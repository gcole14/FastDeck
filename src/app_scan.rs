//! Scans the machine for installed desktop apps (Start Menu shortcuts and
//! registry "App Paths") so the GUI can offer one-click "open app" shortcuts.
//!
//! Scanning runs on a background thread; the UI polls [`installed_apps`].
//! UWP / Store apps are not scanned (no COM shell-folder enumeration).

use std::collections::HashSet;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumKeyExW,
    RegOpenKeyExW, RegQueryValueExW,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSource {
    StartMenu,
    AppPaths,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct InstalledApp {
    pub name: String,
    /// Value to store in `ActionConfig::Open.path` (resolved .exe when known,
    /// otherwise the .lnk path).
    pub path: String,
    pub source: AppSource,
}

// ---------------------------------------------------------------------------
// Cached background accessor
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct AppsSnapshot {
    pub apps: Arc<Vec<InstalledApp>>,
    /// A scan is currently running.
    pub scanning: bool,
    /// At least one scan has completed.
    pub loaded: bool,
}

struct Cache {
    apps: Option<Arc<Vec<InstalledApp>>>,
    scanning: bool,
    loaded: bool,
    started: bool,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache {
    apps: None,
    scanning: false,
    loaded: false,
    started: false,
});

fn spawn_scan(c: &mut Cache) {
    if c.scanning {
        return;
    }
    c.scanning = true;
    c.started = true;
    let _ = std::thread::Builder::new()
        .name("app-scan".into())
        .spawn(|| {
            let apps = std::panic::catch_unwind(scan_installed_apps).unwrap_or_default();
            if let Ok(mut c) = CACHE.lock() {
                c.apps = Some(Arc::new(apps));
                c.scanning = false;
                c.loaded = true;
            }
        });
}

/// Returns the cached result, starting the first scan on demand. Never blocks.
pub fn installed_apps() -> AppsSnapshot {
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if !c.started {
        spawn_scan(&mut c);
    }
    AppsSnapshot {
        apps: c.apps.clone().unwrap_or_default(),
        scanning: c.scanning,
        loaded: c.loaded,
    }
}

/// Starts a fresh scan in the background (no-op if one is running).
pub fn rescan() {
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    spawn_scan(&mut c);
}

// ---------------------------------------------------------------------------
// Scanning
// ---------------------------------------------------------------------------

pub fn scan_installed_apps() -> Vec<InstalledApp> {
    let mut found = Vec::new();
    for var in ["ProgramData", "APPDATA"] {
        if let Some(base) = std::env::var_os(var) {
            let root = PathBuf::from(base)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs");
            walk_start_menu(&root, 0, &mut found);
        }
    }
    scan_app_paths(&mut found);
    finalize(found)
}

fn walk_start_menu(dir: &Path, depth: usize, out: &mut Vec<InstalledApp>) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            walk_start_menu(&path, depth + 1, out);
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
        if !is_lnk {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if is_junk_name(name) {
            continue;
        }
        let lnk = path.to_string_lossy().into_owned();
        let target = std::fs::read(&path)
            .ok()
            .and_then(|b| parse_lnk_target(&b))
            .map(|t| expand_env(&t));
        let final_path = match target {
            Some(t) => {
                if !t.to_ascii_lowercase().ends_with(".exe") || is_junk_exe(&t) {
                    continue; // folder, document, script, uninstaller...
                }
                t
            }
            None => lnk,
        };
        out.push(InstalledApp {
            name: name.trim().to_string(),
            path: final_path,
            source: AppSource::StartMenu,
        });
    }
}

