//go:build windows

// Modified by the BypaxDPI project: Windows TUN support (Wintun). This file is not part of
// upstream SpoofDPI v1.5.3 (Apache-2.0).

package tun

import (
	"encoding/binary"
	"fmt"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"syscall"

	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/netutil"
	"github.com/xvzc/spoofdpi/internal/packet"
	"golang.org/x/sys/windows"
	"golang.zx2c4.com/wireguard/tun"
)

var StateFile = func() string {
	base, err := windows.KnownFolderPath(windows.FOLDERID_LocalAppData, 0)
	if err != nil || base == "" {
		base = `C:\ProgramData`
	}
	dir := filepath.Join(base, "LD-FDPI")
	_ = os.MkdirAll(dir, 0o700)
	return filepath.Join(dir, "ld-fdpi-tun.state")
}()

func system32Netsh() string {
	if sysDir, err := windows.GetSystemDirectory(); err == nil && sysDir != "" {
		return filepath.Join(sysDir, "netsh.exe")
	}
	return `C:\Windows\System32\netsh.exe`
}

// createTunDevice loads the verified official wintun.dll next to the binary
// via WireGuard's permitted Wintun API without embedding or dropping drivers.
func createTunDevice() (tun.Device, error) {
	return tun.CreateTUN("LD-TUN", 1500)
}

type tunSystemNetworkWindows struct {
	logger       zerolog.Logger
	tunDevice    tun.Device
	defaultRoute *packet.Route
}

// NewTUNSystemNetwork creates a new TUNSystemNetwork for TUN mode on Windows.
func NewTUNSystemNetwork(
	logger zerolog.Logger,
	defaultRoute *packet.Route,
	fibID int,
) (TUNSystemNetwork, error) {
	dev, err := createTunDevice()
	if err != nil {
		return nil, fmt.Errorf("failed to create Wintun device: %w", err)
	}

	return &tunSystemNetworkWindows{
		logger:       logger,
		tunDevice:    dev,
		defaultRoute: defaultRoute,
	}, nil
}

func (n *tunSystemNetworkWindows) TunDevice() tun.Device {
	return n.tunDevice
}

func (n *tunSystemNetworkWindows) DefaultRoute() *packet.Route {
	return n.defaultRoute
}

func (n *tunSystemNetworkWindows) FIBID() int {
	return 1
}

// Winsock2 ws2ipdef.h constants (not exported by golang.org/x/sys/windows).
const (
	ipUnicastIf   = 31 // IP_UNICAST_IF (expects network byte order interface index)
	ipv6UnicastIf = 31 // IPV6_UNICAST_IF (expects host byte order interface index)
)

// ipv4UnicastIfValue converts a Windows interface index to network byte order
// (big-endian uint32 stored in host int), as required by Winsock2 IP_UNICAST_IF.
func ipv4UnicastIfValue(ifIndex int) int {
	var b [4]byte
	binary.BigEndian.PutUint32(b[:], uint32(ifIndex))
	return int(binary.NativeEndian.Uint32(b[:]))
}

