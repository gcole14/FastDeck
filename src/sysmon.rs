use std::collections::HashMap;
use std::ffi::{OsStr, c_void};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_ADAPTER, D3DKMT_QUERYSTATISTICS_NODE,
    D3DKMT_QUERYSTATISTICS_TYPE, D3DKMTQueryStatistics,
};
use windows_sys::Win32::Foundation::{FILETIME, FreeLibrary, HMODULE, LUID};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_MORE_DATA, PdhAddEnglishCounterW,
    PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{
    GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetSystemTimes};

pub const HISTORY_LEN: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GpuInfo {
    pub id: String,
    pub name: String,
    pub vendor: String,
}

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct SysSnapshot {
    pub seq: u64,
    pub sampled_at: Option<Instant>,
    pub cpu_pct: Option<f32>,
    pub cpu_history: Vec<f32>,
    pub ram_pct: Option<f32>,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_history: Vec<f32>,
    pub gpus: Vec<GpuInfo>,
    pub gpu_pct: HashMap<String, Option<f32>>,
    pub gpu_history: HashMap<String, Vec<f32>>,
}

impl SysSnapshot {
    pub fn resolve_gpu_id<'a>(&'a self, selected: Option<&'a str>) -> Option<&'a str> {
        match selected.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => self
                .gpus
                .iter()
                .find(|g| g.id.eq_ignore_ascii_case(id))
                .map(|g| g.id.as_str()),
            None => self.gpus.first().map(|g| g.id.as_str()),
        }
    }

    pub fn gpu_reading(&self, selected: Option<&str>) -> Option<f32> {
        let id = self.resolve_gpu_id(selected)?;
        self.gpu_pct.get(id).copied().flatten()
    }
}

pub struct SysMonitor {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    pub cpu_pct: Option<f32>,
    pub cpu_history: Vec<f32>,
    pub ram_pct: Option<f32>,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_history: Vec<f32>,
    pub gpus: Vec<GpuInfo>,
    pub gpu_pct: HashMap<String, Option<f32>>,
    pub gpu_history: HashMap<String, Vec<f32>>,
    gpu_kmt: Option<GpuKmtMonitor>,
    gpu_pdh: Option<GpuPdhMonitor>,
    seq: u64,
}

impl SysMonitor {
    pub fn new() -> Self {
        let gpus = enumerate_dxgi_gpus();
        let gpu_kmt = GpuKmtMonitor::open(&gpus);
        // PDH per-process counters are only a fallback when the kernel query is unavailable.
        let gpu_pdh = if gpu_kmt.is_none() {
            GpuPdhMonitor::open()
        } else {
            None
        };
        let mut s = Self {
            prev_idle: 0,
            prev_kernel: 0,
            prev_user: 0,
            cpu_pct: None,
            cpu_history: Vec::with_capacity(HISTORY_LEN),
            ram_pct: None,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            ram_history: Vec::with_capacity(HISTORY_LEN),
            gpus,
            gpu_pct: HashMap::new(),
            gpu_history: HashMap::new(),
            gpu_kmt,
            gpu_pdh,
            seq: 0,
        };
        s.sample_internal(true);
        s
    }

    pub fn sample(&mut self) {
        self.sample_internal(true);
    }

