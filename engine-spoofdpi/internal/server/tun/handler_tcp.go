// Modified by the BypaxDPI project: changed relative to upstream SpoofDPI v1.5.3 (Apache-2.0).

package tun

import (
	"context"
	"errors"
	"net"
	"strings"
	"time"

	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/config"
	"github.com/xvzc/spoofdpi/internal/desync"
	"github.com/xvzc/spoofdpi/internal/logging"
	"github.com/xvzc/spoofdpi/internal/netutil"
	"github.com/xvzc/spoofdpi/internal/proto"
	"github.com/xvzc/spoofdpi/internal/rule"
)

var skipDesyncDomainSuffixes = []string{
	// Microsoft / Xbox / Store / PlayFab
	"xboxlive.com",
	"xbox.com",
	"xboxservices.com",
	"xboxab.com",
	"xbox.net",
	"microsoft.com",
	"windowsupdate.com",
	"msedge.net",
	"live.com",
	"microsoftonline.com",
	"azureedge.net",
	"playfabapi.com",
	"s-microsoft.com",
	"microsoftusercontent.com",
	"msftconnecttest.com",
	"msftncsi.com",
	"msn.com",
	// Major non-blocked game launchers & CDNs
	"steampowered.com",
	"steamcontent.com",
	"steamstatic.com",
	"epicgames.com",
	"unrealengine.com",
	"riotgames.com",
	"leagueoflegends.com",
	"battle.net",
	"blizzard.com",
	"ea.com",
	"origin.com",
	"ubisoft.com",
	"ubi.com",
}

// shouldSkipTLSDesync reports whether host belongs to Microsoft/Xbox/Store
// or a major unblocked game CDN that breaks or stalls on ClientHello splitting.
func shouldSkipTLSDesync(host string) bool {
	h := strings.TrimSuffix(strings.ToLower(strings.TrimSpace(host)), ".")
	if h == "" {
		return false
	}
	for _, suffix := range skipDesyncDomainSuffixes {
		if h == suffix || strings.HasSuffix(h, "."+suffix) {
			return true
		}
	}
	return false
}

type TCPHandler struct {
	logger   zerolog.Logger
	ruleSet  *rule.RuleSet
	cfg      *config.RuntimeConfig
	desyncer *desync.TLSDesyncer
}

func NewTCPHandler(
	logger zerolog.Logger,
	desyncer *desync.TLSDesyncer,
	ruleSet *rule.RuleSet,
	cfg *config.RuntimeConfig,
) *TCPHandler {
	return &TCPHandler{
		logger:   logger,
		ruleSet:  ruleSet,
		cfg:      cfg,
		desyncer: desyncer,
	}
}

func (h *TCPHandler) Handle(
	ctx context.Context,
	lConn net.Conn,
	dst *netutil.Destination,
	sysNet TUNSystemNetwork,
) {
	defer netutil.CloseConns(lConn)

	logger := logging.WithLocalScope(ctx, h.logger, "tcp")

	// Addr-based rule matching using the destination IP
	cfg := h.cfg
	if h.ruleSet != nil {
		q := []rule.Query{{Type: rule.MatchTypeAddr, Value: dst.Addrs[0].String()}}
		if addrRule := h.ruleSet.Search(q); addrRule != nil {
			logger.Trace().RawJSON("summary", addrRule.JSON()).Msg("addr match")
			cfg = &addrRule.Config
		}
	}

	// Set a read deadline for the first byte to avoid hanging indefinitely
	_ = lConn.SetReadDeadline(time.Now().Add(1 * time.Second))

	lBufferedConn := netutil.NewBufferedConn(lConn)
	buf, err := lBufferedConn.Peek(1)

	// Reset deadline
	_ = lConn.SetReadDeadline(time.Time{})

	if err != nil {
		// A client that stays silent (browser preconnect, server-speaks-first
		// protocols) is not an error: closing here resets the socket and the
		// client's later request fails. Only give up when the conn is really gone.
		var nerr net.Error
		if !errors.As(err, &nerr) || !nerr.Timeout() {
			return
		}
		buf = nil

		// On 443 the client always speaks first, so keep waiting for its
		// ClientHello instead of skipping the desync for it.
		if dst.Port == 443 {
			if buf, err = lBufferedConn.Peek(1); err != nil {
				return
			}
		}
	}

	// Check if it's a TLS Handshake (Content Type 0x16)
	if len(buf) > 0 && buf[0] == 0x16 {
		logger.Debug().Msg("detected tls handshake")
		if err := h.handleTLS(ctx, logger, lBufferedConn, dst, cfg, sysNet); err != nil {
			logger.Debug().Err(err).Msg("tls handler failed")
		}
		return
	}

	rConn, err := netutil.DialFastest(
		ctx, dst, "tcp", cfg.Conn.TCPTimeout, sysNet.BindDialer,
	)
	if err != nil {
		logger.Error().Msgf("failed to dial %v", err)
		return
	}

	logger.Debug().Msgf("new remote conn -> %s", rConn.RemoteAddr())

	resCh := make(chan netutil.TransferResult, 2)

	ctx, cancel := context.WithCancel(ctx)
	defer cancel()

	startedAt := time.Now()
	go netutil.TunnelConns(ctx, resCh, lBufferedConn, rConn, netutil.TunnelDirOut)
	go netutil.TunnelConns(ctx, resCh, rConn, lBufferedConn, netutil.TunnelDirIn)

	err = netutil.WaitForTunnelCompletion(
		ctx,
		logger,
		resCh,
		startedAt,
		netutil.DescribeRoute(lConn, rConn),
		nil,
	)
	if err != nil {
		logger.Error().Err(err).Msg("error handling request")
	}
}

