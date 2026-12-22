// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package dpisim

import (
	"runtime"
	"strings"
	"testing"
	"time"
)

// Visit is the result of one "browser opens a site" through the proxy under test.
type Visit struct {
	OK       bool
	Dur      time.Duration
	Attempts int // connections opened for it (1 = worked first time)
}

// Session is one proxy instance with its own strategy memory (what a freshly started engine is).
type Session interface {
	// Visit makes a real TLS client connect to host through the proxy: the proxy protocol handshake,
	// a real crypto/tls handshake (with or without a server name), and the first application bytes.
	Visit(t *testing.T, n *Net, host string, sendSNI bool) Visit
}

// Factory builds sessions for a proxy front end (HTTP CONNECT, SOCKS5, ...).
type Factory struct {
	// New creates a session whose outbound connections go through n. smart selects the Smart Selector;
	// chunk is the manually configured strength (the profile the user would have picked).
	New func(n *Net, smart bool, chunk uint8) Session
	// FirstByte / LastTry are the handshake timeouts New configures. Tests use short ones.
	FirstByte, LastTry time.Duration
}

type outcome struct {
	oks, attempts int
	perHost       []Visit
}

func (o outcome) extra(hosts int) int { return o.attempts - hosts }

func run(t *testing.T, s Session, n *Net, hosts []string) outcome {
	t.Helper()
	var o outcome
	for _, host := range hosts {
		v := s.Visit(t, n, host, true)
		o.perHost = append(o.perHost, v)
		o.attempts += v.Attempts
		if v.OK {
			o.oks++
		}
	}
	return o
}

