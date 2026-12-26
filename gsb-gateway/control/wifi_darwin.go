//go:build darwin

package main

import (
	"errors"
	"fmt"
	"net"
	"os/exec"
	"regexp"
	"strings"
	"sync"
	"time"
)

// macOS counterpart of the GetAdaptersAddresses code: interfaces come from
// the net package, the Wi-Fi device name from networksetup, gateway, DNS
// servers and domain from the interface's DHCP lease (ipconfig), falling back
// to the routing table and scutil for manually configured networks.

const (
	networksetupBin = "/usr/sbin/networksetup"
	scutilBin       = "/usr/sbin/scutil"
	routeBin        = "/sbin/route"
	ipconfigBin     = "/usr/sbin/ipconfig"

	// tunnelDNS is what gsb-core sets as every service's DNS server while
	// TUN is up; it is not a server of the uplink.
	tunnelDNS = "10.255.77.1"
)

func findWifiAdapter() *WifiInfo {
	dev := wifiDevice()
	if dev == "" {
		return nil
	}
	return findAdapter(func(ifc net.Interface) bool { return ifc.Name == dev }, "")
}

// findUplink returns the interface the kernel would use to reach dst (Wi-Fi
// on GSB, but also Ethernet), ignoring our own utun adapter.
func findUplink(dst string) *WifiInfo {
	if net.ParseIP(dst).To4() == nil {
		return nil
	}
	out, err := exec.Command(routeBin, "-n", "get", dst).Output()
	if err != nil {
		return nil
	}
	dev, via := routeField(string(out), "interface"), routeField(string(out), "gateway")
	if dev == "" || isTunnelIf(dev) {
		return nil
	}
	if net.ParseIP(via).To4() == nil {
		via = "" // on-link destination: "gateway" is absent or a link address
	}
	return findAdapter(func(ifc net.Interface) bool { return ifc.Name == dev }, via)
}

// isTunnelIf reports the utun devices (ours and other VPNs'): none of them
// can be the uplink the bypass routes point at.
func isTunnelIf(name string) bool {
	return strings.HasPrefix(name, "utun")
}

var wifiDev struct {
	sync.Mutex
	name string
}

// wifiDevice is the BSD name of the Wi-Fi port ("en0" on most Macs). It does
// not change while the program runs, so it is looked up once.
func wifiDevice() string {
	wifiDev.Lock()
	defer wifiDev.Unlock()
	if wifiDev.name == "" {
		out, _ := exec.Command(networksetupBin, "-listallhardwareports").Output()
		wifiDev.name = parseWifiDevice(string(out))
	}
	return wifiDev.name
}

// parseWifiDevice picks the device of the "Wi-Fi" port (named "AirPort" by
// old releases) from `networksetup -listallhardwareports`.
func parseWifiDevice(out string) string {
	wifi := false
	for _, l := range strings.Split(out, "\n") {
		key, val, _ := strings.Cut(strings.TrimSpace(l), ": ")
		switch key {
		case "Hardware Port":
			port := strings.ToLower(val)
			wifi = strings.Contains(port, "wi-fi") || strings.Contains(port, "airport")
		case "Device":
			if wifi {
				return val
			}
		}
	}
	return ""
}

func findAdapter(match func(ifc net.Interface) bool, gateway string) *WifiInfo {
	ifcs, err := net.Interfaces()
	if err != nil {
		return nil
	}
	for _, ifc := range ifcs {
		if ifc.Flags&net.FlagUp == 0 || ifc.Flags&net.FlagLoopback != 0 || isTunnelIf(ifc.Name) {
			continue
		}
		if !match(ifc) {
			continue
		}
		ip := firstIPv4(ifc)
		if ip == nil {
			continue
		}
		dhcp := dhcpLease(ifc.Name)
		info := &WifiInfo{
			Connected:   true,
			IP:          ip.String(),
			Gateway:     gateway,
			DNSSuffix:   dhcp.domain,
			AdapterName: ifc.Name,
			IfIndex:     uint32(ifc.Index),
			DNSServers:  dhcp.dns,
		}
		if info.Gateway == "" {
			info.Gateway = dhcp.router
		}
		if info.Gateway == "" {
			info.Gateway = defaultGateway(ifc.Name)
		}
		if info.Gateway == "" && strings.HasPrefix(info.IP, "10.50.") {
			// GSB hands out /21 subnets; the gateway is the first host.
			v4 := ip.To4()
			info.Gateway = fmt.Sprintf("%d.%d.%d.1", v4[0], v4[1], v4[2]&248)
		}
		if len(info.DNSServers) == 0 {
			info.DNSServers = linkDNS(ifc.Name)
		}
		return info
	}
	return nil
}

