// Modified by the BypaxDPI project: changed relative to upstream SpoofDPI v1.5.3 (Apache-2.0).

package tun

import (
	"context"
	"errors"
	"net"
	"strconv"
	"sync"
	"sync/atomic"
	"time"

	"github.com/miekg/dns"
	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/config"
	"github.com/xvzc/spoofdpi/internal/desync"
	dnsclient "github.com/xvzc/spoofdpi/internal/dns"
	"github.com/xvzc/spoofdpi/internal/logging"
	"github.com/xvzc/spoofdpi/internal/netutil"
	"github.com/xvzc/spoofdpi/internal/rule"
)

const minNATUDPIdleTimeout = 90 * time.Second

// UDPInjectFunc delivers an unsolicited inbound UDP datagram (Full-Cone NAT)
// back through the TUN stack to the originating client socket.
type UDPInjectFunc func(srcIP net.IP, srcPort uint16, dstIP net.IP, dstPort uint16, payload []byte)

type udpNATSession struct {
	key         string
	clientIP    net.IP
	clientPort  uint16
	pc          net.PacketConn
	idleTimeout time.Duration
	lastActive  atomic.Int64

	flowsMu sync.RWMutex
	flows   map[string]net.Conn

	ctx       context.Context
	cancel    context.CancelFunc
	closeOnce sync.Once
}

func (s *udpNATSession) touch() {
	s.lastActive.Store(time.Now().UnixNano())
}

func (s *udpNATSession) registerFlow(dstKey string, conn net.Conn) {
	s.flowsMu.Lock()
	s.flows[dstKey] = conn
	s.flowsMu.Unlock()
}

func (s *udpNATSession) unregisterFlow(dstKey string, conn net.Conn) {
	s.flowsMu.Lock()
	if cur, ok := s.flows[dstKey]; ok && cur == conn {
		delete(s.flows, dstKey)
	}
	s.flowsMu.Unlock()
}

func (s *udpNATSession) lookupFlow(remoteKey string) net.Conn {
	s.flowsMu.RLock()
	conn := s.flows[remoteKey]
	s.flowsMu.RUnlock()
	return conn
}

func (s *udpNATSession) close() {
	s.closeOnce.Do(func() {
		s.cancel()
		_ = s.pc.Close()
	})
}

type UDPHandler struct {
	logger   zerolog.Logger
	desyncer *desync.UDPDesyncer
	ruleSet  *rule.RuleSet
	cfg      *config.RuntimeConfig
	dns      dnsExchanger

	natMu       sync.Mutex
	natSessions map[string]*udpNATSession
	stackCtx    context.Context
	injectUDP   UDPInjectFunc
}

// dnsExchanger answers a raw DNS query. *dns.Client satisfies it.
type dnsExchanger interface {
	Exchange(ctx context.Context, msg *dns.Msg) (*dns.Msg, error)
}

func NewUDPHandler(
	logger zerolog.Logger,
	desyncer *desync.UDPDesyncer,
	ruleSet *rule.RuleSet,
	cfg *config.RuntimeConfig,
	resolver *dnsclient.Client,
) *UDPHandler {
	h := &UDPHandler{
		logger:      logger,
		desyncer:    desyncer,
		ruleSet:     ruleSet,
		cfg:         cfg,
		natSessions: make(map[string]*udpNATSession),
	}
	if resolver != nil {
		h.dns = resolver
	}
	return h
}

// AttachInjector binds the TUN stack context and callback used to inject
// unsolicited inbound UDP packets (Endpoint-Independent / Full-Cone NAT).
func (h *UDPHandler) AttachInjector(ctx context.Context, fn UDPInjectFunc) {
	h.natMu.Lock()
	h.stackCtx = ctx
	h.injectUDP = fn
	h.natMu.Unlock()
}