    fn sample_internal(&mut self, poll_gpu: bool) {
        // 1. System-wide CPU utilization across all cores via GetSystemTimes
        unsafe {
            let mut idle: FILETIME = zeroed();
            let mut kernel: FILETIME = zeroed();
            let mut user: FILETIME = zeroed();
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                let i = ft_to_u64(idle);
                let k = ft_to_u64(kernel);
                let u = ft_to_u64(user);

                if self.prev_kernel != 0 {
                    let di = i.saturating_sub(self.prev_idle);
                    let dk = k.saturating_sub(self.prev_kernel);
                    let du = u.saturating_sub(self.prev_user);
                    let total = dk.saturating_add(du);
                    if total > 0 {
                        let busy = total.saturating_sub(di);
                        let pct = ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
                        self.cpu_pct = Some(pct);
                        push_history(&mut self.cpu_history, pct);
                    }
                }
                self.prev_idle = i;
                self.prev_kernel = k;
                self.prev_user = u;
            } else {
                self.cpu_pct = None;
            }

            // 2. Physical RAM utilization calculated from total and available physical memory
            let mut mem: MEMORYSTATUSEX = zeroed();
            mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut mem) != 0 && mem.ullTotalPhys > 0 {
                let total = mem.ullTotalPhys as f64;
                let avail = (mem.ullAvailPhys as f64).min(total);
                let used = total - avail;
                let pct = ((used / total) * 100.0).clamp(0.0, 100.0) as f32;
                self.ram_pct = Some(pct);
                self.ram_total_gb = (total / (1024.0 * 1024.0 * 1024.0)) as f32;
                self.ram_used_gb = (used / (1024.0 * 1024.0 * 1024.0)) as f32;
                push_history(&mut self.ram_history, pct);
            } else {
                self.ram_pct = None;
            }
        }

        // 3. Multi-GPU utilization: kernel adapter-node busy time (matches Task Manager),
        //    falling back to Windows PDH GPU Engine counters.
        if poll_gpu {
            if let Some(ref mut kmt) = self.gpu_kmt {
                let map = kmt.collect();
                for gpu in &self.gpus {
                    if let Some(val) = map.get(&gpu.id).copied() {
                        self.gpu_pct.insert(gpu.id.clone(), Some(val));
                        let hist = self
                            .gpu_history
                            .entry(gpu.id.clone())
                            .or_insert_with(|| Vec::with_capacity(HISTORY_LEN));
                        push_history(hist, val);
                    }
                }
            } else if let Some(ref mut pdh) = self.gpu_pdh {
                match pdh.collect() {
                    PdhCollectState::Priming => {}
                    PdhCollectState::Ready(map) => {
                        if self.gpus.is_empty() && !map.is_empty() {
                            let mut ids: Vec<String> = map.keys().cloned().collect();
                            ids.sort();
                            self.gpus = ids
                                .into_iter()
                                .enumerate()
                                .map(|(idx, id)| GpuInfo {
                                    id,
                                    name: format!("GPU {}", idx + 1),
                                    vendor: "GPU".into(),
                                })
                                .collect();
                        }
                        for gpu in &self.gpus {
                            let val = map.get(&gpu.id).copied().unwrap_or(0.0).clamp(0.0, 100.0);
                            self.gpu_pct.insert(gpu.id.clone(), Some(val));
                            let hist = self
                                .gpu_history
                                .entry(gpu.id.clone())
                                .or_insert_with(|| Vec::with_capacity(HISTORY_LEN));
                            push_history(hist, val);
                        }
                    }
                    PdhCollectState::Unavailable => {
                        for gpu in &self.gpus {
                            self.gpu_pct.insert(gpu.id.clone(), None);
                        }
                    }
                }
            } else {
                for gpu in &self.gpus {
                    self.gpu_pct.insert(gpu.id.clone(), None);
                }
            }
        }

        self.seq = self.seq.wrapping_add(1);
    }

    pub fn snapshot(&self) -> SysSnapshot {
        SysSnapshot {
            seq: self.seq,
            sampled_at: Some(Instant::now()),
            cpu_pct: self.cpu_pct,
            cpu_history: self.cpu_history.clone(),
            ram_pct: self.ram_pct,
            ram_used_gb: self.ram_used_gb,
            ram_total_gb: self.ram_total_gb,
            ram_history: self.ram_history.clone(),
            gpus: self.gpus.clone(),
            gpu_pct: self.gpu_pct.clone(),
            gpu_history: self.gpu_history.clone(),
        }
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

// === Shared 1-second hardware polling daemon (shared across all widget instances) ===

static LAST_GPU_DEMAND_EPOCH: AtomicU64 = AtomicU64::new(0);

fn epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn mark_gpu_needed() {
    LAST_GPU_DEMAND_EPOCH.store(epoch_secs(), Ordering::Relaxed);
}

static SHARED_SYS: LazyLock<Mutex<SysSnapshot>> = LazyLock::new(|| {
    mark_gpu_needed();
    let mut mon = SysMonitor::new();
    // Brief warm-up so CPU delta & PDH GPU counters have a real second sample quickly.
    std::thread::sleep(Duration::from_millis(120));
    mon.sample_internal(true);
    let initial = mon.snapshot();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let gpu_active =
                epoch_secs().saturating_sub(LAST_GPU_DEMAND_EPOCH.load(Ordering::Relaxed)) <= 10;
            mon.sample_internal(gpu_active);
            let snap = mon.snapshot();
            if let Ok(mut guard) = SHARED_SYS.lock() {
                *guard = snap;
            }
        }
    });
    Mutex::new(initial)
});

