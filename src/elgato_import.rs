use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config::{
    ActionConfig, BrightnessOp, DeckConfig, KeyConfig, MediaCommand, PageConfig,
};

pub fn default_elgato_profiles_dir() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let p = PathBuf::from(appdata)
        .join("Elgato")
        .join("StreamDeck")
        .join("ProfilesV3");
    if p.exists() { Some(p) } else { None }
}

pub fn import_from_elgato(profiles_v3_dir: &Path, cols: usize) -> io::Result<DeckConfig> {
    // Find first .sdProfile directory
    let mut profile_dirs: Vec<PathBuf> = fs::read_dir(profiles_v3_dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.extension().and_then(|x| x.to_str()) == Some("sdProfile"))
        .collect();
    profile_dirs.sort();

    let sd_profile = profile_dirs.into_iter().next().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("No .sdProfile found in {}", profiles_v3_dir.display()),
        )
    })?;

    let root_manifest_path = sd_profile.join("manifest.json");
    let root_text = fs::read_to_string(&root_manifest_path)?;
    let root_json: Value = serde_json::from_str(&root_text)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    let subprofiles_dir = sd_profile.join("Profiles");
    let mut uuid_to_dir: HashMap<String, PathBuf> = HashMap::new();
    if let Ok(entries) = fs::read_dir(&subprofiles_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    uuid_to_dir.insert(name.to_ascii_lowercase(), p);
                }
            }
        }
    }

    let page_uuids: Vec<String> = root_json
        .pointer("/Pages/Pages")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_ascii_lowercase()))
                .collect()
        })
        .unwrap_or_default();

    let mut pages = Vec::new();
    let mut folder_queue: Vec<String> = Vec::new();
    let mut seen_folders: HashSet<String> = HashSet::new();

    for (idx, puuid) in page_uuids.iter().enumerate() {
        if let Some(dir) = uuid_to_dir.get(puuid) {
            let page = parse_page_dir(
                puuid,
                &format!("Page {}", idx + 1),
                dir,
                cols,
                &mut folder_queue,
            )?;
            pages.push(page);
        }
    }

    let mut folders = Vec::new();
    while let Some(fuuid) = folder_queue.pop() {
        let key = fuuid.to_ascii_lowercase();
        if !seen_folders.insert(key.clone()) {
            continue;
        }
        if let Some(dir) = uuid_to_dir.get(&key) {
            let folder_page = parse_page_dir(&key, &key, dir, cols, &mut folder_queue)?;
            folders.push(folder_page);
        }
    }

    if pages.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Elgato profile had no readable pages",
        ));
    }

    Ok(DeckConfig {
        brightness: 80,
        sleep_timeout_secs: 0,
        web_port: 47321,
        dynamic_auto_switch: true,
        icon_color: None,
        pages,
        folders,
        dynamic_pages: crate::config::default_dynamic_pages(),
    })
}

