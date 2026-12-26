//! Self-service enrollment of machines on a private network.
//!
//! An agent with no token pokes `/mcp` or `/api/enroll`, proves it is on a
//! private address (loopback, RFC 1918, Tailscale CGNAT) and receives a machine
//! token plus ready-to-paste config for Codex and OpenCode. The mode lives in
//! `<data>/enroll.json`: `{"mode":"open"}`, `{"mode":"code","code":"..."}` or
//! `{"mode":"closed"}`. No file means `open`.

use crate::{AppState, NAME, VERSION};
use ochag_store::StoreError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;
use std::net::IpAddr;
use std::path::Path;
use std::time::{Duration, Instant};

pub const WINDOW: Duration = Duration::from_secs(600);
pub const LIMIT: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Open,
    Code(String),
    Closed,
}

impl Mode {
    pub fn name(&self) -> &'static str {
        match self {
            Mode::Open => "open",
            Mode::Code(_) => "code",
            Mode::Closed => "closed",
        }
    }
}

pub fn config(data_dir: &Path) -> Mode {
    let path = data_dir.join("enroll.json");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Mode::Open;
    };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else {
        return Mode::Closed;
    };
    match value.get("mode").and_then(Value::as_str) {
        Some("open") => Mode::Open,
        Some("code") => {
            let code = value.get("code").and_then(Value::as_str).unwrap_or("");
            if code.is_empty() {
                Mode::Closed
            } else {
                Mode::Code(code.to_owned())
            }
        }
        _ => Mode::Closed,
    }
}

/// Loopback, RFC 1918, link-local, Tailscale CGNAT (`100.64.0.0/10`) and IPv6 ULA.
pub fn private_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || is_tailscale(v4)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return private_address(IpAddr::V4(v4));
            }
            let segments = v6.segments();
            v6.is_loopback() || (segments[0] & 0xffc0) == 0xfe80 || (segments[0] & 0xfe00) == 0xfc00
        }
    }
}

fn is_tailscale(v4: std::net::Ipv4Addr) -> bool {
    let octets = v4.octets();
    octets[0] == 100 && (64..=127).contains(&octets[1])
}