pub fn shared_snapshot() -> SysSnapshot {
    SHARED_SYS.lock().unwrap().clone()
}

// === DXGI Hardware GPU Enumeration (NVIDIA, AMD, Intel) ===

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct DxgiAdapterDesc1 {
    description: [u16; 128],
    vendor_id: u32,
    device_id: u32,
    sub_sys_id: u32,
    revision: u32,
    dedicated_video_memory: usize,
    dedicated_system_memory: usize,
    shared_system_memory: usize,
    adapter_luid_low: u32,
    adapter_luid_high: i32,
    flags: u32,
}

const IID_IDXGI_FACTORY1: Guid = Guid {
    data1: 0x770aae78,
    data2: 0xf26f,
    data3: 0x4dba,
    data4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
};
const DXGI_ADAPTER_FLAG_SOFTWARE: u32 = 2;

fn vendor_label(vendor_id: u32) -> &'static str {
    match vendor_id {
        0x10DE => "NVIDIA",
        0x1002 | 0x1022 => "AMD",
        0x8086 => "Intel",
        _ => "GPU",
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn enumerate_dxgi_gpus() -> Vec<GpuInfo> {
    type CreateDxgiFactory1Fn = unsafe extern "system" fn(*const Guid, *mut *mut c_void) -> i32;
    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
    type EnumAdapters1Fn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    type GetDesc1Fn = unsafe extern "system" fn(*mut c_void, *mut DxgiAdapterDesc1) -> i32;

    let mut found: Vec<(usize, GpuInfo)> = Vec::new();
    let mut seen = HashMap::<String, ()>::new();

    unsafe {
        let dll_w = wide_null("dxgi.dll");
        let hmod: HMODULE = LoadLibraryW(dll_w.as_ptr());
        if hmod.is_null() {
            return Vec::new();
        }
        let proc = GetProcAddress(hmod, b"CreateDXGIFactory1\0".as_ptr());
        let Some(proc_fn) = proc else {
            FreeLibrary(hmod);
            return Vec::new();
        };
        let create_factory: CreateDxgiFactory1Fn = std::mem::transmute(proc_fn);

        let mut factory: *mut c_void = null_mut();
        if create_factory(&IID_IDXGI_FACTORY1, &mut factory) < 0 || factory.is_null() {
            FreeLibrary(hmod);
            return Vec::new();
        }

        let f_vtable = *(factory as *const *const *const c_void);
        let f_release: ReleaseFn = std::mem::transmute(*f_vtable.add(2));
        let enum_adapters1: EnumAdapters1Fn = std::mem::transmute(*f_vtable.add(12));

        let mut idx = 0u32;
        loop {
            let mut adapter: *mut c_void = null_mut();
            let hr = enum_adapters1(factory, idx, &mut adapter);
            if hr < 0 || adapter.is_null() {
                break;
            }
            let a_vtable = *(adapter as *const *const *const c_void);
            let a_release: ReleaseFn = std::mem::transmute(*a_vtable.add(2));
            let get_desc1: GetDesc1Fn = std::mem::transmute(*a_vtable.add(10));

            let mut desc: DxgiAdapterDesc1 = zeroed();
            if get_desc1(adapter, &mut desc) >= 0 && (desc.flags & DXGI_ADAPTER_FLAG_SOFTWARE) == 0
            {
                let id = format!(
                    "luid_0x{:08x}_0x{:08x}",
                    desc.adapter_luid_high as u32, desc.adapter_luid_low
                );
                if seen.insert(id.clone(), ()).is_none() {
                    let len = desc
                        .description
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc.description.len());
                    let name = String::from_utf16_lossy(&desc.description[..len])
                        .trim()
                        .to_string();
                    let name = if name.is_empty() {
                        format!("{} GPU {}", vendor_label(desc.vendor_id), idx + 1)
                    } else {
                        name
                    };
                    found.push((
                        desc.dedicated_video_memory,
                        GpuInfo {
                            id,
                            name,
                            vendor: vendor_label(desc.vendor_id).into(),
                        },
                    ));
                }
            }
            a_release(adapter);
            idx += 1;
        }

        f_release(factory);
        FreeLibrary(hmod);
    }

    // Prefer discrete GPUs with larger dedicated VRAM first as the default Auto GPU.
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, info)| info).collect()
}

