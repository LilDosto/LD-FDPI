// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package desync

import (
	"context"
	"errors"
	"fmt"
	"net"
	"sync"
	"time"

	"github.com/xvzc/spoofdpi/internal/config"
	"github.com/xvzc/spoofdpi/internal/netutil"
	"github.com/xvzc/spoofdpi/internal/proto"
)

// DPI boxes differ in how many segments they are willing to reassemble, and the more a hello is
// split, the more packets can be lost or stall. On one real line (1600 fresh connections per
// strategy) splitting only the SNI stalled 0.3% of them, 2-byte chunks 2.4% and 1-byte chunks 3.6%.
// Rather than make the user guess a mode, the handshake starts with the lightest strategy, moves
// on to the next as soon as the server fails to answer, and remembers the one that worked.

const (
	// defaultFirstByteTimeout is how long a strategy gets to make the server start answering before
	// the next one is tried. A reset is detected immediately; this only bounds silent stalls.
	defaultFirstByteTimeout = 2500 * time.Millisecond
	// defaultLastTryTimeout is for the final strategy: nothing is left to fall back to, so be patient.
	defaultLastTryTimeout = 8 * time.Second

	memoryTTL  = 30 * time.Minute
	memoryCap  = 4096
	firstReadN = 16 * 1024
)

// DialFunc opens a fresh TCP connection to the destination.
type DialFunc func(ctx context.Context) (net.Conn, error)

type strategy struct {
	name  string
	mode  config.HTTPSSplitModeType
	chunk uint8
}

var (
	stratSNI    = strategy{name: "sni", mode: config.HTTPSSplitModeSNI}
	stratChunk1 = strategy{name: "chunk-1", mode: config.HTTPSSplitModeChunk, chunk: 1}
)

// ladder returns the strategies to try, in order: the configured one first, then the
// two that proved the most dependable. A remembered strategy for the site goes first.
// Modes the user chose deliberately (custom plans, random, none, skip) are not second-guessed.
func ladder(opts *config.HTTPSOptions, remembered, global string) []strategy {
	if opts.Skip ||
		(opts.SplitMode != config.HTTPSSplitModeSNI && opts.SplitMode != config.HTTPSSplitModeChunk) {
		return []strategy{{name: "configured", mode: opts.SplitMode, chunk: opts.ChunkSize}}
	}

	configured := strategy{mode: opts.SplitMode, chunk: opts.ChunkSize}
	if opts.SplitMode == config.HTTPSSplitModeSNI {
		configured = stratSNI
	} else {
		configured.name = fmt.Sprintf("chunk-%d", opts.ChunkSize)
	}

	out := []strategy{configured}
	for _, s := range []strategy{stratSNI, stratChunk1} {
		dup := false
		for _, e := range out {
			if e.name == s.name {
				dup = true
			}
		}
		if !dup {
			out = append(out, s)
		}
	}

	// Auto: the lightest strategy goes first (measured on a real line: sni stalled on 0.3% of new
	// connections, chunk 2 on 2.4%, chunk 1 on 3.6% - the more segments, the more can go wrong), the
	// configured split stays as the stronger fallback.
	if opts.Auto && opts.SplitMode == config.HTTPSSplitModeChunk {
		out = append([]strategy{stratSNI}, withoutName(out, stratSNI.name)...)
	}

	// A strategy remembered for this site wins; otherwise, in Auto mode, the one that had to
	// be used as a fallback on other sites (the network needs it).
	if remembered == "" && opts.Auto {
		remembered = global
	}
	if remembered != "" {
		for i, s := range out {
			if s.name == remembered && i > 0 {
				// Move it to the front; the others keep their relative order.
				rest := append(append([]strategy{}, out[:i]...), out[i+1:]...)
				out = append([]strategy{s}, rest...)
				break
			}
		}
	}
	return out
}

func withoutName(l []strategy, name string) []strategy {
	out := make([]strategy, 0, len(l))
	for _, s := range l {
		if s.name != name {
			out = append(out, s)
		}
	}
	return out
}

func (s strategy) apply(opts *config.HTTPSOptions) config.HTTPSOptions {
	v := *opts
	if s.name != "configured" {
		v.SplitMode = s.mode
		v.ChunkSize = s.chunk
	}
	return v
}

