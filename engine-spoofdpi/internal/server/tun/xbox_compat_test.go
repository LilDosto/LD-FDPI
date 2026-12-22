// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package tun

import (
	"bytes"
	"context"
	"encoding/binary"
	"io"
	"net"
	"strconv"
	"sync"
	"testing"
	"time"

	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/config"
	"github.com/xvzc/spoofdpi/internal/desync"
	"github.com/xvzc/spoofdpi/internal/netutil"
	"github.com/xvzc/spoofdpi/internal/packet"
	"golang.zx2c4.com/wireguard/tun"
)

type loopbackSysNet struct{}

func (loopbackSysNet) TunDevice() tun.Device      { return nil }
func (loopbackSysNet) DefaultRoute() *packet.Route { return nil }
func (loopbackSysNet) FIBID() int                  { return 1 }
func (loopbackSysNet) BindDialer(_ *net.Dialer, _ string, _ net.IP) error {
	return nil
}
func (loopbackSysNet) BuildJobs() ([]netutil.NetworkJob, error) { return nil, nil }

func buildTestClientHello(sni string) []byte {
	var body bytes.Buffer
	// Legacy version TLS 1.2 + 32-byte random
	body.Write([]byte{0x03, 0x03})
	body.Write(bytes.Repeat([]byte{0xab}, 32))
	// Session ID len = 0
	body.WriteByte(0x00)
	// Cipher suites (2 bytes len + TLS_AES_128_GCM_SHA256)
	body.Write([]byte{0x00, 0x02, 0x13, 0x01})
	// Compression methods (1 byte len + null)
	body.Write([]byte{0x01, 0x00})

	var exts bytes.Buffer
	if sni != "" {
		hostBytes := []byte(sni)
		sniEntryLen := 1 + 2 + len(hostBytes)
		sniExtLen := 2 + sniEntryLen
		exts.Write([]byte{0x00, 0x00}) // server_name extension type
		_ = binary.Write(&exts, binary.BigEndian, uint16(sniExtLen))
		_ = binary.Write(&exts, binary.BigEndian, uint16(sniEntryLen))
		exts.WriteByte(0x00) // host_name type
		_ = binary.Write(&exts, binary.BigEndian, uint16(len(hostBytes)))
		exts.Write(hostBytes)
	}
	_ = binary.Write(&body, binary.BigEndian, uint16(exts.Len()))
	body.Write(exts.Bytes())

	var handshake bytes.Buffer
	handshake.WriteByte(0x01) // ClientHello
	bLen := body.Len()
	handshake.Write([]byte{byte(bLen >> 16), byte(bLen >> 8), byte(bLen)})
	handshake.Write(body.Bytes())

	var record bytes.Buffer
	record.Write([]byte{0x16, 0x03, 0x01}) // Handshake TLS 1.0 record header
	_ = binary.Write(&record, binary.BigEndian, uint16(handshake.Len()))
	record.Write(handshake.Bytes())
	return record.Bytes()
}

func startTCPEchoServer(t *testing.T, reply []byte) (*netutil.Destination, func()) {
	t.Helper()
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatalf("listen tcp: %v", err)
	}
	var wg sync.WaitGroup
	wg.Add(1)
	go func() {
		defer wg.Done()
		for {
			c, err := ln.Accept()
			if err != nil {
				return
			}
			go func(conn net.Conn) {
				defer conn.Close()
				buf := make([]byte, 4096)
				n, rErr := conn.Read(buf)
				if rErr != nil || n == 0 {
					return
				}
				if reply != nil {
					_, _ = conn.Write(reply)
				} else {
					_, _ = conn.Write(buf[:n])
				}
			}(c)
		}
	}()
	tcpAddr := ln.Addr().(*net.TCPAddr)
	dst := &netutil.Destination{
		Port:  tcpAddr.Port,
		Addrs: []net.IP{tcpAddr.IP},
	}
	return dst, func() {
		_ = ln.Close()
		wg.Wait()
	}
}

func TestShouldSkipTLSDesync(t *testing.T) {
	shouldSkip := []string{
		"assets1.xboxlive.com",
		"XVCF1.XBOXLIVE.COM.",
		"xbox.com",
		"licensing.mp.microsoft.com",
		"tlu.dl.delivery.mp.microsoft.com",
		"login.live.com",
		"login.microsoftonline.com",
		"storeedgefd.dsx.mp.microsoft.com",
		"1234.playfabapi.com",
		"steamcontent.com",
		"epicgames.com",
		"riotgames.com",
		"battle.net",
		"ea.com",
		"ubisoft.com",
	}
	for _, host := range shouldSkip {
		if !shouldSkipTLSDesync(host) {
			t.Errorf("expected shouldSkipTLSDesync(%q) = true, got false", host)
		}
	}

	shouldDesync := []string{
		"",
		"discord.com",
		"gateway.discord.gg",
		"roblox.com",
		"example.com",
		"notxboxlive.com",
	}
	for _, host := range shouldDesync {
		if shouldSkipTLSDesync(host) {
			t.Errorf("expected shouldSkipTLSDesync(%q) = false, got true", host)
		}
	}
}

