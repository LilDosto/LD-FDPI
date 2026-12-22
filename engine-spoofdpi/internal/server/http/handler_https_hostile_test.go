// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package http

import (
	"bufio"
	"context"
	"crypto/tls"
	"io"
	"net"
	"strings"
	"testing"
	"time"

	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/config"
	"github.com/xvzc/spoofdpi/internal/desync"
	"github.com/xvzc/spoofdpi/internal/nettest/dpisim"
	"github.com/xvzc/spoofdpi/internal/netutil"
)

// The HTTP CONNECT front end (Windows Normal Mode) against the common hostile-network suite: see
// package dpisim. Everything but the wire is real: the CONNECT reply, reading the browser's ClientHello,
// the strategy ladder and its learning, forwarding the first answer bytes, tunneling the rest.

const (
	firstByteForTests = 150 * time.Millisecond
	lastTryForTests   = 400 * time.Millisecond
)

type connectSession struct{ h *HTTPSHandler }

type bufConn struct {
	net.Conn
	r *bufio.Reader
}

func (c *bufConn) Read(p []byte) (int, error) { return c.r.Read(p) }

func (s connectSession) Visit(t *testing.T, n *dpisim.Net, host string, sendSNI bool) dpisim.Visit {
	t.Helper()
	before := n.Dials()
	browser, proxySide := net.Pipe()
	defer browser.Close()

	dst := &netutil.Destination{Host: host, Addrs: []net.IP{net.ParseIP("203.0.113.9")}, Port: 443}
	done := make(chan struct{})
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	go func() {
		// handleNewConnection (http.go) closes the browser's connection when HandleRequest returns
		// (`defer netutil.CloseConns(conn)`); without that the browser would wait forever.
		defer close(done)
		defer proxySide.Close()
		_ = s.h.HandleRequest(ctx, proxySide, dst, nil)
	}()

	start := time.Now()
	br := bufio.NewReader(browser)
	status, err := br.ReadString('\n')
	if err != nil || !strings.Contains(status, " 200") {
		t.Fatalf("%s: proxy did not answer CONNECT with 200: %q %v", host, status, err)
	}
	for {
		line, err := br.ReadString('\n')
		if err != nil {
			t.Fatalf("%s: reading CONNECT reply: %v", host, err)
		}
		if line == "\r\n" || line == "\n" {
			break
		}
	}

	cfg := &tls.Config{InsecureSkipVerify: true}
	if sendSNI {
		cfg.ServerName = host
	}
	tc := tls.Client(&bufConn{Conn: browser, r: br}, cfg)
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
	browser.Close()
	select {
	case <-done:
	case <-time.After(5 * time.Second):
		t.Fatalf("%s: handler did not finish after the browser went away (leaked goroutine/conn)", host)
	}
	return dpisim.Visit{OK: ok, Dur: dur, Attempts: n.Dials() - before}
}

func TestHostileNetwork_HTTPConnect(t *testing.T) {
	dpisim.RunSuite(t, dpisim.Factory{
		FirstByte: firstByteForTests,
		LastTry:   lastTryForTests,
		New: func(n *dpisim.Net, smart bool, chunk uint8) dpisim.Session {
			cfg := &config.RuntimeConfig{}
			cfg.HTTPS = config.HTTPSOptions{SplitMode: config.HTTPSSplitModeChunk, ChunkSize: chunk, Auto: smart}
			d := desync.NewTLSDesyncer(zerolog.Nop(), nil, nil).WithHandshakeTimeouts(firstByteForTests, lastTryForTests)
			h := NewHTTPSHandler(zerolog.Nop(), d, cfg)
			h.dial = n.Dial
			return connectSession{h: h}
		},
	})
}
