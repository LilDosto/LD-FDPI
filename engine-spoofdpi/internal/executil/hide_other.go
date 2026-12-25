//go:build !windows

package executil

import "os/exec"

func resolveExecutable(name string) string {
	return name
}

func hideWindow(_ *exec.Cmd) {}
