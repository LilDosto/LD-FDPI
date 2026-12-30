// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package netutil

import "testing"

func TestValidateJobCommand_WindowsAccepts(t *testing.T) {
	ok := []string{
		`netsh interface ipv4 set address name="BypaxTUN" source=static address=10.0.0.1 mask=255.255.255.252 gateway=none`,
		`netsh interface ipv4 set address name="BypaxTUN" source=dhcp`,
		`netsh interface ipv4 add route 0.0.0.0/1 "BypaxTUN" 10.0.0.2 metric=1`,
		`netsh interface ipv4 delete route 128.0.0.0/1 "BypaxTUN"`,
		`netsh interface ipv4 set dnsservers name="BypaxTUN" source=static address=1.1.1.1 validate=no`,
		`netsh interface ipv4 add dnsservers name="BypaxTUN" address=1.0.0.1 index=2 validate=no`,
		`netsh interface ipv4 add route 192.168.1.1/32 "BypaxTUN" 10.0.0.2 metric=1`,
		`netsh interface ipv4 set dnsservers name="BypaxTUN #2" source=dhcp`,
		`netsh interface ipv4 set interface interface="LD-TUN" metric=1`,
		`netsh interface ipv4 set interface interface="LD-TUN" metric=automatic`,
		`netsh interface ipv6 add route ::/1 "LD-TUN" metric=1`,
		`netsh interface ipv6 delete route 8000::/1 "LD-TUN"`,
	}
	for _, c := range ok {
		if err := validateJobCommand("windows", c); err != nil {
			t.Errorf("should accept %q: %v", c, err)
		}
	}
}

func TestValidateJobCommand_Rejects(t *testing.T) {
	bad := []struct{ goos, cmd string }{
		// shell metacharacters / chaining
		{"windows", `netsh interface ipv4 delete route 0.0.0.0/1 "BypaxTUN" & calc.exe`},
		{"windows", `netsh interface ipv4 delete route 0.0.0.0/1 "BypaxTUN" | whoami`},
		{"linux", `ip link delete spoofdpi0; rm -rf /`},
		{"darwin", "ifconfig utun3 destroy $(id)"},
		{"darwin", "ifconfig utun3 destroy `id`"},
		{"windows", "netsh interface ipv4 delete route 0.0.0.0/1 \"BypaxTUN\"\r\ncalc"},
		// other executables
		{"windows", `cmd /c calc`},
		{"windows", `powershell -c calc`},
		{"windows", `route delete 0.0.0.0`},
		{"linux", `sh -c id`},
		{"darwin", `/bin/sh -c id`},
		// netsh outside the allowed shape
		{"windows", `netsh advfirewall set allprofiles state off`},
		{"windows", `netsh winhttp set proxy 1.2.3.4:80`},
		{"windows", `netsh interface portproxy add v4tov4 listenport=1 connectport=2`},
		// forged commands must not touch the physical adapter
		{"windows", `netsh interface ipv4 set dnsservers name="Ethernet" source=static address=6.6.6.6 validate=no`},
		{"windows", `netsh interface ipv4 set address name="Wi-Fi" source=dhcp`},
		{"windows", `netsh interface ipv4 delete route 0.0.0.0/0 "Ethernet"`},
		{"windows", `netsh interface ipv4 set interface interface="Ethernet" metric=1`},
		{"windows", `netsh interface ipv6 add route ::/1 "Ethernet" metric=1`},
		// mentioning the TUN name elsewhere must not satisfy the check
		{"windows", `netsh interface ipv4 set dnsservers name="Ethernet" source=static address=6.6.6.6 comment=BypaxTUN`},
		{"windows", `netsh interface ipv4 set address name="BypaxTUN" name="Ethernet" source=dhcp`},
		{"windows", `netsh interface ipv4 delete route 0.0.0.0/0 "Ethernet" BypaxTUN`},
		// size, quotes, empty-arg tricks
		{"windows", `netsh interface ipv4 delete route 0.0.0.0/1 "BypaxTUN`},
	}
	for _, c := range bad {
		if err := validateJobCommand(c.goos, c.cmd); err == nil {
			t.Errorf("should reject (%s) %q", c.goos, c.cmd)
		}
	}
}

func TestValidateJobCommand_UnixAccepts(t *testing.T) {
	ok := []struct{ goos, cmd string }{
		{"darwin", "ifconfig utun3 10.0.0.1 10.0.0.2 up"},
		{"darwin", "ifconfig utun3 destroy"},
		{"darwin", "route add -ifscope en0 default 192.168.1.1"},
		{"darwin", "route -n add -net 0.0.0.0/1 -interface utun3"},
		{"darwin", "route -n delete -host 8.8.8.8 -interface utun3"},
		{"linux", "ip link set dev spoofdpi0 up"},
		{"linux", "ip route add 0.0.0.0/1 dev spoofdpi0"},
		{"linux", "ip route del default table 100"},
	}
	for _, c := range ok {
		if err := validateJobCommand(c.goos, c.cmd); err != nil {
			t.Errorf("should accept (%s) %q: %v", c.goos, c.cmd, err)
		}
	}
}

func TestValidateJobCommand_EmptyIsNoop(t *testing.T) {
	if err := validateJobCommand("windows", ""); err != nil {
		t.Fatalf("empty command must be a no-op, got %v", err)
	}
}

func TestValidateJobCommand_TooLong(t *testing.T) {
	long := "netsh interface ipv4 delete route 0.0.0.0/1 \"BypaxTUN\" "
	for len(long) < 600 {
		long += "a"
	}
	if err := validateJobCommand("windows", long); err == nil {
		t.Fatal("overlong command must be rejected")
	}
}
