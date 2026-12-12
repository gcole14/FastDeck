use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::{copy_nonoverlapping, null, null_mut};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
const CF_UNICODETEXT: u32 = 13;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, SendInput, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
    VK_F1, VK_F2, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_F10, VK_F11, VK_F12,
    VK_F13, VK_F14, VK_F15, VK_F16, VK_F17, VK_F18, VK_F19, VK_F20, VK_F21, VK_F22, VK_F23,
    VK_F24, VK_HOME, VK_INSERT, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN,
    VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP, VK_MENU,
    VK_NEXT, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA,
    VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PRIOR, VK_RCONTROL, VK_RETURN, VK_RIGHT,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SNAPSHOT, VK_SPACE, VK_TAB, VK_UP,
    VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::config::{ActionConfig, BrightnessOp, MediaCommand};
use crate::win_dialogs::focus_running_app;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub enum DeckEffect {
    None,
    OpenFolder(String),
    Back,
    NextPage,
    PrevPage,
    GotoPage(usize),
    Brightness(BrightnessOp),
    Sleep,
    ToggleDynamic,
}

pub fn execute_action(action: &ActionConfig) -> DeckEffect {
    match action {
        ActionConfig::None => DeckEffect::None,
        ActionConfig::Folder { folder_id } => DeckEffect::OpenFolder(folder_id.clone()),
        ActionConfig::Back => DeckEffect::Back,
        ActionConfig::NextPage => DeckEffect::NextPage,
        ActionConfig::PrevPage => DeckEffect::PrevPage,
        ActionConfig::GotoPage { page_index } => DeckEffect::GotoPage(*page_index),
        ActionConfig::Brightness { mode } => DeckEffect::Brightness(*mode),
        ActionConfig::Sleep => DeckEffect::Sleep,
        ActionConfig::ToggleDynamic => DeckEffect::ToggleDynamic,
        ActionConfig::Hotkey { modifiers, key, vk } => {
            send_hotkey(modifiers, key.as_deref(), *vk);
            DeckEffect::None
        }
        ActionConfig::Media { command } => {
            send_media(*command);
            DeckEffect::None
        }
        ActionConfig::Open {
            path,
            args,
            focus_if_running,
        } => {
            let has_args = args.as_deref().map(|a| !a.trim().is_empty()).unwrap_or(false);
            if *focus_if_running && !has_args && focus_running_app(path) {
                return DeckEffect::None;
            }
            shell_open(path, args.as_deref());
            DeckEffect::None
        }
        ActionConfig::Url {
            url,
            open_in_browser,
        } => {
            if *open_in_browser {
                let target = if url.contains("://") || url.contains(':') {
                    url.clone()
                } else {
                    format!("https://{url}")
                };
                shell_open(&target, None);
            } else {
                let target = url.clone();
                thread::spawn(move || {
                    let _ = Command::new("powershell.exe")
                        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &format!("try {{ Invoke-WebRequest -UseBasicParsing -Uri '{}' | Out-Null }} catch {{}}", target.replace('\'', "''"))])
                        .creation_flags(CREATE_NO_WINDOW)
                        .spawn();
                });
            }
            DeckEffect::None
        }
        ActionConfig::Shell { command } => {
            let cmd = command.clone();
            thread::spawn(move || {
                let _ = Command::new("powershell.exe")
                    .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &cmd])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn();
            });
            DeckEffect::None
        }
        ActionConfig::Text {
            text,
            send_enter,
            paste_mode,
        } => {
            let text = text.clone();
            let send_enter = *send_enter;
            let paste_mode = *paste_mode;
            thread::spawn(move || {
                if paste_mode {
                    paste_unicode_text(&text);
                } else {
                    type_unicode_text(&text);
                }
                if send_enter {
                    thread::sleep(Duration::from_millis(20));
                    tap_vk(VK_RETURN);
                }
            });
            DeckEffect::None
        }
        ActionConfig::Multi { steps } => {
            let steps = steps.clone();
            thread::spawn(move || {
                for step in steps {
                    if step.delay_ms > 0 {
                        thread::sleep(Duration::from_millis(step.delay_ms));
                    }
                    let _ = execute_action(&step.action);
                }
            });
            DeckEffect::None
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn shell_open(target: &str, args: Option<&str>) {
    let op = to_wide_null("open");
    let file = to_wide_null(target);
    let params = args.map(to_wide_null);
    let params_ptr = params.as_ref().map(|v| v.as_ptr()).unwrap_or(null());
    unsafe {
        ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            params_ptr,
            null(),
            SW_SHOWNORMAL,
        );
    }
}

