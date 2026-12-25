package netutil

import (
	"net"
	"testing"
)

func TestIsValidForClientBlocksLanSSRFOnAllPorts(t *testing.T) {
	listen := &net.TCPAddr{IP: net.ParseIP("0.0.0.0"), Port: 18080}
	lanClient := &net.TCPAddr{IP: net.ParseIP("192.168.1.50"), Port: 54321}
	loopClient := &net.TCPAddr{IP: net.ParseIP("127.0.0.1"), Port: 54321}

	blockedForLan := []struct {
		name string
		ip   string
		port int
	}{
		{"loopback v4 other port", "127.0.0.1", 5432},
		{"loopback v6 other port", "::1", 8080},
		{"link-local metadata", "169.254.169.254", 80},
		{"unspecified", "0.0.0.0", 80},
	}

	for _, tc := range blockedForLan {
		dst := &Destination{Host: tc.ip, Addrs: []net.IP{net.ParseIP(tc.ip)}, Port: tc.port}
		ok, err := dst.IsValidForClient(listen, lanClient)
		if ok || err == nil {
			t.Fatalf("%s: expected LAN SSRF target %s:%d to be blocked", tc.name, tc.ip, tc.port)
		}
	}

	publicDst := &Destination{Host: "1.1.1.1", Addrs: []net.IP{net.ParseIP("1.1.1.1")}, Port: 443}
	if ok, err := publicDst.IsValidForClient(listen, lanClient); !ok || err != nil {
		t.Fatalf("expected public target to be allowed for LAN client, got ok=%v err=%v", ok, err)
	}

	selfLoopDst := &Destination{Host: "127.0.0.1", Addrs: []net.IP{net.ParseIP("127.0.0.1")}, Port: 18080}
	if ok, err := selfLoopDst.IsValidForClient(listen, loopClient); ok || err == nil {
		t.Fatalf("expected self-loop on listen port to be blocked for loopback client")
	}

	if ok, err := publicDst.IsValidForClient(listen, loopClient); !ok || err != nil {
		t.Fatalf("expected public target to be allowed for loopback client, got ok=%v err=%v", ok, err)
	}
}
