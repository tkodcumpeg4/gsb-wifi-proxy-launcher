//go:build linux && !android

package main

import (
	"fmt"
	"os"
	"os/exec"
	"os/user"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
)

// Linux has no single system proxy switch. setSystemProxy covers what desktop
// apps actually read: GNOME's gsettings (also used by Cinnamon, Budgie, MATE
// apps via GIO), KDE's kioslaverc, and HTTP_PROXY & co. through a systemd
// environment.d file, which apps started after the next login inherit.

const noProxyEnv = "localhost,127.0.0.1,10.*,192.168.*"

var proxyEnvVars = []string{"HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"}

// sudoUser is the person behind `sudo gsb-gateway …`. The system proxy is a
// setting of their desktop session, not of root's, which nobody is logged in
// as. It is nil when not running under sudo.
type desktopUser struct {
	uid, gid uint32
	home     string
}

func sudoUser() *desktopUser {
	name := os.Getenv("SUDO_USER")
	if os.Geteuid() != 0 || name == "" || name == "root" {
		return nil
	}
	uid, err1 := strconv.ParseUint(os.Getenv("SUDO_UID"), 10, 32)
	gid, err2 := strconv.ParseUint(os.Getenv("SUDO_GID"), 10, 32)
	if err1 != nil || err2 != nil {
		return nil
	}
	home := "/home/" + name
	if u, err := user.Lookup(name); err == nil && u.HomeDir != "" {
		home = u.HomeDir
	}
	return &desktopUser{uint32(uid), uint32(gid), home}
}

// sessionBus returns the D-Bus address of the session the settings belong to,
// or "" if there is none (SSH, a server): gsettings then has nothing to talk
// to and would only pretend to succeed.
func sessionBus() string {
	u := sudoUser()
	if u == nil {
		if a := os.Getenv("DBUS_SESSION_BUS_ADDRESS"); a != "" {
			return a
		}
	}
	uid := uint32(os.Getuid())
	if u != nil {
		uid = u.uid
	}
	sock := fmt.Sprintf("/run/user/%d/bus", uid)
	if _, err := os.Stat(sock); err != nil {
		return ""
	}
	return "unix:path=" + sock
}

// userCommand runs a settings tool as the desktop user, in their session.
func userCommand(name string, args ...string) *exec.Cmd {
	c := exec.Command(name, args...)
	env := os.Environ()
	if bus := sessionBus(); bus != "" {
		env = append(env, "DBUS_SESSION_BUS_ADDRESS="+bus)
	}
	if u := sudoUser(); u != nil {
		c.SysProcAttr = &syscall.SysProcAttr{Credential: &syscall.Credential{Uid: u.uid, Gid: u.gid}}
		env = append(env,
			"HOME="+u.home,
			"XDG_CONFIG_HOME="+filepath.Join(u.home, ".config"),
			fmt.Sprintf("XDG_RUNTIME_DIR=/run/user/%d", u.uid))
	}
	c.Env = env
	return c
}

func proxyEnvFile() string {
	var dir string
	if u := sudoUser(); u != nil {
		dir = filepath.Join(u.home, ".config")
	} else if d, err := os.UserConfigDir(); err == nil {
		dir = d
	} else {
		return ""
	}
	return filepath.Join(dir, "environment.d", "90-gsb-gateway-proxy.conf")
}

// giveToDesktopUser hands files root just created under the user's home to them.
func giveToDesktopUser(paths ...string) {
	if u := sudoUser(); u != nil {
		for _, p := range paths {
			os.Chown(p, int(u.uid), int(u.gid))
		}
	}
}

func setSystemProxy(enable bool) bool {
	host, port, _ := strings.Cut(localProxyAddr, ":")
	ok := false

	if _, err := exec.LookPath("gsettings"); err == nil && sessionBus() != "" {
		if enable {
			for _, scheme := range []string{"http", "https"} {
				gsettings("set", "org.gnome.system.proxy."+scheme, "host", host)
				gsettings("set", "org.gnome.system.proxy."+scheme, "port", port)
			}
			gsettings("set", "org.gnome.system.proxy", "ignore-hosts", "['localhost', '127.0.0.0/8', '10.0.0.0/8', '192.168.0.0/16', '::1']")
			ok = gsettings("set", "org.gnome.system.proxy", "mode", "manual") == nil
		} else {
			ok = gsettings("set", "org.gnome.system.proxy", "mode", "none") == nil
		}
	}

	for _, kw := range []string{"kwriteconfig6", "kwriteconfig5"} {
		if _, err := exec.LookPath(kw); err != nil {
			continue
		}
		set := func(key, val string) error {
			return userCommand(kw, "--file", "kioslaverc", "--group", "Proxy Settings", "--key", key, val).Run()
		}
		if enable {
			set("httpProxy", "http://"+host+" "+port)
			set("httpsProxy", "http://"+host+" "+port)
			set("NoProxyFor", noProxyEnv)
			ok = set("ProxyType", "1") == nil || ok
		} else {
			ok = set("ProxyType", "0") == nil || ok
		}
		break
	}

	url := "http://" + localProxyAddr
	if f := proxyEnvFile(); f != "" {
		if enable {
			var b strings.Builder
			for _, v := range proxyEnvVars {
				val := url
				if v == "NO_PROXY" {
					val = noProxyEnv
				}
				b.WriteString(v + "=" + val + "\n" + strings.ToLower(v) + "=" + val + "\n")
			}
			os.MkdirAll(filepath.Dir(f), 0o755)
			ok = os.WriteFile(f, []byte(b.String()), 0o644) == nil || ok
			giveToDesktopUser(filepath.Dir(filepath.Dir(f)), filepath.Dir(f), f)
		} else {
			os.Remove(f)
			ok = true
		}
	}
	for _, v := range proxyEnvVars {
		if enable {
			val := url
			if v == "NO_PROXY" {
				val = noProxyEnv
			}
			os.Setenv(v, val)
		} else {
			os.Unsetenv(v)
		}
	}

	if !ok {
		stats.setError("Sistem proxy hatası: gsettings/kwriteconfig bulunamadı")
		return false
	}
	updateConfig(func(c *Config) { c.SystemProxyEnabled = enable })
	return true
}

func gsettings(args ...string) error {
	return userCommand("gsettings", args...).Run()
}

type SysProxyStatus struct {
	Enabled bool   `json:"enabled"`
	Server  string `json:"server"`
}

// getSystemProxyStatus reads GNOME's setting when a session is available, else
// the flag this app last stored.
func getSystemProxyStatus() SysProxyStatus {
	if sessionBus() != "" {
		if out, err := userCommand("gsettings", "get", "org.gnome.system.proxy", "mode").Output(); err == nil {
			if strings.Trim(strings.TrimSpace(string(out)), "'") != "manual" {
				return SysProxyStatus{}
			}
			h, _ := userCommand("gsettings", "get", "org.gnome.system.proxy.http", "host").Output()
			p, _ := userCommand("gsettings", "get", "org.gnome.system.proxy.http", "port").Output()
			return SysProxyStatus{Enabled: true, Server: strings.Trim(strings.TrimSpace(string(h)), "'") + ":" + strings.TrimSpace(string(p))}
		}
	}
	if getConfig().SystemProxyEnabled {
		return SysProxyStatus{Enabled: true, Server: localProxyAddr}
	}
	return SysProxyStatus{}
}
