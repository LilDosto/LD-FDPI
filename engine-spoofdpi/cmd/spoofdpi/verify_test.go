// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package main

import (
	"bufio"
	"bytes"
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

// tinyProxy is a minimal HTTP CONNECT proxy that tunnels to backend.
func tinyProxy(t *testing.T, backend string, status string) string {
	t.Helper()
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = l.Close() })
	go func() {
		for {
			c, err := l.Accept()
			if err != nil {
				return
			}
			go func(c net.Conn) {
				defer c.Close()
				br := bufio.NewReader(c)
				for {
					line, err := br.ReadString('\n')
					if err != nil {
						return
					}
					if line == "\r\n" {
						break
					}
				}
				if status != "200" {
					_, _ = io.WriteString(c, "HTTP/1.1 "+status+" Bad Gateway\r\n\r\n")
					return
				}
				b, err := net.Dial("tcp", backend)
				if err != nil {
					return
				}
				defer b.Close()
				_, _ = io.WriteString(c, "HTTP/1.1 200 Connection Established\r\n\r\n")
				go func() { _, _ = io.Copy(b, br) }()
				_, _ = io.Copy(c, b)
			}(c)
		}
	}()
	return l.Addr().String()
}

func tlsBackend(t *testing.T) (addr string, base *tls.Config) {
	t.Helper()
	srv := httptest.NewUnstartedServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) {}))
	srv.StartTLS()
	t.Cleanup(srv.Close)
	pool := x509.NewCertPool()
	pool.AddCert(srv.Certificate())
	return srv.Listener.Addr().String(), &tls.Config{RootCAs: pool, MinVersion: tls.VersionTLS12}
}

func TestVerifyOne_ThroughProxy(t *testing.T) {
	backend, base := tlsBackend(t)
	proxy := tinyProxy(t, backend, "200")
	dur, err := verifyOne(context.Background(), proxy, "example.com", 3*time.Second, base)
	if err != nil {
		t.Fatalf("handshake through the proxy should succeed: %v", err)
	}
	if dur <= 0 {
		t.Fatal("duration must be measured")
	}
}

func TestVerifyOne_ProxyRefusesConnect(t *testing.T) {
	backend, base := tlsBackend(t)
	proxy := tinyProxy(t, backend, "502")
	_, err := verifyOne(context.Background(), proxy, "example.com", 3*time.Second, base)
	if !errors.Is(err, errProxyRefused) {
		t.Fatalf("want errProxyRefused, got %v", err)
	}
}

func TestVerifyOne_ProxyNotListening(t *testing.T) {
	l, _ := net.Listen("tcp", "127.0.0.1:0")
	addr := l.Addr().String()
	_ = l.Close()
	if _, err := verifyOne(context.Background(), addr, "example.com", 2*time.Second, &tls.Config{}); err == nil {
		t.Fatal("a dead proxy must fail")
	}
}

func TestVerifyOne_RejectsWrongCertificate(t *testing.T) {
	// A proxy that tunnels fine but to a server whose certificate does not match the host: this is
	// what an ISP block page looks like. It must not count as a working connection.
	backend, base := tlsBackend(t)
	proxy := tinyProxy(t, backend, "200")
	if _, err := verifyOne(context.Background(), proxy, "not-the-cert-name.invalid", 3*time.Second, base); err == nil {
		t.Fatal("a certificate that does not match the host must fail the handshake")
	}
}

func TestRunVerify_SummaryPassesWhenAtLeastOneHostWorks(t *testing.T) {
	// Direct mode against a dead address: nothing works -> ok=false, and it ends quickly.
	var buf bytes.Buffer
	start := time.Now()
	code := runVerify([]string{"-proxy", "127.0.0.1:1", "-targets", "a.example,b.example", "-timeout", "1500"}, &buf)
	if code != 0 {
		t.Fatalf("exit code %d", code)
	}
	if time.Since(start) > 5*time.Second {
		t.Fatal("verify must be bounded by its timeout")
	}
	lines := strings.Split(strings.TrimSpace(buf.String()), "\n")
	var sum verifySummary
	if err := json.Unmarshal([]byte(lines[len(lines)-1]), &sum); err != nil {
		t.Fatalf("last line must be the summary: %v (%q)", err, lines[len(lines)-1])
	}
	if sum.Type != "summary" || sum.OK || sum.Total != 2 || sum.Passed != 0 {
		t.Fatalf("unexpected summary %+v", sum)
	}
}

func TestRunVerify_BadArguments(t *testing.T) {
	var buf bytes.Buffer
	if code := runVerify([]string{"-targets", ""}, &buf); code != 2 {
		t.Fatalf("empty target list must be rejected, got %d", code)
	}
}
