use std::ffi::{OsStr, OsString};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_TERMINATE, TerminateProcess,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, PostMessageW, SW_SHOWNORMAL, WM_APP,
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
            // Signal the existing instance's tray window to unhide & focus its GUI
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
