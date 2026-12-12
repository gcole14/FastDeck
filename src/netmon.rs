use std::collections::HashMap;
use std::ffi::{OsStr, c_void};
use std::mem::size_of;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetBestInterface, GetIfTable2, ICMP_ECHO_REPLY, IP_SUCCESS, IcmpCloseHandle,
    IcmpCreateFile, IcmpSendEcho, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};

pub const HISTORY_LEN: usize = 20;
pub const DEFAULT_PING_HOST: &str = "1.1.1.1";
pub const DEFAULT_PING_MAX_MS: u32 = 150;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NetworkOptions {
    pub host: String,
    pub ping_max_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    /// 0.0 means adaptive rolling ceiling; > 0.0 fixes scale ceiling in Mbps.
    pub max_mbps: f32,
}

impl Default for NetworkOptions {
    fn default() -> Self {
        Self {
            host: DEFAULT_PING_HOST.into(),
            ping_max_ms: DEFAULT_PING_MAX_MS,
            adapter: None,
            max_mbps: 0.0,
        }
    }
}

pub fn is_default(o: &NetworkOptions) -> bool {
    *o == NetworkOptions::default()
}

impl NetworkOptions {
    pub fn normalized_host(&self) -> String {
        let trimmed = self.host.trim();
        if trimmed.is_empty() {
            DEFAULT_PING_HOST.to_string()
        } else {
            trimmed.to_string()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetAdapterInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub up: bool,
    pub link_mbps: u64,
}

#[derive(Debug, Clone, Default)]
pub struct NetSnapshot {
    pub seq: u64,
    pub ping_seq: u64,
    pub adapters: Vec<NetAdapterInfo>,
    pub primary_adapter_id: Option<String>,
    pub rx_mbps: HashMap<String, Option<f32>>,
    pub tx_mbps: HashMap<String, Option<f32>>,
    pub rx_history: HashMap<String, Vec<f32>>,
    pub tx_history: HashMap<String, Vec<f32>>,
    pub ping_ms: HashMap<String, Option<f32>>,
    pub ping_history: HashMap<String, Vec<f32>>,
}

impl NetSnapshot {
    pub fn resolve_adapter_id<'a>(&'a self, selected: Option<&'a str>) -> Option<&'a str> {
        match selected.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => self
                .adapters
                .iter()
                .find(|a| a.id.eq_ignore_ascii_case(id) && a.up)
                .map(|a| a.id.as_str()),
            None => self
                .primary_adapter_id
                .as_deref()
                .filter(|pid| self.adapters.iter().any(|a| a.id == *pid && a.up))
                .or_else(|| self.adapters.iter().find(|a| a.up).map(|a| a.id.as_str())),
        }
    }

    pub fn download_reading(&self, selected: Option<&str>) -> Option<f32> {
        let id = self.resolve_adapter_id(selected)?;
        self.rx_mbps.get(id).copied().flatten()
    }

    pub fn upload_reading(&self, selected: Option<&str>) -> Option<f32> {
        let id = self.resolve_adapter_id(selected)?;
        self.tx_mbps.get(id).copied().flatten()
    }

    pub fn download_series(&self, selected: Option<&str>) -> &[f32] {
        self.resolve_adapter_id(selected)
            .and_then(|id| self.rx_history.get(id))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn upload_series(&self, selected: Option<&str>) -> &[f32] {
        self.resolve_adapter_id(selected)
            .and_then(|id| self.tx_history.get(id))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn ping_reading(&self, host: &str) -> Option<f32> {
        let key = normalize_host_key(host);
        self.ping_ms.get(&key).copied().flatten()
    }

    pub fn ping_series(&self, host: &str) -> &[f32] {
        let key = normalize_host_key(host);
        self.ping_history
            .get(&key)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

fn normalize_host_key(host: &str) -> String {
    let h = host.trim();
    if h.is_empty() {
        DEFAULT_PING_HOST.to_string()
    } else {
        h.to_ascii_lowercase()
    }
}

pub fn format_speed(mbps: f32) -> (String, &'static str) {
    let mbps = mbps.max(0.0);
    if mbps >= 1000.0 {
        let gbps = mbps / 1000.0;
        if gbps >= 10.0 {
            (format!("{gbps:.0}"), "Gbps")
        } else {
            (format!("{gbps:.1}"), "Gbps")
        }
    } else if mbps < 0.05 {
        ("0.0".into(), "Mbps")
    } else if mbps < 10.0 {
        (format!("{mbps:.1}"), "Mbps")
    } else {
        (format!("{mbps:.0}"), "Mbps")
    }
}

pub fn format_ping(ms: f32) -> (String, &'static str) {
    let ms = ms.max(0.0);
    if ms >= 1000.0 {
        (format!("{:.1}", ms / 1000.0), "s")
    } else if ms < 1.0 {
        ("<1".into(), "ms")
    } else {
        (format!("{:.0}", ms.round()), "ms")
    }
}

/// Computes an adaptive ceiling in Mbps from rolling throughput samples so idle noise stays low
/// while active transfers remain legible without jittery y-axis pumping.
pub fn adaptive_speed_ceiling(history: &[f32], current: f32) -> f32 {
    let peak = history.iter().copied().fold(current.max(0.0), f32::max);
    let raw = (peak * 1.25).max(1.0);
    // Snap smoothly to clean human-scale tiers to reduce visual pumping
    if raw <= 2.0 {
        2.0
    } else if raw <= 5.0 {
        5.0
    } else if raw <= 10.0 {
        10.0
    } else if raw <= 25.0 {
        25.0
    } else if raw <= 50.0 {
        50.0
    } else if raw <= 100.0 {
        100.0
    } else if raw <= 250.0 {
        250.0
    } else if raw <= 500.0 {
        500.0
    } else if raw <= 1000.0 {
        1000.0
    } else {
        (raw / 500.0).ceil() * 500.0
    }
}

pub fn bytes_delta_to_mbps(delta_bytes: u64, elapsed_secs: f64) -> f32 {
    if elapsed_secs <= 0.0 {
        return 0.0;
    }
    ((delta_bytes as f64 * 8.0) / (elapsed_secs * 1_000_000.0)).max(0.0) as f32
}

struct PrevCounters {
    at: Instant,
    in_octets: u64,
    out_octets: u64,
}

struct RawAdapterRow {
    id: String,
    if_index: u32,
    name: String,
    description: String,
    up: bool,
    hardware: bool,
    link_mbps: u64,
    in_octets: u64,
    out_octets: u64,
}

pub struct NetMonitor {
    prev: HashMap<String, PrevCounters>,
    pub adapters: Vec<NetAdapterInfo>,
    pub primary_adapter_id: Option<String>,
    pub rx_mbps: HashMap<String, Option<f32>>,
    pub tx_mbps: HashMap<String, Option<f32>>,
    pub rx_history: HashMap<String, Vec<f32>>,
    pub tx_history: HashMap<String, Vec<f32>>,
    seq: u64,
}

impl NetMonitor {
    pub fn new() -> Self {
        let mut m = Self {
            prev: HashMap::new(),
            adapters: Vec::new(),
            primary_adapter_id: None,
            rx_mbps: HashMap::new(),
            tx_mbps: HashMap::new(),
            rx_history: HashMap::new(),
            tx_history: HashMap::new(),
            seq: 0,
        };
        m.sample_interfaces();
        m
    }

    pub fn sample_interfaces(&mut self) {
        let now = Instant::now();
        let best_idx = query_best_interface_index();
        let Some(rows) = read_if_table2() else {
            self.primary_adapter_id = None;
            for a in &self.adapters {
                self.rx_mbps.insert(a.id.clone(), None);
                self.tx_mbps.insert(a.id.clone(), None);
            }
            self.seq = self.seq.wrapping_add(1);
            return;
        };

        let mut primary: Option<String> = None;
        let mut fallback_primary: Option<(bool, u64, String)> = None;
        let mut infos = Vec::with_capacity(rows.len());

        for row in &rows {
            if best_idx.is_some_and(|b| b == row.if_index) && row.up {
                primary = Some(row.id.clone());
            }
            if row.up {
                let traffic = row.in_octets.saturating_add(row.out_octets);
                let better = match &fallback_primary {
                    None => true,
                    Some((hw, prev_traffic, _)) => {
                        (row.hardware && !*hw) || (row.hardware == *hw && traffic > *prev_traffic)
                    }
                };
                if better {
                    fallback_primary = Some((row.hardware, traffic, row.id.clone()));
                }
            }

            if !row.up {
                self.rx_mbps.insert(row.id.clone(), None);
                self.tx_mbps.insert(row.id.clone(), None);
                self.prev.remove(&row.id);
            } else if let Some(prev) = self.prev.get(&row.id) {
                let dt = now.duration_since(prev.at).as_secs_f64();
                if dt >= 0.15 {
                    let din = row.in_octets.saturating_sub(prev.in_octets);
                    let dout = row.out_octets.saturating_sub(prev.out_octets);
                    let rx = bytes_delta_to_mbps(din, dt);
                    let tx = bytes_delta_to_mbps(dout, dt);
                    self.rx_mbps.insert(row.id.clone(), Some(rx));
                    self.tx_mbps.insert(row.id.clone(), Some(tx));
                    let rhist = self
                        .rx_history
                        .entry(row.id.clone())
                        .or_insert_with(|| Vec::with_capacity(HISTORY_LEN));
                    push_history(rhist, rx);
                    let thist = self
                        .tx_history
                        .entry(row.id.clone())
                        .or_insert_with(|| Vec::with_capacity(HISTORY_LEN));
                    push_history(thist, tx);
                    self.prev.insert(
                        row.id.clone(),
                        PrevCounters {
                            at: now,
                            in_octets: row.in_octets,
                            out_octets: row.out_octets,
                        },
                    );
                }
            } else {
                self.prev.insert(
                    row.id.clone(),
                    PrevCounters {
                        at: now,
                        in_octets: row.in_octets,
                        out_octets: row.out_octets,
                    },
                );
            }

            infos.push(NetAdapterInfo {
                id: row.id.clone(),
                name: row.name.clone(),
                description: row.description.clone(),
                up: row.up,
                link_mbps: row.link_mbps,
            });
        }

        let resolved_primary = primary.or_else(|| fallback_primary.map(|(_, _, id)| id));
        // Sort primary first, then active adapters, then alphabetically
        infos.sort_by(|a, b| {
            let ap = resolved_primary.as_deref() == Some(a.id.as_str());
            let bp = resolved_primary.as_deref() == Some(b.id.as_str());
            bp.cmp(&ap).then_with(|| b.up.cmp(&a.up)).then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
        });

        self.adapters = infos;
        self.primary_adapter_id = resolved_primary;
        self.seq = self.seq.wrapping_add(1);
    }
}

fn push_history(buf: &mut Vec<f32>, val: f32) {
    if buf.is_empty() {
        buf.resize(HISTORY_LEN, val);
        return;
    }
    if buf.len() >= HISTORY_LEN {
        buf.remove(0);
    }
    buf.push(val);
}

fn wide_slice_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

fn query_best_interface_index() -> Option<u32> {
    let dest = u32::from_ne_bytes([1, 1, 1, 1]);
    let mut best_idx: u32 = 0;
    let status = unsafe { GetBestInterface(dest, &mut best_idx) };
    if status == 0 && best_idx != 0 {
        Some(best_idx)
    } else {
        None
    }
}

fn read_if_table2() -> Option<Vec<RawAdapterRow>> {
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    const IF_TYPE_TUNNEL: u32 = 131;
    const IF_TYPE_PROP_VIRTUAL: u32 = 53;

    unsafe {
        let mut table_ptr: *mut MIB_IF_TABLE2 = null_mut();
        if GetIfTable2(&mut table_ptr) != 0 || table_ptr.is_null() {
            return None;
        }
        let count = (*table_ptr).NumEntries as usize;
        let first: *const MIB_IF_ROW2 = (*table_ptr).Table.as_ptr();
        let rows = std::slice::from_raw_parts(first, count);

        let mut out = Vec::new();
        for row in rows {
            if row.Type == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            let is_hw = (flags & 0x01) != 0;
            let is_filter = (flags & 0x02) != 0;
            if is_filter {
                continue;
            }
            let up = row.OperStatus == IfOperStatusUp;
            let is_vpn = row.Type == IF_TYPE_PROP_VIRTUAL || row.Type == IF_TYPE_TUNNEL;
            if !is_hw && !(is_vpn && up) {
                continue;
            }

            let alias = wide_slice_to_string(&row.Alias);
            let desc = wide_slice_to_string(&row.Description);
            if alias.is_empty() && desc.is_empty() {
                continue;
            }
            // Exclude disconnected virtual pseudo-adapters with generic names when down
            if !is_hw && !up {
                continue;
            }

            let luid_val = row.InterfaceLuid.Value;
            let id = format!("if_{luid_val:016x}");
            let name = if alias.is_empty() {
                desc.clone()
            } else {
                alias
            };
            let link_bps = row.ReceiveLinkSpeed.max(row.TransmitLinkSpeed);
            let link_mbps = if link_bps == u64::MAX {
                0
            } else {
                link_bps / 1_000_000
            };

            out.push(RawAdapterRow {
                id,
                if_index: row.InterfaceIndex,
                name,
                description: desc,
                up,
                hardware: is_hw,
                link_mbps,
                in_octets: row.InOctets,
                out_octets: row.OutOctets,
            });
        }

        FreeMibTable(table_ptr as *const c_void);
        Some(out)
    }
}

// === Native In-Process ICMP Ping (with TCP connect fallback for IPv6-only hosts) ===

pub fn probe_ping_ms(host: &str) -> Option<f32> {
    let host = host.trim();
    if host.is_empty() {
        return None;
    }

    // Parse IPv4 directly or resolve hostname
    let ipv4 = if let Ok(ip) = host.parse::<Ipv4Addr>() {
        Some(ip)
    } else if host.parse::<IpAddr>().is_ok() {
        None
    } else {
        (host, 443u16).to_socket_addrs().ok().and_then(|mut it| {
            it.find_map(|sa| match sa {
                SocketAddr::V4(v4) => Some(*v4.ip()),
                SocketAddr::V6(_) => None,
            })
        })
    };

    if let Some(ip) = ipv4 {
        if let Some(ms) = icmp_echo_ipv4(ip, 1000) {
            return Some(ms);
        }
        return None;
    }

    // IPv6 fallback: lightweight TCP connect timing on port 443
    let addr = (host, 443u16).to_socket_addrs().ok()?.next()?;
    let start = Instant::now();
    TcpStream::connect_timeout(&addr, Duration::from_millis(1000)).ok()?;
    Some((start.elapsed().as_secs_f32() * 1000.0).max(0.1))
}

fn icmp_echo_ipv4(ip: Ipv4Addr, timeout_ms: u32) -> Option<f32> {
    unsafe {
        let handle = IcmpCreateFile();
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return None;
        }
        let payload = b"fastdeck-ping-01";
        let mut reply_buf = [0u64; 32];
        let dest = u32::from_ne_bytes(ip.octets());
        let start = Instant::now();
        let count = IcmpSendEcho(
            handle,
            dest,
            payload.as_ptr() as *const c_void,
            payload.len() as u16,
            null(),
            reply_buf.as_mut_ptr() as *mut c_void,
            (reply_buf.len() * size_of::<u64>()) as u32,
            timeout_ms,
        );
        let elapsed_ms = start.elapsed().as_secs_f32() * 1000.0;
        IcmpCloseHandle(handle);

        if count == 0 {
            return None;
        }
        let reply = &*(reply_buf.as_ptr() as *const ICMP_ECHO_REPLY);
        if reply.Status != IP_SUCCESS {
            return None;
        }
        if reply.RoundTripTime > 0 {
            Some(reply.RoundTripTime as f32)
        } else {
            Some(elapsed_ms.clamp(0.1, 0.9))
        }
    }
}

// === Shared Background Polling (1s throughput, 1.5s ping, demand-gated) ===

static LAST_THROUGHPUT_DEMAND: AtomicU64 = AtomicU64::new(0);
static PING_DEMAND: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Default::default);

fn epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn mark_throughput_needed() {
    LAST_THROUGHPUT_DEMAND.store(epoch_secs(), Ordering::Relaxed);
}

pub fn mark_ping_needed(host: &str) {
    let key = normalize_host_key(host);
    if let Ok(mut map) = PING_DEMAND.lock() {
        map.insert(key, epoch_secs());
    }
}

static SHARED_NET: LazyLock<Mutex<NetSnapshot>> = LazyLock::new(|| {
    mark_throughput_needed();
    let mut mon = NetMonitor::new();
    std::thread::sleep(Duration::from_millis(160));
    mon.sample_interfaces();
    let initial = NetSnapshot {
        seq: mon.seq,
        ping_seq: 0,
        adapters: mon.adapters.clone(),
        primary_adapter_id: mon.primary_adapter_id.clone(),
        rx_mbps: mon.rx_mbps.clone(),
        tx_mbps: mon.tx_mbps.clone(),
        rx_history: mon.rx_history.clone(),
        tx_history: mon.tx_history.clone(),
        ping_ms: HashMap::new(),
        ping_history: HashMap::new(),
    };

    // Thread 1: 1-second interface throughput sampler
    std::thread::spawn(move || {
        let mut last_adapter_refresh = Instant::now();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let active =
                epoch_secs().saturating_sub(LAST_THROUGHPUT_DEMAND.load(Ordering::Relaxed)) <= 10;
            // Refresh adapter list occasionally even when idle so inspector dropdown stays current
            if active || last_adapter_refresh.elapsed() >= Duration::from_secs(10) {
                last_adapter_refresh = Instant::now();
                mon.sample_interfaces();
                if let Ok(mut guard) = SHARED_NET.lock() {
                    guard.seq = mon.seq;
                    guard.adapters = mon.adapters.clone();
                    guard.primary_adapter_id = mon.primary_adapter_id.clone();
                    guard.rx_mbps = mon.rx_mbps.clone();
                    guard.tx_mbps = mon.tx_mbps.clone();
                    guard.rx_history = mon.rx_history.clone();
                    guard.tx_history = mon.tx_history.clone();
                }
            }
        }
    });

    // Thread 2: 1.5-second shared ping prober (only pings actively displayed/configured hosts)
    std::thread::spawn(move || {
        let mut ping_seq = 0u64;
        loop {
            let now = epoch_secs();
            let active_hosts: Vec<String> = PING_DEMAND
                .lock()
                .map(|mut map| {
                    map.retain(|_, ts| now.saturating_sub(*ts) <= 10);
                    map.keys().cloned().collect()
                })
                .unwrap_or_default();

            if active_hosts.is_empty() {
                std::thread::sleep(Duration::from_millis(400));
                continue;
            }

            let cycle_start = Instant::now();
            let mut results = Vec::with_capacity(active_hosts.len());
            for host in active_hosts {
                let reading = probe_ping_ms(&host);
                results.push((host, reading));
            }
            ping_seq = ping_seq.wrapping_add(1);
            if let Ok(mut guard) = SHARED_NET.lock() {
                guard.ping_seq = ping_seq;
                for (host, reading) in results {
                    guard.ping_ms.insert(host.clone(), reading);
                    if let Some(ms) = reading {
                        let hist = guard
                            .ping_history
                            .entry(host)
                            .or_insert_with(|| Vec::with_capacity(HISTORY_LEN));
                        push_history(hist, ms);
                    }
                }
            }

            let spent = cycle_start.elapsed();
            let target = Duration::from_millis(1500);
            if spent < target {
                std::thread::sleep(target - spent);
            }
        }
    });

    Mutex::new(initial)
});

pub fn shared_snapshot() -> NetSnapshot {
    SHARED_NET.lock().unwrap().clone()
}

// === Optional Manual Peak Link Speed Calibration (user-triggered only) ===

#[derive(Clone, Debug)]
pub enum CalibrationState {
    Idle,
    Running,
    Done(f32),
    Error(String),
}

pub fn spawn_speed_calibration(state: Arc<Mutex<CalibrationState>>) {
    {
        let mut s = state.lock().unwrap();
        if matches!(*s, CalibrationState::Running) {
            return;
        }
        *s = CalibrationState::Running;
    }
    std::thread::spawn(move || {
        let res = run_cloudflare_download_probe();
        let mut s = state.lock().unwrap();
        *s = match res {
            Ok(mbps) => CalibrationState::Done(mbps),
            Err(e) => CalibrationState::Error(e),
        };
    });
}

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn run_cloudflare_download_probe() -> Result<f32, String> {
    let ua = wide_null(&format!("FastDeck/{}", env!("CARGO_PKG_VERSION")));
    let host_w = wide_null("speed.cloudflare.com");
    let path_w = wide_null("/__down?bytes=5000000");
    let method_w = wide_null("GET");

    unsafe {
        let session = WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let conn = WinHttpConnect(session, host_w.as_ptr(), 443, 0);
        if conn.is_null() {
            WinHttpCloseHandle(session);
            return Err("Connect failed".into());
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
            return Err("OpenRequest failed".into());
        }

        let _ = WinHttpSetTimeouts(req, 4_000, 4_000, 8_000, 8_000);
        let ok = WinHttpSendRequest(req, null(), 0, null_mut(), 0, 0, 0) != 0
            && WinHttpReceiveResponse(req, null_mut()) != 0;
        if !ok {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return Err("Offline or request timed out".into());
        }

        let mut status: u32 = 0;
        let mut status_len = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as *mut _,
            &mut status_len,
            null_mut(),
        );
        if status != 200 {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return Err(format!("HTTP {status}"));
        }

        let start = Instant::now();
        let mut total_bytes: u64 = 0;
        let mut scratch = vec![0u8; 65_536];
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req, &mut avail) == 0 || avail == 0 {
                break;
            }
            let to_read = (avail as usize).min(scratch.len());
            let mut read_bytes: u32 = 0;
            if WinHttpReadData(
                req,
                scratch.as_mut_ptr() as *mut _,
                to_read as u32,
                &mut read_bytes,
            ) == 0
                || read_bytes == 0
            {
                break;
            }
            total_bytes += read_bytes as u64;
        }
        let elapsed = start.elapsed().as_secs_f64();

