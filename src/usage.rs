use crate::config::WidgetKind;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    ffi::OsStr,
    io::{BufRead, BufReader, Write},
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio},
    ptr::{null, null_mut},
    sync::{LazyLock, Mutex, mpsc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UsageOptions {
    pub weekly: bool,
    pub fps: u8,
    pub icon_scale: f32,
}
pub fn is_default(o: &UsageOptions) -> bool {
    o.weekly == false && o.fps == 18 && (o.icon_scale - 1.0).abs() < 0.001
}
impl Default for UsageOptions {
    fn default() -> Self {
        Self {
            weekly: false,
            fps: 18,
            icon_scale: 1.0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Provider {
    Codex,
    Claude,
    Antigravity,
}
impl WidgetKind {
    pub fn provider(self) -> Option<Provider> {
        match self {
            Self::Codex => Some(Provider::Codex),
            Self::Claude => Some(Provider::Claude),
            Self::Antigravity => Some(Provider::Antigravity),
            _ => None,
        }
    }
}

fn epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Clone, Copy)]
struct Reading {
    remaining: f32,
    expires: u64,
}
impl Reading {
    fn new(percent: f64, reset: Option<u64>, at: u64) -> Option<Self> {
        if !(0.0..=100.0).contains(&percent) {
            return None;
        }
        let expires = reset.unwrap_or(u64::MAX).min(at.saturating_add(600));
        Some(Self {
            remaining: percent as f32,
            expires,
        })
    }
}
type Windows = [Option<Reading>; 2];

fn parse_rfc3339_epoch(s: &str) -> Option<u64> {
    let s = s.trim();
    if let Ok(t) = humantime::parse_rfc3339(s) {
        return t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs());
    }
    // humantime only parses trailing 'Z'; convert "+HH:MM" / "-HH:MM" offsets to UTC.
    let bytes = s.as_bytes();
    if bytes.len() >= 6 && bytes[bytes.len() - 3] == b':' {
        let sign_pos = bytes.len() - 6;
        let sign: i64 = match bytes[sign_pos] {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
        };
        let hh: i64 = s[sign_pos + 1..sign_pos + 3].parse().ok()?;
        let mm: i64 = s[sign_pos + 4..sign_pos + 6].parse().ok()?;
        if hh > 23 || mm > 59 {
            return None;
        }
        let utc_str = format!("{}Z", &s[..sign_pos]);
        let local_as_utc = humantime::parse_rfc3339(&utc_str)
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_secs() as i64;
        let offset_secs = sign * (hh * 3600 + mm * 60);
        return u64::try_from(local_as_utc - offset_secs).ok();
    }
    None
}

fn parse_reset(v: &Value) -> Result<Option<u64>, ()> {
    if v.is_null() {
        return Ok(None);
    }
    if let Some(secs) = v.as_u64() {
        return Ok(Some(secs));
    }
    if let Some(s) = v.as_str() {
        if s.is_empty() {
            return Ok(None);
        }
        return parse_rfc3339_epoch(s).map(Some).ok_or(());
    }
    Err(())
}

fn parse(provider: Provider, v: &Value, at: u64) -> Windows {
    let mut out = [None; 2];
    match provider {
        Provider::Codex => {
            for key in ["primary", "secondary"] {
                let w = &v["rateLimits"][key];
                let i = match w["windowDurationMins"].as_u64() {
                    Some(300) => 0,
                    Some(10080) => 1,
                    _ => continue,
                };
                if let Some(used) = w["usedPercent"].as_f64() {
                    out[i] = Reading::new(100. - used, w["resetsAt"].as_u64(), at)
                }
            }
        }
        Provider::Claude => {
            let root = if v.get("rate_limits").is_some_and(Value::is_object) {
                &v["rate_limits"]
            } else {
                v
            };
            for (i, key) in ["five_hour", "seven_day"].iter().enumerate() {
                let w = &root[*key];
                let Some(used) = w["used_percentage"]
                    .as_f64()
                    .or_else(|| w["utilization"].as_f64())
                else {
                    continue;
                };
                let Ok(reset) = parse_reset(&w["resets_at"]) else {
                    continue;
                };
                out[i] = Reading::new(100. - used, reset, at);
            }
        }
        Provider::Antigravity => {
            for group in v["command"]["data"]["groups"]
                .as_array()
                .into_iter()
                .flatten()
            {
                for w in group["buckets"].as_array().into_iter().flatten() {
                    let i = match w["id"].as_str() {
                        Some("gemini-5h") => 0,
                        Some("gemini-weekly") => 1,
                        _ => continue,
                    };
                    let Ok(reset) = parse_reset(&w["reset_time"]) else {
                        continue;
                    };
                    if let Some(f) = w["remaining_fraction"].as_f64() {
                        out[i] = Reading::new(f * 100., reset, at)
                    }
                }
            }
        }
    }
    out
}

fn cli(codex: bool) -> Option<Value> {
    let mut cmd = if codex {
        let mut c = Command::new("codex.exe");
        c.arg("app-server");
        c
    } else {
        let mut c = Command::new("agy.exe");
        c.args(["usage", "--json"]);
        // Every 15 minutes agy spawns a background updater whose child gets
        // its own console, which flashes a terminal window. Leave updates to
        // interactive agy runs. The flag only accepts "true", not "1".
        c.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
        c
    };
    let mut child = cmd
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut input = child.stdin.take()?;
    let output = BufReader::new(child.stdout.take()?);
    let (tx, rx) = mpsc::channel();
    // A blocked CLI must never stall the deck or leave a server running.
    std::thread::spawn(move || {
        let read = || -> Option<Value> {
            if !codex {
                return serde_json::from_reader(output).ok();
            }
            let client = json!({"name":"fastdeck","version":env!("CARGO_PKG_VERSION")});
            let init = json!({"method":"initialize","id":1,"params":{"clientInfo":client}});
            writeln!(input, "{init}").ok()?;
            for line in output.lines() {
                let message: Value = serde_json::from_str(&line.ok()?).ok()?;
                match message["id"].as_u64() {
                    Some(1) => {
                        message.get("result")?;
                        writeln!(input, "{}", json!({"method":"initialized","params":{}})).ok()?;
                        writeln!(
                            input,
                            "{}",
                            json!({"method":"account/rateLimits/read","id":2,"params":{}})
                        )
                        .ok()?;
                    }
                    Some(2) => return message.get("result").cloned(),
                    _ => {}
                }
            }
            None
        };
        let _ = tx.send(read());
    });
    let result = rx.recv_timeout(Duration::from_secs(20));
    let _ = child.kill();
    let _ = child.wait();
    result.ok().flatten()
}
fn claude_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("FastDeck/claude-usage.json"))
}