// strategyMemory remembers, per site, which strategy last got an answer.
type strategyMemory struct {
	mu sync.Mutex
	m  map[string]memEntry
	// learned[strategy] = sites on which that strategy had to be used as a fallback. Once two
	// different sites needed the same fallback, it is the network that needs it: it becomes the
	// starting strategy for sites not seen yet instead of costing each of them a stall first.
	learned  map[string]map[string]bool
	global   string
	globalAt time.Time
}

type memEntry struct {
	name string
	at   time.Time
}

func newStrategyMemory() *strategyMemory {
	return &strategyMemory{m: make(map[string]memEntry), learned: make(map[string]map[string]bool)}
}

func (sm *strategyMemory) get(key string) string {
	if key == "" {
		return ""
	}
	sm.mu.Lock()
	defer sm.mu.Unlock()
	e, ok := sm.m[key]
	if !ok || time.Since(e.at) > memoryTTL {
		delete(sm.m, key)
		return ""
	}
	return e.name
}

// learn records that name answered where an earlier strategy did not.
func (sm *strategyMemory) learn(key, name string) {
	if key == "" {
		return
	}
	sm.mu.Lock()
	defer sm.mu.Unlock()
	set := sm.learned[name]
	if set == nil {
		set = make(map[string]bool)
		sm.learned[name] = set
	}
	if len(set) < 64 {
		set[key] = true
	}
	if len(set) >= 2 {
		sm.global = name
		sm.globalAt = time.Now()
	}
}

// touchGlobal keeps the global preference alive while it keeps working.
func (sm *strategyMemory) touchGlobal(name string) {
	sm.mu.Lock()
	defer sm.mu.Unlock()
	if sm.global == name {
		sm.globalAt = time.Now()
	}
}

// globalPref returns the strategy the network turned out to need, or "" when none was learned or
// it has not been confirmed for memoryTTL (a different network must not inherit the heaviest strategy).
func (sm *strategyMemory) globalPref() string {
	sm.mu.Lock()
	defer sm.mu.Unlock()
	if sm.global != "" && time.Since(sm.globalAt) > memoryTTL {
		sm.global = ""
		sm.learned = make(map[string]map[string]bool)
	}
	return sm.global
}

func (sm *strategyMemory) set(key, name string) {
	if key == "" {
		return
	}
	sm.mu.Lock()
	defer sm.mu.Unlock()
	if len(sm.m) >= memoryCap {
		// Cheap bound: the memory is only an optimisation, dropping it costs one retry.
		sm.m = make(map[string]memEntry)
	}
	sm.m[key] = memEntry{name: name, at: time.Now()}
}

// WithHandshakeTimeouts overrides how long a strategy may stay silent before the next one is tried
// (first) and how long the last one is given (last). The defaults suit real networks; tests shrink them.
func (d *TLSDesyncer) WithHandshakeTimeouts(first, last time.Duration) *TLSDesyncer {
	d.firstByte, d.lastTry = first, last
	return d
}

