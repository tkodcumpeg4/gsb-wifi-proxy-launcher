//! Non-persistent IPv4 routes that send traffic into GSB-TUN, plus bypass
//! routes that pin the upstream proxy to the Wi-Fi gateway. Every route added
//! here is recorded and deleted again by `restore` (also on drop).
//!
//! Windows drives `route.exe`; Linux drives iproute2 (`ip`) and, when
//! systemd-resolved is running, points the system resolver at the tunnel.
//! macOS drives `/sbin/route` and points every network service's DNS at the
//! tunnel with `networksetup`, putting the old servers back in `restore`.

use std::net::Ipv4Addr;
use std::process::Command;

use anyhow::{anyhow, bail, Result};

struct Added {
    dest: Ipv4Addr,
    mask: Ipv4Addr,
    gw: Ipv4Addr,
    ifidx: u32,
}

pub struct RouteTable {
    tun_if: u32,
    tun_gw: Ipv4Addr,
    wifi_if: u32,
    wifi_gw: Ipv4Addr,
    added: Vec<Added>,
    #[cfg(target_os = "linux")]
    source_rule: Option<Ipv4Addr>,
}

impl RouteTable {
    pub fn new(tun_if: u32, tun_gw: Ipv4Addr, wifi_if: u32, wifi_gw: Ipv4Addr) -> Self {
        Self {
            tun_if,
            tun_gw,
            wifi_if,
            wifi_gw,
            added: vec![],
            #[cfg(target_os = "linux")]
            source_rule: None,
        }
    }

    pub fn into_tunnel(&mut self, cidr: &str) -> Result<()> {
        let (dest, mask) = parse_cidr(cidr)?;
        // macOS routes carry no interface, only a gateway: a host route that
        // sends the Wi-Fi gateway itself into the tunnel (it is often the DNS
        // server too) would cut the bypass routes off from their next hop.
        // The resolver is moved by set_tunnel_dns instead.
        #[cfg(target_os = "macos")]
        if dest == self.wifi_gw && mask == Ipv4Addr::BROADCAST {
            return Ok(());
        }
        self.add(dest, mask, self.tun_gw, self.tun_if)
    }

    pub fn bypass(&mut self, cidr: &str) -> Result<()> {
        let (dest, mask) = parse_cidr(cidr)?;
        self.add(dest, mask, self.wifi_gw, self.wifi_if)
    }

    fn add(&mut self, dest: Ipv4Addr, mask: Ipv4Addr, gw: Ipv4Addr, ifidx: u32) -> Result<()> {
        sys::add(dest, mask, gw, ifidx)?;
        self.added.push(Added { dest, mask, gw, ifidx });
        Ok(())
    }

    /// Linux only: sockets bound to the Wi-Fi address (the Go bridge with
    /// bind_to_wifi) leave through the Wi-Fi gateway even while the tunnel
    /// owns the main table. Windows does this by itself (strong host send).
    #[cfg(target_os = "linux")]
    pub fn pin_source(&mut self, src: Ipv4Addr) -> Result<()> {
        sys::add_source_rule(src, self.wifi_gw, self.wifi_if)?;
        self.source_rule = Some(src);
        Ok(())
    }

    pub fn restore(&mut self) {
        for a in self.added.drain(..).rev() {
            sys::delete(a.dest, a.mask, a.gw, a.ifidx);
        }
        #[cfg(target_os = "linux")]
        if let Some(src) = self.source_rule.take() {
            sys::delete_source_rule(src);
        }
        #[cfg(target_os = "macos")]
        sys::restore_dns();
    }
}

impl Drop for RouteTable {
    fn drop(&mut self) {
        self.restore();
    }
}

fn parse_cidr(s: &str) -> Result<(Ipv4Addr, Ipv4Addr)> {
    let (ip, len) = match s.split_once('/') {
        Some((ip, len)) => (ip, len.parse::<u32>().map_err(|_| anyhow!("geçersiz önek: {s}"))?),
        None => (s, 32),
    };
    if len > 32 {
        bail!("geçersiz önek: {s}");
    }
    let ip: Ipv4Addr = ip.parse().map_err(|_| anyhow!("geçersiz IPv4: {s}"))?;
    let mask = if len == 0 { 0 } else { u32::MAX << (32 - len) };
    Ok((Ipv4Addr::from(u32::from(ip) & mask), Ipv4Addr::from(mask)))
}

