use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Write};
use std::mem::zeroed;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::Value;
use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows_sys::Win32::Networking::WinHttp::{
    URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
    WINHTTP_FLAG_SECURE, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect,
    WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_OWNER: &str = "gcole14";
pub const REPO_NAME: &str = "FastDeck";
pub const REPO_URL: &str = "https://github.com/gcole14/FastDeck";

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag: String,
    pub html_url: String,
    pub download_url: String,
    pub notes: String,
    pub asset_size: u64,
}

#[derive(Debug, Clone)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate { latest: String },
    Available(ReleaseInfo),
    Downloading { version: String, progress: f32 },
    Installing { version: String },
    Error(String),
}

/// Cleans up leftover `fastdeck.exe.old` from a previous in-app self-update.
pub fn cleanup_old_exe() {
    if let Ok(exe) = std::env::current_exe() {
        let old = old_exe_path(&exe);
        if old.exists() {
            let _ = fs::remove_file(old);
        }
    }
}

/// Called when launched with `--post-update <old_pid>` after replacing the executable.
/// Waits briefly for the old process to exit and release the single-instance mutex + USB HID handle.
pub fn wait_for_old_process(old_pid: u32) {
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, old_pid);
        if !h.is_null() {
            let _ = WaitForSingleObject(h, 6000) == WAIT_OBJECT_0;
            CloseHandle(h);
        } else {
            thread::sleep(Duration::from_millis(500));
        }
    }
    cleanup_old_exe();
}

fn old_exe_path(exe: &PathBuf) -> PathBuf {
    let mut s = exe.as_os_str().to_os_string();
    s.push(".old");
    PathBuf::from(s)
}

fn new_exe_path(exe: &PathBuf) -> PathBuf {
    let mut s = exe.as_os_str().to_os_string();
    s.push(".new");
    PathBuf::from(s)
}

pub fn spawn_check_for_updates(state: Arc<Mutex<UpdateStatus>>) {
    {
        let mut s = state.lock().unwrap();
        if matches!(
            *s,
            UpdateStatus::Checking
                | UpdateStatus::Downloading { .. }
                | UpdateStatus::Installing { .. }
        ) {
            return;
        }
        *s = UpdateStatus::Checking;
    }

    thread::spawn(move || {
        let result = check_latest_release();
        let mut s = state.lock().unwrap();
        match result {
            Ok(Some(info)) => {
                if is_newer_version(&info.version, CURRENT_VERSION) {
                    *s = UpdateStatus::Available(info);
                } else {
                    *s = UpdateStatus::UpToDate {
                        latest: info.version,
                    };
                }
            }
            Ok(None) => {
                *s = UpdateStatus::UpToDate {
                    latest: CURRENT_VERSION.to_string(),
                };
            }
            Err(e) => {
                *s = UpdateStatus::Error(e);
            }
        }
    });
}

pub fn spawn_download_and_install(
    info: ReleaseInfo,
    state: Arc<Mutex<UpdateStatus>>,
    on_ready_to_exit: impl FnOnce() + Send + 'static,
) {
    {
        let mut s = state.lock().unwrap();
        *s = UpdateStatus::Downloading {
            version: info.version.clone(),
            progress: 0.0,
        };
    }

    thread::spawn(move || {
        let version = info.version.clone();
        let res = perform_self_update(&info, &state);
        match res {
            Ok(()) => {
                on_ready_to_exit();
            }
            Err(e) => {
                let mut s = state.lock().unwrap();
                *s = UpdateStatus::Error(format!("Update to v{version} failed: {e}"));
            }
        }
    });
}