// Handshake sends the ClientHello and waits for the server to start answering. The strategies of the
// ladder are raced, not tried one after the other: the next one is started on a FRESH connection as
// soon as the previous one failed (reset, closed) or has stayed silent for d.firstByte, and the first
// connection to receive an answer wins. A silent attempt is NOT abandoned when the next one starts, so
// a server that is merely slow (answers after 3 s) still wins instead of being cut off and retried.
// Every connection that does not win is closed. pre, if not nil, is an already-dialed connection used
// by the first attempt.
//
// It returns the live connection together with the first bytes the server sent; the caller must forward
// those to the client before tunneling the rest. The caller owns the returned connection (and must
// close it).
func (d *TLSDesyncer) Handshake(
	ctx context.Context,
	dial DialFunc,
	pre net.Conn,
	msg *proto.TLSMessage,
	opts *config.HTTPSOptions,
) (net.Conn, []byte, error) {
	key := ""
	if s, e, err := msg.ExtractSNIOffset(); err == nil && e > s && e <= len(msg.Raw()) {
		key = string(msg.Raw()[s:e])
	}
	strategies := ladder(opts, d.memory.get(key), d.memory.globalPref())

	hctx, cancel := context.WithCancel(ctx)
	defer cancel()

	type outcome struct {
		idx   int
		conn  net.Conn
		first []byte
		err   error
	}
	results := make(chan outcome, len(strategies))
	launched, finished := 0, 0
	launch := func() {
		idx := launched
		launched++
		var p net.Conn
		if idx == 0 {
			p = pre
		}
		go func() {
			conn, first, err := d.attempt(hctx, dial, p, msg, opts, strategies[idx])
			results <- outcome{idx: idx, conn: conn, first: first, err: err}
		}()
	}
	// reap closes the connections of attempts that finish after a winner was chosen.
	reap := func() {
		n := launched - finished
		if n <= 0 {
			return
		}
		go func() {
			for i := 0; i < n; i++ {
				if late := <-results; late.conn != nil {
					_ = late.conn.Close()
				}
			}
		}()
	}

	launch()
	timer := time.NewTimer(d.firstByte)
	defer timer.Stop()

	var lastErr error
	for {
		select {
		case o := <-results:
			finished++
			if o.err == nil {
				cancel() // aborts the attempts still waiting; their connections are closed by reap
				reap()
				st := strategies[o.idx]
				d.logger.Debug().Str("sni", key).Str("strategy", st.name).Int("attempt", o.idx+1).
					Msg("server answered")
				d.memory.set(key, st.name)
				if o.idx > 0 {
					d.memory.learn(key, st.name)
				} else {
					d.memory.touchGlobal(st.name)
				}
				return o.conn, o.first, nil
			}
			if netutil.IsConnectionResetByPeer(o.err) {
				lastErr = netutil.ErrBlocked
			} else {
				lastErr = fmt.Errorf("strategy %s: %w", strategies[o.idx].name, o.err)
			}
			d.logger.Debug().Str("sni", key).Str("strategy", strategies[o.idx].name).Err(o.err).
				Msg("no answer to client hello")
			if ctx.Err() != nil {
				reap()
				return nil, nil, ctx.Err()
			}
			// A failed attempt makes the next one start at once, without waiting for the timer.
			if launched < len(strategies) {
				launch()
				resetTimer(timer, d.firstByte)
			} else if finished == launched {
				return nil, nil, lastErr
			}
		case <-timer.C:
			if launched < len(strategies) {
				launch()
				timer.Reset(d.firstByte)
			}
		case <-ctx.Done():
			cancel()
			reap()
			return nil, nil, ctx.Err()
		}
	}
}

func resetTimer(t *time.Timer, d time.Duration) {
	if !t.Stop() {
		select {
		case <-t.C:
		default:
		}
	}
	t.Reset(d)
}

// attempt performs one strategy on one connection: dial (unless pre is given), send the ClientHello,
// wait for the first bytes of the answer. It never outlives ctx: cancelling ctx closes the connection.
func (d *TLSDesyncer) attempt(
	ctx context.Context,
	dial DialFunc,
	pre net.Conn,
	msg *proto.TLSMessage,
	opts *config.HTTPSOptions,
	st strategy,
) (net.Conn, []byte, error) {
	conn := pre
	if conn == nil {
		var err error
		if conn, err = dial(ctx); err != nil {
			return nil, nil, err
		}
	}
	stop := context.AfterFunc(ctx, func() { _ = conn.Close() })

	variant := st.apply(opts)
	if _, err := d.Desync(ctx, conn, msg, &variant); err != nil {
		stop()
		_ = conn.Close()
		return nil, nil, fmt.Errorf("send client hello: %w", err)
	}

	// Patience per attempt: the race decides who wins; an attempt only needs an upper bound.
	_ = conn.SetReadDeadline(time.Now().Add(d.lastTry))
	buf := make([]byte, firstReadN)
	n, err := conn.Read(buf)
	if n > 0 {
		if !stop() { // ctx was cancelled first and the connection is already closed
			_ = conn.Close()
			return nil, nil, ctx.Err()
		}
		_ = conn.SetReadDeadline(time.Time{})
		return conn, buf[:n], nil
	}
	stop()
	_ = conn.Close()
	if err == nil {
		err = errors.New("empty answer")
	}
	return nil, nil, err
}