fn parse_page_dir(
    id: &str,
    default_name: &str,
    dir: &Path,
    cols: usize,
    folder_queue: &mut Vec<String>,
) -> io::Result<PageConfig> {
    let manifest_path = dir.join("manifest.json");
    let text = fs::read_to_string(&manifest_path)?;
    let json: Value = serde_json::from_str(&text)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    let name = json
        .get("Name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default_name)
        .to_string();

    let mut keys = Vec::new();
    if let Some(controllers) = json.get("Controllers").and_then(|v| v.as_array()) {
        for ctrl in controllers {
            if ctrl.get("Type").and_then(|v| v.as_str()) != Some("Keypad") {
                continue;
            }
            let Some(actions_obj) = ctrl.get("Actions").and_then(|v| v.as_object()) else {
                continue;
            };
            for (coord, val) in actions_obj {
                let Some((col, row)) = parse_coord(coord) else {
                    continue;
                };
                let index = row * cols + col;
                if let Some(kc) = parse_action_key(index, val, dir, folder_queue) {
                    keys.push(kc);
                }
            }
        }
    }

    keys.sort_by_key(|k| k.index);
    Ok(PageConfig {
        id: id.to_string(),
        name,
        keys,
    })
}

fn parse_coord(s: &str) -> Option<(usize, usize)> {
    let mut parts = s.split(',');
    let col = parts.next()?.trim().parse::<usize>().ok()?;
    let row = parts.next()?.trim().parse::<usize>().ok()?;
    Some((col, row))
}

fn parse_action_key(
    index: usize,
    val: &Value,
    page_dir: &Path,
    folder_queue: &mut Vec<String>,
) -> Option<KeyConfig> {
    let uuid = val.get("UUID").and_then(|v| v.as_str()).unwrap_or("");
    let settings = val.get("Settings").unwrap_or(&Value::Null);
    let state_idx = val.get("State").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let state = val
        .get("States")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.get(state_idx).or_else(|| arr.first()));

    let show_title = state
        .and_then(|s| s.get("ShowTitle"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let raw_title = if show_title {
        state
            .and_then(|s| s.get("Title"))
            .and_then(|v| v.as_str())
            .filter(|t| !t.trim().is_empty())
            .map(clean_elgato_title)
    } else {
        None
    };

    let title_color = state
        .and_then(|s| s.get("TitleColor"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let title_align = state
        .and_then(|s| s.get("TitleAlignment"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let font_size = state
        .and_then(|s| s.get("FontSize"))
        .and_then(|v| v.as_f64())
        .map(|f| (f as f32).max(10.0));

    let image = state
        .and_then(|s| s.get("Image"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .and_then(|rel| {
            let full = page_dir.join(rel);
            if full.exists() {
                Some(full.to_string_lossy().into_owned())
            } else {
                None
            }
        });

    let action = match uuid {
        "com.elgato.streamdeck.profile.openchild" => {
            if let Some(child_uuid) = settings.get("ProfileUUID").and_then(|v| v.as_str()) {
                let lower = child_uuid.to_ascii_lowercase();
                folder_queue.push(lower.clone());
                ActionConfig::Folder { folder_id: lower }
            } else {
                ActionConfig::None
            }
        }
        "com.elgato.streamdeck.profile.backtoparent" => ActionConfig::Back,
        "com.elgato.streamdeck.page.next" => ActionConfig::NextPage,
        "com.elgato.streamdeck.page.previous" => ActionConfig::PrevPage,
        "com.elgato.streamdeck.page.goto" => {
            let page_index = settings
                .get("PageIndex")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;
            ActionConfig::GotoPage { page_index }
        }
        "com.elgato.streamdeck.system.website" => {
            let url = settings
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let open_in_browser = settings
                .get("openInBrowser")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if url.is_empty() {
                ActionConfig::None
            } else {
                ActionConfig::Url {
                    url,
                    open_in_browser,
                }
            }
        }
        "com.elgato.streamdeck.system.open" => {
            let path = settings
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .to_string();
            if path.is_empty() {
                ActionConfig::None
            } else {
                ActionConfig::Open {
                    path,
                    args: None,
                    focus_if_running: true,
                }
            }
        }
        "com.elgato.streamdeck.system.multimedia" => {
            let idx = settings.get("actionIdx").and_then(|v| v.as_u64()).unwrap_or(1);
            let command = match idx {
                0 => MediaCommand::PrevTrack,
                1 => MediaCommand::PlayPause,
                2 => MediaCommand::NextTrack,
                3 => MediaCommand::Stop,
                4 => MediaCommand::Mute,
                5 => MediaCommand::VolumeUp,
                6 => MediaCommand::VolumeDown,
                _ => MediaCommand::PlayPause,
            };
            ActionConfig::Media { command }
        }
        "com.elgato.streamdeck.system.hotkey" => parse_elgato_hotkey(settings),
        "com.elgato.streamdeck.system.text" => {
            let text = settings
                .get("pastedText")
                .or_else(|| settings.get("text"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let send_enter = settings
                .get("isSendingEnter")
                .or_else(|| settings.get("send_enter"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let typing_mode = settings
                .get("typing_mode")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if text.is_empty() {
                ActionConfig::None
            } else {
                ActionConfig::Text {
                    text,
                    send_enter,
                    paste_mode: !typing_mode,
                }
            }
        }
        "com.elgato.streamdeck.system.keybrightness" => {
            let idx = settings.get("actionIdx").and_then(|v| v.as_u64()).unwrap_or(0);
            let mode = match idx {
                0 => BrightnessOp::Increase,
                1 => BrightnessOp::Decrease,
                2 => BrightnessOp::Set(100),
                3 => BrightnessOp::Set(75),
                4 => BrightnessOp::Set(50),
                5 => BrightnessOp::Set(25),
                6 => BrightnessOp::Set(5),
                _ => BrightnessOp::Cycle,
            };
            ActionConfig::Brightness { mode }
        }
        "com.elgato.streamdeck.system.sleep" => ActionConfig::Sleep,
        _ => ActionConfig::None,
    };

    Some(KeyConfig {
        index,
        title: raw_title,
        title_color,
        title_align,
        font_size,
        bg: None,
        image,
        icon: None,
        icon_color: None,
        usage: Default::default(),
        gpu: None,
        net: Default::default(),
        widget: None,
        action,
    })
}

fn parse_elgato_hotkey(settings: &Value) -> ActionConfig {
    let Some(hk) = settings
        .get("Hotkeys")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
    else {
        return ActionConfig::None;
    };

    let vk = hk.get("VKeyCode").and_then(|v| v.as_i64()).unwrap_or(-1);
    let mut modifiers = Vec::new();
    if hk.get("KeyCtrl").and_then(|v| v.as_bool()).unwrap_or(false) {
        modifiers.push("Ctrl".into());
    }
    if hk.get("KeyShift").and_then(|v| v.as_bool()).unwrap_or(false) {
        modifiers.push("Shift".into());
    }
    if hk.get("KeyOption").and_then(|v| v.as_bool()).unwrap_or(false) {
        modifiers.push("Alt".into());
    }
    if hk.get("KeyCmd").and_then(|v| v.as_bool()).unwrap_or(false) {
        modifiers.push("Win".into());
    }

    if vk <= 0 && modifiers.is_empty() {
        return ActionConfig::None;
    }

    ActionConfig::Hotkey {
        modifiers,
        key: None,
        vk: if vk > 0 && vk <= u16::MAX as i64 {
            Some(vk as u16)
        } else {
            None
        },
    }
}

fn clean_elgato_title(raw: &str) -> String {
    // Elgato profiles often put "Screen\n\n\n\nShot" to push text around an icon;
    // collapse 3+ consecutive newlines down to 1 so our centered renderer looks super sharp.
    let mut lines: Vec<&str> = raw.split('\n').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if lines.is_empty() {
        return String::new();
    }
    if lines.len() > 3 {
        lines.truncate(3);
    }
    lines.join("\n")
}