func TestTCPHandlerNonSNIPassthrough(t *testing.T) {
	dst, stop := startTCPEchoServer(t, nil)
	defer stop()

	cfg := config.DefaultConfig().Runtime
	h := NewTCPHandler(zerolog.Nop(), desync.NewTLSDesyncer(zerolog.Nop(), nil, nil), nil, &cfg)

	cases := []struct {
		name    string
		payload []byte
	}{
		{
			name:    "client_hello_without_sni",
			payload: buildTestClientHello(""),
		},
		{
			name: "non_client_hello_tls_record",
			payload: []byte{
				0x16, 0x03, 0x03, 0x00, 0x06,
				0x0b, 0x00, 0x00, 0x02, 0xaa, 0xbb,
			},
		},
	}

	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			clientSide, serverSide := net.Pipe()
			defer clientSide.Close()

			ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
			defer cancel()

			done := make(chan struct{})
			go func() {
				h.Handle(ctx, serverSide, dst, loopbackSysNet{})
				close(done)
			}()

			if _, err := clientSide.Write(tc.payload); err != nil {
				t.Fatalf("write payload: %v", err)
			}
			reply := make([]byte, len(tc.payload))
			_ = clientSide.SetReadDeadline(time.Now().Add(2 * time.Second))
			if _, err := io.ReadFull(clientSide, reply); err != nil {
				t.Fatalf("expected echoed passthrough payload, got err: %v", err)
			}
			if !bytes.Equal(reply, tc.payload) {
				t.Fatalf("payload mismatch: got %x want %x", reply, tc.payload)
			}
			_ = clientSide.Close()
			<-done
		})
	}
}

func TestTCPHandlerXboxDomainSkipsDesync(t *testing.T) {
	dst, stop := startTCPEchoServer(t, nil)
	defer stop()

	cfg := config.DefaultConfig().Runtime
	cfg.HTTPS.SplitMode = config.HTTPSSplitModeChunk
	cfg.HTTPS.ChunkSize = 1
	cfg.HTTPS.Skip = false

	h := NewTCPHandler(zerolog.Nop(), desync.NewTLSDesyncer(zerolog.Nop(), nil, nil), nil, &cfg)

	payload := buildTestClientHello("assets1.xboxlive.com")
	clientSide, serverSide := net.Pipe()
	defer clientSide.Close()

	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()

	done := make(chan struct{})
	go func() {
		h.Handle(ctx, serverSide, dst, loopbackSysNet{})
		close(done)
	}()

	if _, err := clientSide.Write(payload); err != nil {
		t.Fatalf("write payload: %v", err)
	}
	reply := make([]byte, len(payload))
	_ = clientSide.SetReadDeadline(time.Now().Add(2 * time.Second))
	if _, err := io.ReadFull(clientSide, reply); err != nil {
		t.Fatalf("expected intact xbox ClientHello echo, got err: %v", err)
	}
	if !bytes.Equal(reply, payload) {
		t.Fatalf("ClientHello mismatch: got %x want %x", reply, payload)
	}
	_ = clientSide.Close()
	<-done
}

type mockUDPConn struct {
	net.Conn
	remoteAddr net.Addr
}

func (m *mockUDPConn) RemoteAddr() net.Addr { return m.remoteAddr }