func (n *tunSystemNetworkWindows) BindDialer(
	dialer *net.Dialer,
	network string,
	targetIP net.IP,
) error {
	if n.defaultRoute == nil || n.defaultRoute.Iface.Name == "" {
		return nil
	}

	iface := n.defaultRoute.Iface

	addrs, err := iface.Addrs()
	if err != nil {
		return fmt.Errorf("failed to get interface addresses: %w", err)
	}

	var sourceIP net.IP
	for _, addr := range addrs {
		if ipnet, ok := addr.(*net.IPNet); ok {
			if targetIP.To4() != nil && ipnet.IP.To4() != nil && !ipnet.IP.IsLoopback() {
				sourceIP = ipnet.IP
				break
			} else if targetIP.To4() == nil && ipnet.IP.To4() == nil && !ipnet.IP.IsLoopback() {
				sourceIP = ipnet.IP
				break
			}
		}
	}

	if sourceIP == nil {
		return fmt.Errorf(
			"no suitable IP address found on interface %s for target %s",
			n.defaultRoute.Iface.Name,
			targetIP,
		)
	}

	if strings.HasPrefix(network, "tcp") {
		dialer.LocalAddr = &net.TCPAddr{IP: sourceIP}
	} else if strings.HasPrefix(network, "udp") {
		dialer.LocalAddr = &net.UDPAddr{IP: sourceIP}
	} else {
		dialer.LocalAddr = &net.IPAddr{IP: sourceIP}
	}

	// Windows uses a weak host model: LocalAddr alone does NOT bypass the
	// 0.0.0.0/1 and 128.0.0.0/1 TUN routes. Pin the socket to the physical
	// interface via IP_UNICAST_IF / IPV6_UNICAST_IF so DoH and outbound TCP/UDP
	// never loop back into LD-TUN.
	ifIndex := iface.Index
	if ifIndex > 0 {
		prevControl := dialer.Control
		isV4 := targetIP.To4() != nil || strings.HasSuffix(network, "4")
		dialer.Control = func(netName, address string, c syscall.RawConn) error {
			if prevControl != nil {
				if err := prevControl(netName, address, c); err != nil {
					return err
				}
			}
			var sockErr error
			ctrlErr := c.Control(func(fd uintptr) {
				if isV4 {
					sockErr = windows.SetsockoptInt(
						windows.Handle(fd),
						windows.IPPROTO_IP,
						ipUnicastIf,
						ipv4UnicastIfValue(ifIndex),
					)
				} else {
					sockErr = windows.SetsockoptInt(
						windows.Handle(fd),
						windows.IPPROTO_IPV6,
						ipv6UnicastIf,
						ifIndex,
					)
				}
			})
			if ctrlErr != nil {
				return ctrlErr
			}
			return sockErr
		}
	}

	return nil
}

