// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package desync

import (
	"context"
	"crypto/tls"
	"io"
	"net"
	"sync/atomic"
	"testing"
	"time"

	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/config"
	"github.com/xvzc/spoofdpi/internal/proto"
)

func names(l []strategy) []string {
	out := make([]string, len(l))
	for i, s := range l {
		out[i] = s.name
	}
	return out
}

func equal(a, b []string) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

func TestLadder_Order(t *testing.T) {
	chunk := func(n uint8) *config.HTTPSOptions {
		return &config.HTTPSOptions{SplitMode: config.HTTPSSplitModeChunk, ChunkSize: n}
	}
	auto := func(n uint8) *config.HTTPSOptions {
		return &config.HTTPSOptions{SplitMode: config.HTTPSSplitModeChunk, ChunkSize: n, Auto: true}
	}
	cases := []struct {
		name       string
		opts       *config.HTTPSOptions
		remembered string
		global     string
		want       []string
	}{
		{"chunk2 falls back to sni then chunk1", chunk(2), "", "", []string{"chunk-2", "sni", "chunk-1"}},
		{"chunk1 is not duplicated", chunk(1), "", "", []string{"chunk-1", "sni"}},
		{"sni configured", &config.HTTPSOptions{SplitMode: config.HTTPSSplitModeSNI}, "", "", []string{"sni", "chunk-1"}},
		{"remembered goes first", chunk(2), "sni", "", []string{"sni", "chunk-2", "chunk-1"}},
		{"auto starts with sni, configured is the fallback", auto(2), "", "", []string{"sni", "chunk-2", "chunk-1"}},
		{"auto with chunk1 keeps chunk1 as the fallback", auto(1), "", "", []string{"sni", "chunk-1"}},
		{"auto: global preference starts the site", auto(2), "", "chunk-1", []string{"chunk-1", "sni", "chunk-2"}},
		{"auto: per-site memory beats the global preference", auto(2), "sni", "chunk-1", []string{"sni", "chunk-2", "chunk-1"}},
		{"not auto: global preference is ignored", chunk(2), "", "chunk-1", []string{"chunk-2", "sni", "chunk-1"}},
		{"remembered unknown is ignored", chunk(2), "nope", "", []string{"chunk-2", "sni", "chunk-1"}},
		{"deliberate modes are left alone", &config.HTTPSOptions{SplitMode: config.HTTPSSplitModeNone}, "", "", []string{"configured"}},
		{"skip is left alone", &config.HTTPSOptions{Skip: true, SplitMode: config.HTTPSSplitModeChunk, ChunkSize: 2}, "", "", []string{"configured"}},
	}
	for _, c := range cases {
		if got := names(ladder(c.opts, c.remembered, c.global)); !equal(got, c.want) {
			t.Errorf("%s: got %v want %v", c.name, got, c.want)
		}
	}
}

func TestStrategyMemory_FallbackOnTwoSitesBecomesGlobalPreference(t *testing.T) {
	m := newStrategyMemory()
	m.learn("a.example", "chunk-1")
	if m.globalPref() != "" {
		t.Fatal("one site is not enough to call it the network's need")
	}
	m.learn("a.example", "chunk-1") // same site again: still one site
	if m.globalPref() != "" {
		t.Fatal("the same site twice must not count as two")
	}
	m.learn("b.example", "chunk-1")
	if m.globalPref() != "chunk-1" {
		t.Fatalf("two different sites needed chunk-1, global = %q", m.globalPref())
	}
}

func TestHandshake_AutoStartsWithSNIAndLearnsTheNetworkNeedsMore(t *testing.T) {
	// The "network" only answers when the first segment is a single byte (chunk 1): sni and chunk 2
	// stall. After two sites had to fall back to chunk-1, a third site must start with chunk-1.
	if testing.Short() {
		t.Skip("waits for stall timeouts")
	}
	d := newTestDesyncer()
	var answered atomic.Int32
	dial := fakeServerMax(1, &answered) // answers only if the first segment is <= 1 byte
	opts := &config.HTTPSOptions{SplitMode: config.HTTPSSplitModeChunk, ChunkSize: 2, Auto: true}

	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()
	for _, site := range []string{"one.example", "two.example"} {
		conn, _, err := d.Handshake(ctx, dial, nil, clientHello(t, site), opts)
		if err != nil {
			t.Fatalf("%s: %v", site, err)
		}
		conn.Close()
	}
	if d.memory.globalPref() != "chunk-1" {
		t.Fatalf("expected chunk-1 as the learned global preference, got %q", d.memory.globalPref())
	}

	start := time.Now()
	conn, _, err := d.Handshake(ctx, dial, nil, clientHello(t, "three.example"), opts)
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	if took := time.Since(start); took > time.Second {
		t.Fatalf("a new site should start with the learned strategy, but took %v", took)
	}
}

