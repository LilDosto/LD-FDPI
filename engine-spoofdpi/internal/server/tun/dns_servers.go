// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package tun

import (
	"net"
	"regexp"
	"strings"
)

// Plain DNS queries to a resolver on the local subnet would bypass the TUN's
// 0.0.0.0/1 + 128.0.0.0/1 routes (an on-link route is more specific), so every
// platform routes the system's resolver addresses through the TUN explicitly.
// These helpers only parse text; reading it is platform specific.

var scutilNameserver = regexp.MustCompile(`nameserver\[\d+\]\s*:\s*(\S+)`)

// usableDNSServers keeps unique, non-loopback IPv4 addresses in first-seen order.
func usableDNSServers(candidates []string) []net.IP {
	seen := map[string]bool{}
	var servers []net.IP
	for _, c := range candidates {
		ip := net.ParseIP(strings.TrimSpace(c))
		if ip == nil || ip.To4() == nil || ip.IsLoopback() || ip.IsUnspecified() {
			continue
		}
		key := ip.String()
		if seen[key] {
			continue
		}
		seen[key] = true
		servers = append(servers, ip)
	}
	return servers
}

// parseResolvConf extracts the "nameserver" entries of a resolv.conf file.
func parseResolvConf(content string) []net.IP {
	var candidates []string
	for _, line := range strings.Split(content, "\n") {
		fields := strings.Fields(line)
		if len(fields) >= 2 && fields[0] == "nameserver" {
			candidates = append(candidates, fields[1])
		}
	}
	return usableDNSServers(candidates)
}

// parseScutilDNS extracts the "nameserver[n] : addr" entries of `scutil --dns`.
func parseScutilDNS(content string) []net.IP {
	var candidates []string
	for _, m := range scutilNameserver.FindAllStringSubmatch(content, -1) {
		candidates = append(candidates, m[1])
	}
	return usableDNSServers(candidates)
}
