//go:build !android

package main

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

// The panel and the tray flyout are drawn by gsb-panel, a native executable
// built with Rune (../panel) and embedded like gsb-core. Each window is a
// process of its own that talks to this one over the HTTP API and ends when it
// is closed. If gsb-panel is not in this build, cannot be started, or crashes
// while opening, the WebView2/browser windows take over (openPanelFallback).

// runeCrashWindow is how soon after its start a failing gsb-panel counts as
// "does not work on this machine" rather than as a window that went away.
const runeCrashWindow = 5 * time.Second

// runeWindow runs at most one gsb-panel process.
type runeWindow struct {
	args     []string
	fallback func() // opens the old window instead

	mu       sync.Mutex
	cmd      *exec.Cmd // nil when no window is open
	exitedAt time.Time
	closing  bool // we killed the running process; its exit code means nothing
	broken   bool // gsb-panel failed: use the fallback until the next start
	quitting bool // shutdown has begun: open nothing any more
}

var runePanel = runeWindow{fallback: openPanelFallback}

// openPanel shows the full panel, or brings it forward when it is already open.
func openPanel() { runePanel.open(extractPanel) }

// open starts the window, or raises the one that is already there. extract
// returns the path of the executable.
func (w *runeWindow) open(extract func() (string, error)) {
	w.mu.Lock()
	if w.quitting {
		w.mu.Unlock()
		return
	}
	if w.cmd != nil {
		pid := w.cmd.Process.Pid
		w.mu.Unlock()
		go raiseRuneWindow(pid)
		return
	}
	if !w.broken {
		err := w.start(extract)
		if err == nil {
			w.mu.Unlock()
			return
		}
		if err != errNoRunePanel {
			fmt.Fprintf(os.Stderr, "[!] gsb-panel açılamadı: %v\n", err)
		}
		w.broken = true
	}
	w.mu.Unlock()
	w.fallback()
}

// start runs gsb-panel; w.mu is held.
func (w *runeWindow) start(extract func() (string, error)) error {
	exe, err := extract()
	if err != nil {
		return err
	}
	cmd := exec.Command(exe, append(w.args[:len(w.args):len(w.args)], "--api", webUIAddr)...)
	cmd.Env = withoutProxyEnv(os.Environ())
	cmd.SysProcAttr = runeProcAttr()
	if err := cmd.Start(); err != nil {
		return err
	}
	w.cmd, w.closing = cmd, false
	go w.wait(cmd, time.Now())
	runeStarted(cmd.Process.Pid)
	return nil
}

func (w *runeWindow) wait(cmd *exec.Cmd, started time.Time) {
	err := cmd.Wait()
	w.mu.Lock()
	crashed := err != nil && !w.closing && time.Since(started) < runeCrashWindow
	w.cmd, w.exitedAt = nil, time.Now()
	w.broken = w.broken || crashed
	w.mu.Unlock()
	if crashed {
		fmt.Fprintf(os.Stderr, "[!] gsb-panel açılırken kapandı: %v\n", err)
		w.fallback()
	}
}

// kill ends the running process, if any; w.mu is held.
func (w *runeWindow) kill() {
	if w.cmd != nil {
		w.closing = true
		w.cmd.Process.Kill()
	}
}

// quit closes the window for good: the process is about to exit.
func (w *runeWindow) quit() {
	w.mu.Lock()
	defer w.mu.Unlock()
	w.quitting = true
	w.kill()
}

var errNoRunePanel = errors.New("bu derlemede gsb-panel yok")

// extractPanelMu keeps the two windows from writing the file at the same time.
var extractPanelMu sync.Mutex

// extractPanel writes the embedded gsb-panel to <data>/bin and returns its path.
func extractPanel() (string, error) {
	extractPanelMu.Lock()
	defer extractPanelMu.Unlock()
	return extractPanelTo(filepath.Join(baseDir, "bin", panelExeName), embeddedPanel)
}

func extractPanelTo(path string, data []byte) (string, error) {
	if len(data) == 0 {
		return "", errNoRunePanel // whatever an earlier build left there is stale
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return "", err
	}
	old := path + ".old"
	os.Remove(old)
	err := writeIfChanged(path, data)
	for try := 0; err != nil && try < 5; try++ {
		// An older panel is still running from this file. Windows will not
		// overwrite or delete it, but lets it be renamed out of the way, once
		// nothing else (such as a virus scanner) has it open for a moment.
		if try > 0 {
			time.Sleep(100 * time.Millisecond)
		}
		os.Rename(path, old)
		err = writeIfChanged(path, data)
	}
	return path, err
}

// withoutProxyEnv drops the proxy variables, which may name our own bridge:
// the panel only ever talks to 127.0.0.1.
func withoutProxyEnv(env []string) []string {
	kept := make([]string, 0, len(env))
	for _, kv := range env {
		name, _, _ := strings.Cut(kv, "=")
		switch strings.ToUpper(name) {
		case "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY":
			continue
		}
		kept = append(kept, kv)
	}
	return kept
}