func TestStrategyMemory_GlobalPreferenceExpiresAndStaysAliveWhileUsed(t *testing.T) {
	m := newStrategyMemory()
	m.learn("a.example", "chunk-1")
	m.learn("b.example", "chunk-1")
	if m.globalPref() != "chunk-1" {
		t.Fatal("precondition: chunk-1 should be the global preference")
	}
	// confirmed recently: still alive after a touch, even if the first learn is old
	m.globalAt = time.Now().Add(-memoryTTL + time.Minute)
	m.touchGlobal("chunk-1")
	if time.Since(m.globalAt) > time.Second {
		t.Fatal("touchGlobal must refresh the timestamp")
	}
	// not confirmed for longer than the TTL: forgotten, and the sites counted so far are forgotten too
	m.globalAt = time.Now().Add(-memoryTTL - time.Minute)
	if got := m.globalPref(); got != "" {
		t.Fatalf("an unconfirmed preference must expire, got %q", got)
	}
	m.learn("c.example", "chunk-1")
	if m.globalPref() != "" {
		t.Fatal("one site after an expiry is not enough to bring the preference back")
	}
}

func TestStrategyMemory(t *testing.T) {
	m := newStrategyMemory()
	if m.get("a.example") != "" {
		t.Fatal("empty memory must return nothing")
	}
	m.set("a.example", "sni")
	if m.get("a.example") != "sni" {
		t.Fatal("remembered strategy lost")
	}
	m.set("", "sni") // no key: ignored
	if m.get("") != "" {
		t.Fatal("empty key must not be stored")
	}
}

// clientHello captures the bytes a real TLS client sends first.
func clientHello(t *testing.T, sni string) *proto.TLSMessage {
	t.Helper()
	c1, c2 := net.Pipe()
	go func() {
		_ = tls.Client(c1, &tls.Config{ServerName: sni, InsecureSkipVerify: true}).Handshake()
	}()
	_ = c2.SetReadDeadline(time.Now().Add(2 * time.Second))
	msg, err := proto.ReadTLSMessage(c2)
	_ = c2.Close()
	_ = c1.Close()
	if err != nil {
		t.Fatalf("capture client hello: %v", err)
	}
	return msg
}

// fakeServer plays a "DPI + server": over net.Pipe every Write arrives as one Read, so the
// first read's length is the first chunk the client sent. Chunks shorter than minFirst make
// the "DPI" drop the connection silently; otherwise the server answers.
func fakeServer(minFirst int, answered *atomic.Int32) DialFunc {
	return func(ctx context.Context) (net.Conn, error) {
		client, server := net.Pipe()
		go func() {
			defer server.Close()
			buf := make([]byte, 64*1024)
			n, err := server.Read(buf)
			if err != nil {
				return
			}
			if n < minFirst {
				// DPI-style stall: swallow everything, never answer
				_, _ = io.Copy(io.Discard, server)
				return
			}
			answered.Add(1)
			// net.Pipe has no buffer: keep reading the client's remaining segments while answering,
			// or the client's Write and our Write would wait for each other forever.
			go func() { _, _ = io.Copy(io.Discard, server) }()
			_, _ = server.Write([]byte("SERVER-HELLO"))
			time.Sleep(200 * time.Millisecond)
		}()
		return client, nil
	}
}

// fakeServerMax answers only when the first segment is at most maxFirst bytes.
func fakeServerMax(maxFirst int, answered *atomic.Int32) DialFunc {
	return func(ctx context.Context) (net.Conn, error) {
		client, server := net.Pipe()
		go func() {
			defer server.Close()
			buf := make([]byte, 64*1024)
			n, err := server.Read(buf)
			if err != nil {
				return
			}
			if n > maxFirst {
				_, _ = io.Copy(io.Discard, server)
				return
			}
			answered.Add(1)
			go func() { _, _ = io.Copy(io.Discard, server) }()
			_, _ = server.Write([]byte("SERVER-HELLO"))
			time.Sleep(200 * time.Millisecond)
		}()
		return client, nil
	}
}

