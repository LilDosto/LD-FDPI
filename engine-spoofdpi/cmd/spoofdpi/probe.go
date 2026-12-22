// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package main

import (
	"bytes"
	"context"
	"crypto/tls"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"net"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/config"
	"github.com/xvzc/spoofdpi/internal/desync"
	"github.com/xvzc/spoofdpi/internal/dns"
	"github.com/xvzc/spoofdpi/internal/proto"
)

// `bypax-proxy probe` finds out which ClientHello-splitting strategy works on THIS network.
//
// It opens no proxy and touches no system setting. For every strategy it performs a real TLS
// handshake (certificate verification included) against sites that are blocked on the line,
// sending the ClientHello through the same split code the proxy uses. Go's TLS client offers
// the post-quantum key share by default, so its ClientHello is as large as a modern browser's.
// One JSON object is printed per line so a UI can follow the progress.
//
//	{"type":"result","strategy":"sni","target":"discord.com","ok":true,"ms":214}
//	{"type":"summary","blocked":true,"recommended":"sni", ...}

const (
	probeDefaultTargets    = "discord.com,roblox.com"
	probeDefaultStrategies = "none,sni,chunk-8,chunk-4,chunk-2,chunk-1"
	probeDefaultDoH        = "https://1.1.1.1/dns-query"
)

// preference: when several strategies work equally well, take the one that sends the fewest,
// largest segments (cheapest for the connection).
var probePreference = []string{"sni", "chunk-8", "chunk-4", "chunk-2", "chunk-1"}

type probeStrategy struct {
	Name string
	Opts config.HTTPSOptions
}

func parseProbeStrategy(name string) (probeStrategy, error) {
	switch {
	case name == "none":
		return probeStrategy{name, config.HTTPSOptions{SplitMode: config.HTTPSSplitModeNone}}, nil
	case name == "sni":
		return probeStrategy{name, config.HTTPSOptions{SplitMode: config.HTTPSSplitModeSNI}}, nil
	case strings.HasPrefix(name, "chunk-"):
		var n int
		if _, err := fmt.Sscanf(name, "chunk-%d", &n); err != nil || n < 1 || n > 64 {
			return probeStrategy{}, fmt.Errorf("bad chunk size in %q", name)
		}
		return probeStrategy{name, config.HTTPSOptions{
			SplitMode: config.HTTPSSplitModeChunk, ChunkSize: uint8(n),
		}}, nil
	}
	return probeStrategy{}, fmt.Errorf("unknown strategy %q", name)
}

type probeResult struct {
	Type     string `json:"type"`
	Strategy string `json:"strategy"`
	Target   string `json:"target"`
	OK       bool   `json:"ok"`
	Ms       int64  `json:"ms"`
	Err      string `json:"err,omitempty"`
}

type probeScore struct {
	Strategy string `json:"strategy"`
	OK       int    `json:"ok"`
	Total    int    `json:"total"`
	AvgMs    int64  `json:"avg_ms"`
}

type probeSummary struct {
	Type         string       `json:"type"`
	Blocked      bool         `json:"blocked"`
	BlockedHosts []string     `json:"blocked_hosts"`
	Recommended  string       `json:"recommended"`
	Scores       []probeScore `json:"scores"`
	HelloBytes   int          `json:"hello_bytes"`
	Reason       string       `json:"reason"`
}

// helloSplitter sends the first Write (the ClientHello) through the desyncer and passes
// everything else straight through.
type helloSplitter struct {
	net.Conn
	d     *desync.TLSDesyncer
	opts  config.HTTPSOptions
	ctx   context.Context
	sent  bool
	hello int
}

func (c *helloSplitter) Write(p []byte) (int, error) {
	if c.sent {
		return c.Conn.Write(p)
	}
	c.sent = true
	c.hello = len(p)
	msg, err := proto.ReadTLSMessage(bytes.NewReader(p))
	if err != nil || !msg.IsClientHello() {
		return c.Conn.Write(p)
	}
	if _, err := c.d.Desync(c.ctx, c.Conn, msg, &c.opts); err != nil {
		return 0, err
	}
	return len(p), nil
}