// RunSuite is the common acceptance suite for a proxy front end. Every scenario drives the real proxy
// code against a real TLS server over a simulated network (see the package comment).
func RunSuite(t *testing.T, f Factory) {
	t.Run("LightDPI_EverythingOpensFirstTime", func(t *testing.T) {
		n := New(t)
		hosts := Hosts(8)
		for _, beh := range []Behaviour{Reset, Drop} {
			n.Configure(1, beh, hosts...)
			for _, smart := range []bool{true, false} {
				o := run(t, f.New(n, smart, 2), n, hosts)
				if o.oks != len(hosts) || o.extra(len(hosts)) != 0 {
					t.Fatalf("light/%s smart=%v: ok=%d/%d extra attempts=%d, want all ok and no retries",
						beh, smart, o.oks, len(hosts), o.extra(len(hosts)))
				}
			}
		}
	})

	t.Run("MediumDPI", func(t *testing.T) {
		medium, _, _ := Params(t)
		n := New(t)
		hosts := Hosts(10)
		for _, beh := range []Behaviour{Reset, Drop} {
			n.Configure(medium, beh, hosts...)

			on := run(t, f.New(n, true, 2), n, hosts)
			if on.oks != len(hosts) {
				t.Fatalf("medium/%s smart: only %d/%d opened", beh, on.oks, len(hosts))
			}
			// the first two sites cost one retry each (sni is read by this box), then the network is known
			if on.extra(len(hosts)) != 2 {
				t.Fatalf("medium/%s smart: %d extra attempts, want 2 (learn the network from two sites)", beh, on.extra(len(hosts)))
			}
			for i := 2; i < len(hosts); i++ {
				if on.perHost[i].Attempts != 1 {
					t.Fatalf("medium/%s smart: site %d needed %d attempts after the network was learned", beh, i, on.perHost[i].Attempts)
				}
				if beh == Drop && on.perHost[i].Dur > f.FirstByte {
					t.Fatalf("medium/drop smart: site %d took %v although the network was learned (stall paid again)", i, on.perHost[i].Dur)
				}
			}

			off := run(t, f.New(n, false, 2), n, hosts)
			if off.oks != len(hosts) || off.extra(len(hosts)) != 0 {
				t.Fatalf("medium/%s manual chunk-2: ok=%d extra=%d, want all ok and no retries", beh, off.oks, off.extra(len(hosts)))
			}
			t.Logf("medium/%-5s  smart: ok=%d/%d extra attempts=%d   manual(chunk-2): extra=%d",
				beh, on.oks, len(hosts), on.extra(len(hosts)), off.extra(len(hosts)))
		}
	})

	t.Run("HeavyDPI_OnlyOneByteChunksPass", func(t *testing.T) {
		_, heavy, _ := Params(t)
		n := New(t)
		hosts := Hosts(10)
		for _, beh := range []Behaviour{Reset, Drop} {
			n.Configure(heavy, beh, hosts...)

			on := run(t, f.New(n, true, 2), n, hosts)
			if on.oks != len(hosts) {
				t.Fatalf("heavy/%s smart: only %d/%d opened", beh, on.oks, len(hosts))
			}
			// two sites pay two retries each (sni, then chunk-2 fail), the rest start with chunk-1
			if on.extra(len(hosts)) != 4 {
				t.Fatalf("heavy/%s smart: %d extra attempts, want 4", beh, on.extra(len(hosts)))
			}
			for i := 2; i < len(hosts); i++ {
				if on.perHost[i].Attempts != 1 {
					t.Fatalf("heavy/%s smart: site %d needed %d attempts after the network was learned", beh, i, on.perHost[i].Attempts)
				}
			}
			if beh == Drop {
				// the stalls of one site overlap (they are raced): about 2 x firstByte, not 2 x lastTry
				if d := on.perHost[0].Dur; d > 2*f.FirstByte+300*time.Millisecond {
					t.Fatalf("heavy/drop smart: first site took %v, stalls must be raced (≈%v)", d, 2*f.FirstByte)
				}
			}

			manual2 := run(t, f.New(n, false, 2), n, hosts) // the wrong profile for this network
			manual1 := run(t, f.New(n, false, 1), n, hosts) // the right one
			if manual2.oks != len(hosts) || manual1.oks != len(hosts) {
				t.Fatalf("heavy/%s manual: ok chunk2=%d chunk1=%d of %d", beh, manual2.oks, manual1.oks, len(hosts))
			}
			if manual1.extra(len(hosts)) != 0 {
				t.Fatalf("heavy/%s manual chunk-1: %d extra attempts, want 0", beh, manual1.extra(len(hosts)))
			}
			t.Logf("heavy/%-5s  smart: extra=%d   manual wrong profile (chunk-2): extra=%d   manual right profile (chunk-1): extra=%d",
				beh, on.extra(len(hosts)), manual2.extra(len(hosts)), manual1.extra(len(hosts)))
			if on.extra(len(hosts)) >= manual2.extra(len(hosts)) {
				t.Fatalf("heavy/%s: smart (%d) must cost less than a wrong manual profile (%d)", beh, on.extra(len(hosts)), manual2.extra(len(hosts)))
			}
		}
	})

	t.Run("NothingWorks_FailsCleanlyAndQuickly", func(t *testing.T) {
		_, _, impossible := Params(t)
		n := New(t)
		hosts := Hosts(4)
		for _, beh := range []Behaviour{Reset, Drop} {
			n.Configure(impossible, beh, hosts...)
			s := f.New(n, true, 2)
			bound := f.FirstByte*2 + f.LastTry + 500*time.Millisecond
			for _, host := range hosts {
				v := s.Visit(t, n, host, true)
				if v.OK {
					t.Fatalf("%s/%s: a connection the DPI reads completely must not succeed", host, beh)
				}
				if v.Dur > bound {
					t.Fatalf("%s/%s: failure took %v, bound %v", host, beh, v.Dur, bound)
				}
				if v.Attempts != 3 {
					t.Fatalf("%s/%s: %d attempts, want the whole ladder (3)", host, beh, v.Attempts)
				}
			}
			// nothing worked, so nothing may have been "learned": when the network lets traffic through
			// again, the very next connection must work first time
			n.Configure(1, beh, hosts...)
			v := s.Visit(t, n, HostName(99), true)
			if !v.OK || v.Attempts != 1 {
				t.Fatalf("%s: after the network recovered: ok=%v attempts=%d, want ok in one attempt", beh, v.OK, v.Attempts)
			}
		}
	})

	t.Run("OnlySomeHostsBlocked_OthersStayFast", func(t *testing.T) {
		_, heavy, _ := Params(t)
		n := New(t)
		blocked := Hosts(4)
		n.Configure(heavy, Drop, blocked...)
		s := f.New(n, true, 2)

		run(t, s, n, blocked) // the network is learned from the blocked sites
		for _, host := range []string{"open-a.example.org", "open-b.example.org", "open-c.example.org"} {
			v := s.Visit(t, n, host, true)
			if !v.OK || v.Attempts != 1 || v.Dur > f.FirstByte {
				t.Fatalf("%s (not blocked): ok=%v attempts=%d dur=%v, want a normal single-attempt open", host, v.OK, v.Attempts, v.Dur)
			}
		}
	})

	t.Run("NetworkChangeMidSession", func(t *testing.T) {
		medium, heavy, _ := Params(t)
		n := New(t)
		hosts := Hosts(12)
		s := f.New(n, true, 2)

		// 1) a network where sni is enough
		n.Configure(1, Reset, hosts...)
		if o := run(t, s, n, hosts[:4]); o.oks != 4 || o.extra(4) != 0 {
			t.Fatalf("light phase: ok=%d extra=%d", o.oks, o.extra(4))
		}
		// 2) the user moves to a network with a heavy DPI. Sites seen before remember "sni", which now
		// fails: they must recover through the ladder, and new sites must work too.
		n.Configure(heavy, Drop, hosts...)
		if o := run(t, s, n, hosts[:4]); o.oks != 4 {
			t.Fatalf("heavy phase, revisiting old sites: ok=%d/4", o.oks)
		}
		if o := run(t, s, n, hosts[4:]); o.oks != len(hosts)-4 {
			t.Fatalf("heavy phase, new sites: ok=%d/%d", o.oks, len(hosts)-4)
		}
		// 3) and to a medium one: whatever is remembered must still open everything
		n.Configure(medium, Reset, hosts...)
		if o := run(t, s, n, hosts); o.oks != len(hosts) {
			t.Fatalf("medium phase: ok=%d/%d", o.oks, len(hosts))
		}
		// 4) back to a light network: the heavier remembered strategy still works, first time
		n.Configure(1, Reset, hosts...)
		if o := run(t, s, n, hosts); o.oks != len(hosts) || o.extra(len(hosts)) != 0 {
			t.Fatalf("back on light: ok=%d extra=%d, want all ok first time", o.oks, o.extra(len(hosts)))
		}
	})

	t.Run("NoSNI_IsNotConfusedByTheLadder", func(t *testing.T) {
		_, heavy, _ := Params(t)
		n := New(t)
		n.Configure(heavy, Drop, Hosts(4)...)
		s := f.New(n, true, 2)
		for i := 0; i < 3; i++ {
			v := s.Visit(t, n, "ip-literal.example", false) // a hello without a server name
			if !v.OK || v.Attempts != 1 {
				t.Fatalf("no-SNI visit %d: ok=%v attempts=%d, want ok in one attempt", i, v.OK, v.Attempts)
			}
		}
	})

	t.Run("SlowHonestServer_IsNotCutOffAndRetried", func(t *testing.T) {
		n := New(t)
		n.Configure(1, Reset)                       // no blocking at all
		n.Slow = f.FirstByte + 100*time.Millisecond // answers after the first-byte timeout
		s := f.New(n, true, 2)

		v := s.Visit(t, n, "slow.example.org", true)
		if !v.OK {
			t.Fatal("a slow but honest server must still open")
		}
		// the next strategy was started alongside, but the first connection was kept and answered
		if v.Dur > n.Slow+f.FirstByte {
			t.Fatalf("took %v for a server that answers after %v: the first connection must not be abandoned", v.Dur, n.Slow)
		}
		t.Logf("slow server (%v): opened in %v with %d attempts", n.Slow, v.Dur, v.Attempts)
	})

	t.Run("NoLeaksAfterManyVisits", func(t *testing.T) {
		_, heavy, _ := Params(t)
		n := New(t)
		n.Configure(heavy, Drop, Hosts(30)...)
		s := f.New(n, true, 2)

		before := goroutines()
		run(t, s, n, Hosts(30))
		time.Sleep(f.LastTry + 300*time.Millisecond) // let abandoned attempts hit their deadlines
		after := goroutines()
		if after > before+8 {
			t.Fatalf("goroutines grew from %d to %d after 30 visits: attempts or connections leak", before, after)
		}
	})
}

func goroutines() int {
	var buf [1 << 16]byte
	n := runtime.Stack(buf[:], true)
	return strings.Count(string(buf[:n]), "\ngoroutine ") + 1
}
