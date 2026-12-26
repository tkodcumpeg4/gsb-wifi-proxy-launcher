//go:build darwin

package main

import (
	"os"
	"os/exec"
	"path/filepath"
	"syscall"
)

// On macOS the panel opens as a Chromium-family app window (its own profile
// under <data>/webview, no tabs or address bar) and falls back to the default
// browser (Safari etc.). There is no embedded WebView.
func openPanel() {
	url := "http://" + webUIAddr
	roots := []string{"/Applications"}
	if home, err := os.UserHomeDir(); err == nil {
		roots = append(roots, filepath.Join(home, "Applications"))
	}
	for _, app := range []string{
		"Google Chrome", "Chromium", "Microsoft Edge", "Brave Browser", "Vivaldi",
	} {
		for _, root := range roots {
			path := filepath.Join(root, app+".app", "Contents", "MacOS", app)
			if !fileExists(path) {
				continue
			}
			c := exec.Command(path, "--app="+url, "--window-size=1180,820", "--user-data-dir="+dataPath("webview"))
			c.SysProcAttr = &syscall.SysProcAttr{Setsid: true} // outlive a terminal close
			if c.Start() == nil {
				go c.Wait()
				return
			}
		}
	}
	openURL(url)
}

// openTrayPopup: the menu bar has no anchored popup here, so a click opens
// the full panel.
func openTrayPopup() { openPanel() }