fn claude_credentials_path() -> Option<PathBuf> {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(|h| PathBuf::from(h).join(".claude"))
        })?;
    Some(dir.join(".credentials.json"))
}

fn claude_oauth_token() -> Option<String> {
    let raw = std::fs::read_to_string(claude_credentials_path()?).ok()?;
    let json: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    let oauth = &json["claudeAiOauth"];
    if let Some(expires_ms) = oauth["expiresAt"].as_u64() {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis() as u64;
        if expires_ms > 0 && expires_ms <= now_ms {
            return None;
        }
    }
    let token = oauth["accessToken"].as_str()?.trim();
    if token.is_empty() || token.contains('\r') || token.contains('\n') {
        return None;
    }
    Some(token.to_string())
}

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn winhttp_get_https(host: &str, path: &str, headers: &str) -> Option<(u32, Vec<u8>)> {
    const MAX_BODY_BYTES: usize = 256 * 1024;
    let ua = wide_null(&format!("FastDeck/{}", env!("CARGO_PKG_VERSION")));
    let host_w = wide_null(host);
    let path_w = wide_null(path);
    let method_w = wide_null("GET");
    let headers_w = wide_null(headers);

    unsafe {
        let session = WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        );
        if session.is_null() {
            return None;
        }
        let conn = WinHttpConnect(session, host_w.as_ptr(), 443, 0);
        if conn.is_null() {
            WinHttpCloseHandle(session);
            return None;
        }
        let req = WinHttpOpenRequest(
            conn,
            method_w.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        );
        if req.is_null() {
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return None;
        }

        let _ = WinHttpSetTimeouts(req, 5_000, 5_000, 10_000, 10_000);
        if headers_w.len() > 1 {
            let _ = WinHttpAddRequestHeaders(
                req,
                headers_w.as_ptr(),
                (headers_w.len() - 1) as u32,
                WINHTTP_ADDREQ_FLAG_ADD,
            );
        }

        let ok = WinHttpSendRequest(req, null(), 0, null_mut(), 0, 0, 0) != 0
            && WinHttpReceiveResponse(req, null_mut()) != 0;
        if !ok {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return None;
        }

        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as *mut _,
            &mut status_len,
            null_mut(),
        );

        let mut body = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req, &mut avail) == 0 || avail == 0 {
                break;
            }
            let remaining = MAX_BODY_BYTES.saturating_sub(body.len());
            if remaining == 0 {
                break;
            }
            let to_read = (avail as usize).min(remaining).min(16_384);
            let old_len = body.len();
            body.resize(old_len + to_read, 0);
            let mut read_bytes: u32 = 0;
            if WinHttpReadData(
                req,
                body[old_len..].as_mut_ptr() as *mut _,
                to_read as u32,
                &mut read_bytes,
            ) == 0
            {
                body.truncate(old_len);
                break;
            }
            body.truncate(old_len + read_bytes as usize);
        }

        WinHttpCloseHandle(req);
        WinHttpCloseHandle(conn);
        WinHttpCloseHandle(session);
        Some((status, body))
    }
}

