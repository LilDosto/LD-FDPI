// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package dns

import (
	"context"
	"errors"
	"net/netip"
	"strings"
	"time"

	"github.com/xvzc/spoofdpi/internal/config"
	"github.com/xvzc/spoofdpi/internal/logging"
)

// lookupBudget is the total time one name resolution may take; primaryDoHBudget is the
// share the configured DoH server gets before the fallbacks are tried. Without the split a
// dead primary would eat the whole budget and the browser would see a 502 for every site.
const (
	lookupBudget     = 5 * time.Second
	primaryDoHBudget = 2 * time.Second
)

// dohFallbacks are IP-addressed DoH endpoints (no bootstrap lookup needed) that are tried,
// in order, when the configured DoH server is unreachable. The ISP's own resolver is
// deliberately NOT a fallback: it is the one that poisons blocked names, and a poisoned
// answer would also be cached.
var dohFallbacks = []string{
	"https://1.1.1.1/dns-query",
	"https://8.8.8.8/dns-query",
	"https://94.140.14.14/dns-query",
}

// lookup resolves domain with the resolver the config selects. In DoH mode, transport
// failures of the primary server fall through to dohFallbacks.
func (c *Client) lookup(
	ctx context.Context,
	cfg *config.RuntimeConfig,
	domain string,
	qTypes []uint16,
) ([]netip.Addr, uint32, error) {
	resolver := c.pick(cfg.DNS.Mode)
	server := c.serverFor(cfg)
	if cfg.DNS.Mode != config.DNSModeHTTPS {
		return resolver.resolve(ctx, server, domain, qTypes)
	}

	pctx, pcancel := context.WithTimeout(ctx, primaryDoHBudget)
	addrs, ttl, err := resolver.resolve(pctx, server, domain, qTypes)
	pcancel()
	if err == nil {
		return addrs, ttl, nil
	}
	// The server answered but the name does not exist: asking others won't change that.
	if strings.Contains(err.Error(), "record not found") {
		return nil, 0, err
	}

	logger := logging.WithLocalScope(ctx, c.logger, "client")
	errs := []error{err}
	for _, up := range dohFallbacks {
		if up == server {
			continue
		}
		if ctx.Err() != nil {
			break
		}
		a, t, e := c.https.resolve(ctx, up, domain, qTypes)
		if e == nil {
			logger.Warn().Str("domain", domain).Str("via", up).
				Msg("primary DoH server failed, answered by fallback")
			return a, t, nil
		}
		errs = append(errs, e)
	}
	return nil, 0, errors.Join(errs...)
}
