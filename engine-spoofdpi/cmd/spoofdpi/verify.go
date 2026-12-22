// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package main

import (
	"bufio"
	"context"
	"crypto/tls"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"net"
	"strings"
	"sync"
	"time"
)

// `bypax-proxy verify` answers "does the connection actually work end to end?" - the question the
// old "is the port open" check could not. It completes a REAL TLS handshake (certificate included)
// to a few hosts, through the running proxy (-proxy host:port) or straight through the system route
// (no -proxy, used by the tunnel mode). The handshakes also warm the path: the proxy's DoH
// connection, its DNS cache and the line itself are exercised before the app tells the user
// "connected". One JSON object per line:
//
//	{"type":"result","target":"discord.com","ok":true,"ms":312}
//	{"type":"summary","ok":true,"passed":2,"total":3,"ms":640}
//
// The check passes when at least one host completes a handshake: it proves the path works. Whether a
// given host is reachable is not the proxy's fault (a site can be down), so several are tried.

// Two sites that are commonly blocked, plus one that never is. Going through the proxy, the blocked pair
// also lets the strategy ladder learn what the network needs (it takes two different sites) BEFORE the app
// says "connected", so the first pages the user opens do not pay for the learning.
const verifyDefaultTargets = "discord.com,roblox.com,www.cloudflare.com"

type verifyResult struct {
	Type   string `json:"type"`
	Target string `json:"target"`
	OK     bool   `json:"ok"`
	Ms     int64  `json:"ms"`
	Err    string `json:"err,omitempty"`
}

type verifySummary struct {
	Type   string `json:"type"`
	OK     bool   `json:"ok"`
	Passed int    `json:"passed"`
	Total  int    `json:"total"`
	Ms     int64  `json:"ms"`
}

// bufferedConn lets TLS read through the bufio.Reader that parsed the CONNECT reply.
type bufferedConn struct {
	net.Conn
	r *bufio.Reader
}

func (c *bufferedConn) Read(p []byte) (int, error) { return c.r.Read(p) }

var errProxyRefused = errors.New("proxy refused CONNECT")

// verifyOne performs one handshake. proxy == "" dials the host directly.
func verifyOne(ctx context.Context, proxy, host string, timeout time.Duration, base *tls.Config) (time.Duration, error) {
	ctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	start := time.Now()

	var d net.Dialer
	var conn net.Conn
	var err error
	if proxy != "" {
		if conn, err = d.DialContext(ctx, "tcp", proxy); err != nil {
			return 0, err
		}
	} else if conn, err = d.DialContext(ctx, "tcp", net.JoinHostPort(host, "443")); err != nil {
		return 0, err
	}
	defer conn.Close()
	if dl, ok := ctx.Deadline(); ok {
		_ = conn.SetDeadline(dl)
	}

	tlsConn := conn
	if proxy != "" {
		if _, err := fmt.Fprintf(conn, "CONNECT %s:443 HTTP/1.1\r\nHost: %s:443\r\n\r\n", host, host); err != nil {
			return 0, err
		}
		br := bufio.NewReader(conn)
		status, err := br.ReadString('\n')
		if err != nil {
			return 0, err
		}
		if !strings.Contains(status, " 200") {
			return 0, fmt.Errorf("%w: %s", errProxyRefused, strings.TrimSpace(status))
		}
		for { // skip the reply headers
			line, err := br.ReadString('\n')
			if err != nil {
				return 0, err
			}
			if line == "\r\n" || line == "\n" {
				break
			}
		}
		tlsConn = &bufferedConn{Conn: conn, r: br}
	}

	cfg := base.Clone()
	cfg.ServerName = host
	if err := tls.Client(tlsConn, cfg).HandshakeContext(ctx); err != nil {
		return 0, err
	}
	return time.Since(start), nil
}

func runVerify(args []string, out io.Writer) int {
	fs := flag.NewFlagSet("verify", flag.ContinueOnError)
	fs.SetOutput(io.Discard)
	proxy := fs.String("proxy", "", "host:port of the running proxy; empty = direct (tunnel mode)")
	targetsF := fs.String("targets", verifyDefaultTargets, "comma separated hosts")
	timeoutF := fs.Int("timeout", 5000, "per handshake timeout in ms")
	if err := fs.Parse(args); err != nil {
		fmt.Fprintln(out, `{"type":"error","err":"bad arguments"}`)
		return 2
	}
	var targets []string
	for _, h := range strings.Split(*targetsF, ",") {
		if h = strings.TrimSpace(h); h != "" {
			targets = append(targets, h)
		}
	}
	if len(targets) == 0 {
		fmt.Fprintln(out, `{"type":"error","err":"no targets"}`)
		return 2
	}

	ctx, cancel := context.WithTimeout(context.Background(), time.Duration(*timeoutF)*time.Millisecond+2*time.Second)
	defer cancel()
	base := &tls.Config{MinVersion: tls.VersionTLS12, NextProtos: []string{"h2", "http/1.1"}}
	timeout := time.Duration(*timeoutF) * time.Millisecond

	start := time.Now()
	var mu sync.Mutex
	enc := json.NewEncoder(out)
	passed := 0
	var wg sync.WaitGroup
	for _, h := range targets {
		wg.Add(1)
		go func(h string) {
			defer wg.Done()
			dur, err := verifyOne(ctx, *proxy, h, timeout, base)
			r := verifyResult{Type: "result", Target: h, OK: err == nil, Ms: dur.Milliseconds()}
			if err != nil {
				r.Err = shortErr(err)
			}
			mu.Lock()
			if r.OK {
				passed++
			}
			_ = enc.Encode(r)
			mu.Unlock()
		}(h)
	}
	wg.Wait()
	_ = enc.Encode(verifySummary{
		Type: "summary", OK: passed > 0, Passed: passed, Total: len(targets), Ms: time.Since(start).Milliseconds(),
	})
	return 0
}
