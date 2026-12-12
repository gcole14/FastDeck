use std::ffi::{OsStr, OsString};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::ptr::{null, null_mut};

use image::RgbaImage;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE, RECT,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, ReleaseDC,
};
use windows_sys::Win32::Storage::FileSystem::SearchPathW;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_SZ, RegCloseKey,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, CreateMutexW, GetCurrentThreadId, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    TerminateProcess,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_ICON, SHGFI_ICONLOCATION, SHGFI_LARGEICON, SHGetFileInfoW, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, DestroyIcon, FindWindowExW, FindWindowW,
    GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetIconInfo, GetWindow,
    GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    HICON, ICONINFO, IsIconic, IsWindowVisible, PostMessageW, PrivateExtractIconsW, SW_RESTORE,
    SW_SHOW, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow, WM_APP, WS_EX_TOOLWINDOW,
};

pub const WM_FASTDECK_WAKE: u32 = WM_APP + 2;

pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_null() {
                CloseHandle(self.handle);
            }
        }
    }
}

/// Acquires an OS-wide single-instance mutex.
/// Returns `Some(guard)` if we are the primary instance, or `None` if another FastDeck is already running
/// (in which case it wakes the existing instance's window before returning `None`).
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    let name = wide_null("Local\\FastDeckSingleInstanceMutex");
    unsafe {
        let h = CreateMutexW(null(), 1, name.as_ptr());
        if h.is_null() {
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(h);
            // Allow the existing instance to take foreground focus, then wake it
            AllowSetForegroundWindow(u32::MAX);
            let cls = wide_null("FastDeckTrayWindow");
            let hwnd = FindWindowW(cls.as_ptr(), null());
            if !hwnd.is_null() {
                PostMessageW(hwnd, WM_FASTDECK_WAKE, 0, 0);
            }
            return None;
        }
        Some(SingleInstanceGuard { handle: h })
    }
}

/// Returns true if the official Elgato `StreamDeck.exe` process is currently running.
pub fn is_elgato_app_running() -> bool {
    !find_process_ids_by_name("StreamDeck.exe").is_empty()
}

/// Terminates running official Elgato `StreamDeck.exe` processes so they stop competing for USB HID.
pub fn stop_elgato_app() -> usize {
    let pids = find_process_ids_by_name("StreamDeck.exe");
    let mut killed = 0;
    unsafe {
        for pid in pids {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !h.is_null() {
                if TerminateProcess(h, 0) != 0 {
                    killed += 1;
                }
                CloseHandle(h);
            }
        }
    }
    killed
}

fn find_process_ids_by_name(target: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return pids;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = OsString::from_wide(&entry.szExeFile[..len])
                    .to_string_lossy()
                    .into_owned();
                if name.eq_ignore_ascii_case(target) {
                    pids.push(entry.th32ProcessID);
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    pids
}

#[derive(Debug, Clone, Default)]
pub struct ForegroundApp {
    pub exe_name: String,
    pub window_title: String,
    pub pid: u32,
}

/// Returns the executable filename (e.g. `"Discord.exe"`) and window title of the
/// currently focused top-level Windows foreground window.
pub fn get_foreground_app() -> Option<ForegroundApp> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }

        let mut title_buf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
        let window_title = if tlen > 0 {
            OsString::from_wide(&title_buf[..tlen as usize])
                .to_string_lossy()
                .into_owned()
        } else {
            String::new()
        };

        let mut exe_name = String::new();
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !h.is_null() {
            let mut path_buf = [0u16; 1024];
            let mut len = path_buf.len() as u32;
            if QueryFullProcessImageNameW(h, 0, path_buf.as_mut_ptr(), &mut len) != 0 && len > 0 {
                let full = OsString::from_wide(&path_buf[..len as usize])
                    .to_string_lossy()
                    .into_owned();
                if let Some(fname) = Path::new(&full).file_name().and_then(|s| s.to_str()) {
                    exe_name = fname.to_string();
                }
            }
            CloseHandle(h);
        }

        if exe_name.is_empty() {
            return None;
        }
        Some(ForegroundApp {
            exe_name,
            window_title,
            pid,
        })
    }
}

