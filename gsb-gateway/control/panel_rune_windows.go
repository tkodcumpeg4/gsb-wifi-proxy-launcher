package main

import (
	_ "embed"
	"runtime"
	"syscall"
	"time"

	"golang.org/x/sys/windows"
)

//go:embed embedded/gsb-panel.exe
var embeddedPanel []byte

const panelExeName = "gsb-panel.exe"

var runeFlyout = runeWindow{args: []string{"--mini"}, fallback: openTrayPopupFallback}

// flyoutReopenGuard: clicking the tray icon while the flyout is open first
// blurs it, which closes it; that same click must not open it again.
const flyoutReopenGuard = 400 * time.Millisecond

type flyoutAction int

const (
	flyoutOpen flyoutAction = iota
	flyoutClose
	flyoutIgnore
)

// flyoutClick decides what a click on the tray icon does.
func flyoutClick(running bool, sinceExit time.Duration) flyoutAction {
	switch {
	case running:
		return flyoutClose
	case sinceExit < flyoutReopenGuard:
		return flyoutIgnore
	}
	return flyoutOpen
}

// openTrayPopup toggles the flyout next to the tray.
func openTrayPopup() {
	w := &runeFlyout
	w.mu.Lock()
	action := flyoutClick(w.cmd != nil, time.Since(w.exitedAt))
	if w.broken {
		action = flyoutOpen // the WebView2 flyout does its own toggling
	}
	if action == flyoutClose {
		w.kill()
	}
	w.mu.Unlock()
	if action == flyoutOpen {
		w.open(extractPanel)
	}
}

// closeRuneWindows ends the panel and flyout processes before we exit.
func closeRuneWindows() {
	runeFlyout.quit()
	runePanel.quit()
}

// runeProcAttr is hiddenCmd without HideWindow: that sets SW_HIDE in the
// child's STARTUPINFO, which Windows applies to its first window.
func runeProcAttr() *syscall.SysProcAttr {
	return &syscall.SysProcAttr{CreationFlags: windows.CREATE_NO_WINDOW}
}

// runeStarted hands the focus to a window we just started. The flyout depends
// on it: a window that never had the focus does not notice losing it.
func runeStarted(pid int) {
	procAllowSetForeground.Call(uintptr(pid))
	go raiseRuneWindow(pid)
}

// raiseRuneWindow brings the process's window to the front, waiting for it if
// the process is still starting. It tries a few times: a flyout that closes in
// the same moment can make Windows activate the next window instead.
func raiseRuneWindow(pid int) {
	tries := 0
	for deadline := time.Now().Add(5 * time.Second); time.Now().Before(deadline) && tries < 3; time.Sleep(50 * time.Millisecond) {
		h := processWindow(uint32(pid))
		if h == 0 {
			continue
		}
		if windows.GetForegroundWindow() == h {
			return
		}
		forceForeground(h)
		tries++
	}
}

// processWindow returns the visible top-level window of a process, or 0.
func processWindow(pid uint32) windows.HWND {
	var h uintptr
	for {
		h, _, _ = procFindWindowEx.Call(0, h, 0, 0)
		if h == 0 {
			return 0
		}
		var owner uint32
		windows.GetWindowThreadProcessId(windows.HWND(h), &owner)
		if owner != pid || !windows.IsWindowVisible(windows.HWND(h)) {
			continue
		}
		// Rune's event loop has a helper window that is formally visible.
		var gwlExStyle int32 = -20
		const wsExNoActivate = 0x08000000
		if ex, _, _ := procGetWindowLongPtr.Call(h, uintptr(gwlExStyle)); ex&wsExNoActivate == 0 {
			return windows.HWND(h)
		}
	}
}

// forceForeground is focusWindow for a window of another process. Windows
// refuses that while a third process is in front (e.g. the flyout whose button
// asked for the panel) unless we share its input queue for the moment.
func forceForeground(h windows.HWND) {
	front := windows.GetForegroundWindow()
	focusWindow(h)
	if front == 0 || windows.GetForegroundWindow() != front {
		return // done, or on its way
	}
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	var pid uint32
	frontThread, _ := windows.GetWindowThreadProcessId(front, &pid)
	self := windows.GetCurrentThreadId()
	if r, _, _ := procAttachThreadInput.Call(uintptr(self), uintptr(frontThread), 1); r != 0 {
		focusWindow(h)
		procAttachThreadInput.Call(uintptr(self), uintptr(frontThread), 0)
	}
}

var (
	procFindWindowEx       = user32win.NewProc("FindWindowExW")
	procGetWindowLongPtr   = user32win.NewProc("GetWindowLongPtrW")
	procAttachThreadInput  = user32win.NewProc("AttachThreadInput")
	procAllowSetForeground = user32win.NewProc("AllowSetForegroundWindow")
)