enum ClaudeApiResult {
    Ok(Windows),
    RateLimited,
    Unavailable,
}

fn fetch_claude_oauth() -> ClaudeApiResult {
    let Some(token) = claude_oauth_token() else {
        return ClaudeApiResult::Unavailable;
    };
    let headers = format!(
        "Authorization: Bearer {token}\r\nanthropic-beta: oauth-2025-04-20\r\nAccept: application/json\r\n"
    );
    let Some((status, body)) = winhttp_get_https("api.anthropic.com", "/api/oauth/usage", &headers)
    else {
        return ClaudeApiResult::Unavailable;
    };
    if status == 429 {
        return ClaudeApiResult::RateLimited;
    }
    if status != 200 {
        return ClaudeApiResult::Unavailable;
    }
    let Ok(json) = serde_json::from_slice::<Value>(&body) else {
        return ClaudeApiResult::Unavailable;
    };
    ClaudeApiResult::Ok(parse(Provider::Claude, &json, epoch()))
}

fn claude_file_mtime() -> Option<u64> {
    std::fs::metadata(claude_path()?)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

fn poll_claude_file() -> Option<(u64, Windows)> {
    let path = claude_path()?;
    let file = std::fs::File::open(path).ok()?;
    let at = file
        .metadata()
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs();
    if at > epoch() + 5 {
        return None;
    }
    Some((
        at,
        parse(Provider::Claude, &serde_json::from_reader(file).ok()?, at),
    ))
}

// Claude also sends project and session details. Persist only numeric quota fields.
pub fn capture_claude() -> Option<String> {
    let input: Value = serde_json::from_reader(std::io::stdin().lock()).ok()?;
    let now = epoch();
    let readings = parse(Provider::Claude, &input, now);
    let mut data = json!({"rate_limits":{}});
    let mut labels = Vec::new();
    for (i, (key, label)) in [("five_hour", "5h"), ("seven_day", "7d")]
        .into_iter()
        .enumerate()
    {
        if let Some(r) = readings[i].filter(|r| r.expires > now) {
            data["rate_limits"][key] = json!({
                "used_percentage":input["rate_limits"][key]["used_percentage"],
                "resets_at":r.expires
            });
            labels.push(format!("{label} {:.0}%", r.remaining));
        }
    }
    if labels.is_empty() {
        return None;
    }
    let path = claude_path()?;
    std::fs::create_dir_all(path.parent()?).ok()?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temp, data.to_string()).ok()?;
    if std::fs::rename(&temp, path).is_err() {
        let _ = std::fs::remove_file(temp);
        return None;
    }
    Some(format!("{} remaining", labels.join(" | ")))
}

