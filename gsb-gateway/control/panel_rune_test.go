//go:build !android

package main

import (
	"errors"
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
)

// The tests run this test binary in place of gsb-panel; the variable tells the
// copy how to behave.
const stubEnv = "GSB_TEST_PANEL_STUB"

func init() {
	switch os.Getenv(stubEnv) {
	case "crash":
		os.Exit(3)
	case "close":
		os.Exit(0)
	case "stay":
		time.Sleep(30 * time.Second)
		os.Exit(0)
	}
}

func stubWindow(t *testing.T, mode string) (w *runeWindow, fallbacks chan struct{}) {
	t.Setenv(stubEnv, mode)
	fallbacks = make(chan struct{}, 10)
	w = &runeWindow{fallback: func() { fallbacks <- struct{}{} }}
	t.Cleanup(w.quit)
	return w, fallbacks
}

func (w *runeWindow) running() bool {
	w.mu.Lock()
	defer w.mu.Unlock()
	return w.cmd != nil
}

func waitClosed(t *testing.T, w *runeWindow) {
	t.Helper()
	for deadline := time.Now().Add(10 * time.Second); w.running(); time.Sleep(10 * time.Millisecond) {
		if time.Now().After(deadline) {
			t.Fatal("process still running")
		}
	}
}

func testExe() (string, error) { return os.Executable() }

func TestRuneWindowSingleProcess(t *testing.T) {
	w, fallbacks := stubWindow(t, "stay")
	w.open(testExe)
	first := w.cmd
	w.open(testExe)
	if first == nil || w.cmd != first {
		t.Fatal("second open must keep the first process")
	}
	w.quit()
	waitClosed(t, w)
	w.open(testExe)
	if w.running() {
		t.Error("opened a window while quitting")
	}
	if len(fallbacks) != 0 {
		t.Error("closing the window ourselves must not open the fallback")
	}
}

func TestRuneWindowCrashFallsBack(t *testing.T) {
	w, fallbacks := stubWindow(t, "crash")
	w.open(testExe)
	select {
	case <-fallbacks:
	case <-time.After(10 * time.Second):
		t.Fatal("no fallback after a crash")
	}
	// From now on the fallback is used directly.
	w.open(func() (string, error) { t.Error("gsb-panel tried again"); return "", errNoRunePanel })
	if len(fallbacks) != 1 {
		t.Errorf("fallbacks = %d, want 1", len(fallbacks))
	}
}

func TestRuneWindowNormalClose(t *testing.T) {
	w, fallbacks := stubWindow(t, "close")
	for range 2 { // can be opened again afterwards
		w.open(testExe)
		waitClosed(t, w)
	}
	if len(fallbacks) != 0 || w.broken {
		t.Error("closing the window at once is not a failure")
	}
}

func TestRuneWindowStartFailure(t *testing.T) {
	for name, extract := range map[string]func() (string, error){
		"no panel":  func() (string, error) { return "", errNoRunePanel },
		"extract":   func() (string, error) { return "", errors.New("disk full") },
		"not there": func() (string, error) { return filepath.Join(t.TempDir(), "gsb-panel"), nil },
	} {
		w, fallbacks := stubWindow(t, "stay")
		w.open(extract)
		if len(fallbacks) != 1 || w.running() {
			t.Errorf("%s: fallbacks = %d, running = %v", name, len(fallbacks), w.running())
		}
	}
}

func TestExtractPanel(t *testing.T) {
	path := filepath.Join(t.TempDir(), "bin", panelExeName)
	if _, err := extractPanelTo(path, nil); err != errNoRunePanel {
		t.Errorf("empty placeholder: %v", err)
	}
	for _, content := range []string{"one", "two"} {
		p, err := extractPanelTo(path, []byte(content))
		if err != nil {
			t.Fatal(err)
		}
		if got, _ := os.ReadFile(p); string(got) != content {
			t.Errorf("content = %q, want %q", got, content)
		}
	}
}

// An update must get past a panel that is still running from the old file.
func TestExtractPanelWhileRunning(t *testing.T) {
	path := filepath.Join(t.TempDir(), panelExeName)
	self, _ := os.Executable()
	exe, err := os.ReadFile(self)
	if err != nil {
		t.Fatal(err)
	}
	w, _ := stubWindow(t, "stay")
	w.open(func() (string, error) { return extractPanelTo(path, exe) })
	if !w.running() {
		t.Fatal("stub did not start")
	}
	if _, err := extractPanelTo(path, exe); err != nil {
		t.Errorf("same content: %v", err)
	}
	if _, err := extractPanelTo(path, []byte("new")); err != nil {
		t.Errorf("new content: %v", err)
	}
	if got, _ := os.ReadFile(path); string(got) != "new" {
		t.Error("file was not updated")
	}
	w.quit() // or Windows cannot remove the temp dir
	waitClosed(t, w)
}

func TestWithoutProxyEnv(t *testing.T) {
	got := withoutProxyEnv([]string{"PATH=/bin", "HTTP_PROXY=x", "https_proxy=x", "All_Proxy=x", "no_proxy=x", "HOME=/h"})
	if want := []string{"PATH=/bin", "HOME=/h"}; !slices.Equal(got, want) {
		t.Errorf("got %v, want %v", got, want)
	}
}

func TestAPIWindowPanel(t *testing.T) {
	runePanel.quitting = true // so that no window opens here
	defer func() { runePanel.quitting = false }()
	r := httptest.NewRequest("POST", "/api/window/panel", strings.NewReader("{}"))
	r.Host = webUIAddr
	rec := httptest.NewRecorder()
	newAPI().ServeHTTP(rec, r)
	if rec.Code != 200 || rec.Body.String() != `{"ok":true}` {
		t.Errorf("%d %s", rec.Code, rec.Body)
	}
}