        WinHttpCloseHandle(req);
        WinHttpCloseHandle(conn);
        WinHttpCloseHandle(session);

        if total_bytes < 100_000 || elapsed <= 0.005 {
            return Err("Incomplete transfer".into());
        }
        let mbps = bytes_delta_to_mbps(total_bytes, elapsed);
        Ok((mbps.round()).max(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_and_ping_formatting() {
        assert_eq!(format_speed(0.01), ("0.0".into(), "Mbps"));
        assert_eq!(format_speed(2.34), ("2.3".into(), "Mbps"));
        assert_eq!(format_speed(248.6), ("249".into(), "Mbps"));
        assert_eq!(format_speed(1450.0), ("1.5".into(), "Gbps"));
        assert_eq!(format_speed(10200.0), ("10".into(), "Gbps"));
        assert_eq!(format_ping(0.4), ("<1".into(), "ms"));
        assert_eq!(format_ping(18.4), ("18".into(), "ms"));
        assert_eq!(format_ping(1260.0), ("1.3".into(), "s"));
    }

    #[test]
    fn throughput_math_and_adaptive_ceiling() {
        // 12.5 MB in 1 second = 100 Mbps
        let mbps = bytes_delta_to_mbps(12_500_000, 1.0);
        assert!((mbps - 100.0).abs() < 0.01);
        assert_eq!(adaptive_speed_ceiling(&[0.0, 0.2, 0.5], 0.4), 2.0);
        assert_eq!(adaptive_speed_ceiling(&[12.0, 48.0, 35.0], 30.0), 100.0);
        assert_eq!(adaptive_speed_ceiling(&[600.0, 820.0], 700.0), 1500.0);
    }

    #[test]
    fn live_network_interfaces_and_icmp_ping() {
        let mut mon = NetMonitor::new();
        std::thread::sleep(Duration::from_millis(200));
        mon.sample_interfaces();
        assert!(
            !mon.adapters.is_empty(),
            "expected at least one network adapter"
        );
        let primary = mon
            .primary_adapter_id
            .as_ref()
            .expect("expected an active primary adapter");
        assert!(mon.rx_mbps.get(primary).and_then(|v| *v).is_some());
        assert!(mon.tx_mbps.get(primary).and_then(|v| *v).is_some());

        let rtt = probe_ping_ms("1.1.1.1").expect("ICMP echo to 1.1.1.1");
        assert!(rtt > 0.0 && rtt < 1000.0, "unexpected RTT: {rtt}");
    }
}
