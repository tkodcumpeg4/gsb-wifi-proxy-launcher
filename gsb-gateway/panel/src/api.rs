//! Client for the Go control plane's local API (control/api.go), and the
//! shape of `GET /api/status`. Plain HTTP/1.0 over loopback: no proxy, no TLS,
//! so the system proxy this very app configures can never get in the way.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Go encodes nil slices, maps and pointers as `null`: read those as defaults.
fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Status {
    #[serde(deserialize_with = "nullable")]
    pub wifi: Wifi,
    #[serde(deserialize_with = "nullable")]
    pub config: Config,
    #[serde(deserialize_with = "nullable")]
    pub sys_proxy: SysProxy,
    #[serde(deserialize_with = "nullable")]
    pub stats: Stats,
    #[serde(deserialize_with = "nullable")]
    pub proxies: Vec<Proxy>,
    #[serde(deserialize_with = "nullable")]
    pub tun: Tun,
    #[serde(deserialize_with = "nullable")]
    pub relay: Relay,
    pub force_tun: bool,
    #[serde(deserialize_with = "nullable")]
    pub usage_count: UsageCount,
    pub is_admin: bool,
}

/// The anonymous usage count (control/usage_count.go).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct UsageCount {
    /// This build has a counter to report to; otherwise the notice leaves it out.
    pub available: bool,
    /// The user went past the start-up notice.
    pub accepted: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Wifi {
    pub connected: bool,
    pub ip: String,
    pub gateway: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub active_proxy_host: String,
    pub active_proxy_port: u16,
    pub active_proxy_uni: String,
    pub username: String,
    pub has_password: bool,
    pub warp_shield_enabled: bool,
    pub tls_fragment_enabled: bool,
    pub ip_connect_mode: bool,
    pub bind_to_wifi: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SysProxy {
    pub enabled: bool,
    pub server: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub pooled_hits: u64,
    pub anonymized_connects: u64,
    pub active_connections: i64,
    pub bytes_transferred: u64,
    pub total_bytes: u64,
    pub scan_in_progress: bool,
    pub wiresock_running: bool,
    #[serde(deserialize_with = "nullable")]
    pub last_proxy_check: ProxyCheck,
    #[serde(deserialize_with = "nullable")]
    pub last_8888_check: Reach,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProxyCheck {
    pub tcp_ok: bool,
    pub status_code: i64,
    #[serde(deserialize_with = "nullable")]
    pub status_text: String,
    pub latency_ms: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Reach {
    pub proxy_8888_ok: bool,
    pub proxy_8888_latency_ms: Option<i64>,
    #[serde(deserialize_with = "nullable")]
    pub proxy_8888_detail: String,
    pub direct_8888_ok: bool,
    pub direct_latency_ms: Option<i64>,
    #[serde(deserialize_with = "nullable")]
    pub exit_ip: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Proxy {
    pub uni: String,
    pub host: String,
    pub port: u16,
    #[serde(deserialize_with = "nullable")]
    pub ip: String,
    pub scan: Option<ProxyCheck>,
    pub is_active: bool,
    #[serde(rename = "has_Saved_creds")]
    pub has_saved_creds: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Tun {
    pub running: bool,
    pub starting: bool,
    pub udp: bool,
    pub tx_bytes: u64,
    pub rx_bytes: u64,
    pub last_error: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Relay {
    pub server: String,
    pub has_token: bool,
    pub fingerprint: String,
}

#[derive(Clone, Copy, Debug)]
pub struct Api(pub SocketAddr);

impl Api {
    pub fn status(self) -> Result<Status, String> {
        serde_json::from_str(&self.request("GET", "/api/status", None, Duration::from_secs(10))?).map_err(|e| e.to_string())
    }

    /// Error answers (400 and up) carry `{ok:false,error}`, so the body is
    /// returned whatever the status code is.
    pub fn post(self, path: &str, body: &Value) -> Result<Value, String> {
        // Starting TUN on Linux waits for the user's password; tests take a while too.
        let text = self.request("POST", path, Some(body.to_string()), Duration::from_secs(150))?;
        serde_json::from_str(&text).map_err(|_| text)
    }

    fn request(self, method: &str, path: &str, body: Option<String>, timeout: Duration) -> Result<String, String> {
        let run = || -> std::io::Result<Vec<u8>> {
            let mut c = TcpStream::connect_timeout(&self.0, Duration::from_secs(3))?;
            c.set_read_timeout(Some(timeout))?;
            c.set_write_timeout(Some(Duration::from_secs(10)))?;
            let body = body.unwrap_or_default();
            // One write: the server may answer and close before a body that comes
            // in a segment of its own, and the reset would lose the answer.
            let head = format!(
                "{method} {path} HTTP/1.0\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                self.0,
                body.len()
            );
            c.write_all(head.as_bytes())?;
            let mut out = Vec::new();
            c.read_to_end(&mut out)?;
            Ok(out)
        };
        let raw = run().map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&raw);
        text.split_once("\r\n\r\n").map(|(_, b)| b.to_owned()).ok_or_else(|| "boş yanıt".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_and_go_nulls_parse() {
        let s: Status = serde_json::from_str(include_str!("../fixtures/status.json")).unwrap();
        assert!(s.tun.running && s.proxies.len() > 3);
        let s: Status = serde_json::from_str(r#"{"proxies":null,"tun":null,"stats":{"last_proxy_check":null}}"#).unwrap();
        assert!(s.proxies.is_empty() && !s.stats.last_proxy_check.tcp_ok);
    }
}