func (h *TCPHandler) passthroughTLS(
	ctx context.Context,
	logger zerolog.Logger,
	lConn net.Conn,
	dst *netutil.Destination,
	cfg *config.RuntimeConfig,
	sysNet TUNSystemNetwork,
	initial []byte,
) error {
	rConn, err := netutil.DialFastest(
		ctx, dst, "tcp", cfg.Conn.TCPTimeout, sysNet.BindDialer,
	)
	if err != nil {
		return err
	}
	defer func() { netutil.CloseConns(rConn) }()

	logger.Debug().
		Str("sni", dst.Host).
		Msgf("tls passthrough conn (%s -> %s)", lConn.RemoteAddr(), rConn.RemoteAddr())

	if len(initial) > 0 {
		if _, err := rConn.Write(initial); err != nil {
			return err
		}
	}

	resCh := make(chan netutil.TransferResult, 2)
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()

	startedAt := time.Now()
	go netutil.TunnelConns(ctx, resCh, lConn, rConn, netutil.TunnelDirOut)
	go netutil.TunnelConns(ctx, resCh, rConn, lConn, netutil.TunnelDirIn)

	return netutil.WaitForTunnelCompletion(
		ctx,
		logger,
		resCh,
		startedAt,
		netutil.DescribeRoute(lConn, rConn),
		nil,
	)
}

func (h *TCPHandler) handleTLS(
	ctx context.Context,
	logger zerolog.Logger,
	lConn net.Conn,
	dst *netutil.Destination,
	cfg *config.RuntimeConfig,
	sysNet TUNSystemNetwork,
) error {
	// Read ClientHello
	tlsMsg, err := proto.ReadTLSMessage(lConn)
	if err != nil {
		return err
	}

	if !tlsMsg.IsClientHello() {
		logger.Debug().Msg("tls handshake is not client hello; passing through untouched")
		return h.passthroughTLS(ctx, logger, lConn, dst, cfg, sysNet, tlsMsg.Raw())
	}

	// Extract SNI; direct-IP or game TLS often omits SNI and must still pass through.
	start, end, err := tlsMsg.ExtractSNIOffset()
	if err != nil {
		logger.Debug().Err(err).Msg("tls client hello missing sni; passing through untouched")
		return h.passthroughTLS(ctx, logger, lConn, dst, cfg, sysNet, tlsMsg.Raw())
	}
	dst.Host = string(tlsMsg.Raw()[start:end])

	logger.Trace().Str("value", dst.Host).Msg("extracted sni field")

	// Domain-based matching overrides addr-based cfg when SNI is available
	domainMatched := false
	if h.ruleSet != nil && dst.Host != "" {
		q := []rule.Query{{Type: rule.MatchTypeDomain, Value: dst.Host}}
		if domainRule := h.ruleSet.Search(q); domainRule != nil {
			logger.Trace().RawJSON("summary", domainRule.JSON()).Msg("domain match")
			cfg = &domainRule.Config
			domainMatched = true
		}
	}

	if cfg.HTTPS.Skip || (!domainMatched && shouldSkipTLSDesync(dst.Host)) {
		logger.Debug().Str("sni", dst.Host).Msg("skipping tls desync for allowlisted domain")
		return h.passthroughTLS(ctx, logger, lConn, dst, cfg, sysNet, tlsMsg.Raw())
	}

	// Dial Remote
	h.desyncer.PrepareHopTrack(dst.Addrs, &cfg.HTTPS)

	dial := func(ctx context.Context) (net.Conn, error) {
		return netutil.DialFastest(ctx, dst, "tcp", cfg.Conn.TCPTimeout, sysNet.BindDialer)
	}
	rConn, err := dial(ctx)
	if err != nil {
		return err
	}
	// rConn may be replaced by Handshake (a retry uses a fresh connection): close whatever it holds last.
	defer func() { netutil.CloseConns(rConn) }()

	logger.Debug().
		Msgf("new remote conn (%s -> %s)", lConn.RemoteAddr(), rConn.RemoteAddr())

	// Send ClientHello with Desync. If the server does not answer, the same ClientHello is
	// retried on a fresh connection with the next strategy (see desync.Handshake).
	conn, first, err := h.desyncer.Handshake(ctx, dial, rConn, tlsMsg, &cfg.HTTPS)
	if err != nil {
		return err
	}
	rConn = conn
	if _, err := lConn.Write(first); err != nil {
		return err
	}

	// Tunnel rest
	resCh := make(chan netutil.TransferResult, 2)

	ctx, cancel := context.WithCancel(ctx)
	defer cancel()

	startedAt := time.Now()
	go netutil.TunnelConns(ctx, resCh, lConn, rConn, netutil.TunnelDirOut)
	go netutil.TunnelConns(ctx, resCh, rConn, lConn, netutil.TunnelDirIn)

	return netutil.WaitForTunnelCompletion(
		ctx,
		logger,
		resCh,
		startedAt,
		netutil.DescribeRoute(lConn, rConn),
		nil,
	)
}
