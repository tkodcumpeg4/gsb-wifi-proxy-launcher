// gsb-gateway is the control plane of GSB Gateway: the web panel on
// 127.0.0.1:8765, the HTTP/CONNECT bridge on 127.0.0.1:8880 and the OS
// integration (*_windows.go / *_linux.go). It replaces the Python "Turbo v2" build feature-for-feature
// (see ../docs/BEHAVIOR.md) and supervises the Rust data plane (../core),
// which provides the system-wide TUN mode.
package main

import (
	"flag"
	"fmt"
	"net"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"sync"
	"syscall"
	"time"
)

func main() {
	// `gsb-gateway cli …` (Linux): the terminal settings screen and one-shot
	// commands, see cli_linux.go.
	if len(os.Args) > 1 && runSubcommand(os.Args[1], os.Args[2:]) {
		return
	}
	noBrowser := flag.Bool("no-browser", false, "başlangıçta paneli açma")
	noTray := flag.Bool("no-tray", false, "tray simgesi olmadan çalıştır (konsol/servis modu)")
	dir := flag.String("data-dir", "", "ayar/veri klasörü (varsayılan: Windows %APPDATA%\\GSB Gateway, Linux ~/.config/gsb-gateway)")
	withTun := flag.Bool("tun", false, "başlangıçta sanal adaptörü (TUN) aç")
	flag.Parse()
	if headlessDefault() {
		// No desktop session: there is neither a tray nor a browser to open.
		*noTray, *noBrowser = true, true
		fmt.Println("[*] Grafik oturum yok; ayarlar için başka bir terminalde: gsb-gateway cli")
	}

	startGateway(*dir, *withTun, true)
	if !*noBrowser {
		go func() { time.Sleep(800 * time.Millisecond); openPanel() }()
	}

	if *noTray {
		select {} // headless/console mode: run until signalled
	}
	runTray() // blocks on the main goroutine until the user quits
	shutdown(0)
}

// startGateway loads the settings from dir (or the default data dir) and
// starts the bridge, the panel/API server and the background loops. It
// returns once they are running. restoreTun reopens TUN when it was on at the
// last exit; the terminal UI passes false and asks first, because the
// password prompt must not land inside its screen.
func startGateway(dir string, withTun, restoreTun bool) {
	resourceDir = exeDir()
	baseDir = dir
	if baseDir == "" {
		baseDir = defaultDataDir()
	}
	baseDir, _ = filepath.Abs(baseDir)
	seedDataDir()
	loadDNSCache()
	loadConfig()
	loadUsage()
	go usagePersistLoop()
	go usageCountLoop()

	// After a UAC relaunch the old instance may still hold the ports briefly.
	ln := listenRetry(webUIAddr, 10*time.Second)

	go poolWarmerLoop()
	go watchUplink()
	go runLocalBridge()
	go resumeSystemProxy()
	go run8888Test()
	go scanAllProxies()

	sig := make(chan os.Signal, 1)
	// Console close / logoff / shutdown arrive as SIGTERM on Windows.
	signal.Notify(sig, os.Interrupt, syscall.SIGTERM)
	go func() {
		<-sig
		shutdown(0)
	}()

	if withTun || (restoreTun && getConfig().TunEnabled) {
		go func() {
			time.Sleep(time.Second)
			if err := startTUN(); err != nil {
				fmt.Fprintf(os.Stderr, "[!] TUN başlatılamadı: %v\n", err)
			} else {
				fmt.Println("[+] Sanal adaptör (GSB-TUN) aktif: tüm sistem trafiği proxy üzerinden")
			}
		}()
	}

	srv := &http.Server{Handler: newAPI(), ReadHeaderTimeout: 10 * time.Second}
	fmt.Printf("[+] GSB Kontrol Merkezi arayüzü aktif: http://%s\n", webUIAddr)
	go func() {
		if err := srv.Serve(ln); err != nil {
			fmt.Fprintf(os.Stderr, "[!] Panel durdu: %v\n", err)
			shutdown(1)
		}
	}()
}

func listenRetry(addr string, wait time.Duration) net.Listener {
	deadline := time.Now().Add(wait)
	for {
		ln, err := net.Listen("tcp4", addr)
		if err == nil {
			return ln
		}
		if time.Now().After(deadline) {
			fmt.Fprintf(os.Stderr, "[!] %s açılamadı: %v\n", addr, err)
			os.Exit(1)
		}
		time.Sleep(300 * time.Millisecond)
	}
}

// shutdownMu is never unlocked: quitting from the tray calls shutdown from
// two goroutines, and the second must not exit before the first has cleaned up.
var shutdownMu sync.Mutex

// shutdown closes the panel windows, releases the system proxy and tears down
// the TUN adapter (routes are restored by gsb-core) before exiting. The
// persisted tun_enabled and system_proxy_enabled flags are kept so the next
// start comes back in the same mode.
func shutdown(code int) {
	shutdownMu.Lock()
	closeRuneWindows()
	releaseSystemProxy()
	saveUsage()
	stopTUN()
	os.Exit(code)
}