pub fn machine_name(value: &str) -> Result<String, EnrollError> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 60 {
        return Err(EnrollError::BadRequest(
            "machine: латиница, цифры, точка, дефис или подчёркивание, до 60 знаков".into(),
        ));
    }
    let mut chars = value.chars();
    let first = chars.next().unwrap();
    let valid = first.is_ascii_alphanumeric()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !valid {
        return Err(EnrollError::BadRequest(
            "machine: латиница, цифры, точка, дефис или подчёркивание, до 60 знаков".into(),
        ));
    }
    Ok(value.to_owned())
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct EnrollRequest {
    #[serde(default)]
    pub machine: String,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub code: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct EnrollConfig {
    pub mcp_url: String,
    pub opencode: Value,
    pub codex: String,
    pub curl: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct EnrollResponse {
    pub token: String,
    pub machine: String,
    pub note: String,
    pub config: EnrollConfig,
}

#[derive(Clone, Debug)]
pub enum EnrollError {
    Forbidden(String),
    BadRequest(String),
    Internal(String),
}

impl EnrollError {
    pub fn status(&self) -> u16 {
        match self {
            EnrollError::Forbidden(_) => 403,
            EnrollError::BadRequest(_) => 400,
            EnrollError::Internal(_) => 500,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            EnrollError::Forbidden(_) => "enroll_forbidden",
            EnrollError::BadRequest(_) => "enroll_bad_request",
            EnrollError::Internal(_) => "internal",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            EnrollError::Forbidden(message)
            | EnrollError::BadRequest(message)
            | EnrollError::Internal(message) => message,
        }
    }
}

impl fmt::Display for EnrollError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for EnrollError {}

fn rate_ok(state: &AppState, peer: IpAddr) -> bool {
    let Ok(mut attempts) = state.enroll_attempts.lock() else {
        return false;
    };
    let now = Instant::now();
    for stamps in attempts.values_mut() {
        stamps.retain(|stamp| now.duration_since(*stamp) < WINDOW);
    }
    let entry = attempts.entry(peer).or_default();
    if entry.len() >= LIMIT {
        false
    } else {
        entry.push(now);
        true
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn perform_enroll(
    state: &AppState,
    peer: Option<IpAddr>,
    request: EnrollRequest,
    base_url: &str,
) -> Result<EnrollResponse, EnrollError> {
    let Some(peer) = peer else {
        return Err(EnrollError::Forbidden(
            "не удалось определить адрес клиента: выдача токенов только в приватной сети".into(),
        ));
    };
    let mode = config(&state.data_dir);
    if mode == Mode::Closed {
        return Err(EnrollError::Forbidden(
            "выдача токенов в Очаге выключена".into(),
        ));
    }
    if !private_address(peer) {
        return Err(EnrollError::Forbidden(
            "выдача токенов доступна только в приватной сети".into(),
        ));
    }
    if !rate_ok(state, peer) {
        return Err(EnrollError::Forbidden(
            "слишком много попыток, повторите позже".into(),
        ));
    }
    let machine = machine_name(&request.machine)?;
    if let Mode::Code(expected) = &mode {
        if !constant_time_eq(&request.code, expected) {
            return Err(EnrollError::Forbidden("неверный код подключения".into()));
        }
    }
    let hostname: String = request.hostname.trim().chars().take(80).collect();
    let platform: String = request.platform.trim().chars().take(80).collect();
    let mut note = String::from("self-enrollment");
    if !hostname.is_empty() {
        note.push_str(&format!(" · {hostname}"));
    }
    if !platform.is_empty() {
        note.push_str(&format!(" · {platform}"));
    }
    let (_id, token) = state
        .store
        .create_token(&machine, "agent", Some(&note))
        .map_err(|error: StoreError| EnrollError::Internal(error.to_string()))?;
    state
        .store
        .touch_machine(&machine, non_empty(&platform))
        .map_err(|error| EnrollError::Internal(error.to_string()))?;
    state
        .store
        .log_system_event(
            "machine.enrolled",
            None,
            Some(&machine),
            "self-enrollment",
            Some(&machine),
            &note,
        )
        .map_err(|error| EnrollError::Internal(error.to_string()))?;

    let base = base_url.trim_end_matches('/');
    let mcp_url = format!("{base}/mcp");
    let opencode = json!({
        "mcp": {
            "servers": {
                "ochag": {
                    "type": "remote",
                    "url": mcp_url,
                    "oauth": false,
                    "headers": { "Authorization": format!("Bearer {token}") }
                }
            }
        }
    });
    let codex = format!(
        "[mcp_servers.ochag]\nurl = {url:?}\nhttp_headers = {{ Authorization = {auth:?} }}\n",
        url = mcp_url,
        auth = format!("Bearer {token}")
    );
    let curl = format!(
        "curl -s {base}/api/discover && curl -s -X POST {base}/api/enroll -H 'Content-Type: application/json' -d '{{\"machine\":\"{machine}\"}}'"
    );
    let _ = (NAME, VERSION);
    Ok(EnrollResponse {
        token,
        machine,
        note,
        config: EnrollConfig {
            mcp_url,
            opencode,
            codex,
            curl,
        },
    })
}

fn non_empty(value: &str) -> Option<&str> {
    if value.is_empty() { None } else { Some(value) }
}

/// A short description for `discover` responses.
pub fn discover(url_host: &str) -> Value {
    json!({
        "name": NAME,
        "version": VERSION,
        "mcp": format!("{url_host}/mcp"),
        "enroll": format!("{url_host}/api/enroll"),
    })
}

/// The public discovery answer without needing a state.
pub fn public_identity_header() -> &'static str {
    "Очаг"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn private_networks_are_accepted_and_public_refused() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.50",
            "172.20.0.5",
            "100.104.216.12",
            "::1",
            "fd7a:115c:a1e0::1",
            "::ffff:100.100.1.2",
        ] {
            assert!(private_address(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "8.8.8.8",
            "100.200.0.1",
            "203.0.113.9",
            "2001:4860:4860::8888",
        ] {
            assert!(!private_address(ip.parse().unwrap()), "{ip}");
        }
        assert!(is_tailscale(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(is_tailscale(Ipv4Addr::new(100, 127, 255, 254)));
        assert!(!is_tailscale(Ipv4Addr::new(100, 128, 0, 1)));
    }

    #[test]
    fn machine_names_follow_the_strict_pattern() {
        assert_eq!(machine_name("icebook").unwrap(), "icebook");
        assert_eq!(machine_name("gem12-alt").unwrap(), "gem12-alt");
        assert!(machine_name("").is_err());
        assert!(machine_name("плохое").is_err());
        assert!(machine_name("-bad").is_err());
    }
}
