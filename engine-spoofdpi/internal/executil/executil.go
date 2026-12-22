package executil

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"

	"mvdan.cc/sh/shell"
)

func Commandf(format string, args ...any) (string, error) {
	return Command(fmt.Sprintf(format, args...))
}

func resolveExecutable(name string) string {
	if runtime.GOOS == "windows" && name == "netsh" {
		root := os.Getenv("SystemRoot")
		if root == "" {
			root = `C:\Windows`
		}
		return filepath.Join(root, "System32", "netsh.exe")
	}
	return name
}

func Command(cmd string) (string, error) {
	args, err := shell.Fields(cmd, nil)
	if err != nil {
		return "", err
	}
	if len(args) == 0 {
		return "", nil
	}
	exe := resolveExecutable(args[0])
	c := exec.Command(exe, args[1:]...)
	hideWindow(c)
	out, err := c.CombinedOutput()
	return string(out), err
}
