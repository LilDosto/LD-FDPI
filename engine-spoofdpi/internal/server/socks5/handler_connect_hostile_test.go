// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package socks5

import (
	"context"
	"crypto/tls"
	"io"
	"net"
	"testing"
	"time"

	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/config"
	"github.com/xvzc/spoofdpi/internal/desync"
	"github.com/xvzc/spoofdpi/internal/nettest/dpisim"
	"github.com/xvzc/spoofdpi/internal/netutil"
	"github.com/xvzc/spoofdpi/internal/proto"
)

// The SOCKS5 front end (what the Android app uses) against the common hostile-network suite: see
// package dpisim. Everything but the wire is real: the SOCKS5 success reply, reading the app's
// ClientHello, the strategy ladder and its learning, forwarding the first answer bytes, tunneling the rest.

const (
	firstByteForTests = 150 * time.Millisecond
	lastTryForTests   = 400 * time.Millisecond
)

type socksSession struct{ h *ConnectHandler }

func (s socksSession) Visit(t *testing.T, n *dpisim.Net, host string, sendSNI bool) dpisim.Visit {
	t.Helper()
	before := n.Dials()
	app, proxySide := net.Pipe()
	defer app.Close()

	dst := &netutil.Destination{Host: host, Addrs: []net.IP{net.ParseIP("203.0.113.9")}, Port: 443}
	done := make(chan struct{})
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	go func() {
		// the SOCKS5 server closes the client's connection when the handler returns
		defer close(done)
		defer proxySide.Close()
		_ = s.h.Handle(ctx, proxySide, &proto.SOCKS5Request{}, dst, nil)
	}()

	start := time.Now()
	reply := make([]byte, 10) // VER REP RSV ATYP BND.ADDR(4) BND.PORT(2)
	if _, err := io.ReadFull(app, reply); err != nil || reply[0] != 5 || reply[1] != 0 {
		t.Fatalf("%s: SOCKS5 connect did not succeed: reply=%v err=%v", host, reply, err)
	}

	cfg := &tls.Config{InsecureSkipVerify: true}
	if sendSNI {
		cfg.ServerName = host
	}
	tc := tls.Client(app, cfg)
	hctx, hcancel := context.WithTimeout(ctx, 8*time.Second)
	defer hcancel()
	ok := tc.HandshakeContext(hctx) == nil
	if ok {
		b := make([]byte, 5)
		if _, err := io.ReadFull(tc, b); err != nil || string(b) != "hello" {
			ok = false
		}
	}
	dur := time.Since(start)
	app.Close()
	select {
	case <-done:
	case <-time.After(5 * time.Second):
		t.Fatalf("%s: handler did not finish after the app went away (leaked goroutine/conn)", host)
	}
	return dpisim.Visit{OK: ok, Dur: dur, Attempts: n.Dials() - before}
}

func TestHostileNetwork_SOCKS5(t *testing.T) {
	dpisim.RunSuite(t, dpisim.Factory{
		FirstByte: firstByteForTests,
		LastTry:   lastTryForTests,
		New: func(n *dpisim.Net, smart bool, chunk uint8) dpisim.Session {
			cfg := &config.RuntimeConfig{}
			cfg.HTTPS = config.HTTPSOptions{SplitMode: config.HTTPSSplitModeChunk, ChunkSize: chunk, Auto: smart}
			d := desync.NewTLSDesyncer(zerolog.Nop(), nil, nil).WithHandshakeTimeouts(firstByteForTests, lastTryForTests)
			h := NewConnectHandler(zerolog.Nop(), d, net.TCPAddr{}, cfg)
			h.dial = n.Dial
			return socksSession{h: h}
		},
	})
}
