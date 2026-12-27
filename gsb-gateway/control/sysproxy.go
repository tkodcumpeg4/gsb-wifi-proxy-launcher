package main

import (
	"runtime"
	"sync"
)

// The system proxy points at our own bridge, so it must not outlive the
// process: apps would keep dialing 127.0.0.1:8880 with nobody listening.
// shutdown releases it and the next start resumes it. In between,
// system_proxy_enabled stays true in config.json to remember the choice.

// sysProxyLifecycle serializes resume and release. release never unlocks it,
// so a late resume cannot turn the proxy back on while the process exits.
var sysProxyLifecycle sync.Mutex

// sysProxyExitPlan decides what to do on exit. A proxy that belongs to another
// program is left alone. resume is the flag to store for the next start.
func sysProxyExitPlan(st SysProxyStatus, flag bool, goos string) (release, resume bool) {
	if st.Enabled {
		ours := st.Server == localProxyAddr
		return ours, ours
	}
	// Off according to the OS, yet we turned it on. On Windows the user
	// switched it off in Settings: clean up the environment and WinHTTP parts
	// and respect that. On Linux the status only covers GNOME, so KDE lands
	// here with the proxy still on.
	return flag, flag && goos != "windows"
}

func releaseSystemProxy() {
	sysProxyLifecycle.Lock() // held until the process exits
	release, resume := sysProxyExitPlan(getSystemProxyStatus(), getConfig().SystemProxyEnabled, runtime.GOOS)
	if !release {
		return
	}
	if setSystemProxy(false) && resume {
		updateConfig(func(c *Config) { c.SystemProxyEnabled = true })
	}
}

// resumeSystemProxy turns the proxy back on if it was on at the last exit,
// unless another program's proxy has been configured since.
func resumeSystemProxy() {
	sysProxyLifecycle.Lock()
	defer sysProxyLifecycle.Unlock()
	if !getConfig().SystemProxyEnabled {
		return
	}
	if st := getSystemProxyStatus(); st.Enabled && st.Server != localProxyAddr {
		return
	}
	setSystemProxy(true)
}