func TestUDPHandlerConeNATReusesExternalPort(t *testing.T) {
	// Start two distinct UDP responders A and B so we can observe the external source port
	// presented by UDPHandler to multiple peers from the same client endpoint.
	pcA, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatalf("listen A: %v", err)
	}
	defer pcA.Close()

	pcB, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatalf("listen B: %v", err)
	}
	defer pcB.Close()

	// Unsolicited third peer C for Full-Cone inbound delivery test.
	pcC, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatalf("listen C: %v", err)
	}
	defer pcC.Close()

	seenA := make(chan *net.UDPAddr, 1)
	seenB := make(chan *net.UDPAddr, 1)

	go func() {
		buf := make([]byte, 512)
		n, addr, rErr := pcA.ReadFrom(buf)
		if rErr == nil {
			seenA <- addr.(*net.UDPAddr)
			_, _ = pcA.WriteTo(append([]byte("A:"), buf[:n]...), addr)
		}
	}()
	go func() {
		buf := make([]byte, 512)
		n, addr, rErr := pcB.ReadFrom(buf)
		if rErr == nil {
			seenB <- addr.(*net.UDPAddr)
			_, _ = pcB.WriteTo(append([]byte("B:"), buf[:n]...), addr)
		}
	}()

	cfg := config.DefaultConfig().Runtime
	h := NewUDPHandler(zerolog.Nop(), desync.NewUDPDesyncer(zerolog.Nop(), nil, nil), nil, &cfg, nil)

	type injectedPkt struct {
		srcIP   net.IP
		srcPort uint16
		dstIP   net.IP
		dstPort uint16
		payload []byte
	}
	injectedCh := make(chan injectedPkt, 1)

	stackCtx, stackCancel := context.WithCancel(context.Background())
	defer stackCancel()

	h.AttachInjector(stackCtx, func(srcIP net.IP, srcPort uint16, dstIP net.IP, dstPort uint16, payload []byte) {
		injectedCh <- injectedPkt{
			srcIP:   srcIP,
			srcPort: srcPort,
			dstIP:   dstIP,
			dstPort: dstPort,
			payload: payload,
		}
	})

	clientAddr := &net.UDPAddr{IP: net.ParseIP("10.88.0.1"), Port: 3074}

	// Flow A
	cA, sA := net.Pipe()
	defer cA.Close()
	addrA := pcA.LocalAddr().(*net.UDPAddr)
	dstA := &netutil.Destination{Port: addrA.Port, Addrs: []net.IP{addrA.IP}}
	go h.Handle(stackCtx, &mockUDPConn{Conn: sA, remoteAddr: clientAddr}, dstA, loopbackSysNet{})

	// Flow B from the exact same client IP:Port (10.88.0.1:3074)
	cB, sB := net.Pipe()
	defer cB.Close()
	addrB := pcB.LocalAddr().(*net.UDPAddr)
	dstB := &netutil.Destination{Port: addrB.Port, Addrs: []net.IP{addrB.IP}}
	go h.Handle(stackCtx, &mockUDPConn{Conn: sB, remoteAddr: clientAddr}, dstB, loopbackSysNet{})

	if _, err := cA.Write([]byte("pingA")); err != nil {
		t.Fatalf("write A: %v", err)
	}
	if _, err := cB.Write([]byte("pingB")); err != nil {
		t.Fatalf("write B: %v", err)
	}

	var extA, extB *net.UDPAddr
	select {
	case extA = <-seenA:
	case <-time.After(2 * time.Second):
		t.Fatal("timeout waiting for packet at peer A")
	}
	select {
	case extB = <-seenB:
	case <-time.After(2 * time.Second):
		t.Fatal("timeout waiting for packet at peer B")
	}

	if !extA.IP.Equal(extB.IP) || extA.Port != extB.Port {
		t.Fatalf("expected Endpoint-Independent external mapping, got A=%s B=%s", extA, extB)
	}

	// Verify both replies return to their respective flow sockets concurrently
	// (net.Pipe writes are unbuffered/synchronous, so A and B may finish in either order).
	errChA := make(chan error, 1)
	errChB := make(chan error, 1)
	go func() {
		repBuf := make([]byte, 64)
		_ = cA.SetReadDeadline(time.Now().Add(2 * time.Second))
		nA, rErr := cA.Read(repBuf)
		if rErr != nil {
			errChA <- rErr
			return
		}
		if string(repBuf[:nA]) != "A:pingA" {
			errChA <- io.ErrUnexpectedEOF
			return
		}
		errChA <- nil
	}()
	go func() {
		repBuf := make([]byte, 64)
		_ = cB.SetReadDeadline(time.Now().Add(2 * time.Second))
		nB, rErr := cB.Read(repBuf)
		if rErr != nil {
			errChB <- rErr
			return
		}
		if string(repBuf[:nB]) != "B:pingB" {
			errChB <- io.ErrUnexpectedEOF
			return
		}
		errChB <- nil
	}()
	if err := <-errChA; err != nil {
		t.Fatalf("reply A failed: %v", err)
	}
	if err := <-errChB; err != nil {
		t.Fatalf("reply B failed: %v", err)
	}

	// Unsolicited inbound packet from peer C to the shared external mapped port.
	if _, err := pcC.WriteTo([]byte("unsolicited-xbox-peer"), extA); err != nil {
		t.Fatalf("write unsolicited C: %v", err)
	}
	addrC := pcC.LocalAddr().(*net.UDPAddr)
	select {
	case pkt := <-injectedCh:
		if !pkt.srcIP.Equal(addrC.IP) || pkt.srcPort != uint16(addrC.Port) {
			t.Fatalf("unexpected injected src: %s:%d want %s", pkt.srcIP, pkt.srcPort, addrC)
		}
		if !pkt.dstIP.Equal(clientAddr.IP) || pkt.dstPort != uint16(clientAddr.Port) {
			t.Fatalf("unexpected injected dst: %s:%d want %s", pkt.dstIP, pkt.dstPort, clientAddr)
		}
		if string(pkt.payload) != "unsolicited-xbox-peer" {
			t.Fatalf("unexpected injected payload: %q", string(pkt.payload))
		}
	case <-time.After(2 * time.Second):
		t.Fatal("timeout waiting for Full-Cone unsolicited UDP injection")
	}

	// Verify context cancellation cleans up NAT session.
	key := net.JoinHostPort(clientAddr.IP.String(), strconv.Itoa(clientAddr.Port))
	stackCancel()
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		h.natMu.Lock()
		_, stillExists := h.natSessions[key]
		h.natMu.Unlock()
		if !stillExists {
			return
		}
		time.Sleep(20 * time.Millisecond)
	}
	t.Fatalf("expected NAT session %s to be cleaned up after context cancel", key)
}