fn make_key_input(vk: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send_inputs(inputs: &[INPUT]) {
    if inputs.is_empty() {
        return;
    }
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        );
    }
}

fn tap_vk(vk: u16) {
    let ext = if is_extended_vk(vk) {
        KEYEVENTF_EXTENDEDKEY
    } else {
        0
    };
    send_inputs(&[
        make_key_input(vk, ext),
        make_key_input(vk, ext | KEYEVENTF_KEYUP),
    ]);
}

fn send_media(cmd: MediaCommand) {
    let vk = match cmd {
        MediaCommand::PrevTrack => VK_MEDIA_PREV_TRACK,
        MediaCommand::PlayPause => VK_MEDIA_PLAY_PAUSE,
        MediaCommand::NextTrack => VK_MEDIA_NEXT_TRACK,
        MediaCommand::Stop => VK_MEDIA_STOP,
        MediaCommand::Mute => VK_VOLUME_MUTE,
        MediaCommand::VolumeUp => VK_VOLUME_UP,
        MediaCommand::VolumeDown => VK_VOLUME_DOWN,
    };
    tap_vk(vk);
}

fn send_hotkey(modifiers: &[String], key: Option<&str>, vk_override: Option<u16>) {
    let mut mod_vks: Vec<u16> = Vec::new();
    for m in modifiers {
        if let Some(vk) = parse_modifier_vk(m) {
            mod_vks.push(vk);
        }
    }
    let main_vk = vk_override.or_else(|| key.and_then(parse_key_vk));

    let mut inputs = Vec::with_capacity(mod_vks.len() * 2 + 2);
    for &vk in &mod_vks {
        let ext = if is_extended_vk(vk) { KEYEVENTF_EXTENDEDKEY } else { 0 };
        inputs.push(make_key_input(vk, ext));
    }
    if let Some(vk) = main_vk {
        let ext = if is_extended_vk(vk) { KEYEVENTF_EXTENDEDKEY } else { 0 };
        inputs.push(make_key_input(vk, ext));
        inputs.push(make_key_input(vk, ext | KEYEVENTF_KEYUP));
    }
    for &vk in mod_vks.iter().rev() {
        let ext = if is_extended_vk(vk) { KEYEVENTF_EXTENDEDKEY } else { 0 };
        inputs.push(make_key_input(vk, ext | KEYEVENTF_KEYUP));
    }
    send_inputs(&inputs);
}

fn paste_unicode_text(text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * size_of::<u16>();

    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            type_unicode_text(text);
            return;
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if !hmem.is_null() {
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                GlobalUnlock(hmem);
                SetClipboardData(CF_UNICODETEXT as u32, hmem);
            }
        }
        CloseClipboard();
    }

    thread::sleep(Duration::from_millis(15));
    // Ctrl + V
    send_inputs(&[
        make_key_input(VK_CONTROL, 0),
        make_key_input(b'V' as u16, 0),
        make_key_input(b'V' as u16, KEYEVENTF_KEYUP),
        make_key_input(VK_CONTROL, KEYEVENTF_KEYUP),
    ]);
}

fn type_unicode_text(text: &str) {
    let mut inputs = Vec::new();
    for unit in text.encode_utf16() {
        let mut down: INPUT = unsafe { zeroed() };
        down.r#type = INPUT_KEYBOARD;
        down.Anonymous.ki = KEYBDINPUT {
            wVk: 0,
            wScan: unit,
            dwFlags: KEYEVENTF_UNICODE,
            time: 0,
            dwExtraInfo: 0,
        };
        let mut up = down;
        up.Anonymous.ki.dwFlags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP;
        inputs.push(down);
        inputs.push(up);
    }
    send_inputs(&inputs);
}