/// Returns a list of currently running process executable names (e.g. `["discord.exe", ...]`).
pub fn list_running_process_names() -> Vec<String> {
    let mut names = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return names;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = OsString::from_wide(&entry.szExeFile[..len])
                    .to_string_lossy()
                    .to_ascii_lowercase();
                if !name.is_empty() {
                    names.push(name);
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    names.sort();
    names.dedup();
    names
}

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Opens a native Windows file picker dialog.
/// `filter_pairs`: pairs of `(label, pattern)` e.g. `[("Images", "*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif")]`.
pub fn pick_file(title: &str, filter_pairs: &[(&str, &str)]) -> Option<String> {
    let mut filter_wide: Vec<u16> = Vec::new();
    for (label, pat) in filter_pairs {
        filter_wide.extend(OsStr::new(label).encode_wide());
        filter_wide.push(0);
        filter_wide.extend(OsStr::new(pat).encode_wide());
        filter_wide.push(0);
    }
    filter_wide.push(0);

    let title_wide = wide_null(title);
    let mut file_buf = vec![0u16; 4096];

    unsafe {
        let mut ofn: OPENFILENAMEW = zeroed();
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.lpstrFilter = filter_wide.as_ptr();
        ofn.lpstrFile = file_buf.as_mut_ptr();
        ofn.nMaxFile = file_buf.len() as u32;
        ofn.lpstrTitle = title_wide.as_ptr();
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

        if GetOpenFileNameW(&mut ofn) != 0 {
            let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let s = OsString::from_wide(&file_buf[..len])
                .to_string_lossy()
                .into_owned();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

pub fn pick_image_file() -> Option<String> {
    pick_file(
        "Select Key Icon Image",
        &[
            ("Image Files (*.png, *.jpg, *.webp, *.bmp, *.gif)", "*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif"),
            ("All Files (*.*)", "*.*"),
        ],
    )
}

pub fn pick_package_file() -> Option<String> {
    pick_file(
        "Install Stream Deck Package",
        &[
            (
                "Stream Deck packages (*.streamDeckIconPack, *.streamDeckProfile, *.streamDeckPlugin, *.zip)",
                "*.streamDeckIconPack;*.streamDeckProfile;*.streamDeckPlugin;*.streamDeckAudio;*.zip",
            ),
            ("All Files (*.*)", "*.*"),
        ],
    )
}

pub fn show_error(title: &str, message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let title = wide_null(title);
    let message = wide_null(message);
    unsafe {
        MessageBoxW(null_mut(), message.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

pub fn pick_app_file() -> Option<String> {
    pick_file(
        "Select Application or File to Open",
        &[
            ("Executables & Scripts (*.exe, *.bat, *.cmd, *.ps1, *.lnk)", "*.exe;*.bat;*.cmd;*.ps1;*.lnk"),
            ("All Files (*.*)", "*.*"),
        ],
    )
}

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "FastDeck";

pub fn is_autostart_enabled() -> bool {
    let subkey = wide_null(RUN_SUBKEY);
    let val_name = wide_null(RUN_VALUE);
    unsafe {
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let mut reg_type = 0u32;
        let mut size = 0u32;
        let exists = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut reg_type,
            null_mut(),
            &mut size,
        ) == 0;
        RegCloseKey(hkey);
        exists
    }
}

pub fn set_autostart_enabled(enable: bool) -> Result<(), String> {
    let subkey = wide_null(RUN_SUBKEY);
    let val_name = wide_null(RUN_VALUE);
    unsafe {
        let mut hkey: HKEY = null_mut();
        let status = RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey);
        if status != 0 {
            return Err(format!("Failed to open HKCU Run registry key (code {status})"));
        }
        let res = if enable {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd = format!("\"{}\" --minimized", exe.display());
            let cmd_wide = wide_null(&cmd);
            let byte_len = (cmd_wide.len() * size_of::<u16>()) as u32;
            let st = RegSetValueExW(
                hkey,
                val_name.as_ptr(),
                0,
                REG_SZ,
                cmd_wide.as_ptr() as *const u8,
                byte_len,
            );
            if st == 0 {
                Ok(())
            } else {
                Err(format!("RegSetValueExW failed (code {st})"))
            }
        } else {
            let _ = RegDeleteValueW(hkey, val_name.as_ptr());
            Ok(())
        };
        RegCloseKey(hkey);
        res
    }
}

/// Immediately unhides, restores, and focuses the current process's main FastDeck GUI window
/// at the Win32 level (needed because winit/eframe pauses `update()` while hidden).
pub fn wake_own_gui_window() {
    let my_pid = std::process::id();
    unsafe {
        let mut hwnd = FindWindowExW(null_mut(), null_mut(), null(), null());
        let mut title_buf = [0u16; 128];
        let mut class_buf = [0u16; 128];
        while !hwnd.is_null() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == my_pid {
                let clen = GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32);
                let cls = if clen > 0 {
                    OsString::from_wide(&class_buf[..clen as usize])
                        .to_string_lossy()
                        .into_owned()
                } else {
                    String::new()
                };
                if cls != "FastDeckTrayWindow" {
                    let tlen =
                        GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
                    let title = if tlen > 0 {
                        OsString::from_wide(&title_buf[..tlen as usize])
                            .to_string_lossy()
                            .into_owned()
                    } else {
                        String::new()
                    };
                    if title.starts_with("FastDeck") {
                        if IsIconic(hwnd) != 0 {
                            ShowWindow(hwnd, SW_RESTORE);
                        } else {
                            ShowWindow(hwnd, SW_SHOW);
                        }
                        SetForegroundWindow(hwnd);
                        return;
                    }
                }
            }
            hwnd = FindWindowExW(null_mut(), hwnd, null(), null());
        }
    }
}

/// Attempts to find an already-running visible or taskbar-minimized window for `path_or_cmd`
/// and bring it to the foreground. Returns `true` if a running app window was focused,
/// or `false` if the app isn't running (or has no visible window, e.g. hidden in tray).
pub fn focus_running_app(path_or_cmd: &str) -> bool {
    let raw = path_or_cmd.trim().trim_matches('"');
    if raw.is_empty() {
        return false;
    }

    let Some(exe_name) = resolve_exe_filename(raw) else {
        return false;
    };

    let pids = find_process_ids_by_name(&exe_name);
    if pids.is_empty() {
        return false;
    }

    // Collect candidate top-level application windows in Z-order (front-most first)
    let mut windows = Vec::new();
    unsafe {
        let mut hwnd = FindWindowExW(null_mut(), null_mut(), null(), null());
        while !hwnd.is_null() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pids.contains(&pid)
                && IsWindowVisible(hwnd) != 0
                && GetWindow(hwnd, GW_OWNER).is_null()
                && GetWindowTextLengthW(hwnd) > 0
            {
                let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if (ex_style & WS_EX_TOOLWINDOW) == 0 {
                    let mut rc: RECT = zeroed();
                    let has_area = GetWindowRect(hwnd, &mut rc) != 0
                        && (rc.right - rc.left) > 40
                        && (rc.bottom - rc.top) > 40;
                    if has_area || IsIconic(hwnd) != 0 {
                        windows.push(hwnd);
                    }
                }
            }
            hwnd = FindWindowExW(null_mut(), hwnd, null(), null());
        }
    }

    if windows.is_empty() {
        return false;
    }

    let fg = unsafe { GetForegroundWindow() };
    // If one of the app's windows is already focused and there are multiple windows,
    // cycle to the next window; otherwise bring the top-most window to front.
    let target = if let Some(pos) = windows.iter().position(|&h| h == fg) {
        if windows.len() > 1 {
            windows[(pos + 1) % windows.len()]
        } else {
            windows[0]
        }
    } else {
        windows[0]
    };

    bring_window_to_front(target);
    true
}

fn resolve_exe_filename(raw: &str) -> Option<String> {
    let resolved = resolve_target_path(raw).unwrap_or_else(|| raw.to_string());
    let lower = resolved.to_ascii_lowercase();

    if lower.ends_with(".exe") {
        return Path::new(&resolved)
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string());
    }

    // For .lnk shortcuts, try resolving their icon/target binary via Shell
    if lower.ends_with(".lnk") {
        if let Some((icon_file, _)) = query_shell_icon_location(&resolved) {
            if icon_file.to_ascii_lowercase().ends_with(".exe") {
                return Path::new(&icon_file)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_string());
            }
        }
    }

    None
}