func (h *UDPHandler) Handle(
	ctx context.Context,
	lConn net.Conn,
	dst *netutil.Destination,
	sysNet TUNSystemNetwork,
) {
	defer netutil.CloseConns(lConn)

	logger := logging.WithLocalScope(ctx, h.logger, "udp")

	// Plain DNS never leaves the tunnel as-is: the ISP's resolver poisons blocked
	// names, and an app that gets a wrong IP can't be helped by any SNI desync.
	if dst.Port == 53 && h.dns != nil {
		h.handleDNS(ctx, logger, lConn)
		return
	}

	// Addr-based rule matching
	cfg := h.cfg
	if h.ruleSet != nil && len(dst.Addrs) > 0 {
		if matched := h.ruleSet.Search(
			[]rule.Query{{Type: rule.MatchTypeAddr, Value: dst.Addrs[0].String()}},
		); matched != nil {
			logger.Trace().RawJSON("summary", matched.JSON()).Msg("match")
			cfg = &matched.Config
		}
	}

	if !cfg.UDP.Skip && cfg.UDP.FakeCount > 0 && h.desyncer != nil {
		h.handleDesyncUDP(ctx, logger, lConn, dst, cfg, sysNet)
		return
	}

	h.handleConeNAT(ctx, logger, lConn, dst, cfg, sysNet)
}

func (h *UDPHandler) handleDesyncUDP(
	ctx context.Context,
	logger zerolog.Logger,
	lConn net.Conn,
	dst *netutil.Destination,
	cfg *config.RuntimeConfig,
	sysNet TUNSystemNetwork,
) {
	// Register destination for TTL learning when fakes will be sent.
	h.desyncer.PrepareHopTrack(dst.Addrs, &cfg.UDP)

	// Dial remote connection
	rawConn, err := netutil.DialFastest(ctx, dst, "udp", 0, sysNet.BindDialer)
	if err != nil {
		logger.Error().Msgf("error dialing to %s", dst.String())
		return
	}

	timeout := cfg.Conn.UDPIdleTimeout

	rConnWrapped := netutil.NewIdleTimeoutConn(rawConn, timeout)
	lConnWrapped := netutil.NewIdleTimeoutConn(lConn, timeout)

	_, _ = h.desyncer.Desync(ctx, lConnWrapped, rConnWrapped, &cfg.UDP)

	logger.Debug().
		Msgf("new remote conn (%s -> %s)", lConn.RemoteAddr(), rConnWrapped.RemoteAddr())

	resCh := make(chan netutil.TransferResult, 2)

	ctx, cancel := context.WithCancel(ctx)
	defer cancel()

	startedAt := time.Now()
	go netutil.TunnelConns(ctx, resCh, lConnWrapped, rConnWrapped, netutil.TunnelDirOut)
	go netutil.TunnelConns(ctx, resCh, rConnWrapped, lConnWrapped, netutil.TunnelDirIn)

	err = netutil.WaitForTunnelCompletion(
		ctx,
		logger,
		resCh,
		startedAt,
		netutil.DescribeRoute(lConnWrapped, rConnWrapped),
		nil,
	)
	if err != nil {
		logger.Error().Err(err).Msg("error handling request")
	}
}