fn poll(p: Provider) -> Option<Windows> {
    if p == Provider::Claude {
        if let Some((_, windows)) = poll_claude_file() {
            let now = epoch();
            if windows.iter().any(|w| w.is_some_and(|r| r.expires > now)) {
                return Some(windows);
            }
        }
        return match fetch_claude_oauth() {
            ClaudeApiResult::Ok(windows) => Some(windows),
            ClaudeApiResult::RateLimited | ClaudeApiResult::Unavailable => None,
        };
    }
    Some(parse(p, &cli(p == Provider::Codex)?, epoch()))
}

#[derive(Default)]
struct Cache {
    last: Option<Instant>,
    next_api_at: Option<Instant>,
    rate_limited_until: Option<Instant>,
    last_file_at: Option<u64>,
    polling: bool,
    windows: Windows,
}
static CACHE: LazyLock<[Mutex<Cache>; 3]> = LazyLock::new(Default::default);
pub fn remaining(p: Provider, weekly: bool) -> Option<f32> {
    let slot = &CACHE[p as usize];
    let mut state = slot.lock().unwrap();
    let now = epoch();
    let now_inst = Instant::now();
    let mut expired = false;
    for window in &mut state.windows {
        if window.is_some_and(|r| r.expires <= now) {
            *window = None;
            expired = true;
        }
    }
    if p == Provider::Claude {
        let check_due = expired
            || state
                .last
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(3));
        if !state.polling && check_due {
            state.last = Some(now_inst);
            let file_mtime = claude_file_mtime();
            let file_changed =
                file_mtime.is_some_and(|at| at <= now + 5 && state.last_file_at != Some(at));
            let api_due = state.next_api_at.is_none_or(|t| now_inst >= t)
                || (expired && state.rate_limited_until.is_none_or(|t| now_inst >= t));
            if file_changed || api_due {
                state.polling = true;
                std::thread::spawn(move || {
                    let mut merged: Windows = [None; 2];
                    let mut new_file_at = None;
                    let mut skip_api = false;

                    if file_changed {
                        if let Some((at, windows)) = poll_claude_file() {
                            new_file_at = Some(at);
                            let now_s = epoch();
                            let mut valid_count = 0;
                            for (dst, src) in merged.iter_mut().zip(windows) {
                                if src.is_some_and(|r| r.expires > now_s) {
                                    *dst = src;
                                    valid_count += 1;
                                }
                            }
                            if valid_count == 2 {
                                skip_api = true;
                            }
                        } else if let Some(at) = file_mtime {
                            new_file_at = Some(at);
                        }
                    }

                    let mut next_api_at = None;
                    let mut rate_limited_until = None;
                    if skip_api {
                        next_api_at = Some(Instant::now() + Duration::from_secs(120));
                    } else if api_due {
                        match fetch_claude_oauth() {
                            ClaudeApiResult::Ok(windows) => {
                                let now_s = epoch();
                                for (dst, src) in merged.iter_mut().zip(windows) {
                                    if dst.is_none() && src.is_some_and(|r| r.expires > now_s) {
                                        *dst = src;
                                    }
                                }
                                next_api_at = Some(Instant::now() + Duration::from_secs(120));
                                rate_limited_until = Some(None);
                            }
                            ClaudeApiResult::RateLimited => {
                                let until = Instant::now() + Duration::from_secs(300);
                                next_api_at = Some(until);
                                rate_limited_until = Some(Some(until));
                            }
                            ClaudeApiResult::Unavailable => {
                                next_api_at = Some(Instant::now() + Duration::from_secs(120));
                            }
                        }
                    }

                    let mut cache = slot.lock().unwrap();
                    cache.polling = false;
                    if let Some(at) = new_file_at {
                        cache.last_file_at = Some(at);
                    }
                    if let Some(t) = next_api_at {
                        cache.next_api_at = Some(t);
                    }
                    if let Some(rl) = rate_limited_until {
                        cache.rate_limited_until = rl;
                    }
                    let now_s = epoch();
                    for (old, new) in cache.windows.iter_mut().zip(merged) {
                        if new.is_some_and(|r| r.expires > now_s) {
                            *old = new;
                        }
                    }
                });
            }
        }
        return state.windows[weekly as usize].map(|r| r.remaining);
    }

    if !state.polling
        && (expired
            || state
                .last
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(120)))
    {
        state.polling = true;
        state.last = Some(now_inst);
        std::thread::spawn(move || {
            let response = poll(p);
            let mut cache = slot.lock().unwrap();
            cache.polling = false;
            if let Some(windows) = response {
                for (old, new) in cache.windows.iter_mut().zip(windows) {
                    if new.is_some_and(|r| r.expires > epoch()) {
                        *old = new
                    }
                }
            }
        });
    }
    state.windows[weekly as usize].map(|r| r.remaining)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_roundtrip() {
        use crate::config::KeyConfig;
        let mut key: KeyConfig = toml::from_str("index = 2").unwrap();
        assert_eq!(key.usage, UsageOptions::default());
        key.widget = Some(WidgetKind::Antigravity);
        key.usage = UsageOptions {
            weekly: true,
            fps: 15,
            icon_scale: 0.85,
        };
        let copy: KeyConfig = toml::from_str(&toml::to_string_pretty(&key).unwrap()).unwrap();
        assert_eq!(copy.usage, key.usage);
        assert_eq!(copy.widget, key.widget);
        // Backwards compatibility: old config without icon_scale defaults to 1.0
        let legacy: KeyConfig = toml::from_str("index = 3\nwidget = \"codex\"\n[usage]\nweekly = true\nfps = 16\n").unwrap();
        assert_eq!(legacy.usage.icon_scale, 1.0);
    }

    #[test]
    fn windows() {
        let c = parse(
            Provider::Codex,
            &json!({"rateLimits":{"secondary":{"usedPercent":12,"windowDurationMins":10080},"primary":{"usedPercent":75,"windowDurationMins":300,"resetsAt":200}}}),
            100,
        );
        assert_eq!(c.map(|v| v.unwrap().remaining), [25., 88.]);
        assert_eq!(c[0].unwrap().expires, 200);
        let a = parse(
            Provider::Claude,
            &json!({"rate_limits":{"five_hour":{"used_percentage":12.5},"seven_day":{"used_percentage":101}}}),
            100,
        );
        assert_eq!(a[0].unwrap().remaining, 87.5);
        assert!(a[1].is_none());
        assert_eq!(a[0].unwrap().expires, 700);
        let oauth = parse(
            Provider::Claude,
            &json!({
                "five_hour": {"utilization": 17.0, "resets_at": "1970-01-01T00:05:00.500000+00:00"},
                "seven_day": {"utilization": 3.0, "resets_at": "1970-01-01T01:06:00+01:00"}
            }),
            100,
        );
        assert_eq!(oauth.map(|v| v.unwrap().remaining), [83., 97.]);
        assert_eq!(oauth[0].unwrap().expires, 300);
        assert_eq!(oauth[1].unwrap().expires, 360);
        let g = parse(
            Provider::Antigravity,
            &json!({"command":{"data":{"groups":[{"buckets":[{"id":"3p-5h","remaining_fraction":1},{"id":"gemini-weekly","remaining_fraction":0.23,"reset_time":"1970-01-01T00:04:00Z"}]}]}}}),
            100,
        );
        assert!(g[0].is_none());
        assert_eq!(g[1].unwrap().remaining, 23.);
        assert_eq!(g[1].unwrap().expires, 240);
    }
    #[test]
    #[ignore = "requires signed-in local CLIs"]
    fn live() {
        for p in [Provider::Codex, Provider::Claude, Provider::Antigravity] {
            let data = poll(p).unwrap_or_else(|| panic!("{p:?} returned None"));
            assert!(
                data.iter().all(|v| v.is_some_and(|r| r.expires > epoch())),
                "{p:?}"
            );
        }
    }
}
