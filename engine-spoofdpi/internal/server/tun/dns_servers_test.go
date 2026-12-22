// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package tun

import (
	"net"
	"testing"
)

func ipStrings(ips []net.IP) []string {
	out := make([]string, len(ips))
	for i, ip := range ips {
		out[i] = ip.String()
	}
	return out
}

func TestParseResolvConf(t *testing.T) {
	conf := "# generated\nnameserver 127.0.0.53\nnameserver 192.168.1.1\nnameserver 192.168.1.1\nnameserver ::1\nnameserver 2001:4860:4860::8888\nnameserver 8.8.8.8\noptions edns0\nsearch lan\n"
	got := ipStrings(parseResolvConf(conf))
	want := []string{"192.168.1.1", "8.8.8.8"}
	if len(got) != len(want) || got[0] != want[0] || got[1] != want[1] {
		t.Fatalf("got %v, want %v", got, want)
	}
}

func TestParseScutilDNS(t *testing.T) {
	out := "DNS configuration\n\nresolver #1\n  nameserver[0] : 192.168.1.1\n  nameserver[1] : fe80::1%en0\n  if_index : 14 (en0)\n\nresolver #2\n  nameserver[0] : 192.168.1.1\n  nameserver[1] : 9.9.9.9\n"
	got := ipStrings(parseScutilDNS(out))
	want := []string{"192.168.1.1", "9.9.9.9"}
	if len(got) != len(want) || got[0] != want[0] || got[1] != want[1] {
		t.Fatalf("got %v, want %v", got, want)
	}
}

func TestUsableDNSServersEmpty(t *testing.T) {
	if got := usableDNSServers([]string{"", "localhost", "0.0.0.0", "127.0.0.1"}); len(got) != 0 {
		t.Fatalf("expected none, got %v", got)
	}
}