// === Kernel adapter-node GPU utilization (same source as Task Manager) ===
//
// Task Manager reads each engine's (node's) adapter-wide busy time via D3DKMTQueryStatistics
// and reports the busiest engine. Summing the per-process PDH "GPU Engine" counters instead
// can wildly overstate load: per-process running time overlaps and also counts work that is
// queued/waiting on a fence (notably with hardware-accelerated GPU scheduling), so the PDH
// sum can sit near 100% while the engine is actually idle.

/// Parses our `luid_0x{high:08x}_0x{low:08x}` GPU id back into a kernel LUID.
fn parse_luid(id: &str) -> Option<LUID> {
    let rest = id.strip_prefix("luid_0x")?;
    let (high, low) = rest.split_once("_0x")?;
    Some(LUID {
        HighPart: u32::from_str_radix(high, 16).ok()? as i32,
        LowPart: u32::from_str_radix(low, 16).ok()?,
    })
}

struct KmtAdapter {
    id: String,
    luid: LUID,
    nodes: u32,
    prev: Option<(Instant, Vec<i64>)>,
}

struct GpuKmtMonitor {
    adapters: Vec<KmtAdapter>,
}

impl GpuKmtMonitor {
    fn open(gpus: &[GpuInfo]) -> Option<Self> {
        let adapters: Vec<KmtAdapter> = gpus
            .iter()
            .filter_map(|g| {
                let luid = parse_luid(&g.id)?;
                let nodes = kmt_node_count(luid)?;
                (nodes > 0).then(|| KmtAdapter {
                    id: g.id.clone(),
                    luid,
                    nodes,
                    prev: None,
                })
            })
            .collect();
        (!adapters.is_empty()).then_some(Self { adapters })
    }

    /// Busiest-engine utilization per adapter since the previous call. An adapter is
    /// absent from the map on its first (priming) sample or if the query fails.
    fn collect(&mut self) -> HashMap<String, f32> {
        let mut out = HashMap::new();
        for a in &mut self.adapters {
            let now = Instant::now();
            let Some(times) = (0..a.nodes)
                .map(|n| kmt_node_running_time(a.luid, n))
                .collect::<Option<Vec<i64>>>()
            else {
                a.prev = None;
                continue;
            };
            if let Some((then, prev)) = a.prev.as_ref() {
                let wall_100ns = now.duration_since(*then).as_nanos() as f64 / 100.0;
                if wall_100ns > 0.0 {
                    let busiest = times
                        .iter()
                        .zip(prev)
                        .map(|(cur, old)| cur.saturating_sub(*old).max(0) as f64 / wall_100ns)
                        .fold(0.0f64, f64::max);
                    out.insert(a.id.clone(), (busiest * 100.0).clamp(0.0, 100.0) as f32);
                }
            }
            a.prev = Some((now, times));
        }
        out
    }
}

fn kmt_query(
    luid: LUID,
    ty: D3DKMT_QUERYSTATISTICS_TYPE,
    node: u32,
) -> Option<D3DKMT_QUERYSTATISTICS> {
    unsafe {
        let mut q: D3DKMT_QUERYSTATISTICS = zeroed();
        q.Type = ty;
        q.AdapterLuid = luid;
        q.Anonymous.QueryNode.NodeId = node;
        (D3DKMTQueryStatistics(&q) >= 0).then_some(q)
    }
}

fn kmt_node_count(luid: LUID) -> Option<u32> {
    let q = kmt_query(luid, D3DKMT_QUERYSTATISTICS_ADAPTER, 0)?;
    Some(unsafe { q.QueryResult.AdapterInformation.NodeCount })
}

