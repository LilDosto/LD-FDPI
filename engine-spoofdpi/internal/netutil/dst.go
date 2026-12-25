package netutil

import (
	"fmt"
	"net"
	"strconv"
)

// Destination identifies *where* to dial — domain name, candidate
// IPs, and port. Per-dial concerns (timeout, bind hook, etc.) are
// passed to DialFastest separately so a Destination value can be
// reused across rule lookups without carrying stale settings.
type Destination struct {
	Host  string
	Addrs []net.IP
	Port  int
}

func (d *Destination) String() string {
	return net.JoinHostPort(d.Host, strconv.Itoa(d.Port))
}

func (d *Destination) IsValid(listenAddr *net.TCPAddr) (bool, error) {
	return d.IsValidForClient(listenAddr, nil)
}

func extractRemoteIP(addr net.Addr) net.IP {
	if addr == nil {
		return nil
	}
	switch a := addr.(type) {
	case *net.TCPAddr:
		return a.IP
	case *net.UDPAddr:
		return a.IP
	default:
		host, _, err := net.SplitHostPort(addr.String())
		if err != nil {
			return net.ParseIP(addr.String())
		}
		return net.ParseIP(host)
	}
}

// IsValidForClient blocks recursive self-dialing for all clients and blocks
// SSRF to loopback, link-local, unspecified, or local interface addresses on
// ANY port when the request comes from a non-loopback (LAN) peer.
func (d *Destination) IsValidForClient(listenAddr *net.TCPAddr, remoteAddr net.Addr) (bool, error) {
	clientIP := extractRemoteIP(remoteAddr)
	isLanClient := clientIP != nil && !clientIP.IsLoopback()

	if !isLanClient && d.Port != listenAddr.Port {
		return true, nil
	}

	ifAddrs, err := net.InterfaceAddrs()
	if err != nil {
		return false, err
	}

	for _, dstAddr := range d.Addrs {
		ip := dstAddr
		if ip.IsLoopback() {
			return false, fmt.Errorf("loopback addr detected %v", ip.String())
		}
		if isLanClient && (ip.IsLinkLocalUnicast() || ip.IsLinkLocalMulticast() || ip.IsUnspecified()) {
			return false, fmt.Errorf("restricted internal addr detected %v", ip.String())
		}

		for _, addr := range ifAddrs {
			if ipnet, ok := addr.(*net.IPNet); ok {
				if ipnet.IP.Equal(ip) {
					return false, fmt.Errorf("interface addr detected %v", ip.String())
				}
			}
		}
	}

	return true, nil
}
