//go:build windows

package tun

import "testing"

func TestIPv4UnicastIfNetworkByteOrder(t *testing.T) {
	// Interface index 12 (0x0000000C) in big-endian bytes is [0x00, 0x00, 0x00, 0x0C],
	// which as a little-endian uint32 on x64 Windows is 0x0C000000.
	got := ipv4UnicastIfValue(12)
	if uint32(got) != 0x0C000000 {
		t.Fatalf("expected 0x0C000000 for ifIndex 12, got 0x%08X", uint32(got))
	}
}