fn kmt_node_running_time(luid: LUID, node: u32) -> Option<i64> {
    let q = kmt_query(luid, D3DKMT_QUERYSTATISTICS_NODE, node)?;
    Some(unsafe { q.QueryResult.NodeInformation.GlobalInformation.RunningTime })
}

// === Windows PDH GPU Engine Utilization Monitor (fallback) ===

enum PdhCollectState {
    Priming,
    Ready(HashMap<String, f32>),
    Unavailable,
}

struct GpuPdhMonitor {
    query: isize,
    counter: isize,
    primed: bool,
    buf: Vec<u64>,
}

// SAFETY: GpuPdhMonitor owns its PDH query handle exclusively and is only moved into one thread.
unsafe impl Send for GpuPdhMonitor {}

impl GpuPdhMonitor {
    fn open() -> Option<Self> {
        unsafe {
            let mut query: isize = 0;
            if PdhOpenQueryW(null(), 0, &mut query) != 0 || query == 0 {
                return None;
            }
            let path_w = wide_null(r"\GPU Engine(*)\Utilization Percentage");
            let mut counter: isize = 0;
            if PdhAddEnglishCounterW(query, path_w.as_ptr(), 0, &mut counter) != 0 || counter == 0 {
                PdhCloseQuery(query);
                return None;
            }
            Some(Self {
                query,
                counter,
                primed: false,
                buf: Vec::new(),
            })
        }
    }

    fn collect(&mut self) -> PdhCollectState {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return PdhCollectState::Unavailable;
            }
            if !self.primed {
                self.primed = true;
                return PdhCollectState::Priming;
            }

            let mut buf_size: u32 = 0;
            let mut item_count: u32 = 0;
            let status = PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                null_mut(),
            );
            if status != PDH_MORE_DATA && status != 0 {
                return PdhCollectState::Unavailable;
            }
            if buf_size == 0 || item_count == 0 {
                return PdhCollectState::Ready(HashMap::new());
            }

            let words = (buf_size as usize).div_ceil(size_of::<u64>());
            if self.buf.len() < words {
                self.buf.resize(words, 0);
            }
            let status = PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                self.buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W,
            );
            if status != 0 {
                return PdhCollectState::Unavailable;
            }

            let items = std::slice::from_raw_parts(
                self.buf.as_ptr() as *const PDH_FMT_COUNTERVALUE_ITEM_W,
                item_count as usize,
            );

            let mut entries = Vec::with_capacity(items.len());
            for item in items {
                // PDH_CSTATUS_VALID_DATA (0) or PDH_CSTATUS_NEW_DATA (1)
                if item.FmtValue.CStatus > 1 || item.szName.is_null() {
                    continue;
                }
                let val = item.FmtValue.Anonymous.doubleValue;
                if !val.is_finite() || val < 0.0 {
                    continue;
                }
                let name = wide_ptr_to_string(item.szName);
                entries.push((name, val));
            }
            PdhCollectState::Ready(aggregate_pdh_gpu_entries(&entries))
        }
    }
}

