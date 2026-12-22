// Modified by the BypaxDPI project: LAN client filter. This file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package netutil

import (
	"net"
	"testing"
)

type fakeConn struct {
	net.Conn
	addr net.Addr
}

func (f fakeConn) RemoteAddr() net.Addr { return f.addr }

func TestIsLocalClient(t *testing.T) {
	cases := map[string]bool{
		"127.0.0.1": true, "192.168.1.20": true, "10.1.2.3": true, "172.16.5.5": true,
		"169.254.1.1": true, "::1": true, "fd00::5": true,
		"8.8.8.8": false, "81.213.1.1": false, "2001:4860::1": false, "172.32.0.1": false,
	}
	for ip, want := range cases {
		got := IsLocalClient(fakeConn{addr: &net.TCPAddr{IP: net.ParseIP(ip), Port: 1}})
		if got != want {
			t.Errorf("%s: got %v want %v", ip, got, want)
		}
	}
	if IsLocalClient(nil) {
		t.Error("nil conn must be rejected")
	}
}
