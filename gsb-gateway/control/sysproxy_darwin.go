//go:build darwin

package main

import (
	"os"
	"os/exec"
	"strings"
)

// macOS keeps the web proxy per network service (Wi-Fi, Ethernet, …).
// setSystemProxy sets it on every enabled service with networksetup, which
// Safari, Chrome and most apps follow, plus HTTP_PROXY & co. for the
// processes this one starts.

const noProxyEnv = "localhost,127.0.0.1,10.*,192.168.*"

var proxyEnvVars = []string{"HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"}

// proxyBypass is the "bypass proxy settings for these hosts" list.
var proxyBypass = []string{"localhost", "127.0.0.1", "::1", "*.local", "169.254/16", "10.0.0.0/8", "192.168.0.0/16"}

// networkServices lists the enabled services. The first line of the listing
// is a note; disabled services are marked with an asterisk.
func networkServices() []string {
	out, err := exec.Command(networksetupBin, "-listallnetworkservices").Output()
	if err != nil {
		return nil
	}
	return parseNetworkServices(string(out))
}

func parseNetworkServices(out string) []string {
	var services []string
	for i, l := range strings.Split(out, "\n") {
		l = strings.TrimSpace(l)
		if i == 0 || l == "" || strings.HasPrefix(l, "*") {
			continue
		}
		services = append(services, l)
	}
	return services
}

// runNetworksetup applies the commands as this user (enough for an
// administrator account). networksetup can report a refusal on stdout with
// exit code 0, so any output of these silent commands counts as a failure.
func runNetworksetup(cmds [][]string) bool {
	for _, args := range cmds {
		out, err := exec.Command(networksetupBin, args...).CombinedOutput()
		if err != nil || strings.TrimSpace(string(out)) != "" {
			return false
		}
	}
	return true
}

// runNetworksetupAsAdmin applies all commands behind one password window,
// for accounts that may not change network settings themselves.
func runNetworksetupAsAdmin(cmds [][]string) bool {
	if os.Geteuid() == 0 || !fileExists(osascriptBin) {
		return false
	}
	lines := make([]string, len(cmds))
	for i, args := range cmds {
		words := []string{networksetupBin}
		for _, a := range args {
			words = append(words, shellQuote(a))
		}
		lines[i] = strings.Join(words, " ")
	}
	script := "do shell script " + appleScriptString(strings.Join(lines, " && ")) +
		" with prompt " + appleScriptString("GSB Gateway, sistem proxy ayarını değiştirmek için yönetici parolasını istiyor.") +
		" with administrator privileges"
	return exec.Command(osascriptBin, "-e", script).Run() == nil
}

func setSystemProxy(enable bool) bool {
	host, port, _ := strings.Cut(localProxyAddr, ":")
	var cmds [][]string
	for _, svc := range networkServices() {
		if enable {
			cmds = append(cmds,
				[]string{"-setwebproxy", svc, host, port, "off"},
				[]string{"-setsecurewebproxy", svc, host, port, "off"},
				append([]string{"-setproxybypassdomains", svc}, proxyBypass...))
		} else {
			cmds = append(cmds,
				[]string{"-setwebproxystate", svc, "off"},
				[]string{"-setsecurewebproxystate", svc, "off"})
		}
	}
	ok := len(cmds) > 0 && (runNetworksetup(cmds) || runNetworksetupAsAdmin(cmds))

	url := "http://" + localProxyAddr
	for _, v := range proxyEnvVars {
		if enable && ok {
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
		stats.setError("Sistem proxy hatası: networksetup ayarı uygulayamadı")
		return false
	}
	updateConfig(func(c *Config) { c.SystemProxyEnabled = enable })
	return true
}

type SysProxyStatus struct {
	Enabled bool   `json:"enabled"`
	Server  string `json:"server"`
}

// getSystemProxyStatus reads the proxy in effect (that of the primary network
// service) from `scutil --proxy`, else the flag this app last stored.
func getSystemProxyStatus() SysProxyStatus {
	if out, err := exec.Command(scutilBin, "--proxy").Output(); err == nil {
		return parseScutilProxy(string(out))
	}
	if getConfig().SystemProxyEnabled {
		return SysProxyStatus{Enabled: true, Server: localProxyAddr}
	}
	return SysProxyStatus{}
}

// parseScutilProxy reads "HTTPEnable : 1", "HTTPProxy : 127.0.0.1" and
// "HTTPPort : 8880" from the dictionary scutil prints.
func parseScutilProxy(out string) SysProxyStatus {
	val := map[string]string{}
	for _, l := range strings.Split(out, "\n") {
		if k, v, ok := strings.Cut(l, " : "); ok {
			val[strings.TrimSpace(k)] = strings.TrimSpace(v)
		}
	}
	if val["HTTPEnable"] != "1" || val["HTTPProxy"] == "" {
		return SysProxyStatus{}
	}
	return SysProxyStatus{Enabled: true, Server: val["HTTPProxy"] + ":" + val["HTTPPort"]}
}