fn scan_app_paths(out: &mut Vec<InstalledApp>) {
    const SUB: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths";
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        unsafe {
            let mut hkey: HKEY = null_mut();
            let sub = wide_null(SUB);
            if RegOpenKeyExW(root, sub.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                continue;
            }
            let mut i = 0u32;
            loop {
                let mut buf = [0u16; 512];
                let mut len = buf.len() as u32;
                let rc = RegEnumKeyExW(
                    hkey,
                    i,
                    buf.as_mut_ptr(),
                    &mut len,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                );
                i += 1;
                if rc == 234 {
                    continue; // ERROR_MORE_DATA: skip oversize name
                }
                if rc != 0 {
                    break;
                }
                let key_name = OsString::from_wide(&buf[..len as usize])
                    .to_string_lossy()
                    .into_owned();
                if !key_name.to_ascii_lowercase().ends_with(".exe") {
                    continue;
                }
                let full = format!("{SUB}\\{key_name}");
                let Some(raw) = read_default_string(root, &full) else {
                    continue;
                };
                let exe = expand_env(raw.trim().trim_matches('"'));
                if is_junk_exe(&exe) || exe.to_ascii_lowercase().contains("\\windowsapps\\") {
                    continue;
                }
                let stem = key_name.trim_end_matches(".exe").trim_end_matches(".EXE");
                if stem.is_empty() || is_junk_name(stem) {
                    continue;
                }
                out.push(InstalledApp {
                    name: prettify(stem),
                    path: exe,
                    source: AppSource::AppPaths,
                });
            }
            RegCloseKey(hkey);
        }
    }
}

