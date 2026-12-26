//go:build darwin

package main

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
)

// On macOS only gsb-core needs root (to create the utun device, add routes
// and set the DNS servers), so the panel and menu bar item keep running as
// the logged-in user and the core alone is started with administrator
// rights: directly when already root, through sudo when it needs no password
// right now, otherwise through the system's password window (osascript).

const (
	osascriptBin = "/usr/bin/osascript"
	sudoBin      = "/usr/bin/sudo"
)

func init() {
	coreReadyTimeout = 2 * time.Minute // includes the password prompt
}

// isElevated reports whether TUN can be started from this process: as root,
// or by asking for the administrator password. The panel only offers a
// relaunch when this is false.
func isElevated() bool {
	return os.Geteuid() == 0 || fileExists(osascriptBin) || fileExists(sudoBin)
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
	case exec.Command(sudoBin, "-n", "true").Run() == nil:
		// sudo is unlocked (same terminal, or NOPASSWD): no window needed.
		return exec.Command(sudoBin, append([]string{"-n", "--"}, full...)...)
	}
	return adminRelayCommand(full)
}

// coreRelay runs as the user, with the pipes startTUN gave it. AppleScript's
// `do shell script … with administrator privileges` shows the password window
// but gives its command neither our stdin nor a live stdout, so the control
// protocol crosses over three FIFOs in a private folder: $1 is that folder,
// $2 the AppleScript that starts gsb-core as root on the other ends.
//
// A closed stdin still stops the core: the feeder `cat` ends, the FIFO closes
// and gsb-core reads EOF. The script exits with the core's exit status.
const coreRelay = `
dir=$1
umask 077
mkdir "$dir" && mkfifo "$dir/in" "$dir/out" "$dir/err" || exit 1
trap 'rm -rf "$dir"' EXIT
if ! /usr/bin/osascript -e "$2" >&2; then
	echo "Yönetici izni alınamadı (parola penceresi iptal edildi veya açılamadı)" >&2
	exit 1
fi
exec 3<&0
cat <&3 >"$dir/in" &
feeder=$!
cat <"$dir/err" >&2 &
errlog=$!
cat <"$dir/out"
kill "$feeder" 2>/dev/null
wait "$errlog"
rc=$(cat "$dir/rc" 2>/dev/null)
exit "${rc:-1}"
`

var relaySeq int

// adminRelayCommand wraps the gsb-core command line in coreRelay.
func adminRelayCommand(full []string) *exec.Cmd {
	relaySeq++
	dir := filepath.Join(os.TempDir(), fmt.Sprintf("gsb-core-%d-%d-%d", os.Getpid(), relaySeq, time.Now().UnixNano()))
	quoted := make([]string, len(full))
	for i, a := range full {
		quoted[i] = shellQuote(a)
	}
	fifo := func(name string) string { return shellQuote(filepath.Join(dir, name)) }
	// Root side. The outer redirection to /dev/null lets `do shell script`
	// return at once; the inner one holds "out" open until the exit status
	// is on disk, so the relay never reads rc too early.
	root := fmt.Sprintf("( ( %s <%s 2>%s; echo $? >%s ) >%s ) >/dev/null 2>&1 &",
		strings.Join(quoted, " "), fifo("in"), fifo("err"), fifo("rc"), fifo("out"))
	script := "do shell script " + appleScriptString(root) +
		" with prompt " + appleScriptString("GSB Gateway, sanal adaptörü (TUN) açmak için yönetici parolasını istiyor.") +
		" with administrator privileges"
	return exec.Command("/bin/sh", "-c", coreRelay, "gsb-core-relay", dir, script)
}

// shellQuote quotes s as one /bin/sh word.
func shellQuote(s string) string {
	return "'" + strings.ReplaceAll(s, "'", `'\''`) + "'"
}

// appleScriptString quotes s as an AppleScript string literal.
func appleScriptString(s string) string {
	return `"` + strings.NewReplacer(`\`, `\\`, `"`, `\"`).Replace(s) + `"`
}

// relaunchElevated is never needed on macOS (see isElevated); it reports
// false so callers keep running.
func relaunchElevated(extra ...string) bool { return false }