func (h *UDPHandler) handleConeNAT(
	ctx context.Context,
	logger zerolog.Logger,
	lConn net.Conn,
	dst *netutil.Destination,
	cfg *config.RuntimeConfig,
	sysNet TUNSystemNetwork,
) {
	if len(dst.Addrs) == 0 {
		return
	}

	dstIP := dst.Addrs[0]
	if ip4 := dstIP.To4(); ip4 != nil {
		dstIP = ip4
	}
	remoteUDP := &net.UDPAddr{IP: dstIP, Port: dst.Port}
	dstKey := remoteUDP.String()

	clientHost, clientPortStr, err := net.SplitHostPort(lConn.RemoteAddr().String())
	if err != nil {
		logger.Debug().Err(err).Msg("invalid udp client remote address")
		return
	}
	clientIP := net.ParseIP(clientHost)
	if ip4 := clientIP.To4(); ip4 != nil {
		clientIP = ip4
	}
	clientPortNum, err := strconv.Atoi(clientPortStr)
	if err != nil || clientIP == nil || clientPortNum <= 0 || clientPortNum > 65535 {
		logger.Debug().Str("client", lConn.RemoteAddr().String()).Msg("invalid udp client endpoint")
		return
	}
	clientKey := net.JoinHostPort(clientIP.String(), clientPortStr)

	idleTimeout := cfg.Conn.UDPIdleTimeout
	if idleTimeout < minNATUDPIdleTimeout {
		idleTimeout = minNATUDPIdleTimeout
	}

	sess, err := h.getOrCreateNATSession(clientKey, clientIP, uint16(clientPortNum), dstIP, idleTimeout, sysNet, logger)
	if err != nil {
		logger.Error().Err(err).Str("dst", dstKey).Msg("failed to open udp nat session")
		return
	}

	sess.registerFlow(dstKey, lConn)
	defer sess.unregisterFlow(dstKey, lConn)

	logger.Debug().
		Str("client", clientKey).
		Str("mapped", sess.pc.LocalAddr().String()).
		Str("dst", dstKey).
		Msg("udp cone nat flow active")

	buf := make([]byte, 65535)
	for {
		if ctx.Err() != nil || sess.ctx.Err() != nil {
			return
		}
		_ = lConn.SetReadDeadline(time.Now().Add(idleTimeout))
		n, err := lConn.Read(buf)
		if err != nil {
			return
		}
		sess.touch()
		if _, err := sess.pc.WriteTo(buf[:n], remoteUDP); err != nil {
			logger.Debug().Err(err).Str("dst", dstKey).Msg("udp nat write failed")
			return
		}
	}
}

func (h *UDPHandler) getOrCreateNATSession(
	clientKey string,
	clientIP net.IP,
	clientPort uint16,
	dstIP net.IP,
	idleTimeout time.Duration,
	sysNet TUNSystemNetwork,
	logger zerolog.Logger,
) (*udpNATSession, error) {
	h.natMu.Lock()
	if h.natSessions == nil {
		h.natSessions = make(map[string]*udpNATSession)
	}
	if existing, ok := h.natSessions[clientKey]; ok && existing.ctx.Err() == nil {
		existing.touch()
		h.natMu.Unlock()
		return existing, nil
	}

	parentCtx := h.stackCtx
	if parentCtx == nil {
		parentCtx = context.Background()
	}

	d := &net.Dialer{}
	if sysNet != nil {
		if err := sysNet.BindDialer(d, "udp4", dstIP); err != nil {
			h.natMu.Unlock()
			return nil, err
		}
	}

	bindIP := "0.0.0.0"
	if ua, ok := d.LocalAddr.(*net.UDPAddr); ok && ua.IP != nil {
		bindIP = ua.IP.String()
	} else if dstIP != nil && dstIP.IsLoopback() {
		bindIP = "127.0.0.1"
	}

	sessCtx, cancel := context.WithCancel(parentCtx)
	lc := net.ListenConfig{Control: d.Control}
	pc, err := lc.ListenPacket(sessCtx, "udp4", net.JoinHostPort(bindIP, "0"))
	if err != nil {
		cancel()
		h.natMu.Unlock()
		return nil, err
	}

	sess := &udpNATSession{
		key:         clientKey,
		clientIP:    clientIP,
		clientPort:  clientPort,
		pc:          pc,
		idleTimeout: idleTimeout,
		flows:       make(map[string]net.Conn),
		ctx:         sessCtx,
		cancel:      cancel,
	}
	sess.touch()
	h.natSessions[clientKey] = sess
	h.natMu.Unlock()

	go h.runNATReadLoop(sess, logger)
	return sess, nil
}

func (h *UDPHandler) removeNATSession(sess *udpNATSession) {
	h.natMu.Lock()
	if cur, ok := h.natSessions[sess.key]; ok && cur == sess {
		delete(h.natSessions, sess.key)
	}
	h.natMu.Unlock()
	sess.close()
}