pub use sys::{flush_dns, set_tunnel_dns};

#[cfg(windows)]
mod sys {
    use super::*;
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub fn add(dest: Ipv4Addr, mask: Ipv4Addr, gw: Ipv4Addr, ifidx: u32) -> Result<()> {
        // A stale copy (e.g. from a crashed run) would make `route add` fail.
        let _ = route(&["delete", &dest.to_string(), "mask", &mask.to_string(), &gw.to_string()]);
        route(&[
            "add",
            &dest.to_string(),
            "mask",
            &mask.to_string(),
            &gw.to_string(),
            "metric",
            "1",
            "if",
            &ifidx.to_string(),
        ])
    }

    pub fn delete(dest: Ipv4Addr, mask: Ipv4Addr, gw: Ipv4Addr, ifidx: u32) {
        let _ = route(&[
            "delete",
            &dest.to_string(),
            "mask",
            &mask.to_string(),
            &gw.to_string(),
            "if",
            &ifidx.to_string(),
        ]);
    }

    fn route(args: &[&str]) -> Result<()> {
        let out = Command::new("route").args(args).creation_flags(CREATE_NO_WINDOW).output()?;
        // route.exe reports most failures on stdout with exit code 0.
        let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
        if !out.status.success() || text.contains("failed") || text.contains("başarısız") {
            bail!("route {} → {}", args.join(" "), text.trim());
        }
        Ok(())
    }

    /// Windows takes the adapter's DNS server from the Wintun configuration.
    pub fn set_tunnel_dns(_tun_name: &str, _dns: Ipv4Addr) {}

    pub fn flush_dns() {
        let _ = Command::new("ipconfig").arg("/flushdns").creation_flags(CREATE_NO_WINDOW).output();
    }
}

#[cfg(target_os = "linux")]
mod sys {
    use super::*;

    /// Policy-routing table/priority for `pin_source` ("GS" = 0x4753).
    const SOURCE_TABLE: &str = "18259";
    const SOURCE_RULE_MAIN: &str = "18258";

    fn prefix(dest: Ipv4Addr, mask: Ipv4Addr) -> String {
        format!("{dest}/{}", u32::from(mask).count_ones())
    }

    /// Interface name for an ifindex, from sysfs (no libc needed).
    fn ifname(ifidx: u32) -> Result<String> {
        for e in std::fs::read_dir("/sys/class/net")?.flatten() {
            let idx = std::fs::read_to_string(e.path().join("ifindex")).unwrap_or_default();
            if idx.trim().parse::<u32>().ok() == Some(ifidx) {
                return Ok(e.file_name().to_string_lossy().into_owned());
            }
        }
        bail!("ifindex {ifidx} için arayüz bulunamadı")
    }

    pub fn add(dest: Ipv4Addr, mask: Ipv4Addr, gw: Ipv4Addr, ifidx: u32) -> Result<()> {
        // `replace` also overwrites a stale copy left by a crashed run.
        // `onlink`: take the gateway as given, even if it is not in a subnet
        // the interface knows about (a bypass gateway guessed for GSB's /21).
        let dev = ifname(ifidx)?;
        ip(&["-4", "route", "replace", &prefix(dest, mask), "via", &gw.to_string(), "dev", &dev, "metric", "1", "onlink"])
    }

    pub fn delete(dest: Ipv4Addr, mask: Ipv4Addr, gw: Ipv4Addr, ifidx: u32) {
        let (dest, gw) = (prefix(dest, mask), gw.to_string());
        let mut args = vec!["-4", "route", "del", &dest, "via", &gw, "metric", "1"];
        let dev = ifname(ifidx).unwrap_or_default();
        if !dev.is_empty() {
            args.extend(["dev", &dev]);
        }
        let _ = ip(&args);
    }

