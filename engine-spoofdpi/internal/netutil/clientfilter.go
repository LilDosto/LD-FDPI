// Modified by the BypaxDPI project: LAN client filter. This file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package netutil

import "net"

// IsLocalClient reports whether the remote peer of conn is allowed to use the proxy:
// loopback, private (RFC 1918 / ULA) or link-local addresses only. When LAN sharing is on the
// proxy listens on 0.0.0.0; this keeps it from acting as an open proxy for public addresses
// (for example if a router forwards the port by mistake).
func IsLocalClient(conn net.Conn) bool {
	if conn == nil {
		return false
	}
	var ip net.IP
	switch a := conn.RemoteAddr().(type) {
	case *net.TCPAddr:
		ip = a.IP
	case *net.UDPAddr:
		ip = a.IP
	default:
		host, _, err := net.SplitHostPort(conn.RemoteAddr().String())
		if err != nil {
			return false
		}
		ip = net.ParseIP(host)
	}
	if ip == nil {
		return false
	}
	return ip.IsLoopback() || ip.IsPrivate() || ip.IsLinkLocalUnicast()
}