// probeOnce performs one full TLS handshake with the strategy. It returns the duration and the
// size of the ClientHello it sent.
func probeOnce(
	ctx context.Context,
	d *desync.TLSDesyncer,
	addr, host string,
	st probeStrategy,
	base *tls.Config,
	timeout time.Duration,
) (time.Duration, int, error) {
	ctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()

	start := time.Now()
	raw, err := (&net.Dialer{}).DialContext(ctx, "tcp", addr)
	if err != nil {
		return 0, 0, err
	}
	defer raw.Close()

	sp := &helloSplitter{Conn: raw, d: d, opts: st.Opts, ctx: ctx}
	cfg := base.Clone()
	cfg.ServerName = host
	tc := tls.Client(sp, cfg)
	if err := tc.HandshakeContext(ctx); err != nil {
		return 0, sp.hello, err
	}
	return time.Since(start), sp.hello, nil
}

// probeTarget tries one strategy on one target. A target counts as working only if two
// handshakes in a row succeed (a single lucky one is how "sometimes it opens" happens); the
// second attempt is skipped as soon as the first fails.
func probeTarget(
	ctx context.Context,
	d *desync.TLSDesyncer,
	addr, host string,
	st probeStrategy,
	base *tls.Config,
	timeout time.Duration,
	attempts int,
) (probeResult, int) {
	res := probeResult{Type: "result", Strategy: st.Name, Target: host}
	var total time.Duration
	hello := 0
	for i := 0; i < attempts; i++ {
		dur, h, err := probeOnce(ctx, d, addr, host, st, base, timeout)
		if h > hello {
			hello = h
		}
		if err != nil {
			res.Err = shortErr(err)
			return res, hello
		}
		total += dur
	}
	res.OK = true
	res.Ms = (total / time.Duration(attempts)).Milliseconds()
	return res, hello
}

func shortErr(err error) string {
	s := err.Error()
	switch {
	case strings.Contains(s, "reset"):
		return "reset"
	case strings.Contains(s, "deadline") || strings.Contains(s, "timeout") || strings.Contains(s, "i/o timeout"):
		return "timeout"
	case strings.Contains(s, "certificate"):
		return "certificate"
	case strings.Contains(s, "EOF"):
		return "closed"
	}
	if len(s) > 80 {
		s = s[:80]
	}
	return s
}

// summarize picks the recommendation. Only targets the plain (no-split) handshake could NOT reach
// count: on a target that is open anyway every strategy "works" and says nothing.
func summarize(results []probeResult, order []string, targets []string) probeSummary {
	sum := probeSummary{Type: "summary", BlockedHosts: []string{}, Scores: []probeScore{}}

	baseline := map[string]bool{} // target -> reachable without any split
	hasBaseline := false
	for _, r := range results {
		if r.Strategy == "none" {
			hasBaseline = true
			baseline[r.Target] = r.OK
		}
	}
	for _, t := range targets {
		if hasBaseline && !baseline[t] {
			sum.BlockedHosts = append(sum.BlockedHosts, t)
		}
	}
	sum.Blocked = len(sum.BlockedHosts) > 0

	counted := map[string]bool{}
	for _, t := range sum.BlockedHosts {
		counted[t] = true
	}
	if !sum.Blocked { // nothing blocked: score against every target
		for _, t := range targets {
			counted[t] = true
		}
	}

	type acc struct {
		ok, total int
		ms        int64
	}
	by := map[string]*acc{}
	for _, r := range results {
		if r.Strategy == "none" || !counted[r.Target] {
			continue
		}
		a := by[r.Strategy]
		if a == nil {
			a = &acc{}
			by[r.Strategy] = a
		}
		a.total++
		if r.OK {
			a.ok++
			a.ms += r.Ms
		}
	}
	for _, name := range order {
		a := by[name]
		if a == nil {
			continue
		}
		s := probeScore{Strategy: name, OK: a.ok, Total: a.total}
		if a.ok > 0 {
			s.AvgMs = a.ms / int64(a.ok)
		}
		sum.Scores = append(sum.Scores, s)
	}

	if !sum.Blocked {
		sum.Recommended = "sni"
		sum.Reason = "no-block-detected"
		return sum
	}

	// best success ratio first; ties go to the preferred (cheapest) strategy
	rank := map[string]int{}
	for i, n := range probePreference {
		rank[n] = i
	}
	best := -1.0
	for _, s := range sum.Scores {
		if s.Total == 0 {
			continue
		}
		ratio := float64(s.OK) / float64(s.Total)
		if ratio > best || (ratio == best && rank[s.Strategy] < rank[sum.Recommended]) {
			best = ratio
			sum.Recommended = s.Strategy
		}
	}
	switch {
	case best <= 0:
		sum.Recommended = ""
		sum.Reason = "none-worked"
	case best < 1:
		sum.Reason = "partial"
	default:
		sum.Reason = "ok"
	}
	return sum
}