fn is_extended_vk(vk: u16) -> bool {
    matches!(
        vk,
        VK_LWIN
            | VK_RWIN
            | VK_RCONTROL
            | VK_RMENU
            | VK_LEFT
            | VK_RIGHT
            | VK_UP
            | VK_DOWN
            | VK_HOME
            | VK_END
            | VK_PRIOR
            | VK_NEXT
            | VK_INSERT
            | VK_DELETE
            | VK_SNAPSHOT
    )
}

fn parse_modifier_vk(name: &str) -> Option<u16> {
    match name.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Some(VK_CONTROL),
        "lctrl" => Some(VK_LCONTROL),
        "rctrl" => Some(VK_RCONTROL),
        "shift" => Some(VK_SHIFT),
        "lshift" => Some(VK_LSHIFT),
        "rshift" => Some(VK_RSHIFT),
        "alt" | "opt" | "option" => Some(VK_MENU),
        "lalt" | "lopt" => Some(VK_LMENU),
        "ralt" | "ropt" => Some(VK_RMENU),
        "win" | "cmd" | "super" | "meta" | "lwin" | "lcmd" => Some(VK_LWIN),
        "rwin" | "rcmd" => Some(VK_RWIN),
        _ => None,
    }
}

fn parse_key_vk(name: &str) -> Option<u16> {
    let upper = name.trim().to_ascii_uppercase();
    if upper.len() == 1 {
        let b = upper.as_bytes()[0];
        if b.is_ascii_alphanumeric() {
            return Some(b as u16);
        }
    }
    match upper.as_str() {
        "F1" => Some(VK_F1),
        "F2" => Some(VK_F2),
        "F3" => Some(VK_F3),
        "F4" => Some(VK_F4),
        "F5" => Some(VK_F5),
        "F6" => Some(VK_F6),
        "F7" => Some(VK_F7),
        "F8" => Some(VK_F8),
        "F9" => Some(VK_F9),
        "F10" => Some(VK_F10),
        "F11" => Some(VK_F11),
        "F12" => Some(VK_F12),
        "F13" => Some(VK_F13),
        "F14" => Some(VK_F14),
        "F15" => Some(VK_F15),
        "F16" => Some(VK_F16),
        "F17" => Some(VK_F17),
        "F18" => Some(VK_F18),
        "F19" => Some(VK_F19),
        "F20" => Some(VK_F20),
        "F21" => Some(VK_F21),
        "F22" => Some(VK_F22),
        "F23" => Some(VK_F23),
        "F24" => Some(VK_F24),
        "RETURN" | "ENTER" => Some(VK_RETURN),
        "ESC" | "ESCAPE" => Some(VK_ESCAPE),
        "SPACE" => Some(VK_SPACE),
        "TAB" => Some(VK_TAB),
        "BACKSPACE" | "BACK" => Some(VK_BACK),
        "DELETE" | "DEL" => Some(VK_DELETE),
        "INSERT" | "INS" => Some(VK_INSERT),
        "HOME" => Some(VK_HOME),
        "END" => Some(VK_END),
        "PAGEUP" | "PGUP" => Some(VK_PRIOR),
        "PAGEDOWN" | "PGDN" => Some(VK_NEXT),
        "LEFT" => Some(VK_LEFT),
        "RIGHT" => Some(VK_RIGHT),
        "UP" => Some(VK_UP),
        "DOWN" => Some(VK_DOWN),
        "PRINTSCREEN" | "PRTSC" => Some(VK_SNAPSHOT),
        "MINUS" | "-" => Some(VK_OEM_MINUS),
        "EQUAL" | "PLUS" | "=" => Some(VK_OEM_PLUS),
        "COMMA" | "," => Some(VK_OEM_COMMA),
        "PERIOD" | "." => Some(VK_OEM_PERIOD),
        "SLASH" | "/" => Some(VK_OEM_2),
        "SEMICOLON" | ";" => Some(VK_OEM_1),
        "APOSTROPHE" | "'" => Some(VK_OEM_7),
        "QUOTELEFT" | "`" => Some(VK_OEM_3),
        "BRACKETLEFT" | "[" => Some(VK_OEM_4),
        "BRACKETRIGHT" | "]" => Some(VK_OEM_6),
        "BACKSLASH" | "\\" => Some(VK_OEM_5),
        _ => None,
    }
}
