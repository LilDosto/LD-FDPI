// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package dns

import (
	"context"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"sync/atomic"
	"testing"
	"time"

	mdns "github.com/miekg/dns"
	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/config"
)

// fakeDoH answers every A query with ip (or with an empty answer when ip == "").
func fakeDoH(t *testing.T, ip string, hits *atomic.Int32) *httptest.Server {
	t.Helper()
	return httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits.Add(1)
		body, _ := io.ReadAll(r.Body)
		q := new(mdns.Msg)
		if err := q.Unpack(body); err != nil {
			http.Error(w, "bad", http.StatusBadRequest)
			return
		}
		resp := new(mdns.Msg)
		resp.SetReply(q)
		if ip != "" {
			resp.Answer = append(resp.Answer, &mdns.A{
				Hdr: mdns.RR_Header{Name: q.Question[0].Name, Rrtype: mdns.TypeA, Class: mdns.ClassINET, Ttl: 60},
				A:   net.ParseIP(ip),
			})
		}
		out, _ := resp.Pack()
		w.Header().Set("Content-Type", "application/dns-message")
		_, _ = w.Write(out)
	}))
}

func newTestClient(primaryURL string, httpc *http.Client) (*Client, *config.RuntimeConfig) {
	cfg := &config.RuntimeConfig{}
	cfg.DNS.Mode = config.DNSModeHTTPS
	cfg.DNS.HTTPSURL = primaryURL
	cfg.DNS.QType = config.DNSQueryIPv4
	return &Client{
		logger: zerolog.Nop(),
		https:  &httpsResolver{logger: zerolog.Nop(), client: httpc},
		cfg:    cfg,
	}, cfg
}

func setFallbacks(t *testing.T, urls ...string) {
	t.Helper()
	old := dohFallbacks
	dohFallbacks = urls
	t.Cleanup(func() { dohFallbacks = old })
}

func ctxWithBudget() (context.Context, context.CancelFunc) {
	return context.WithTimeout(context.Background(), lookupBudget)
}

func TestLookup_DeadPrimaryFallsBackToNextDoH(t *testing.T) {
	var fbHits atomic.Int32
	fb := fakeDoH(t, "203.0.113.7", &fbHits)
	defer fb.Close()

	// Nothing listens on port 1: the primary fails at once.
	c, cfg := newTestClient("https://127.0.0.1:1/dns-query", fb.Client())
	setFallbacks(t, fb.URL+"/dns-query")

	ctx, cancel := ctxWithBudget()
	defer cancel()
	addrs, _, err := c.lookup(ctx, cfg, "blocked.example", []uint16{mdns.TypeA})
	if err != nil {
		t.Fatalf("fallback should have answered, got %v", err)
	}
	if len(addrs) != 1 || addrs[0] != mustAddr("203.0.113.7") {
		t.Fatalf("unexpected answer %v", addrs)
	}
	if fbHits.Load() == 0 {
		t.Fatal("fallback server was never asked")
	}
}

func TestLookup_HealthyPrimaryDoesNotTouchFallbacks(t *testing.T) {
	var pHits, fbHits atomic.Int32
	primary := fakeDoH(t, "198.51.100.1", &pHits)
	defer primary.Close()
	fb := fakeDoH(t, "203.0.113.7", &fbHits)
	defer fb.Close()

	c, cfg := newTestClient(primary.URL+"/dns-query", primary.Client())
	setFallbacks(t, fb.URL+"/dns-query")

	ctx, cancel := ctxWithBudget()
	defer cancel()
	addrs, _, err := c.lookup(ctx, cfg, "ok.example", []uint16{mdns.TypeA})
	if err != nil || len(addrs) != 1 || addrs[0] != mustAddr("198.51.100.1") {
		t.Fatalf("primary answer expected, got %v / %v", addrs, err)
	}
	if fbHits.Load() != 0 {
		t.Fatalf("fallback must stay idle, got %d hits", fbHits.Load())
	}
}

func TestLookup_NameNotFoundSkipsFallbacks(t *testing.T) {
	var pHits, fbHits atomic.Int32
	primary := fakeDoH(t, "", &pHits) // empty answer = "record not found"
	defer primary.Close()
	fb := fakeDoH(t, "203.0.113.7", &fbHits)
	defer fb.Close()

	c, cfg := newTestClient(primary.URL+"/dns-query", primary.Client())
	setFallbacks(t, fb.URL+"/dns-query")

	ctx, cancel := ctxWithBudget()
	defer cancel()
	if _, _, err := c.lookup(ctx, cfg, "nope.example", []uint16{mdns.TypeA}); err == nil {
		t.Fatal("a missing name must stay an error")
	}
	if fbHits.Load() != 0 {
		t.Fatalf("a missing name must not trigger fallbacks, got %d hits", fbHits.Load())
	}
}

func TestLookup_AllServersDeadReturnsErrorWithinBudget(t *testing.T) {
	c, cfg := newTestClient("https://127.0.0.1:1/dns-query", &http.Client{Timeout: time.Second})
	setFallbacks(t, "https://127.0.0.1:2/dns-query", "https://127.0.0.1:3/dns-query")

	ctx, cancel := ctxWithBudget()
	defer cancel()
	start := time.Now()
	if _, _, err := c.lookup(ctx, cfg, "x.example", []uint16{mdns.TypeA}); err == nil {
		t.Fatal("expected an error when every server is down")
	}
	if d := time.Since(start); d > lookupBudget {
		t.Fatalf("took %v, over the %v budget", d, lookupBudget)
	}
}

func mustAddr(s string) netip.Addr { return netip.MustParseAddr(s) }
