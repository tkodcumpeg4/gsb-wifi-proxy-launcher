//go:build linux && !android

package main

import (
	_ "embed"
	"os/exec"
	"strconv"
	"syscall"
)

//go:embed embedded/gsb-panel
var embeddedPanel []byte

const panelExeName = "gsb-panel"

// openTrayPopup: Linux tray hosts have no anchored popups, so a click opens
// the full panel.
func openTrayPopup() { openPanel() }

// closeRuneWindows ends the panel process before we exit.
func closeRuneWindows() { runePanel.quit() }

func runeProcAttr() *syscall.SysProcAttr { return nil }

// runeStarted: the window manager focuses new windows by itself.
func runeStarted(pid int) {}

// raiseRuneWindow is best effort: only X11 lets another program do it, and
// only xdotool finds a window by pid.
func raiseRuneWindow(pid int) {
	exec.Command("xdotool", "search", "--onlyvisible", "--pid", strconv.Itoa(pid), "windowactivate").Run()
}