func (h *UDPHandler) runNATReadLoop(sess *udpNATSession, logger zerolog.Logger) {
	stop := context.AfterFunc(sess.ctx, func() {
		sess.close()
	})
	defer stop()
	defer h.removeNATSession(sess)

	buf := make([]byte, 65535)
	tick := 15 * time.Second
	if sess.idleTimeout < tick {
		tick = sess.idleTimeout
	}

	for {
		if sess.ctx.Err() != nil {
			return
		}
		_ = sess.pc.SetReadDeadline(time.Now().Add(tick))
		n, addr, err := sess.pc.ReadFrom(buf)
		if err != nil {
			if sess.ctx.Err() != nil || errors.Is(err, net.ErrClosed) {
				return
			}
			var nerr net.Error
			if errors.As(err, &nerr) && nerr.Timeout() {
				last := time.Unix(0, sess.lastActive.Load())
				if time.Since(last) >= sess.idleTimeout {
					return
				}
				continue
			}
			if netutil.IsConnectionResetByPeer(err) {
				// Windows returns WSAECONNRESET on unconnected UDP sockets after an ICMP Port Unreachable.
				continue
			}
			logger.Debug().Err(err).Str("client", sess.key).Msg("udp nat read ended")
			return
		}

		sess.touch()
		rAddr, ok := addr.(*net.UDPAddr)
		if !ok || n == 0 {
			continue
		}
		rIP := rAddr.IP
		if ip4 := rIP.To4(); ip4 != nil {
			rIP = ip4
		}
		remoteKey := (&net.UDPAddr{IP: rIP, Port: rAddr.Port}).String()

		if flowConn := sess.lookupFlow(remoteKey); flowConn != nil {
			_, _ = flowConn.Write(buf[:n])
			continue
		}

		h.natMu.Lock()
		inject := h.injectUDP
		h.natMu.Unlock()
		if inject != nil {
			payload := make([]byte, n)
			copy(payload, buf[:n])
			inject(rIP, uint16(rAddr.Port), sess.clientIP, sess.clientPort, payload)
		}
	}
}

// handleDNS answers the DNS queries an application sends to dst:53 over DoH.
func (h *UDPHandler) handleDNS(ctx context.Context, logger zerolog.Logger, lConn net.Conn) {
	buf := make([]byte, 4096)
	for {
		_ = lConn.SetReadDeadline(time.Now().Add(10 * time.Second))
		n, err := lConn.Read(buf)
		if err != nil {
			return
		}

		query := new(dns.Msg)
		if err := query.Unpack(buf[:n]); err != nil || len(query.Question) == 0 {
			continue
		}

		go func() {
			resp := h.answerDNS(ctx, logger, query)
			out, err := resp.Pack()
			if err != nil {
				return
			}
			_, _ = lConn.Write(out)
		}()
	}
}

func (h *UDPHandler) answerDNS(ctx context.Context, logger zerolog.Logger, query *dns.Msg) *dns.Msg {
	q := query.Question[0]

	// With IPv4-only the tunnel drops v6 anyway; an empty answer makes the app
	// move on to the A record immediately instead of waiting on a dead AAAA.
	if q.Qtype == dns.TypeAAAA && h.cfg.DNS.QType == config.DNSQueryIPv4 {
		return new(dns.Msg).SetReply(query)
	}

	ctx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()

	start := time.Now()
	resp, err := h.dns.Exchange(ctx, query)
	if err != nil {
		logger.Warn().Err(err).Str("name", q.Name).Msg("doh query failed")
		return new(dns.Msg).SetRcode(query, dns.RcodeServerFailure)
	}
	logger.Debug().
		Str("name", q.Name).
		Str("type", dns.TypeToString[q.Qtype]).
		Int("answers", len(resp.Answer)).
		Dur("took", time.Since(start)).
		Msg("dns answered over doh")

	resp.Id = query.Id
	size := dns.MinMsgSize
	if opt := query.IsEdns0(); opt != nil {
		size = int(opt.UDPSize())
	}
	resp.Truncate(size)
	return resp
}
