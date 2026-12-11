use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::render::{TileSpec, TitleAlign, parse_hex_color};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeckConfig {
    #[serde(default = "default_brightness")]
    pub brightness: u8,
    #[serde(default)]
    pub sleep_timeout_secs: u32,
    #[serde(default = "default_web_port")]
    pub web_port: u16,
    #[serde(default)]
    pub pages: Vec<PageConfig>,
    #[serde(default)]
    pub folders: Vec<PageConfig>,
}

fn default_brightness() -> u8 {
    80
}

fn default_web_port() -> u16 {
    47321
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageConfig {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub keys: Vec<KeyConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyConfig {
    /// Zero-based linear key index (row * cols + col)
    pub index: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_align: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget: Option<WidgetKind>,
    #[serde(default)]
    pub action: ActionConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetKind {
    Clock,
    Cpu,
    Ram,
    Timer,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActionConfig {
    #[default]
    None,
    /// Send a keyboard shortcut (e.g. modifiers: ["Win", "Shift"], key: "S", or vk: 83)
    Hotkey {
        #[serde(default)]
        modifiers: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vk: Option<u16>,
    },
    /// System multimedia control
    Media {
        command: MediaCommand,
    },
    /// Open an application, file, or folder via ShellExecuteW
    Open {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        args: Option<String>,
    },
    /// Open a URL in browser (or silent HTTP GET if open_in_browser == false)
    Url {
        url: String,
        #[serde(default = "default_true")]
        open_in_browser: bool,
    },
    /// Run a PowerShell or cmd command detached
    Shell {
        command: String,
    },
    /// Type or paste UTF-8 text (including emojis!)
    Text {
        text: String,
        #[serde(default)]
        send_enter: bool,
        #[serde(default)]
        paste_mode: bool,
    },
    /// Open a nested folder by ID
    Folder {
        folder_id: String,
    },
    /// Return to parent folder / page
    Back,
    NextPage,
    PrevPage,
    GotoPage {
        page_index: usize,
    },
    /// Adjust Stream Deck LCD brightness
    Brightness {
        mode: BrightnessOp,
    },
    /// Put Stream Deck display to sleep until next press
    Sleep,
    /// Run multiple actions in sequence with optional delay_ms
    Multi {
        steps: Vec<MultiStep>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiStep {
    #[serde(default)]
    pub delay_ms: u64,
    pub action: ActionConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaCommand {
    PrevTrack,
    PlayPause,
    NextTrack,
    Stop,
    Mute,
    VolumeUp,
    VolumeDown,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrightnessOp {
    Increase,
    Decrease,
    Set(u8),
    Cycle,
}

fn default_true() -> bool {
    true
}

impl KeyConfig {
    pub fn to_tile_spec(&self, pressed: bool) -> TileSpec {
        let default_icon = self.icon.clone().or_else(|| match &self.action {
            ActionConfig::Back => Some("back".into()),
            ActionConfig::Folder { .. } => Some("folder".into()),
            ActionConfig::NextPage => Some("next_page".into()),
            ActionConfig::PrevPage => Some("prev_page".into()),
            ActionConfig::Media { command } => Some(
                match command {
                    MediaCommand::Mute => "mute",
                    MediaCommand::VolumeUp => "vol_up",
                    MediaCommand::VolumeDown => "vol_down",
                    MediaCommand::PlayPause => "play_pause",
                    _ => "play_pause",
                }
                .into(),
            ),
            ActionConfig::Brightness { .. } => Some("brightness".into()),
            ActionConfig::Sleep => Some("sleep".into()),
            ActionConfig::Url { .. } => Some("web".into()),
            ActionConfig::Shell { .. } => Some("terminal".into()),
            ActionConfig::Hotkey { .. } => Some("hotkey".into()),
            ActionConfig::Text { .. } => Some("text".into()),
            ActionConfig::Open { .. } => Some("open".into()),
            _ => None,
        });

        let bg = self
            .bg
            .as_deref()
            .map(|s| parse_hex_color(s, [18, 20, 26]))
            .unwrap_or_else(|| {
                if self.image.is_some() {
                    [0, 0, 0]
                } else {
                    [18, 20, 26]
                }
            });

        let title_color = self
            .title_color
            .as_deref()
            .map(|s| parse_hex_color(s, [255, 255, 255]))
            .unwrap_or([255, 255, 255]);

        let title_align = self
            .title_align
            .as_deref()
            .map(TitleAlign::from_str)
            .unwrap_or(TitleAlign::Bottom);

        let font_size = self.font_size.unwrap_or(13.0).clamp(8.0, 28.0);

        TileSpec {
            bg,
            image_path: self.image.clone(),
            icon: default_icon,
            title: self.title.clone(),
            title_color,
            title_align,
            font_size_x10: (font_size * 10.0).round() as u16,
            outline: true,
            pressed,
        }
    }
}

impl DeckConfig {
    pub fn load_toml(path: &Path) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        toml::from_str(&text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("TOML parse error: {e}")))
    }

    pub fn save_toml(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("TOML serialize error: {e}")))?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        fs::write(path, text)
    }

    pub fn default_demo() -> Self {
        Self {
            brightness: 80,
            sleep_timeout_secs: 0,
            web_port: 47321,
            pages: vec![PageConfig {
                id: "main".into(),
                name: "Main".into(),
                keys: vec![
                    KeyConfig {
                        index: 0,
                        title: None,
                        title_color: None,
                        title_align: None,
                        font_size: None,
                        bg: Some("#101622".into()),
                        image: None,
                        icon: None,
                        widget: Some(WidgetKind::Clock),
                        action: ActionConfig::None,
                    },
                    KeyConfig {
                        index: 1,
                        title: None,
                        title_color: None,
                        title_align: None,
                        font_size: None,
                        bg: Some("#101a16".into()),
                        image: None,
                        icon: None,
                        widget: Some(WidgetKind::Cpu),
                        action: ActionConfig::None,
                    },
                    KeyConfig {
                        index: 2,
                        title: None,
                        title_color: None,
                        title_align: None,
                        font_size: None,
                        bg: Some("#181224".into()),
                        image: None,
                        icon: None,
                        widget: Some(WidgetKind::Ram),
                        action: ActionConfig::None,
                    },
                    KeyConfig {
                        index: 3,
                        title: Some("Screen\nShot".into()),
                        title_color: None,
                        title_align: Some("bottom".into()),
                        font_size: Some(12.0),
                        bg: Some("#16202e".into()),
                        image: None,
                        icon: Some("hotkey".into()),
                        widget: None,
                        action: ActionConfig::Hotkey {
                            modifiers: vec!["Win".into(), "Shift".into()],
                            key: Some("S".into()),
                            vk: None,
                        },
                    },
                    KeyConfig {
                        index: 4,
                        title: Some("Desktop".into()),
                        title_color: None,
                        title_align: Some("bottom".into()),
                        font_size: Some(12.0),
                        bg: Some("#16202e".into()),
                        image: None,
                        icon: Some("hotkey".into()),
                        widget: None,
                        action: ActionConfig::Hotkey {
                            modifiers: vec!["Win".into()],
                            key: Some("D".into()),
                            vk: None,
                        },
                    },
                    KeyConfig {
                        index: 10,
                        title: Some("Mute".into()),
                        title_color: None,
                        title_align: Some("bottom".into()),
                        font_size: Some(12.0),
                        bg: Some("#241418".into()),
                        image: None,
                        icon: Some("mute".into()),
                        widget: None,
                        action: ActionConfig::Media {
                            command: MediaCommand::Mute,
                        },
                    },
                    KeyConfig {
                        index: 11,
                        title: Some("Vol -".into()),
                        title_color: None,
                        title_align: Some("bottom".into()),
                        font_size: Some(12.0),
                        bg: Some("#142028".into()),
                        image: None,
                        icon: Some("vol_down".into()),
                        widget: None,
                        action: ActionConfig::Media {
                            command: MediaCommand::VolumeDown,
                        },
                    },
                    KeyConfig {
                        index: 12,
                        title: Some("Vol +".into()),
                        title_color: None,
                        title_align: Some("bottom".into()),
                        font_size: Some(12.0),
                        bg: Some("#142028".into()),
                        image: None,
                        icon: Some("vol_up".into()),
                        widget: None,
                        action: ActionConfig::Media {
                            command: MediaCommand::VolumeUp,
                        },
                    },
                    KeyConfig {
                        index: 13,
                        title: Some("Play".into()),
                        title_color: None,
                        title_align: Some("bottom".into()),
                        font_size: Some(12.0),
                        bg: Some("#12241a".into()),
                        image: None,
                        icon: Some("play_pause".into()),
                        widget: None,
                        action: ActionConfig::Media {
                            command: MediaCommand::PlayPause,
                        },
                    },
                    KeyConfig {
                        index: 14,
                        title: Some("Sleep".into()),
                        title_color: None,
                        title_align: Some("bottom".into()),
                        font_size: Some(12.0),
                        bg: Some("#1a1628".into()),
                        image: None,
                        icon: Some("sleep".into()),
                        widget: None,
                        action: ActionConfig::Sleep,
                    },
                ],
            }],
            folders: Vec::new(),
        }
    }
}
