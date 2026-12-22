// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

// Package dpisim simulates the wire between the proxy and a TLS server, with a DPI box in the middle.
// It exists for tests only: they drive the REAL proxy code (CONNECT or SOCKS5 handler, strategy ladder,
// tunneling) against a REAL TLS server and a real crypto/tls client, and vary only the network.
//
// net.Pipe keeps every Write as one "segment", which is exactly the granularity a DPI box reasons about.
// The box reassembles the first MaxSegs segments of a connection and blocks it if it can read a blocked
// host name in them. That one parameter reproduces the range seen in practice:
//
//	light       (1 segment)  reads only the first segment: splitting the name anywhere works
//	medium                   rebuilds a name split byte by byte (sni mode), but not a hello cut in 2-byte chunks
//	heavy                    reads so many segments that only 1-byte chunks stay hidden
//	impossible               reads everything: nothing helps
//
// A blocked connection is either reset at once or has its packets silently swallowed (the nastier case:
// the client only notices by timing out).
package dpisim

import (
	"bytes"
	"context"
	"crypto/tls"
	"fmt"
	"io"
	"net"
	"net/http/httptest"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/xvzc/spoofdpi/internal/netutil"
	"github.com/xvzc/spoofdpi/internal/proto"
)

type Behaviour int

const (
	Reset Behaviour = iota // the connection is torn down at once
	Drop                   // packets are swallowed, nothing is answered
)

func (b Behaviour) String() string {
	if b == Drop {
		return "drop"
	}
	return "reset"
}

// Net is one simulated network. It is safe to reconfigure it between (not during) connections.
type Net struct {
	mu        sync.Mutex
	maxSegs   int
	blocked   map[string]bool
	behaviour Behaviour
	cert      tls.Certificate

	// Slow makes an honest, unblocked server answer this much late.
	Slow time.Duration

	dials atomic.Int32
}

func New(t testing.TB) *Net {
	t.Helper()
	srv := httptest.NewUnstartedServer(nil)
	srv.StartTLS()
	cert := srv.TLS.Certificates[0]
	srv.Close()
	return &Net{cert: cert, blocked: map[string]bool{}}
}

// Configure sets the DPI strength (0 = no DPI), what it does to a blocked connection and which hosts it blocks.
func (n *Net) Configure(maxSegs int, beh Behaviour, blockedHosts ...string) {
	n.mu.Lock()
	defer n.mu.Unlock()
	n.maxSegs, n.behaviour = maxSegs, beh
	n.blocked = map[string]bool{}
	for _, h := range blockedHosts {
		n.blocked[h] = true
	}
}

// Dials is the number of connections opened so far (each retry of a handshake is one more).
func (n *Net) Dials() int { return int(n.dials.Load()) }

// Dial opens a connection through the DPI box to a fresh TLS server. It has the shape handlers expect.
func (n *Net) Dial(_ context.Context, _ *netutil.Destination, _ time.Duration) (net.Conn, error) {
	n.dials.Add(1)
	engine, dpiIn := net.Pipe()
	dpiOut, server := net.Pipe()
	go n.serve(server)
	go n.middlebox(dpiIn, dpiOut)
	return engine, nil
}

func (n *Net) serve(c net.Conn) {
	defer c.Close()
	tc := tls.Server(c, &tls.Config{Certificates: []tls.Certificate{n.cert}})
	if err := tc.Handshake(); err != nil {
		return
	}
	_, _ = tc.Write([]byte("hello"))
	_, _ = io.Copy(io.Discard, tc)
}

func (n *Net) middlebox(in, out net.Conn) {
	defer in.Close()
	defer out.Close()

	n.mu.Lock()
	maxSegs, beh, slow := n.maxSegs, n.behaviour, n.Slow
	blocked := make([]string, 0, len(n.blocked))
	for h := range n.blocked {
		blocked = append(blocked, h)
	}
	n.mu.Unlock()

	var segs [][]byte
	collected, want := 0, -1
	buf := make([]byte, 64*1024)
	for maxSegs > 0 && len(segs) < maxSegs && (want < 0 || collected < want) {
		k, err := in.Read(buf)
		if err != nil {
			return
		}
		segs = append(segs, append([]byte(nil), buf[:k]...))
		collected += k
		if want < 0 && collected >= 5 {
			head := bytes.Join(segs, nil)
			want = 5 + int(head[3])<<8 + int(head[4]) // TLS record length: the whole ClientHello
		}
	}

	seen := bytes.Join(segs, nil)
	for _, h := range blocked {
		if maxSegs > 0 && bytes.Contains(seen, []byte(h)) {
			if beh == Reset {
				return
			}
			_, _ = io.Copy(io.Discard, in)
			return
		}
	}

	for _, s := range segs {
		if _, err := out.Write(s); err != nil {
			return
		}
	}
	go func() { _, _ = io.Copy(out, in) }()
	if slow > 0 {
		time.Sleep(slow)
	}
	_, _ = io.Copy(in, out)
}

// HostName / Hosts give distinct, equally long names so the segment arithmetic below holds for all of them.
func HostName(i int) string { return fmt.Sprintf("site%02d.blocked.example", i) }

func Hosts(n int) []string {
	out := make([]string, n)
	for i := range out {
		out[i] = HostName(i)
	}
	return out
}

// Params derives the DPI strengths from a real ClientHello, so the numbers stay right if the hello size
// or the host name length changes.
func Params(t testing.TB) (medium, heavy, impossible int) {
	t.Helper()
	host := HostName(0)
	c1, c2 := net.Pipe()
	go func() {
		_ = tls.Client(c1, &tls.Config{ServerName: host, InsecureSkipVerify: true}).Handshake()
	}()
	_ = c2.SetReadDeadline(time.Now().Add(2 * time.Second))
	msg, err := proto.ReadTLSMessage(c2)
	_ = c2.Close()
	_ = c1.Close()
	if err != nil {
		t.Fatal(err)
	}
	_, end, err := msg.ExtractSNIOffset()
	if err != nil {
		t.Fatal(err)
	}
	medium = 1 + len(host) // sni mode: a prefix segment, then one segment per byte of the name
	heavy = (end + 1) / 2  // 2-byte chunks reveal `end` bytes by then; 1-byte chunks only half of it
	impossible = end + 20  // sees even 1-byte chunks completely
	if !(medium*2 < end && heavy > medium) {
		t.Fatalf("unexpected hello geometry: end=%d medium=%d heavy=%d", end, medium, heavy)
	}
	return
}
