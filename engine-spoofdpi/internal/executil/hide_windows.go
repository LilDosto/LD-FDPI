//go:build windows

package executil

import (
	"os/exec"
	"path/filepath"
	"syscall"

	"golang.org/x/sys/windows"
)

func resolveExecutable(name string) string {
	if name == "netsh" {
		if sysDir, err := windows.GetSystemDirectory(); err == nil && sysDir != "" {
			return filepath.Join(sysDir, "netsh.exe")
		}
		return `C:\Windows\System32\netsh.exe`
	}
	return name
}

func hideWindow(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{HideWindow: true}
}