fn read_default_string(root: HKEY, subkey: &str) -> Option<String> {
    unsafe {
        let mut hkey: HKEY = null_mut();
        let sub = wide_null(subkey);
        if RegOpenKeyExW(root, sub.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut ty = 0u32;
        let mut bytes = 0u32;
        let mut ok = RegQueryValueExW(hkey, null(), null_mut(), &mut ty, null_mut(), &mut bytes);
        let mut buf = vec![0u16; 1];
        if ok == 0 && bytes > 0 && bytes <= 8192 {
            buf = vec![0u16; (bytes as usize).div_ceil(2) + 1];
            ok = RegQueryValueExW(
                hkey,
                null(),
                null_mut(),
                &mut ty,
                buf.as_mut_ptr() as *mut u8,
                &mut bytes,
            );
        } else {
            ok = 1;
        }
        RegCloseKey(hkey);
        if ok != 0 {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = OsString::from_wide(&buf[..len]).to_string_lossy().into_owned();
        (!s.trim().is_empty()).then_some(s)
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

// ---------------------------------------------------------------------------
// Pure helpers (unit-tested)
// ---------------------------------------------------------------------------

const JUNK_WORDS: &[&str] = &[
    "uninstall",
    "uninst",
    "readme",
    "read me",
    "help",
    "documentation",
    "website",
    "web site",
    "release notes",
    "changelog",
    "license",
    "user guide",
    "manual",
    "faq",
    "getting started",
    "what's new",
    "whats new",
    "visit ",
    "online ",
    "support",
    "repair",
];

pub(crate) fn is_junk_name(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n.is_empty() || JUNK_WORDS.iter().any(|w| n.contains(w))
}

/// Uninstallers, installers and updaters are never useful launch targets.
pub(crate) fn is_junk_exe(path: &str) -> bool {
    let file = path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    file.starts_with("unins")
        || file.contains("uninstall")
        || file.starts_with("setup")
        || file == "msiexec.exe"
        || file == "update.exe"
}

fn prettify(stem: &str) -> String {
    let mut c = stem.chars();
    match c.next() {
        Some(f) => format!("{}{}", f.to_uppercase(), c.as_str()),
        None => String::new(),
    }
}

fn expand_env(input: &str) -> String {
    let mut out = String::new();
    let mut rest = input;
    while let Some(s) = rest.find('%') {
        out.push_str(&rest[..s]);
        let after = &rest[s + 1..];
        match after.find('%') {
            Some(e) => {
                match std::env::var(&after[..e]) {
                    Ok(v) if !after[..e].is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(&after[..e]);
                        out.push('%');
                    }
                }
                rest = &after[e + 1..];
            }
            None => {
                out.push('%');
                rest = after;
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Drops missing files, dedupes by display name and resolved exe (case-insensitive,
/// first occurrence wins so Start Menu entries beat App Paths), sorts by name.
pub(crate) fn dedupe_and_sort(apps: Vec<InstalledApp>) -> Vec<InstalledApp> {
    let mut names = HashSet::new();
    let mut paths = HashSet::new();
    let mut out = Vec::new();
    for a in apps {
        let nk = a.name.trim().to_ascii_lowercase();
        let pk = a.path.trim().to_ascii_lowercase();
        if nk.is_empty() || pk.is_empty() || names.contains(&nk) || paths.contains(&pk) {
            continue;
        }
        names.insert(nk);
        paths.insert(pk);
        out.push(a);
    }
    out.sort_by_key(|a| a.name.to_ascii_lowercase());
    out
}

fn finalize(apps: Vec<InstalledApp>) -> Vec<InstalledApp> {
    dedupe_and_sort(apps.into_iter().filter(|a| Path::new(&a.path).exists()).collect())
}

/// Extracts the local target path from a `.lnk` file (MS-SHLLINK LinkInfo block).
/// Returns None for shortcuts without a LinkInfo local path (e.g. MSI-advertised).
pub(crate) fn parse_lnk_target(b: &[u8]) -> Option<String> {
    let u16_at = |o: usize| b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]));
    let u32_at = |o: usize| {
        b.get(o..o + 4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    if u32_at(0)? != 0x4C {
        return None;
    }
    let flags = u32_at(0x14)?;
    let mut off = 0x4C;
    if flags & 1 != 0 {
        off += 2 + u16_at(off)? as usize;
    }
    if flags & 2 == 0 {
        return None;
    }
    let base = off;
    let info_size = u32_at(base)? as usize;
    let header_size = u32_at(base + 4)? as usize;
    let info_flags = u32_at(base + 8)?;
    if info_flags & 1 == 0 || base + info_size > b.len() {
        return None;
    }
    let read_ansi = |o: usize| -> Option<String> {
        let s = b.get(base + o..base + info_size)?;
        let end = s.iter().position(|&c| c == 0)?;
        Some(String::from_utf8_lossy(&s[..end]).into_owned())
    };
    let read_wide = |o: usize| -> Option<String> {
        let s = b.get(base + o..base + info_size)?;
        let v: Vec<u16> = s
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect();
        Some(String::from_utf16_lossy(&v))
    };
    let (local, suffix) = if header_size >= 0x24 {
        let lo = u32_at(base + 0x1C)? as usize;
        let so = u32_at(base + 0x20)? as usize;
        (read_wide(lo)?, if so != 0 { read_wide(so)? } else { String::new() })
    } else {
        let lo = u32_at(base + 0x10)? as usize;
        let so = u32_at(base + 0x18)? as usize;
        (read_ansi(lo)?, if so != 0 { read_ansi(so)? } else { String::new() })
    };
    let full = format!("{local}{suffix}");
    (!full.trim().is_empty()).then_some(full)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, path: &str, source: AppSource) -> InstalledApp {
        InstalledApp {
            name: name.into(),
            path: path.into(),
            source,
        }
    }

    #[test]
    fn junk_names() {
        for n in ["Uninstall Foo", "Foo README", "Foo Help", "Foo Website", "Release Notes"] {
            assert!(is_junk_name(n), "{n}");
        }
        for n in ["Notepad", "Visual Studio Code", "Discord"] {
            assert!(!is_junk_name(n), "{n}");
        }
        assert!(is_junk_exe("C:\\x\\unins000.exe"));
        assert!(!is_junk_exe("C:\\x\\code.exe"));
    }

    #[test]
    fn dedupes_by_name_and_path() {
        let v = dedupe_and_sort(vec![
            app("Zed", "C:\\a\\zed.exe", AppSource::StartMenu),
            app("alpha", "C:\\a\\alpha.exe", AppSource::StartMenu),
            app("ALPHA", "C:\\b\\alpha2.exe", AppSource::AppPaths),
            app("Other", "c:\\A\\ZED.exe", AppSource::AppPaths),
        ]);
        let names: Vec<_> = v.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["alpha", "Zed"]);
    }

    #[test]
    fn env_expansion() {
        unsafe { std::env::set_var("FD_TEST_X", "C:\\X") };
        assert_eq!(expand_env("%FD_TEST_X%\\a.exe"), "C:\\X\\a.exe");
        assert_eq!(expand_env("%NOPE_NOPE%\\a"), "%NOPE_NOPE%\\a");
    }

    #[test]
    fn lnk_garbage_is_none() {
        assert!(parse_lnk_target(&[1, 2, 3]).is_none());
    }

    #[test]
    fn scans_this_machine() {
        let apps = scan_installed_apps();
        println!("app_scan: found {} apps", apps.len());
        for a in apps.iter().take(15) {
            println!("  {} -> {} ({:?})", a.name, a.path, a.source);
        }
        let lnk = apps.iter().filter(|a| a.path.to_lowercase().ends_with(".lnk")).count();
        println!("  unresolved .lnk entries: {lnk}");
    }
}