pub fn check_latest_release() -> Result<Option<ReleaseInfo>, String> {
    let url = format!(
        "https://api.github.com/repos/{REPO_OWNER}/{REPO_NAME}/releases/latest"
    );
    let (status, body) = winhttp_get_bytes(&url, true, None)?;
    if status == 404 {
        // No releases published yet
        return Ok(None);
    }
    if status != 200 {
        return Err(format!("GitHub API returned HTTP {status}"));
    }

    let json: Value = serde_json::from_slice(&body)
        .map_err(|e| format!("Failed parsing GitHub release JSON: {e}"))?;

    let tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Release missing tag_name".to_string())?
        .to_string();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let html_url = json
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or(REPO_URL)
        .to_string();
    let notes = json
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let assets = json
        .get("assets")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    // Find fastdeck.exe (case-insensitive) or any .exe asset
    let asset = assets
        .iter()
        .find(|a| {
            a.get("name")
                .and_then(|n| n.as_str())
                .map(|n| n.eq_ignore_ascii_case("fastdeck.exe"))
                .unwrap_or(false)
        })
        .or_else(|| {
            assets.iter().find(|a| {
                a.get("name")
                    .and_then(|n| n.as_str())
                    .map(|n| n.to_ascii_lowercase().ends_with(".exe"))
                    .unwrap_or(false)
            })
        });

    let Some(asset) = asset else {
        return Ok(None);
    };

    let download_url = asset
        .get("browser_download_url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Release asset missing browser_download_url".to_string())?
        .to_string();
    let asset_size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);

    Ok(Some(ReleaseInfo {
        version,
        tag,
        html_url,
        download_url,
        notes,
        asset_size,
    }))
}