    /// Two rules for packets from `src`: first the main table minus its /0
    /// and /1 routes (keeps the LAN and the /32 bypasses), then a table whose
    /// only route is the Wi-Fi default.
    pub fn add_source_rule(src: Ipv4Addr, gw: Ipv4Addr, ifidx: u32) -> Result<()> {
        let dev = ifname(ifidx)?;
        delete_source_rule(src);
        let from = format!("{src}/32");
        ip(&["-4", "route", "replace", "default", "via", &gw.to_string(), "dev", &dev, "table", SOURCE_TABLE])?;
        ip(&["-4", "rule", "add", "from", &from, "lookup", "main", "suppress_prefixlength", "1", "priority", SOURCE_RULE_MAIN])?;
        ip(&["-4", "rule", "add", "from", &from, "lookup", SOURCE_TABLE, "priority", SOURCE_TABLE])
    }

    pub fn delete_source_rule(src: Ipv4Addr) {
        let from = format!("{src}/32");
        while ip(&["-4", "rule", "del", "from", &from, "priority", SOURCE_RULE_MAIN]).is_ok() {}
        while ip(&["-4", "rule", "del", "from", &from, "priority", SOURCE_TABLE]).is_ok() {}
        let _ = ip(&["-4", "route", "flush", "table", SOURCE_TABLE]);
    }

    fn ip(args: &[&str]) -> Result<()> {
        let out = Command::new("ip").args(args).output().map_err(|e| anyhow!("ip çalıştırılamadı: {e}"))?;
        if !out.status.success() {
            bail!("ip {} → {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(())
    }

    /// With systemd-resolved, make the tunnel the only DNS route ("~."), so
    /// the resolver never asks the (filtering) Wi-Fi DNS over its own link.
    /// The settings vanish with the link when gsb-core exits.
    pub fn set_tunnel_dns(tun_name: &str, dns: Ipv4Addr) {
        let run = |args: &[&str]| Command::new("resolvectl").args(args).output().map(|o| o.status.success()).unwrap_or(false);
        if run(&["dns", tun_name, &dns.to_string()]) {
            run(&["domain", tun_name, "~."]);
            run(&["default-route", tun_name, "yes"]);
        }
    }

    pub fn flush_dns() {
        let _ = Command::new("resolvectl").arg("flush-caches").output();
    }
}

#[cfg(target_os = "macos")]
mod sys {
    use super::*;
    use std::sync::Mutex;

    // Absolute paths: `do shell script` and sudo hand root a minimal PATH.
    const ROUTE: &str = "/sbin/route";
    const NETWORKSETUP: &str = "/usr/sbin/networksetup";

    /// The DNS servers each network service had before set_tunnel_dns, so a
    /// later run can put them back if this one is killed before `restore`.
    const DNS_STATE: &str = "/var/run/gsb-core-dns.state";

    /// (service, servers it had; empty = automatic/DHCP)
    static SAVED_DNS: Mutex<Vec<(String, Vec<String>)>> = Mutex::new(Vec::new());

    /// `-host a.b.c.d` for a /32, `-net a.b.c.d/len` otherwise.
    fn target(dest: Ipv4Addr, mask: Ipv4Addr) -> [String; 2] {
        match u32::from(mask).count_ones() {
            32 => ["-host".into(), dest.to_string()],
            len => ["-net".into(), format!("{dest}/{len}")],
        }
    }

    /// macOS routes are bound to their gateway: the tunnel's peer address
    /// leads into the utun device, the Wi-Fi gateway out of the uplink, so
    /// the interface index is not needed.
    pub fn add(dest: Ipv4Addr, mask: Ipv4Addr, gw: Ipv4Addr, _ifidx: u32) -> Result<()> {
        let [kind, to] = target(dest, mask);
        // A stale copy (e.g. from a crashed run) would make `route add` fail.
        let _ = route(&["-n", "delete", &kind, &to]);
        route(&["-n", "add", &kind, &to, &gw.to_string()])
    }

    pub fn delete(dest: Ipv4Addr, mask: Ipv4Addr, gw: Ipv4Addr, _ifidx: u32) {
        let [kind, to] = target(dest, mask);
        let _ = route(&["-n", "delete", &kind, &to, &gw.to_string()]);
    }

    fn route(args: &[&str]) -> Result<()> {
        let out = Command::new(ROUTE).args(args).output().map_err(|e| anyhow!("route çalıştırılamadı: {e}"))?;
        // route(8) reports some failures only on stderr, with exit code 0.
        let err = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() || err.contains("route:") {
            bail!("route {} → {}", args.join(" "), err.trim());
        }
        Ok(())
    }

    fn networksetup(args: &[&str]) -> Option<String> {
        let out = Command::new(NETWORKSETUP).args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Enabled network services (Wi-Fi, Ethernet, …). The first line of the
    /// listing is a note; disabled services are marked with an asterisk.
    fn services() -> Vec<String> {
        networksetup(&["-listallnetworkservices"])
            .unwrap_or_default()
            .lines()
            .skip(1)
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('*'))
            .map(String::from)
            .collect()
    }

    /// Manually set DNS servers of a service; empty when they come from DHCP
    /// (networksetup then prints a sentence instead of addresses).
    fn current_dns(service: &str) -> Vec<String> {
        networksetup(&["-getdnsservers", service])
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|l| l.parse::<std::net::IpAddr>().is_ok())
            .map(String::from)
            .collect()
    }

    fn apply_dns(service: &str, servers: &[String]) {
        let mut args = vec!["-setdnsservers", service];
        if servers.is_empty() {
            args.push("Empty"); // back to the servers DHCP hands out
        } else {
            args.extend(servers.iter().map(String::as_str));
        }
        if networksetup(&args).is_none() {
            log::warn!("networksetup {} başarısız", args.join(" "));
        }
    }

    fn read_state() -> Vec<(String, Vec<String>)> {
        std::fs::read_to_string(DNS_STATE)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(svc, dns)| (svc.to_string(), dns.split_whitespace().map(String::from).collect()))
            .collect()
    }