impl Drop for GpuPdhMonitor {
    fn drop(&mut self) {
        if self.query != 0 {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
}

unsafe fn wide_ptr_to_string(ptr: *const u16) -> String {
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 && len < 512 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

/// Parses Windows PDH GPU Engine instance names like:
/// `pid_10192_luid_0x00000000_0x0000EE94_phys_0_eng_0_engtype_3D`
/// and computes per-GPU utilization using Windows Task Manager's engine-max aggregation.
pub fn parse_gpu_instance_name(name: &str) -> Option<(String, String)> {
    let lower = name.to_ascii_lowercase();
    let luid_start = lower.find("luid_")?;
    let rest = &lower[luid_start..];
    let phys_rel = rest.find("_phys_")?;
    let luid = &rest[..phys_rel];
    let engine = &rest[phys_rel + 1..];
    if luid.len() < 10 || engine.is_empty() {
        return None;
    }
    Some((luid.to_string(), engine.to_string()))
}

pub fn aggregate_pdh_gpu_entries(entries: &[(String, f64)]) -> HashMap<String, f32> {
    let mut engine_sums: HashMap<(String, String), f64> = HashMap::new();
    for (name, val) in entries {
        if let Some((luid, engine)) = parse_gpu_instance_name(name) {
            *engine_sums.entry((luid, engine)).or_insert(0.0) += *val;
        }
    }
    let mut per_gpu: HashMap<String, f32> = HashMap::new();
    for ((luid, _engine), sum) in engine_sums {
        let pct = sum.clamp(0.0, 100.0) as f32;
        per_gpu
            .entry(luid)
            .and_modify(|max| *max = max.max(pct))
            .or_insert(pct);
    }
    per_gpu
}

pub fn local_clock_strings() -> (String, String) {
    unsafe {
        let mut st = zeroed();
        GetLocalTime(&mut st);
        let time_str = format!("{:02}:{:02}", st.wHour, st.wMinute);
        let dow = match st.wDayOfWeek {
            0 => "SUN",
            1 => "MON",
            2 => "TUE",
            3 => "WED",
            4 => "THU",
            5 => "FRI",
            6 => "SAT",
            _ => "",
        };
        let sub_str = format!("{} {:02}/{:02}", dow, st.wMonth, st.wDay);
        (time_str, sub_str)
    }
}

pub fn current_process_working_set_mb() -> f64 {
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS = zeroed();
        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) != 0 {
            pmc.WorkingSetSize as f64 / (1024.0 * 1024.0)
        } else {
            0.0
        }
    }
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_instance_parsing_and_aggregation() {
        let entries = vec![
            (
                "pid_100_luid_0x00000000_0x0000EE94_phys_0_eng_0_engtype_3D".to_string(),
                18.5,
            ),
            (
                "pid_200_luid_0x00000000_0x0000EE94_phys_0_eng_0_engtype_3D".to_string(),
                24.0,
            ),
            (
                "pid_100_luid_0x00000000_0x0000EE94_phys_0_eng_1_engtype_Copy".to_string(),
                9.0,
            ),
            (
                "pid_300_luid_0x00000000_0x000125B0_phys_0_eng_0_engtype_3D".to_string(),
                62.5,
            ),
        ];
        let agg = aggregate_pdh_gpu_entries(&entries);
        assert_eq!(agg.get("luid_0x00000000_0x0000ee94"), Some(&42.5));
        assert_eq!(agg.get("luid_0x00000000_0x000125b0"), Some(&62.5));
    }

    #[test]
    fn luid_round_trips_through_gpu_id() {
        let luid = parse_luid("luid_0x00000001_0x0000f927").expect("parse");
        assert_eq!((luid.HighPart, luid.LowPart), (1, 0xf927));
        assert!(parse_luid("pid_1_luid_0x0").is_none());
        assert!(parse_luid("luid_0xzz_0x1").is_none());
    }

    #[test]
    fn kernel_gpu_monitor_reads_dxgi_adapters() {
        let gpus = enumerate_dxgi_gpus();
        let Some(mut kmt) = GpuKmtMonitor::open(&gpus) else {
            return; // No WDDM statistics on this machine (e.g. CI VM).
        };
        assert!(kmt.collect().is_empty(), "first sample only primes");
        std::thread::sleep(Duration::from_millis(250));
        let map = kmt.collect();
        assert!(!map.is_empty());
        assert!(map.values().all(|v| (0.0..=100.0).contains(v)));
    }

    #[test]
    fn live_hardware_monitoring() {
        let mut mon = SysMonitor::new();
        std::thread::sleep(Duration::from_millis(200));
        mon.sample();
        let snap = mon.snapshot();
        let cpu = snap.cpu_pct.expect("CPU reading");
        let ram = snap.ram_pct.expect("RAM reading");
        assert!((0.0..=100.0).contains(&cpu));
        assert!((0.0..=100.0).contains(&ram));
        assert!(snap.ram_total_gb > 0.0);
        assert!(!snap.gpus.is_empty(), "expected at least one DXGI GPU");
        let gpu = snap.gpu_reading(None).expect("GPU reading");
        assert!((0.0..=100.0).contains(&gpu));
    }
}