fn perform_self_update(
    info: &ReleaseInfo,
    state: &Arc<Mutex<UpdateStatus>>,
) -> Result<(), String> {
    let exe_path = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let new_path = new_exe_path(&exe_path);
    let old_path = old_exe_path(&exe_path);

    let progress_state = Arc::clone(state);
    let ver = info.version.clone();
    let expected = info.asset_size;

    let (status, bytes) = winhttp_get_bytes(
        &info.download_url,
        false,
        Some(Box::new(move |downloaded, total| {
            let denom = if total > 0 { total } else { expected };
            let pct = if denom > 0 {
                (downloaded as f32 / denom as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if let Ok(mut guard) = progress_state.lock() {
                *guard = UpdateStatus::Downloading {
                    version: ver.clone(),
                    progress: pct,
                };
            }
        })),
    )?;

    if status != 200 {
        return Err(format!("Asset download returned HTTP {status}"));
    }

    // Validate Windows PE header ("MZ") and reasonable size (> 100 KB)
    if bytes.len() < 100_000 || bytes.get(0..2) != Some(b"MZ") {
        return Err("Downloaded file is not a valid Windows executable".into());
    }

    {
        let mut s = state.lock().unwrap();
        *s = UpdateStatus::Installing {
            version: info.version.clone(),
        };
    }

    // Write new binary next to current exe
    {
        let mut f = File::create(&new_path).map_err(|e| format!("create temp exe: {e}"))?;
        f.write_all(&bytes)
            .map_err(|e| format!("write temp exe: {e}"))?;
        f.sync_all().map_err(|e| format!("flush temp exe: {e}"))?;
    }

    // Atomic Windows self-replace: rename running exe -> .old, rename .new -> exe
    if old_path.exists() {
        let _ = fs::remove_file(&old_path);
    }
    if let Err(e) = fs::rename(&exe_path, &old_path) {
        let _ = fs::remove_file(&new_path);
        return Err(format!("rename running exe failed: {e}"));
    }
    if let Err(e) = fs::rename(&new_path, &exe_path) {
        // Roll back!
        let _ = fs::rename(&old_path, &exe_path);
        let _ = fs::remove_file(&new_path);
        return Err(format!("activate new exe failed: {e}"));
    }

    // Spawn updated binary passing our current PID so it waits for us to release mutex & HID
    let my_pid = std::process::id().to_string();
    Command::new(&exe_path)
        .args(["--post-update", &my_pid])
        .spawn()
        .map_err(|e| format!("relaunch failed: {e}"))?;

    Ok(())
}

pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    parse_semver(candidate) > parse_semver(current)
}

fn parse_semver(s: &str) -> (u64, u64, u64) {
    let clean = s
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('-')
        .next()
        .unwrap_or("");
    let mut parts = clean.split('.');
    let major = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (major, minor, patch)
}

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

type ProgressCb = Box<dyn FnMut(u64, u64)>;

pub(crate) fn winhttp_get_bytes(
    url: &str,
    is_github_api: bool,
    mut on_progress: Option<ProgressCb>,
) -> Result<(u32, Vec<u8>), String> {
    let url_wide = wide_null(url);

    let mut host_buf = [0u16; 256];
    let mut path_buf = vec![0u16; 4096];
    let mut extra_buf = vec![0u16; 8192];
    let mut comps: URL_COMPONENTS = unsafe { zeroed() };
    comps.dwStructSize = std::mem::size_of::<URL_COMPONENTS>() as u32;
    comps.lpszHostName = host_buf.as_mut_ptr();
    comps.dwHostNameLength = host_buf.len() as u32;
    comps.lpszUrlPath = path_buf.as_mut_ptr();
    comps.dwUrlPathLength = path_buf.len() as u32;
    // Signed download links carry their credentials in the query string.
    comps.lpszExtraInfo = extra_buf.as_mut_ptr();
    comps.dwExtraInfoLength = extra_buf.len() as u32;

    unsafe {
        if WinHttpCrackUrl(
            url_wide.as_ptr(),
            (url_wide.len() - 1) as u32,
            0,
            &mut comps,
        ) == 0
        {
            return Err(format!("WinHttpCrackUrl failed: {}", io::Error::last_os_error()));
        }
        let mut request_path: Vec<u16> = path_buf[..comps.dwUrlPathLength as usize].to_vec();
        request_path.extend_from_slice(&extra_buf[..comps.dwExtraInfoLength as usize]);
        request_path.push(0);

        let ua = wide_null(&format!("FastDeck/{CURRENT_VERSION}"));
        let session = WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        );
        if session.is_null() {
            return Err(format!("WinHttpOpen failed: {}", io::Error::last_os_error()));
        }

        let conn = WinHttpConnect(session, host_buf.as_ptr(), comps.nPort, 0);
        if conn.is_null() {
            WinHttpCloseHandle(session);
            return Err(format!("WinHttpConnect failed: {}", io::Error::last_os_error()));
        }

        let method = wide_null("GET");
        let flags = if comps.nPort == 443 || url.starts_with("https://") {
            WINHTTP_FLAG_SECURE
        } else {
            0
        };
        let req = WinHttpOpenRequest(
            conn,
            method.as_ptr(),
            request_path.as_ptr(),
            null(),
            null(),
            null(),
            flags,
        );
        if req.is_null() {
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return Err(format!(
                "WinHttpOpenRequest failed: {}",
                io::Error::last_os_error()
            ));
        }

        if is_github_api {
            let hdr = wide_null("Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n");
            WinHttpAddRequestHeaders(
                req,
                hdr.as_ptr(),
                (hdr.len() - 1) as u32,
                WINHTTP_ADDREQ_FLAG_ADD,
            );
        }

        if WinHttpSendRequest(req, null(), 0, null_mut(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(req, null_mut()) == 0
        {
            let err = io::Error::last_os_error();
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return Err(format!("HTTP request failed: {err}"));
        }

        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status_code as *mut u32 as *mut _,
            &mut status_len,
            null_mut(),
        );

        let mut content_len: u32 = 0;
        let mut cl_len = std::mem::size_of::<u32>() as u32;
        let has_cl = WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut content_len as *mut u32 as *mut _,
            &mut cl_len,
            null_mut(),
        ) != 0;
        let total_expected = if has_cl { content_len as u64 } else { 0 };

        let mut body = Vec::with_capacity((total_expected as usize).min(16 * 1024 * 1024));
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req, &mut avail) == 0 {
                let err = io::Error::last_os_error();
                WinHttpCloseHandle(req);
                WinHttpCloseHandle(conn);
                WinHttpCloseHandle(session);
                return Err(format!("WinHttpQueryDataAvailable failed: {err}"));
            }
            if avail == 0 {
                break;
            }
            let chunk_size = (avail as usize).min(65536);
            let old_len = body.len();
            body.resize(old_len + chunk_size, 0);
            let mut read_bytes: u32 = 0;
            if WinHttpReadData(
                req,
                body[old_len..].as_mut_ptr() as *mut _,
                chunk_size as u32,
                &mut read_bytes,
            ) == 0
            {
                let err = io::Error::last_os_error();
                WinHttpCloseHandle(req);
                WinHttpCloseHandle(conn);
                WinHttpCloseHandle(session);
                return Err(format!("WinHttpReadData failed: {err}"));
            }
            body.truncate(old_len + read_bytes as usize);
            if let Some(ref mut cb) = on_progress {
                cb(body.len() as u64, total_expected);
            }
        }

        WinHttpCloseHandle(req);
        WinHttpCloseHandle(conn);
        WinHttpCloseHandle(session);
        Ok((status_code, body))
    }
}
