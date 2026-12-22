// Modified by the BypaxDPI project: changed relative to upstream SpoofDPI v1.5.3 (Apache-2.0).

package dns

import (
	"context"
	"errors"
	"fmt"
	"net"
	"net/netip"
	"net/url"
	"slices"
	"strings"
	"time"

	"github.com/miekg/dns"
	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/cache"
	"github.com/xvzc/spoofdpi/internal/config"
	"github.com/xvzc/spoofdpi/internal/logging"
)

// internalResolver is the interface implemented by the three DNS backends.
type internalResolver interface {
	resolve(
		ctx context.Context,
		server, domain string,
		qTypes []uint16,
	) ([]netip.Addr, uint32, error)
}

type hostname string

func (h hostname) Bytes() []byte { return []byte(h) }

// Client is the top-level DNS resolver. It holds the three backends, a shared
// cache, and the runtime config. Callers hold *Client directly — it does not
// implement an interface.
type Client struct {
	logger zerolog.Logger
	https  *httpsResolver
	udp    *udpResolver
	system *systemResolver
	cache  cache.Cache[hostname, []netip.Addr]
	cfg    *config.RuntimeConfig
}

func NewClient(
	logger zerolog.Logger,
	cfg *config.RuntimeConfig,
) *Client {
	https := newHTTPSResolver(logger, cfg)
	udp := newUDPResolver(logger, cfg)
	system := newSystemResolver(logger, cfg)

	logger.Info().Msg("dns info")
	logger.Info().Msgf(" query type '%s'", cfg.DNS.QType.String())
	logger.Info().Msgf(" resolvers")
	for _, info := range []struct{ name, dst string }{
		{"udp", cfg.DNS.Addr.String()},
		{"https", cfg.DNS.HTTPSURL},
		{"system", "builtin"},
		{"cache", "dynamic"},
	} {
		logger.Info().Str("dst", info.dst).Msgf("  %s", info.name)
	}

	return &Client{
		logger: logger,
		https:  https,
		udp:    udp,
		system: system,
		cache: cache.NewTTLCache[hostname, []netip.Addr](cache.TTLCacheAttrs{
			NumOfShards:     64,
			CleanupInterval: 3 * time.Minute,
		}),
		cfg: cfg,
	}
}

func (c *Client) Resolve(
	ctx context.Context,
	rule *config.Rule,
	domain string,
) ([]netip.Addr, error) {
	cfg := c.cfg
	if rule != nil {
		cfg = &rule.Config
	}

	logger := logging.WithLocalScope(ctx, c.logger, "client")

	if ip, err := netip.ParseAddr(domain); err == nil {
		return []netip.Addr{ip}, nil
	}

	ctx, cancel := context.WithTimeout(ctx, lookupBudget)
	defer cancel()

	qTypes := parseQueryTypes(cfg.DNS.QType)

	useCache := cfg.DNS.Cache && cfg.DNS.Mode != config.DNSModeSystem
	if useCache {
		if addrs, ok := c.cache.Get(hostname(domain)); ok {
			logger.Debug().Str("domain", domain).Msg("cache hit")
			return addrs, nil
		}
		logger.Debug().Str("domain", domain).Msg("cache miss")
	}

	t1 := time.Now()
	addrs, ttl, err := c.lookup(ctx, cfg, domain, qTypes)
	if err != nil {
		return nil, err
	}

	logger.Debug().
		Str("domain", domain).
		Int("len", len(addrs)).
		Str("took", fmt.Sprintf("%.3fms", float64(time.Since(t1).Microseconds())/1000.0)).
		Msg("dns lookup ok")

	if useCache {
		_ = c.cache.Set(
			hostname(domain),
			addrs,
			cache.Options().WithTTL(cacheTTL(ttl)),
		)
	}

	return addrs, nil
}

func (c *Client) pick(mode config.DNSModeType) internalResolver {
	switch mode {
	case config.DNSModeHTTPS:
		return c.https
	case config.DNSModeUDP:
		return c.udp
	default:
		return c.system
	}
}

func (c *Client) serverFor(cfg *config.RuntimeConfig) string {
	switch cfg.DNS.Mode {
	case config.DNSModeHTTPS:
		upstream := cfg.DNS.HTTPSURL
		if !strings.HasPrefix(upstream, "https://") {
			upstream = "https://" + upstream + "/dns-query"
		}
		return upstream
	case config.DNSModeUDP:
		return cfg.DNS.Addr.String()
	default:
		return ""
	}
}

// SetDialerBinder pins the DoH connections to a given interface. Needed in TUN
// mode, where an unbound DoH dial would be routed back into the tunnel itself.
func (c *Client) SetDialerBinder(b DialerBinder) {
	c.https.binder.Store(&b)
}

// Fallback DoH endpoints addressed by IP. TUN mode cannot resolve a DoH
// hostname through the system resolver (that query is what we are answering).
var fallbackDoHUpstreams = []string{
	"https://1.1.1.1/dns-query",
	"https://8.8.8.8/dns-query",
	"https://94.140.14.14/dns-query",
}

// dohUpstreams returns the configured DoH URL when it is IP-addressed, followed
// by the IP-based fallbacks.
func (c *Client) dohUpstreams() []string {
	var list []string
	if raw := strings.TrimSpace(c.cfg.DNS.HTTPSURL); raw != "" {
		if !strings.HasPrefix(raw, "https://") {
			raw = "https://" + raw + "/dns-query"
		}
		if u, err := url.Parse(raw); err == nil && net.ParseIP(u.Hostname()) != nil {
			list = append(list, raw)
		}
	}
	for _, fb := range fallbackDoHUpstreams {
		if !slices.Contains(list, fb) {
			list = append(list, fb)
		}
	}
	return list
}

// Exchange forwards a raw DNS message over DoH, trying each upstream in turn.
// It is used by TUN mode to answer the queries that applications send to
// whatever DNS server Windows picked (usually the ISP's, which poisons blocked names).
func (c *Client) Exchange(ctx context.Context, msg *dns.Msg) (*dns.Msg, error) {
	var errs []error
	for _, upstream := range c.dohUpstreams() {
		resp, err := c.https.exchange(ctx, msg.Copy(), upstream)
		if err == nil {
			return resp, nil
		}
		errs = append(errs, err)
		if ctx.Err() != nil {
			break
		}
	}
	return nil, errors.Join(errs...)
}

// maxCacheTTL caps how long an answer is reused regardless of the record TTL: some
// zones publish day-long TTLs, and a stale address for a moved server is far more
// costly to the user than an extra DoH round trip every few minutes.
const maxCacheTTL = 5 * time.Minute

func cacheTTL(recordTTL uint32) time.Duration {
	d := time.Duration(recordTTL) * time.Second
	if d > maxCacheTTL {
		return maxCacheTTL
	}
	return d
}