fn bring_window_to_front(hwnd: windows_sys::Win32::Foundation::HWND) {
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }

        let fg = GetForegroundWindow();
        if fg == hwnd {
            return;
        }

        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.is_null() {
            GetWindowThreadProcessId(fg, null_mut())
        } else {
            0
        };
        let target_tid = GetWindowThreadProcessId(hwnd, null_mut());

        let attached_fg = fg_tid != 0 && fg_tid != cur_tid
            && AttachThreadInput(cur_tid, fg_tid, 1) != 0;
        let attached_target = target_tid != 0
            && target_tid != cur_tid
            && target_tid != fg_tid
            && AttachThreadInput(cur_tid, target_tid, 1) != 0;

        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);

        if attached_target {
            AttachThreadInput(cur_tid, target_tid, 0);
        }
        if attached_fg {
            AttachThreadInput(cur_tid, fg_tid, 0);
        }
    }
}

pub fn open_shell(target: &str) {
    let op = wide_null("open");
    let file = wide_null(target);
    unsafe {
        ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Extracts the Windows system icon for an executable, shortcut (`.lnk`/`.url`), file, or folder
/// as an `RgbaImage` with full 32-bit alpha transparency.
pub fn extract_app_icon_rgba(path_or_cmd: &str, preferred_size: u32) -> Option<RgbaImage> {
    let raw = path_or_cmd.trim().trim_matches('"');
    if raw.is_empty() {
        return None;
    }

    let resolved = resolve_target_path(raw)?;
    let lower = resolved.to_ascii_lowercase();
    let size = preferred_size.clamp(32, 256);

    // 1. Handle .url shortcuts (e.g. Steam desktop game shortcuts with IconFile=...)
    if lower.ends_with(".url") {
        if let Some((icon_file, icon_idx)) = parse_url_shortcut_icon(&resolved) {
            if let Some(img) = extract_from_file_hi_res(&icon_file, icon_idx, size) {
                return Some(img);
            }
        }
    }

    // 2. Direct high-resolution extraction for .exe / .dll / .ico
    if lower.ends_with(".exe") || lower.ends_with(".dll") || lower.ends_with(".ico") {
        if let Some(img) = extract_from_file_hi_res(&resolved, 0, size) {
            return Some(img);
        }
    }

    // 3. Query shell icon location (resolves .lnk targets and custom folder/file icons to high-res PE/ICO)
    if let Some((icon_file, icon_idx)) = query_shell_icon_location(&resolved) {
        if !icon_file.is_empty() {
            if let Some(img) = extract_from_file_hi_res(&icon_file, icon_idx, size) {
                return Some(img);
            }
        }
    }

    // 4. Fallback: SHGetFileInfoW large icon (works for .lnk, folders, document associations, etc.)
    let hicon = unsafe {
        let wide = wide_null(&resolved);
        let mut shfi: SHFILEINFOW = zeroed();
        let res = SHGetFileInfoW(
            wide.as_ptr(),
            0,
            &mut shfi,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res != 0 && !shfi.hIcon.is_null() {
            shfi.hIcon
        } else {
            null_mut()
        }
    };
    if !hicon.is_null() {
        let img = hicon_to_rgba(hicon);
        unsafe { DestroyIcon(hicon) };
        return img;
    }

    None
}

fn resolve_target_path(raw: &str) -> Option<String> {
    if Path::new(raw).exists() {
        return Some(raw.to_string());
    }
    // Expand simple %ENV% variables if present
    let expanded = expand_env_vars(raw);
    if expanded != raw && Path::new(&expanded).exists() {
        return Some(expanded);
    }

    // Search PATH / System32 via SearchPathW
    let name_wide = wide_null(raw);
    let ext_wide = wide_null(".exe");
    let mut buf = vec![0u16; 4096];
    let n = unsafe {
        SearchPathW(
            null(),
            name_wide.as_ptr(),
            ext_wide.as_ptr(),
            buf.len() as u32,
            buf.as_mut_ptr(),
            null_mut(),
        )
    };
    if n > 0 && (n as usize) < buf.len() {
        let found = OsString::from_wide(&buf[..n as usize])
            .to_string_lossy()
            .into_owned();
        if Path::new(&found).exists() {
            return Some(found);
        }
    }

    // Check Windows "App Paths" registry (resolves "steam", "chrome", "firefox", etc.)
    let candidates = if raw.to_ascii_lowercase().ends_with(".exe") {
        vec![raw.to_string()]
    } else {
        vec![format!("{raw}.exe"), raw.to_string()]
    };
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for cand in &candidates {
            let subkey = format!(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{cand}"
            );
            if let Some(val) = read_registry_default_string(root, &subkey) {
                let clean = val.trim().trim_matches('"').to_string();
                if Path::new(&clean).exists() {
                    return Some(clean);
                }
            }
        }
    }

    None
}

fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let mut var = String::new();
            let mut closed = false;
            for vc in chars.by_ref() {
                if vc == '%' {
                    closed = true;
                    break;
                }
                var.push(vc);
            }
            if closed && !var.is_empty() {
                if let Ok(val) = std::env::var(&var) {
                    out.push_str(&val);
                } else {
                    out.push('%');
                    out.push_str(&var);
                    out.push('%');
                }
            } else {
                out.push('%');
                out.push_str(&var);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn read_registry_default_string(root: HKEY, subkey: &str) -> Option<String> {
    let sub_w = wide_null(subkey);
    unsafe {
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut reg_type = 0u32;
        let mut byte_len = 0u32;
        let ok = RegQueryValueExW(
            hkey,
            null(),
            null_mut(),
            &mut reg_type,
            null_mut(),
            &mut byte_len,
        );
        if ok != 0 || byte_len == 0 || byte_len > 8192 {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (byte_len as usize + 1) / 2];
        let ok2 = RegQueryValueExW(
            hkey,
            null(),
            null_mut(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        );
        RegCloseKey(hkey);
        if ok2 != 0 {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(OsString::from_wide(&buf[..len]).to_string_lossy().into_owned())
    }
}

fn parse_url_shortcut_icon(path: &str) -> Option<(String, i32)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut icon_file = None;
    let mut icon_idx = 0i32;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if k.trim().eq_ignore_ascii_case("IconFile") {
                let v = v.trim().trim_matches('"');
                if !v.is_empty() {
                    icon_file = Some(expand_env_vars(v));
                }
            } else if k.trim().eq_ignore_ascii_case("IconIndex") {
                icon_idx = v.trim().parse().unwrap_or(0);
            }
        }
    }
    icon_file.map(|f| (f, icon_idx))
}

fn query_shell_icon_location(path: &str) -> Option<(String, i32)> {
    unsafe {
        let wide = wide_null(path);
        let mut shfi: SHFILEINFOW = zeroed();
        let res = SHGetFileInfoW(
            wide.as_ptr(),
            0,
            &mut shfi,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICONLOCATION,
        );
        if res == 0 {
            return None;
        }
        let len = shfi
            .szDisplayName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(shfi.szDisplayName.len());
        let file = OsString::from_wide(&shfi.szDisplayName[..len])
            .to_string_lossy()
            .into_owned();
        if file.is_empty() {
            None
        } else {
            Some((file, shfi.iIcon))
        }
    }
}

fn extract_from_file_hi_res(file_path: &str, icon_index: i32, size: u32) -> Option<RgbaImage> {
    let wide = wide_null(file_path);
    let mut hicon: HICON = null_mut();
    let mut icon_id: u32 = 0;
    let count = unsafe {
        PrivateExtractIconsW(
            wide.as_ptr(),
            icon_index,
            size as i32,
            size as i32,
            &mut hicon,
            &mut icon_id,
            1,
            0,
        )
    };
    if count == 0 || count == u32::MAX || hicon.is_null() {
        return None;
    }
    let img = hicon_to_rgba(hicon);
    unsafe { DestroyIcon(hicon) };
    img
}

fn hicon_to_rgba(hicon: HICON) -> Option<RgbaImage> {
    unsafe {
        let mut info: ICONINFO = zeroed();
        if GetIconInfo(hicon, &mut info) == 0 {
            return None;
        }
        let result = (|| -> Option<RgbaImage> {
            let hbm_color = info.hbmColor;
            if hbm_color.is_null() {
                return None;
            }
            let mut bmp: BITMAP = zeroed();
            if GetObjectW(
                hbm_color,
                size_of::<BITMAP>() as i32,
                &mut bmp as *mut _ as *mut _,
            ) == 0
            {
                return None;
            }
            let w = bmp.bmWidth.unsigned_abs();
            let h = bmp.bmHeight.unsigned_abs();
            if w == 0 || h == 0 || w > 512 || h > 512 {
                return None;
            }

            let hdc = GetDC(null_mut());
            if hdc.is_null() {
                return None;
            }

            let mut bmi: BITMAPINFO = zeroed();
            bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w as i32;
            bmi.bmiHeader.biHeight = -(h as i32); // top-down DIB
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;

            let pixel_bytes = (w as usize) * (h as usize) * 4;
            let mut color_bgra = vec![0u8; pixel_bytes];
            let got = GetDIBits(
                hdc,
                hbm_color,
                0,
                h,
                color_bgra.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            );
            if got == 0 {
                ReleaseDC(null_mut(), hdc);
                return None;
            }

            let has_alpha = color_bgra.chunks_exact(4).any(|px| px[3] != 0);
            let mut mask_bgra = Vec::new();
            if !has_alpha && !info.hbmMask.is_null() {
                mask_bgra.resize(pixel_bytes, 0);
                let _ = GetDIBits(
                    hdc,
                    info.hbmMask,
                    0,
                    h,
                    mask_bgra.as_mut_ptr() as *mut _,
                    &mut bmi,
                    DIB_RGB_COLORS,
                );
            }
            ReleaseDC(null_mut(), hdc);

            let mut rgba = vec![0u8; pixel_bytes];
            for i in 0..(w as usize * h as usize) {
                let off = i * 4;
                let b = color_bgra[off];
                let g = color_bgra[off + 1];
                let r = color_bgra[off + 2];
                let a = if has_alpha {
                    color_bgra[off + 3]
                } else if !mask_bgra.is_empty() {
                    if mask_bgra[off] == 0 { 255 } else { 0 }
                } else {
                    255
                };
                rgba[off] = r;
                rgba[off + 1] = g;
                rgba[off + 2] = b;
                rgba[off + 3] = a;
            }

            RgbaImage::from_raw(w, h, rgba)
        })();

        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_system_icons() {
        for target in [
            r"C:\Program Files (x86)\Steam\steam.exe",
            "notepad",
        ] {
            if let Some(img) = extract_app_icon_rgba(target, 96) {
                let opaque = img.pixels().filter(|p| p.0[3] > 20).count();
                let non_black = img
                    .pixels()
                    .filter(|p| p.0[3] > 20 && (p.0[0] > 10 || p.0[1] > 10 || p.0[2] > 10))
                    .count();
                println!(
                    "target={target} -> {}x{}, opaque={opaque}, non_black={non_black}",
                    img.width(),
                    img.height()
                );
                assert!(opaque > 50, "expected visible opaque pixels for {target}");
            } else {
                println!("target={target} -> None");
            }
        }
    }
}

/// Native "Save as" dialog. `default_name` pre-fills the file name and `default_ext`
/// (no dot) is appended when the user omits an extension.
pub fn pick_save_file(
    title: &str,
    filter_pairs: &[(&str, &str)],
    default_name: &str,
    default_ext: &str,
) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::{GetSaveFileNameW, OFN_OVERWRITEPROMPT};

    let mut filter_wide: Vec<u16> = Vec::new();
    for (label, pat) in filter_pairs {
        filter_wide.extend(OsStr::new(label).encode_wide());
        filter_wide.push(0);
        filter_wide.extend(OsStr::new(pat).encode_wide());
        filter_wide.push(0);
    }
    filter_wide.push(0);

    let title_wide = wide_null(title);
    let ext_wide = wide_null(default_ext);
    let mut file_buf = vec![0u16; 4096];
    for (i, c) in OsStr::new(default_name).encode_wide().take(file_buf.len() - 1).enumerate() {
        file_buf[i] = c;
    }

    unsafe {
        let mut ofn: OPENFILENAMEW = zeroed();
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.lpstrFilter = filter_wide.as_ptr();
        ofn.lpstrFile = file_buf.as_mut_ptr();
        ofn.nMaxFile = file_buf.len() as u32;
        ofn.lpstrTitle = title_wide.as_ptr();
        ofn.lpstrDefExt = ext_wide.as_ptr();
        ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

        if GetSaveFileNameW(&mut ofn) != 0 {
            let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let s = OsString::from_wide(&file_buf[..len]).to_string_lossy().into_owned();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

pub fn pick_profile_file() -> Option<String> {
    pick_file(
        "Import FastDeck Profile",
        &[("FastDeck profiles (*.fdprofile)", "*.fdprofile"), ("All Files (*.*)", "*.*")],
    )
}

pub fn pick_profile_save_path(default_name: &str) -> Option<String> {
    pick_save_file(
        "Export FastDeck Profile",
        &[("FastDeck profiles (*.fdprofile)", "*.fdprofile")],
        default_name,
        "fdprofile",
    )
}