    /// macOS asks the resolvers of its network services, which usually sit on
    /// the Wi-Fi subnet and would be reached directly, past the tunnel. So
    /// every service is pointed at the tunnel's DNS address, which the
    /// 0.0.0.0/1 route carries into GSB-TUN; `restore_dns` undoes it.
    pub fn set_tunnel_dns(_tun_name: &str, dns: Ipv4Addr) {
        let dns = dns.to_string();
        // What a killed run left behind is the real "before".
        let stale = read_state();
        let mut saved = SAVED_DNS.lock().unwrap();
        for svc in services() {
            let before = match stale.iter().find(|(s, _)| *s == svc) {
                Some((_, d)) => d.clone(),
                None => current_dns(&svc).into_iter().filter(|d| *d != dns).collect(),
            };
            saved.push((svc, before));
        }
        let state: String = saved.iter().map(|(s, d)| format!("{s}\t{}\n", d.join(" "))).collect();
        if let Err(e) = std::fs::write(DNS_STATE, state) {
            log::warn!("{DNS_STATE} yazılamadı: {e}");
        }
        for (svc, _) in saved.iter() {
            apply_dns(svc, std::slice::from_ref(&dns));
        }
    }

    pub fn restore_dns() {
        let mut saved = SAVED_DNS.lock().unwrap();
        for (svc, before) in saved.drain(..) {
            apply_dns(&svc, &before);
        }
        let _ = std::fs::remove_file(DNS_STATE);
    }

    pub fn flush_dns() {
        let _ = Command::new("/usr/bin/dscacheutil").arg("-flushcache").output();
        let _ = Command::new("/usr/bin/killall").args(["-HUP", "mDNSResponder"]).output();
    }
}

#[cfg(test)]
mod tests {
    use super::parse_cidr;

    #[test]
    fn cidr() {
        assert_eq!(parse_cidr("0.0.0.0/1").unwrap(), ("0.0.0.0".parse().unwrap(), "128.0.0.0".parse().unwrap()));
        assert_eq!(parse_cidr("203.0.113.10").unwrap().1, "255.255.255.255".parse::<std::net::Ipv4Addr>().unwrap());
        assert_eq!(parse_cidr("10.50.3.7/21").unwrap().0, "10.50.0.0".parse::<std::net::Ipv4Addr>().unwrap());
        assert!(parse_cidr("1.2.3.4/33").is_err());
    }
}
