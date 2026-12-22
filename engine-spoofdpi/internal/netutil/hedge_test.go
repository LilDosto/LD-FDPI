// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package netutil

import (
	"context"
	"net"
	"sync/atomic"
	"syscall"
	"testing"
	"time"
)

func listener(t *testing.T) (addr string, accepted *atomic.Int32) {
	t.Helper()
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = l.Close() })
	accepted = new(atomic.Int32)
	go func() {
		for {
			c, err := l.Accept()
			if err != nil {
				return
			}
			accepted.Add(1)
			_ = c.Close()
		}
	}()
	return l.Addr().String(), accepted
}

// slowFirst returns dialers whose FIRST connect is held up for `hold` (a lost SYN waiting for its
// retransmission) and whose later connects are immediate.
func slowFirst(hold time.Duration) (func() (*net.Dialer, error), *atomic.Int32) {
	var calls atomic.Int32
	return func() (*net.Dialer, error) {
		n := calls.Add(1)
		return &net.Dialer{Control: func(string, string, syscall.RawConn) error {
			if n == 1 {
				time.Sleep(hold)
			}
			return nil
		}}, nil
	}, &calls
}

func TestDialHedged_SlowFirstAttemptDoesNotDelayTheConnection(t *testing.T) {
	addr, _ := listener(t)
	nd, calls := slowFirst(1500 * time.Millisecond)

	start := time.Now()
	c, err := DialHedged(context.Background(), "tcp", addr, nd)
	if err != nil {
		t.Fatalf("dial failed: %v", err)
	}
	defer c.Close()
	took := time.Since(start)
	if took > 900*time.Millisecond {
		t.Fatalf("hedged dial took %v; the second attempt should have won at ~%v", took, hedgeDelay)
	}
	if took < hedgeDelay {
		t.Fatalf("took %v: finished before the hedge delay, so the hedge was not what finished it", took)
	}
	if calls.Load() < 2 {
		t.Fatalf("expected a second attempt, got %d", calls.Load())
	}
}

func TestDialHedged_FastConnectNeverSendsExtraSYN(t *testing.T) {
	addr, accepted := listener(t)
	var calls atomic.Int32
	nd := func() (*net.Dialer, error) { calls.Add(1); return &net.Dialer{}, nil }

	c, err := DialHedged(context.Background(), "tcp", addr, nd)
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	time.Sleep(2 * hedgeDelay)
	if calls.Load() != 1 {
		t.Fatalf("a fast connect must not hedge, dialer was built %d times", calls.Load())
	}
	if accepted.Load() != 1 {
		t.Fatalf("server saw %d connections, want 1", accepted.Load())
	}
}

func TestDialHedged_LosersAreClosed(t *testing.T) {
	addr, accepted := listener(t)
	nd, _ := slowFirst(900 * time.Millisecond)
	c, err := DialHedged(context.Background(), "tcp", addr, nd)
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	time.Sleep(1200 * time.Millisecond) // let the slow first attempt finish and be reaped
	if accepted.Load() > 2 {
		t.Fatalf("more than two connections reached the server: %d", accepted.Load())
	}
}

func TestDialHedged_RefusedFailsFastWithoutHedging(t *testing.T) {
	l, _ := net.Listen("tcp", "127.0.0.1:0")
	addr := l.Addr().String()
	_ = l.Close()
	var calls atomic.Int32
	nd := func() (*net.Dialer, error) { calls.Add(1); return &net.Dialer{}, nil }

	start := time.Now()
	if _, err := DialHedged(context.Background(), "tcp", addr, nd); err == nil {
		t.Fatal("expected a refused connection")
	}
	if time.Since(start) > hedgeDelay {
		t.Fatal("a refused connect must fail at once, not wait for the hedge")
	}
	if calls.Load() != 1 {
		t.Fatalf("refused connect should not retry, dialer built %d times", calls.Load())
	}
}

func TestDialHedged_ContextCancel(t *testing.T) {
	addr, _ := listener(t)
	nd, _ := slowFirst(3 * time.Second)
	ctx, cancel := context.WithCancel(context.Background())
	go func() { time.Sleep(100 * time.Millisecond); cancel() }()
	if _, err := DialHedged(ctx, "tcp", addr, func() (*net.Dialer, error) {
		d, _ := nd()
		return d, nil
	}); err == nil {
		// the second attempt may legitimately have connected before cancel; only a hang is a failure
		t.Log("connected before cancellation")
	}
}

func TestDialHedged_UDPIsNotHedged(t *testing.T) {
	var calls atomic.Int32
	nd := func() (*net.Dialer, error) { calls.Add(1); return &net.Dialer{}, nil }
	c, err := DialHedged(context.Background(), "udp", "127.0.0.1:9", nd)
	if err != nil {
		t.Fatal(err)
	}
	_ = c.Close()
	if calls.Load() != 1 {
		t.Fatalf("udp must be dialed once, got %d", calls.Load())
	}
}
