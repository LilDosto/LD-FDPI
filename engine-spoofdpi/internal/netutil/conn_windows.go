//go:build windows

// Modified by the BypaxDPI project: changed relative to upstream SpoofDPI v1.5.3 (Apache-2.0).

package netutil

import "syscall"

func setsockoptInt(fd uintptr, level, opt, val int) error {
	return syscall.SetsockoptInt(syscall.Handle(fd), level, opt, val)
}