func (n *tunSystemNetworkWindows) BuildJobs() ([]netutil.NetworkJob, error) {
	tunName, err := n.tunDevice.Name()
	if err != nil {
		tunName = "LD-TUN"
	}

	cidr, err := netutil.FindSafeCIDR()
	if err != nil {
		return nil, fmt.Errorf("failed to find safe subnet: %w", err)
	}

	tunLocalIP, err := netutil.AddrInCIDR(cidr, 1)
	if err != nil {
		return nil, fmt.Errorf("failed to get local IP: %w", err)
	}
	tunRemoteIP, err := netutil.AddrInCIDR(cidr, 2)
	if err != nil {
		return nil, fmt.Errorf("failed to get gateway IP: %w", err)
	}

	var jobs []netutil.NetworkJob

	// 1. IP address assignment to the Wintun adapter
	jobs = append(jobs, netutil.NetworkJob{
		Description: "configure TUN interface IP",
		Apply:       fmt.Sprintf("netsh interface ipv4 set address name=\"%s\" source=static address=%s mask=255.255.255.252 gateway=none", tunName, tunLocalIP),
		Reset:       fmt.Sprintf("netsh interface ipv4 set address name=\"%s\" source=dhcp", tunName),
	})

	// 2. Route 0.0.0.0/1 via TUN
	jobs = append(jobs, netutil.NetworkJob{
		Description: "route 0.0.0.0/1 through TUN",
		Apply:       fmt.Sprintf("netsh interface ipv4 add route 0.0.0.0/1 \"%s\" %s metric=1", tunName, tunRemoteIP),
		Reset:       fmt.Sprintf("netsh interface ipv4 delete route 0.0.0.0/1 \"%s\"", tunName),
	})

	// 3. Route 128.0.0.0/1 via TUN
	jobs = append(jobs, netutil.NetworkJob{
		Description: "route 128.0.0.0/1 through TUN",
		Apply:       fmt.Sprintf("netsh interface ipv4 add route 128.0.0.0/1 \"%s\" %s metric=1", tunName, tunRemoteIP),
		Reset:       fmt.Sprintf("netsh interface ipv4 delete route 128.0.0.0/1 \"%s\"", tunName),
	})

	// 4. Prioritize TUN interface metric so Windows DNS Client queries LD-TUN's
	// DNS servers before physical Ethernet/Wi-Fi adapters (which often have metric 25).
	jobs = append(jobs, netutil.NetworkJob{
		Description: "prioritize TUN interface metric for DNS",
		Apply:       fmt.Sprintf("netsh interface ipv4 set interface interface=\"%s\" metric=1", tunName),
		Reset:       fmt.Sprintf("netsh interface ipv4 set interface interface=\"%s\" metric=automatic", tunName),
		Optional:    true,
	})

	// 5. Configure DNS servers on TUN interface (ensures games/Roblox resolve DNS via TUN)
	jobs = append(jobs, netutil.NetworkJob{
		Description: "configure TUN primary DNS",
		Apply:       fmt.Sprintf("netsh interface ipv4 set dnsservers name=\"%s\" source=static address=1.1.1.1 validate=no", tunName),
		Reset:       fmt.Sprintf("netsh interface ipv4 set dnsservers name=\"%s\" source=dhcp", tunName),
	})

	jobs = append(jobs, netutil.NetworkJob{
		Description: "add TUN secondary DNS",
		Apply:       fmt.Sprintf("netsh interface ipv4 add dnsservers name=\"%s\" address=1.0.0.1 index=2 validate=no", tunName),
		Reset:       "",
	})

	// 6. Capture IPv6 split routes into LD-TUN (IPv4-only gVisor stack drops v6)
	// so dual-stack ISPs (e.g. Superonline 2a02:ff0:...) cannot leak IPv6 DNS
	// queries directly out Ethernet and poison blocked domains with NXDOMAIN.
	jobs = append(jobs, netutil.NetworkJob{
		Description: "capture IPv6 ::/1 through TUN to prevent ISP IPv6 DNS leak",
		Apply:       fmt.Sprintf("netsh interface ipv6 add route ::/1 \"%s\" metric=1", tunName),
		Reset:       fmt.Sprintf("netsh interface ipv6 delete route ::/1 \"%s\"", tunName),
		Optional:    true,
	})
	jobs = append(jobs, netutil.NetworkJob{
		Description: "capture IPv6 8000::/1 through TUN to prevent ISP IPv6 DNS leak",
		Apply:       fmt.Sprintf("netsh interface ipv6 add route 8000::/1 \"%s\" metric=1", tunName),
		Reset:       fmt.Sprintf("netsh interface ipv6 delete route 8000::/1 \"%s\"", tunName),
		Optional:    true,
	})

	// 7. Send the DNS servers of the physical adapter through the TUN as well.
	// They sit on the local subnet (or are reachable via the gateway) so the /1
	// routes above lose to a more specific on-link route and Windows would query
	// the ISP's resolver directly, bypassing the DoH interception.
	if n.defaultRoute != nil {
		for _, ip := range physicalDNSServers(n.defaultRoute.Iface.Name) {
			if ip.Equal(net.ParseIP(tunLocalIP)) || ip.Equal(net.ParseIP(tunRemoteIP)) {
				continue
			}
			jobs = append(jobs, netutil.NetworkJob{
				Description: "route DNS server " + ip.String() + " through TUN",
				Apply:       fmt.Sprintf("netsh interface ipv4 add route %s/32 \"%s\" %s metric=1", ip, tunName, tunRemoteIP),
				Reset:       fmt.Sprintf("netsh interface ipv4 delete route %s/32 \"%s\"", ip, tunName),
				Optional:    true,
			})
		}
	}

	return jobs, nil
}

var ipv4Pattern = regexp.MustCompile(`\b(?:\d{1,3}\.){3}\d{1,3}\b`)

// physicalDNSServers lists the IPv4 DNS servers configured on the given adapter.
// The netsh output is localised, so only the addresses themselves are extracted.
func physicalDNSServers(ifName string) []net.IP {
	if ifName == "" {
		return nil
	}
	cmd := exec.Command(system32Netsh(), "interface", "ipv4", "show", "dnsservers", ifName)
	cmd.SysProcAttr = &syscall.SysProcAttr{HideWindow: true}
	out, err := cmd.Output()
	if err != nil {
		return nil
	}

	seen := map[string]bool{}
	var servers []net.IP
	for _, m := range ipv4Pattern.FindAllString(string(out), -1) {
		ip := net.ParseIP(m)
		if ip == nil || ip.To4() == nil || ip.IsLoopback() || ip.IsUnspecified() || seen[m] {
			continue
		}
		seen[m] = true
		servers = append(servers, ip)
	}
	return servers
}
