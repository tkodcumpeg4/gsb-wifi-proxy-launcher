//go:build darwin

package main

import (
	"reflect"
	"testing"
)

func TestParseWifiDevice(t *testing.T) {
	out := "\nHardware Port: Ethernet Adapter (en3)\nDevice: en3\nEthernet Address: 96:54:dd:00:00:01\n\n" +
		"Hardware Port: Thunderbolt Bridge\nDevice: bridge0\nEthernet Address: 36:a0:5f:00:00:02\n\n" +
		"Hardware Port: Wi-Fi\nDevice: en0\nEthernet Address: c0:c7:db:00:00:03\n"
	if got := parseWifiDevice(out); got != "en0" {
		t.Fatalf("device = %q", got)
	}
	if got := parseWifiDevice("Hardware Port: Ethernet\nDevice: en1\n"); got != "" {
		t.Fatalf("device without Wi-Fi = %q", got)
	}
}

func TestParseLease(t *testing.T) {
	out := "op = BOOTREPLY\nyiaddr = 10.50.3.7\noptions:\n" +
		"dhcp_message_type (uint8): ACK 0x5\n" +
		"server_identifier (ip): 10.106.2.11\n" +
		"subnet_mask (ip): 255.255.248.0\n" +
		"router (ip_mult): {10.50.0.1}\n" +
		"domain_name_server (ip_mult): {10.106.4.20, 10.106.4.21}\n" +
		"domain_name (string): kykwifi.com\nend (none):\n"
	l := parseLease(out)
	if l.router != "10.50.0.1" || l.domain != "kykwifi.com" {
		t.Fatalf("lease = %+v", l)
	}
	if want := []string{"10.106.4.20", "10.106.4.21"}; !reflect.DeepEqual(l.dns, want) {
		t.Fatalf("dns = %v", l.dns)
	}
}

func TestParseScutilDNS(t *testing.T) {
	out := "DNS configuration\n\nresolver #1\n  search domain[0] : kykwifi.com\n" +
		"  nameserver[0] : 10.106.4.20\n  nameserver[1] : 10.255.77.1\n  nameserver[2] : fe80::1\n" +
		"  if_index : 14 (en0)\n  flags    : Request A records\n\n" +
		"resolver #2\n  domain   : local\n  options  : mdns\n\n" +
		"DNS configuration (for scoped queries)\n\nresolver #1\n" +
		"  nameserver[0] : 10.106.4.20\n  if_index : 14 (en0)\n\n" +
		"resolver #2\n  nameserver[0] : 192.168.1.1\n  if_index : 20 (en5)\n"
	if got, want := parseScutilDNS(out, "en0"), []string{"10.106.4.20"}; !reflect.DeepEqual(got, want) {
		t.Fatalf("en0 dns = %v", got)
	}
	if got, want := parseScutilDNS(out, "en5"), []string{"192.168.1.1"}; !reflect.DeepEqual(got, want) {
		t.Fatalf("en5 dns = %v", got)
	}
}

func TestRouteField(t *testing.T) {
	out := "   route to: 8.8.8.8\ndestination: default\n       mask: default\n    gateway: 10.50.0.1\n  interface: en0\n      flags: <UP,GATEWAY,DONE,STATIC,PRCLONING,GLOBAL>\n"
	if got := routeField(out, "interface"); got != "en0" {
		t.Fatalf("interface = %q", got)
	}
	if got := routeField(out, "gateway"); got != "10.50.0.1" {
		t.Fatalf("gateway = %q", got)
	}
	if got := routeField("   route to: 10.50.0.9\n  interface: en0\n", "gateway"); got != "" {
		t.Fatalf("gateway of an on-link route = %q", got)
	}
}

func TestShellAndAppleScriptQuoting(t *testing.T) {
	if got := shellQuote("/Users/a b/it's"); got != `'/Users/a b/it'\''s'` {
		t.Fatalf("shellQuote = %s", got)
	}
	if got := appleScriptString(`say "hi" \ bye`); got != `"say \"hi\" \\ bye"` {
		t.Fatalf("appleScriptString = %s", got)
	}
}

// TestFindUplink runs against the host's real routing table.
func TestFindUplink(t *testing.T) {
	w := findUplink("8.8.8.8")
	if w == nil {
		t.Skip("no IPv4 route to 8.8.8.8")
	}
	if w.IfIndex == 0 || w.IP == "" || w.Gateway == "" {
		t.Fatalf("incomplete uplink: %+v", *w)
	}
	if gw := defaultGateway(w.AdapterName); gw != "" && gw != w.Gateway {
		t.Logf("scoped default gateway %s differs from route get %s", gw, w.Gateway)
	}
	t.Logf("uplink: %+v", *w)
}

func TestParseNetworkServices(t *testing.T) {
	out := "An asterisk (*) denotes that a network service is disabled.\nThunderbolt Bridge\nWi-Fi\n*iPhone USB\n"
	if got, want := parseNetworkServices(out), []string{"Thunderbolt Bridge", "Wi-Fi"}; !reflect.DeepEqual(got, want) {
		t.Fatalf("services = %v", got)
	}
}

func TestParseScutilProxy(t *testing.T) {
	on := "<dictionary> {\n  ExceptionsList : <array> {\n    0 : localhost\n  }\n  HTTPEnable : 1\n  HTTPPort : 8880\n  HTTPProxy : 127.0.0.1\n  HTTPSEnable : 1\n}\n"
	if got := parseScutilProxy(on); !got.Enabled || got.Server != "127.0.0.1:8880" {
		t.Fatalf("on = %+v", got)
	}
	off := "<dictionary> {\n  HTTPEnable : 0\n  ProxyAutoDiscoveryEnable : 1\n}\n"
	if got := parseScutilProxy(off); got.Enabled {
		t.Fatalf("off = %+v", got)
	}
}
