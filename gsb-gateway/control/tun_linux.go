//go:build linux && !android

package main

import (
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"sync/atomic"
	"time"
)

// On Linux only gsb-core needs privileges (CAP_NET_ADMIN for /dev/net/tun and
// the routes), so the panel and tray keep running as the desktop user and the
// core alone is started through pkexec or sudo. Its stdin/stdout pipes survive
// both, so the control protocol is unchanged; a closed stdin still stops it.

// corePromptOnTerminal is set while the terminal UI has stepped aside for this
// process to ask for a password on its terminal (TUI: toggleTun).
var corePromptOnTerminal atomic.Bool

func init() {
	coreReadyTimeout = 2 * time.Minute // includes the polkit password prompt
}

// isElevated reports whether TUN can be started from this process: as root,
// or through pkexec or sudo. The panel only offers a relaunch when this is false.
func isElevated() bool {
	return os.Geteuid() == 0 || hasCommand("pkexec") || hasCommand("sudo")
}

func hasCommand(name string) bool {
	_, err := exec.LookPath(name)
	return err == nil
}

func coreBinaries() (core string, args []string, err error) {
	if c, e := extractBundled(); e == nil && fileExists(c) {
		return c, nil, nil
	}
	for _, dir := range []string{baseDir, exeDir()} {
		if c := filepath.Join(dir, "gsb-core"); fileExists(c) {
			return c, nil, nil
		}
	}
	return "", nil, errors.New("gsb-core çıkarılamadı veya bulunamadı")
}

func coreCommand(core string, args ...string) *exec.Cmd {
	full := append([]string{core}, args...)
	switch {
	case os.Geteuid() == 0:
		return exec.Command(core, args...)
	case corePromptOnTerminal.Load() && hasCommand("sudo"):
		// The user is looking at this terminal; sudo prompts on /dev/tty.
		return exec.Command("sudo", append([]string{"--"}, full...)...)
	case hasCommand("pkexec") && !headlessDefault():
		return exec.Command("pkexec", full...) // the desktop's password window
	case hasCommand("sudo"):
		// Nobody can answer a prompt here: works only if sudo needs no
		// password right now, otherwise it fails at once with the reason.
		return exec.Command("sudo", append([]string{"-n", "--"}, full...)...)
	}
	return exec.Command("pkexec", full...)
}

// relaunchElevated is never needed on Linux (see isElevated); it reports
// false so callers keep running.
func relaunchElevated(extra ...string) bool { return false }
