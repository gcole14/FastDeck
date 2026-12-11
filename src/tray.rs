use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use eframe::egui::{self, ViewportCommand};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTSIZE,
    LoadIconW, LoadImageW, MF_SEPARATOR, MF_STRING, MSG, PostQuitMessage, RegisterClassW,
    SW_SHOWNORMAL, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TrackPopupMenu,
    TranslateMessage, WM_APP, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WNDCLASSW,
};

use crate::engine::EngineCmd;
use crate::win_dialogs::{WM_FASTDECK_WAKE, wake_own_gui_window};

const WM_TRAYICON: u32 = WM_APP + 1;

const ID_SHOW_WINDOW: usize = 1000;
const ID_OPEN_UI: usize = 1001;
const ID_EDIT_CONFIG: usize = 1002;
const ID_RELOAD: usize = 1003;
const ID_IMPORT_ELGATO: usize = 1004;
const ID_BRIGHT_100: usize = 1010;
const ID_BRIGHT_75: usize = 1011;
const ID_BRIGHT_50: usize = 1012;
const ID_BRIGHT_25: usize = 1013;
const ID_SLEEP: usize = 1020;
const ID_QUIT: usize = 1099;

struct TrayContext {
    tx: Sender<EngineCmd>,
    web_url: String,
    config_path: PathBuf,
    show_window: Option<Arc<AtomicBool>>,
    egui_ctx: Option<Arc<Mutex<Option<egui::Context>>>>,
}

static TRAY_CTX: OnceLock<TrayContext> = OnceLock::new();

pub fn spawn_tray(
    tx: Sender<EngineCmd>,
    web_url: String,
    config_path: PathBuf,
    running: Arc<AtomicBool>,
    show_window: Option<Arc<AtomicBool>>,
    egui_ctx: Option<Arc<Mutex<Option<egui::Context>>>>,
) -> thread::JoinHandle<()> {
    let _ = TRAY_CTX.set(TrayContext {
        tx,
        web_url,
        config_path,
        show_window,
        egui_ctx,
    });

    thread::spawn(move || unsafe {
        let hinstance = GetModuleHandleW(null());
        let class_name = wide_null("FastDeckTrayWindow");

        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            lpszClassName: class_name.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            wide_null("FastDeck").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );
        if hwnd.is_null() {
            return;
        }

        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        let embedded_icon = LoadImageW(
            hinstance,
            1 as *const u16,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE,
        );
        nid.hIcon = if !embedded_icon.is_null() {
            embedded_icon
        } else {
            LoadIconW(null_mut(), IDI_APPLICATION)
        };
        let tip = wide_null("FastDeck — Lightweight Rust Stream Deck");
        let copy_len = tip.len().min(nid.szTip.len());
        nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);

        Shell_NotifyIconW(NIM_ADD, &nid);

        let mut msg: MSG = zeroed();
        while running.load(Ordering::Relaxed) && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        Shell_NotifyIconW(NIM_DELETE, &nid);
        DestroyWindow(hwnd);
    })
}

fn wake_gui(ctx: &TrayContext) {
    if let Some(ref flag) = ctx.show_window {
        flag.store(true, Ordering::SeqCst);
    }
    wake_own_gui_window();
    if let Some(ref holder) = ctx.egui_ctx {
        if let Ok(guard) = holder.lock() {
            if let Some(ref egui_ctx) = *guard {
                egui_ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                egui_ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                egui_ctx.send_viewport_cmd(ViewportCommand::Focus);
                egui_ctx.request_repaint();
            }
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_FASTDECK_WAKE => {
            if let Some(ctx) = TRAY_CTX.get() {
                wake_gui(ctx);
            }
            0
        }
        WM_TRAYICON => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP {
                unsafe { show_context_menu(hwnd) };
            } else if ev == WM_LBUTTONDBLCLK {
                if let Some(ctx) = TRAY_CTX.get() {
                    if ctx.show_window.is_some() {
                        wake_gui(ctx);
                    } else {
                        open_shell(&ctx.web_url);
                    }
                }
            }
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            if let Some(ctx) = TRAY_CTX.get() {
                match id {
                    ID_SHOW_WINDOW => {
                        wake_gui(ctx);
                    }
                    ID_OPEN_UI => open_shell(&ctx.web_url),
                    ID_EDIT_CONFIG => open_shell(&ctx.config_path.to_string_lossy()),
                    ID_RELOAD => {
                        let _ = ctx.tx.send(EngineCmd::ReloadConfig);
                    }
                    ID_IMPORT_ELGATO => {
                        let _ = ctx.tx.send(EngineCmd::ImportElgato);
                    }
                    ID_BRIGHT_100 => {
                        let _ = ctx.tx.send(EngineCmd::SetBrightness(100));
                    }
                    ID_BRIGHT_75 => {
                        let _ = ctx.tx.send(EngineCmd::SetBrightness(75));
                    }
                    ID_BRIGHT_50 => {
                        let _ = ctx.tx.send(EngineCmd::SetBrightness(50));
                    }
                    ID_BRIGHT_25 => {
                        let _ = ctx.tx.send(EngineCmd::SetBrightness(25));
                    }
                    ID_SLEEP => {
                        let _ = ctx.tx.send(EngineCmd::ToggleSleep);
                    }
                    ID_QUIT => {
                        let _ = ctx.tx.send(EngineCmd::Quit);
                        if let Some(ref holder) = ctx.egui_ctx {
                            if let Ok(guard) = holder.lock() {
                                if let Some(ref egui_ctx) = *guard {
                                    egui_ctx.send_viewport_cmd(ViewportCommand::Close);
                                    egui_ctx.request_repaint();
                                }
                            }
                        }
                        unsafe { PostQuitMessage(0) };
                    }
                    _ => {}
                }
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        if TRAY_CTX.get().and_then(|c| c.show_window.as_ref()).is_some() {
            AppendMenuW(menu, MF_STRING, ID_SHOW_WINDOW, wide_null("Show FastDeck Window").as_ptr());
        }
        AppendMenuW(menu, MF_STRING, ID_OPEN_UI, wide_null("Open Web Configurator").as_ptr());
        AppendMenuW(menu, MF_STRING, ID_EDIT_CONFIG, wide_null("Edit fastdeck.toml").as_ptr());
        AppendMenuW(menu, MF_STRING, ID_RELOAD, wide_null("Reload Config").as_ptr());
        AppendMenuW(menu, MF_STRING, ID_IMPORT_ELGATO, wide_null("Import Elgato ProfilesV3").as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, ID_BRIGHT_100, wide_null("Brightness: 100%").as_ptr());
        AppendMenuW(menu, MF_STRING, ID_BRIGHT_75, wide_null("Brightness: 75%").as_ptr());
        AppendMenuW(menu, MF_STRING, ID_BRIGHT_50, wide_null("Brightness: 50%").as_ptr());
        AppendMenuW(menu, MF_STRING, ID_BRIGHT_25, wide_null("Brightness: 25%").as_ptr());
        AppendMenuW(menu, MF_STRING, ID_SLEEP, wide_null("Sleep / Wake Display").as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, ID_QUIT, wide_null("Quit FastDeck").as_ptr());

        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn open_shell(target: &str) {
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