func runProbe(args []string, out io.Writer) int {
	fs := flag.NewFlagSet("probe", flag.ContinueOnError)
	fs.SetOutput(io.Discard)
	targetsF := fs.String("targets", probeDefaultTargets, "comma separated hosts blocked on the line")
	stratsF := fs.String("strategies", probeDefaultStrategies, "comma separated strategies")
	dohF := fs.String("doh", probeDefaultDoH, "DNS-over-HTTPS URL (IP based)")
	timeoutF := fs.Int("timeout", 4000, "per handshake timeout in ms")
	attemptsF := fs.Int("attempts", 2, "successful handshakes in a row required")
	if err := fs.Parse(args); err != nil {
		fmt.Fprintln(out, `{"type":"error","err":"bad arguments"}`)
		return 2
	}

	var strategies []probeStrategy
	var order []string
	for _, n := range strings.Split(*stratsF, ",") {
		n = strings.TrimSpace(n)
		if n == "" {
			continue
		}
		st, err := parseProbeStrategy(n)
		if err != nil {
			fmt.Fprintf(out, "{\"type\":\"error\",\"err\":%q}\n", err.Error())
			return 2
		}
		strategies = append(strategies, st)
		order = append(order, n)
	}
	var targets []string
	for _, h := range strings.Split(*targetsF, ",") {
		if h = strings.TrimSpace(h); h != "" {
			targets = append(targets, h)
		}
	}
	if len(strategies) == 0 || len(targets) == 0 {
		fmt.Fprintln(out, `{"type":"error","err":"no strategies or targets"}`)
		return 2
	}

	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()

	// Names are resolved over DoH: the ISP's resolver returns a block page for exactly the
	// hosts we want to test.
	rcfg := &config.RuntimeConfig{}
	rcfg.DNS.Mode = config.DNSModeHTTPS
	rcfg.DNS.HTTPSURL = *dohF
	rcfg.DNS.QType = config.DNSQueryIPv4
	resolver := dns.NewClient(zerolog.Nop(), rcfg)

	addrs := map[string]string{}
	var usable []string
	for _, h := range targets {
		ips, err := resolver.Resolve(ctx, nil, h)
		if err != nil || len(ips) == 0 {
			continue
		}
		addrs[h] = net.JoinHostPort(ips[0].String(), "443")
		usable = append(usable, h)
	}
	if len(usable) == 0 {
		fmt.Fprintln(out, `{"type":"error","err":"dns"}`)
		return 3
	}

	d := desync.NewTLSDesyncer(zerolog.Nop(), nil, nil)
	base := &tls.Config{MinVersion: tls.VersionTLS12, NextProtos: []string{"h2", "http/1.1"}}
	timeout := time.Duration(*timeoutF) * time.Millisecond

	var mu sync.Mutex
	enc := json.NewEncoder(out)
	var results []probeResult
	hello := 0

	// Strategies run side by side (they are independent connections); each walks the targets
	// in turn, so the whole test takes about targets x timeout in the worst case.
	var wg sync.WaitGroup
	for _, st := range strategies {
		wg.Add(1)
		go func(st probeStrategy) {
			defer wg.Done()
			for _, h := range usable {
				r, hb := probeTarget(ctx, d, addrs[h], h, st, base, timeout, *attemptsF)
				mu.Lock()
				results = append(results, r)
				if hb > hello {
					hello = hb
				}
				_ = enc.Encode(r)
				mu.Unlock()
			}
		}(st)
	}
	wg.Wait()

	sort.SliceStable(results, func(i, j int) bool { return results[i].Strategy < results[j].Strategy })
	sum := summarize(results, order, usable)
	sum.HelloBytes = hello
	_ = enc.Encode(sum)
	return 0
}
