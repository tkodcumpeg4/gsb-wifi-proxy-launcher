//go:build darwin

package main

import (
	_ "embed"
	"os"
	"os/exec"
	"path/filepath"
)

// The menu bar item on macOS decodes PNG, like the Linux tray.
//
//go:embed tray.png
var trayIcon []byte

// defaultDataDir is ~/Library/Application Support/gsb-gateway, falling back
// to the exe folder.
func defaultDataDir() string {
	if dir, err := os.UserConfigDir(); err == nil {
		return filepath.Join(dir, "gsb-gateway")
	}
	return exeDir()
}

// openURL opens a link in the default browser.
func openURL(url string) {
	exec.Command("/usr/bin/open", url).Start()
}
