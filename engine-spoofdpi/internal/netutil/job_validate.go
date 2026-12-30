// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package netutil

import (
	"fmt"
	"regexp"
	"runtime"
	"strings"
)

// The state file lives in a user-writable temp directory, yet its commands are
// executed by a (possibly elevated) process, both to apply the configuration and
// to roll it back on the next start. Treating the file as trusted input would let
// any program running as the same user run arbitrary commands with the elevated
// token. Every command is therefore checked against a closed set of shapes
// before it is run; anything else is skipped and logged.

const maxJobCommandLen = 512

// allowedJobTools are the only executables a network job may start (bare names,
// resolved through PATH by the caller).
var allowedJobTools = map[string]bool{
	"netsh":    true,
	"route":    true,
	"ifconfig": true,
	"ip":       true,
}

// Letters, digits and the punctuation that appears in addresses, CIDR ranges,
// interface names and netsh `key="value"` pairs. No shell metacharacters.
var jobCharset = regexp.MustCompile(`^[A-Za-z0-9 ._:/=,"#-]+$`)

// Windows: every netsh command must be one of a few `interface ipv4`/`ipv6` sub-commands whose
// interface argument is the LD-TUN / BypaxTUN adapter, so a forged file cannot touch the physical
// adapter's DNS, addresses, metrics, or routes. The interface must sit in the position netsh reads
// it from (`name=`/`interface=` or the positional route argument) - merely mentioning the TUN name
// elsewhere on the line is not enough.
var winNetshJob = regexp.MustCompile(
	`^netsh interface (` +
		`ipv4 (` +
		`(set address|set dnsservers|add dnsservers) name="?(?:LD-TUN|BypaxTUN)[ #0-9]*"?( |$)` +
		`|` +
		`set interface interface="?(?:LD-TUN|BypaxTUN)[ #0-9]*"? metric=(?:[0-9]+|automatic)$` +
		`|` +
		`(add route|delete route) [0-9./]+ "?(?:LD-TUN|BypaxTUN)[ #0-9]*"?( |$)` +
		`)` +
		`|` +
		`ipv6 (add route|delete route) [0-9a-fA-F:/]+ "?(?:LD-TUN|BypaxTUN)[ #0-9]*"?( metric=[0-9]+)?$` +
		`)`)

// ValidateJobCommand reports whether cmd may be executed by ApplyJobs/ResetJobs.
func ValidateJobCommand(cmd string) error {
	return validateJobCommand(runtime.GOOS, cmd)
}

func validateJobCommand(goos, cmd string) error {
	if cmd == "" {
		return nil
	}
	if len(cmd) > maxJobCommandLen {
		return fmt.Errorf("command too long")
	}
	if !jobCharset.MatchString(cmd) {
		return fmt.Errorf("command contains characters outside the allowed set")
	}
	if strings.Count(cmd, `"`)%2 != 0 {
		return fmt.Errorf("unbalanced quotes")
	}
	tool, _, _ := strings.Cut(cmd, " ")
	if !allowedJobTools[tool] {
		return fmt.Errorf("executable %q is not allowed", tool)
	}
	if goos == "windows" {
		if tool != "netsh" {
			return fmt.Errorf("executable %q is not allowed on windows", tool)
		}
		if !winNetshJob.MatchString(cmd) {
			return fmt.Errorf("netsh command is not an allowed BypaxTUN operation")
		}
		if strings.Count(cmd, "name=") > 1 || strings.Count(cmd, "interface=") > 1 {
			return fmt.Errorf("netsh command names more than one interface")
		}
	}
	return nil
}
