// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package main

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"net"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/desync"
)

func res(strategy, target string, ok bool, ms int64) probeResult {
	return probeResult{Type: "result", Strategy: strategy, Target: target, OK: ok, Ms: ms}
}

var allStrategies = []string{"none", "sni", "chunk-8", "chunk-4", "chunk-2", "chunk-1"}

func TestSummarize_PicksStrategyThatWorksOnEveryBlockedTarget(t *testing.T) {
	targets := []string{"a.example", "b.example"}
	results := []probeResult{
		res("none", "a.example", false, 0), res("none", "b.example", false, 0),
		res("sni", "a.example", true, 200), res("sni", "b.example", false, 0),
		res("chunk-4", "a.example", true, 300), res("chunk-4", "b.example", true, 310),
		res("chunk-1", "a.example", true, 400), res("chunk-1", "b.example", true, 410),
	}
	s := summarize(results, allStrategies, targets)
	if !s.Blocked || len(s.BlockedHosts) != 2 {
		t.Fatalf("both targets are blocked: %+v", s)
	}
	if s.Recommended != "chunk-4" || s.Reason != "ok" {
		t.Fatalf("want chunk-4 (full success, cheaper than chunk-1), got %q/%s", s.Recommended, s.Reason)
	}
}

func TestSummarize_TiePrefersCheapestStrategy(t *testing.T) {
	targets := []string{"a.example"}
	results := []probeResult{
		res("none", "a.example", false, 0),
		res("chunk-1", "a.example", true, 100), res("chunk-2", "a.example", true, 90),
		res("sni", "a.example", true, 300),
	}
	if got := summarize(results, allStrategies, targets).Recommended; got != "sni" {
		t.Fatalf("equal success must go to the cheapest (sni), got %q", got)
	}
}

func TestSummarize_NothingBlocked(t *testing.T) {
	targets := []string{"a.example"}
	results := []probeResult{res("none", "a.example", true, 100), res("sni", "a.example", true, 110)}
	s := summarize(results, allStrategies, targets)
	if s.Blocked || s.Recommended != "sni" || s.Reason != "no-block-detected" {
		t.Fatalf("unexpected summary %+v", s)
	}
}

func TestSummarize_NothingWorks(t *testing.T) {
	targets := []string{"a.example"}
	results := []probeResult{
		res("none", "a.example", false, 0), res("sni", "a.example", false, 0), res("chunk-1", "a.example", false, 0),
	}
	s := summarize(results, allStrategies, targets)
	if !s.Blocked || s.Recommended != "" || s.Reason != "none-worked" {
		t.Fatalf("unexpected summary %+v", s)
	}
}

func TestSummarize_OnlyBlockedTargetsDecide(t *testing.T) {
	// b.example is reachable without any split: a strategy failing there must not be penalised,
	// and its result must not count either way.
	targets := []string{"a.example", "b.example"}
	results := []probeResult{
		res("none", "a.example", false, 0), res("none", "b.example", true, 80),
		res("sni", "a.example", true, 200), res("sni", "b.example", false, 0),
	}
	s := summarize(results, allStrategies, targets)
	if s.Recommended != "sni" || s.Reason != "ok" {
		t.Fatalf("sni works on the only blocked target, got %+v", s)
	}
}

func TestParseProbeStrategy(t *testing.T) {
	for _, ok := range []string{"none", "sni", "chunk-1", "chunk-8", "chunk-64"} {
		if _, err := parseProbeStrategy(ok); err != nil {
			t.Errorf("%q should parse: %v", ok, err)
		}
	}
	for _, bad := range []string{"", "chunk", "chunk-0", "chunk-65", "chunk-x", "disorder", "sni; rm"} {
		if _, err := parseProbeStrategy(bad); err == nil {
			t.Errorf("%q must be rejected", bad)
		}
	}
}

// A real TLS handshake through each strategy against a local server: this exercises the splitter
// end to end (the first Write is intercepted, split and delivered; the rest passes through).
func TestProbeTarget_HandshakeSucceedsThroughEveryStrategy(t *testing.T) {
	srv := httptest.NewUnstartedServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) {}))
	srv.StartTLS()
	defer srv.Close()

	pool := x509.NewCertPool()
	pool.AddCert(srv.Certificate())
	base := &tls.Config{RootCAs: pool, MinVersion: tls.VersionTLS12}
	addr := srv.Listener.Addr().String()
	if _, _, err := net.SplitHostPort(addr); err != nil {
		t.Fatal(err)
	}
	d := desync.NewTLSDesyncer(zerolog.Nop(), nil, nil)

	for _, name := range allStrategies {
		st, err := parseProbeStrategy(name)
		if err != nil {
			t.Fatal(err)
		}
		r, hello := probeTarget(context.Background(), d, addr, "example.com", st, base, 3*time.Second, 2)
		if !r.OK {
			t.Errorf("%s: handshake should succeed, got err %q", name, r.Err)
		}
		if hello < 200 {
			t.Errorf("%s: client hello size %d looks wrong", name, hello)
		}
	}
}

func TestProbeTarget_ReportsFailureWithoutRetryStorm(t *testing.T) {
	// Nothing listens on this port: fails fast, once.
	l, _ := net.Listen("tcp", "127.0.0.1:0")
	addr := l.Addr().String()
	_ = l.Close()
	d := desync.NewTLSDesyncer(zerolog.Nop(), nil, nil)
	st, _ := parseProbeStrategy("sni")
	start := time.Now()
	r, _ := probeTarget(context.Background(), d, addr, "example.com", st, &tls.Config{}, 2*time.Second, 2)
	if r.OK || r.Err == "" {
		t.Fatalf("expected a failure with a reason, got %+v", r)
	}
	if time.Since(start) > 3*time.Second {
		t.Fatal("a refused connection must not wait out the timeout")
	}
}
