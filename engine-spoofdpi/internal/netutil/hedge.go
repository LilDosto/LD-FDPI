// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package netutil

import (
	"context"
	"net"
	"strings"
	"time"
)

// A lost SYN is retransmitted by the OS only after about a second (three on the second loss).
// Measured on a real home line: ~3% of new connections lost their SYN, so a page that opens 40
// connections stalled on at least one of them more often than not, and the stall looked like
// "the site doesn't open the first time". Hedging removes the stall: if the connect has not
// completed after hedgeDelay, a second, independent connect to the same address is raced against
// it (and a third after another delay). The first to complete wins, the others are closed.
// On the same line this took the 99th percentile of connect time from 1183 ms to 432 ms and
// removed every connect slower than 900 ms. The cost is an extra SYN only for connects that are
// already slower than hedgeDelay.
const (
	hedgeDelay    = 350 * time.Millisecond
	hedgeAttempts = 3
)

// DialHedged connects like newDialer().DialContext, but races extra attempts against a slow one.
// newDialer is called once per attempt, so per-attempt settings (deadline, local address) are fresh.
// Only TCP is hedged; any other network is dialed once.
func DialHedged(
	ctx context.Context,
	network, addr string,
	newDialer func() (*net.Dialer, error),
) (net.Conn, error) {
	if !strings.HasPrefix(network, "tcp") {
		d, err := newDialer()
		if err != nil {
			return nil, err
		}
		return d.DialContext(ctx, network, addr)
	}

	hctx, cancel := context.WithCancel(ctx)
	defer cancel()

	type result struct {
		conn net.Conn
		err  error
	}
	results := make(chan result, hedgeAttempts)
	started, failed := 0, 0
	launch := func() {
		started++
		go func() {
			d, err := newDialer()
			if err != nil {
				results <- result{err: err}
				return
			}
			c, err := d.DialContext(hctx, network, addr)
			results <- result{conn: c, err: err}
		}()
	}

	launch()
	timer := time.NewTimer(hedgeDelay)
	defer timer.Stop()

	var firstErr error
	for {
		select {
		case r := <-results:
			if r.err == nil {
				// Cancelling hctx aborts the attempts still connecting; their results (a closed or
				// late connection) are drained and closed so nothing leaks.
				cancel()
				pending := started - failed - 1
				go func() {
					for i := 0; i < pending; i++ {
						if late := <-results; late.conn != nil {
							_ = late.conn.Close()
						}
					}
				}()
				return r.conn, nil
			}
			if firstErr == nil {
				firstErr = r.err
			}
			failed++
			if failed == started {
				// Every attempt that was started has failed (refused, unreachable, deadline): a
				// further SYN would meet the same answer.
				return nil, firstErr
			}
		case <-timer.C:
			if started < hedgeAttempts {
				launch()
				timer.Reset(hedgeDelay)
			}
		case <-ctx.Done():
			return nil, ctx.Err()
		}
	}
}