func firstIPv4(ifc net.Interface) net.IP {
	addrs, _ := ifc.Addrs()
	for _, a := range addrs {
		if n, ok := a.(*net.IPNet); ok && n.IP.To4() != nil {
			return n.IP.To4()
		}
	}
	return nil
}

type lease struct {
	router, domain string
	dns            []string
}

// dhcpLease reads what the DHCP server handed to ifname. Unlike the system
// resolver settings this is untouched by gsb-core's DNS override, so it still
// names the real (GSB) servers while TUN is up.
func dhcpLease(ifname string) lease {
	out, err := exec.Command(ipconfigBin, "getpacket", ifname).Output()
	if err != nil {
		return lease{}
	}
	return parseLease(string(out))
}

var ipv4Re = regexp.MustCompile(`\b(?:\d{1,3}\.){3}\d{1,3}\b`)

// parseLease reads `ipconfig getpacket` lines such as
//
//	router (ip_mult): {10.50.0.1}
//	domain_name_server (ip_mult): {10.106.4.20, 10.106.4.21}
//	domain_name (string): kykwifi.com
func parseLease(out string) lease {
	var l lease
	for _, line := range strings.Split(out, "\n") {
		key, val, ok := strings.Cut(line, ": ")
		if !ok {
			continue
		}
		key, _, _ = strings.Cut(strings.TrimSpace(key), " ")
		switch key {
		case "router":
			l.router = ipv4Re.FindString(val)
		case "domain_name_server":
			l.dns = ipv4Re.FindAllString(val, -1)
		case "domain_name":
			l.domain = strings.TrimSpace(val)
		}
	}
	return l
}

// defaultGateway asks for the default route scoped to ifname, which macOS
// keeps per interface even when another route (or our tunnel) wins globally.
func defaultGateway(ifname string) string {
	out, err := exec.Command(routeBin, "-n", "get", "-ifscope", ifname, "default").Output()
	if err != nil {
		return ""
	}
	if gw := routeField(string(out), "gateway"); net.ParseIP(gw).To4() != nil {
		return gw
	}
	return ""
}

// linkDNS returns the IPv4 resolvers `scutil --dns` lists for ifname.
func linkDNS(ifname string) []string {
	out, err := exec.Command(scutilBin, "--dns").Output()
	if err != nil {
		return nil
	}
	return parseScutilDNS(string(out), ifname)
}

// parseScutilDNS walks the "resolver #n" blocks of `scutil --dns`, keeping the
// nameservers of those bound to ifname ("if_index : 14 (en0)").
func parseScutilDNS(out, ifname string) []string {
	var dns, block []string
	seen := map[string]bool{}
	flush := func(mine bool) {
		for _, d := range block {
			if mine && !seen[d] && d != tunnelDNS {
				seen[d] = true
				dns = append(dns, d)
			}
		}
		block = nil
	}
	mine := false
	for _, line := range strings.Split(out, "\n") {
		key, val, _ := strings.Cut(line, ":")
		key, val = strings.TrimSpace(key), strings.TrimSpace(val)
		switch {
		case strings.HasPrefix(key, "resolver #"):
			flush(mine)
			mine = false
		case strings.HasPrefix(key, "nameserver["):
			if net.ParseIP(val).To4() != nil {
				block = append(block, val)
			}
		case key == "if_index":
			mine = strings.HasSuffix(val, "("+ifname+")")
		}
	}
	flush(mine)
	return dns
}

// routeField returns the value of a "key: value" line of `route -n get`.
func routeField(out, key string) string {
	for _, l := range strings.Split(out, "\n") {
		if k, v, ok := strings.Cut(l, ":"); ok && strings.TrimSpace(k) == key {
			return strings.TrimSpace(v)
		}
	}
	return ""
}

// connectGSBWifi joins the open GSBWIFI network on the Wi-Fi port.
func connectGSBWifi() (string, error) {
	dev := wifiDevice()
	if dev == "" {
		return "", errors.New("Wi-Fi donanımı bulunamadı")
	}
	raw, err := exec.Command(networksetupBin, "-setairportnetwork", dev, "GSBWIFI").CombinedOutput()
	out := strings.TrimSpace(string(raw))
	// networksetup exits 0 on failure; it is silent only when it joined.
	if err == nil && out != "" {
		err = errors.New(out)
	}
	time.Sleep(1500 * time.Millisecond)
	return out, err
}

// hiddenCmd exists for the Windows build (no console window); on macOS it is
// a plain exec.Command.
func hiddenCmd(name string, args ...string) *exec.Cmd {
	return exec.Command(name, args...)
}