func newTestDesyncer() *TLSDesyncer {
	return NewTLSDesyncer(zerolog.Nop(), nil, nil).WithHandshakeTimeouts(150*time.Millisecond, 400*time.Millisecond)
}

func TestHandshake_FallsBackFromStallingStrategyAndRemembers(t *testing.T) {
	// Shorten the stall wait so the test is quick.
	d := newTestDesyncer()
	msg := clientHello(t, "blocked.example")
	var answered atomic.Int32
	// First segment of "chunk 2" is 2 bytes (< 20): stalls. "sni" sends the bytes before the
	// name first (> 20): answered.
	dial := fakeServer(20, &answered)
	opts := &config.HTTPSOptions{SplitMode: config.HTTPSSplitModeChunk, ChunkSize: 2}

	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	start := time.Now()
	conn, first, err := d.Handshake(ctx, dial, nil, msg, opts)
	if err != nil {
		t.Fatalf("handshake should succeed via fallback: %v", err)
	}
	defer conn.Close()
	if string(first) != "SERVER-HELLO" {
		t.Fatalf("first bytes = %q", first)
	}
	if d.memory.get("blocked.example") != "sni" {
		t.Fatalf("expected sni to be remembered, got %q", d.memory.get("blocked.example"))
	}
	if took := time.Since(start); took < d.firstByte || took > d.firstByte+2*time.Second {
		t.Fatalf("expected about one stall timeout (%v), took %v", d.firstByte, took)
	}

	// Second connection to the same site goes straight to the remembered strategy.
	start = time.Now()
	conn2, first2, err := d.Handshake(ctx, dial, nil, msg, opts)
	if err != nil {
		t.Fatalf("second handshake: %v", err)
	}
	defer conn2.Close()
	if string(first2) != "SERVER-HELLO" {
		t.Fatalf("second first bytes = %q", first2)
	}
	if took := time.Since(start); took > time.Second {
		t.Fatalf("remembered strategy should not stall again, took %v", took)
	}
}

func TestHandshake_ConfiguredStrategyWorks_NoFallback(t *testing.T) {
	d := newTestDesyncer()
	msg := clientHello(t, "fine.example")
	var answered atomic.Int32
	dial := fakeServer(1, &answered) // anything is accepted
	opts := &config.HTTPSOptions{SplitMode: config.HTTPSSplitModeChunk, ChunkSize: 2}

	conn, first, err := d.Handshake(context.Background(), dial, nil, msg, opts)
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	if string(first) != "SERVER-HELLO" || answered.Load() != 1 {
		t.Fatalf("first=%q answered=%d (expected exactly one attempt)", first, answered.Load())
	}
	if got := d.memory.get("fine.example"); got != "chunk-2" {
		t.Fatalf("configured strategy should be remembered, got %q", got)
	}
}

func TestHandshake_UsesPreDialedConnectionFirst(t *testing.T) {
	d := newTestDesyncer()
	msg := clientHello(t, "pre.example")
	var answered atomic.Int32
	dial := fakeServer(1, &answered)
	pre, _ := dial(context.Background())
	var dials atomic.Int32
	counting := func(ctx context.Context) (net.Conn, error) { dials.Add(1); return dial(ctx) }

	opts := &config.HTTPSOptions{SplitMode: config.HTTPSSplitModeSNI}
	conn, _, err := d.Handshake(context.Background(), counting, pre, msg, opts)
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	if dials.Load() != 0 {
		t.Fatalf("pre-dialed connection should have been used, but dial was called %d times", dials.Load())
	}
}

func TestHandshake_AllStrategiesFail(t *testing.T) {
	if testing.Short() {
		t.Skip("waits for the stall timeouts")
	}
	d := newTestDesyncer()
	msg := clientHello(t, "dead.example")
	var answered atomic.Int32
	dial := fakeServer(1<<20, &answered) // nothing ever answers
	opts := &config.HTTPSOptions{SplitMode: config.HTTPSSplitModeChunk, ChunkSize: 2}

	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	if _, _, err := d.Handshake(ctx, dial, nil, msg, opts); err == nil {
		t.Fatal("expected an error when no strategy gets an answer")
	}
	if got := d.memory.get("dead.example"); got != "" {
		t.Fatalf("nothing worked, nothing should be remembered, got %q", got)
	}
}
