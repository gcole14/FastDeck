use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::render::{TileSpec, TitleAlign, parse_hex_color};

pub const DEFAULT_ICON_COLOR: [u8; 3] = [122, 228, 196];
pub const DEFAULT_ICON_COLOR_HEX: &str = "#7AE4C4";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeckConfig {
    #[serde(default = "default_brightness")]
    pub brightness: u8,
    #[serde(default)]
    pub sleep_timeout_secs: u32,
    #[serde(default = "default_web_port")]
    pub web_port: u16,
    #[serde(default = "default_true")]
    pub dynamic_auto_switch: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_color: Option<String>,
    #[serde(default)]
    pub pages: Vec<PageConfig>,
    #[serde(default)]
    pub folders: Vec<PageConfig>,
    #[serde(default = "default_dynamic_pages")]
    pub dynamic_pages: Vec<DynamicPageConfig>,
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DynamicMatchMode {
    /// Activate when a matching process owns the active foreground window
    #[default]
    Foreground,
    /// Activate whenever a matching process is running (even if alt-tabbed)
    Running,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynamicPageConfig {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Executable filenames to match (case-insensitive, e.g. ["Discord.exe"])
    #[serde(default)]
    pub match_processes: Vec<String>,
    /// Optional window title substrings to match (case-insensitive)
    #[serde(default)]
    pub match_titles: Vec<String>,
    /// Whether this dynamic page auto-activates when matched
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Foreground window match vs background running process match
    #[serde(default)]
    pub match_mode: DynamicMatchMode,
    /// Higher priority wins if multiple dynamic pages match at once
    #[serde(default)]
    pub priority: i32,
    /// Optional built-in profile preset ("discord", "league")
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default)]
    pub keys: Vec<KeyConfig>,
}

impl DynamicPageConfig {
    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() {
            self.id.clone()
        } else {
            self.name.clone()
        }
    }

    pub fn matches(
        &self,
        fg_exe_lower: Option<&str>,
        fg_title_lower: Option<&str>,
        running_lower: &[String],
    ) -> bool {
        if !self.enabled {
            return false;
        }
        let has_proc_rules = self.match_processes.iter().any(|p| !p.trim().is_empty());
        let has_title_rules = self.match_titles.iter().any(|t| !t.trim().is_empty());
        if !has_proc_rules && !has_title_rules {
            return false;
        }

        let proc_match = if has_proc_rules {
            match self.match_mode {
                DynamicMatchMode::Foreground => fg_exe_lower.is_some_and(|fg| {
                    self.match_processes
                        .iter()
                        .any(|p| !p.trim().is_empty() && fg.eq_ignore_ascii_case(p.trim()))
                }),
                DynamicMatchMode::Running => self.match_processes.iter().any(|p| {
                    let needle = p.trim().to_ascii_lowercase();
                    !needle.is_empty() && running_lower.iter().any(|r| r == &needle)
                }),
            }
        } else {
            false
        };

        let title_match = if has_title_rules {
            fg_title_lower.is_some_and(|title| {
                self.match_titles.iter().any(|t| {
                    let needle = t.trim().to_ascii_lowercase();
                    !needle.is_empty() && title.contains(&needle)
                })
            })
        } else {
            false
        };

        proc_match || title_match
    }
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
    pub icon_color: Option<String>,
    #[serde(default, skip_serializing_if = "crate::usage::is_default")]
    pub usage: crate::usage::UsageOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<String>,
    #[serde(default, skip_serializing_if = "crate::netmon::is_default")]
    pub net: crate::netmon::NetworkOptions,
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
    Gpu,
    Ram,
    Ping,
    Download,
    Upload,
    Timer,
    Codex,
    Claude,
    Antigravity,
    // Discord dynamic widgets
    DiscordMute,
    DiscordDeafen,
    DiscordScreenShare,
    DiscordLeaveCall,
    DiscordSoundboard,
    DiscordStatus,
    // League of Legends dynamic widgets
    LolObjectives,
    LolDragon,
    LolBaron,
    LolNexus,
    LolInhibitors,
    LolCs,
    LolGold,
    LolKda,
    LolAllyTeam,
    LolEnemyTeam,
    LolAlly0,
    LolAlly1,
    LolAlly2,
    LolAlly3,
    LolAlly4,
    LolEnemy0,
    LolEnemy1,
    LolEnemy2,
    LolEnemy3,
    LolEnemy4,
}

impl WidgetKind {
    pub fn sys_metric(self) -> Option<crate::render::liquid::SysMetric> {
        use crate::render::liquid::SysMetric;
        match self {
            Self::Cpu => Some(SysMetric::Cpu),
            Self::Gpu => Some(SysMetric::Gpu),
            Self::Ram => Some(SysMetric::Ram),
            _ => None,
        }
    }

    pub fn net_metric(self) -> Option<crate::render::liquid::NetMetric> {
        use crate::render::liquid::NetMetric;
        match self {
            Self::Ping => Some(NetMetric::Ping),
            Self::Download => Some(NetMetric::Download),
            Self::Upload => Some(NetMetric::Upload),
            _ => None,
        }
    }

    pub fn is_discord(self) -> bool {
        matches!(
            self,
            Self::DiscordMute
                | Self::DiscordDeafen
                | Self::DiscordScreenShare
                | Self::DiscordLeaveCall
                | Self::DiscordSoundboard
                | Self::DiscordStatus
        )
    }

    pub fn is_lol(self) -> bool {
        matches!(
            self,
            Self::LolObjectives
                | Self::LolDragon
                | Self::LolBaron
                | Self::LolNexus
                | Self::LolInhibitors
                | Self::LolCs
                | Self::LolGold
                | Self::LolKda
                | Self::LolAllyTeam
                | Self::LolEnemyTeam
                | Self::LolAlly0
                | Self::LolAlly1
                | Self::LolAlly2
                | Self::LolAlly3
                | Self::LolAlly4
                | Self::LolEnemy0
                | Self::LolEnemy1
                | Self::LolEnemy2
                | Self::LolEnemy3
                | Self::LolEnemy4
        )
    }

    /// Returns `Some((is_enemy, slot_index_0_to_4))` for individual LoL champion timer widgets.
    pub fn lol_player_slot(self) -> Option<(bool, usize)> {
        match self {
            Self::LolAlly0 => Some((false, 0)),
            Self::LolAlly1 => Some((false, 1)),
            Self::LolAlly2 => Some((false, 2)),
            Self::LolAlly3 => Some((false, 3)),
            Self::LolAlly4 => Some((false, 4)),
            Self::LolEnemy0 => Some((true, 0)),
            Self::LolEnemy1 => Some((true, 1)),
            Self::LolEnemy2 => Some((true, 2)),
            Self::LolEnemy3 => Some((true, 3)),
            Self::LolEnemy4 => Some((true, 4)),
            _ => None,
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude",
            Self::Antigravity => "Antigravity (Gemini)",
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
            Self::Ram => "RAM",
            Self::Ping => "Ping",
            Self::Download => "Download Speed",
            Self::Upload => "Upload Speed",
            Self::Clock => "Clock",
            Self::Timer => "Stopwatch Timer",
            Self::DiscordMute => "Discord: Mute Mic",
            Self::DiscordDeafen => "Discord: Deafen",
            Self::DiscordScreenShare => "Discord: Screen Share",
            Self::DiscordLeaveCall => "Discord: Leave Call",
            Self::DiscordSoundboard => "Discord: Soundboard",
            Self::DiscordStatus => "Discord: Voice Status",
            Self::LolObjectives => "LoL: Objectives (Drag/Baron)",
            Self::LolDragon => "LoL: Dragon / Elder",
            Self::LolBaron => "LoL: Baron / Herald",
            Self::LolNexus => "LoL: Nexus & Turrets",
            Self::LolInhibitors => "LoL: Inhibitors",
            Self::LolCs => "LoL: CS & CS/min",
            Self::LolGold => "LoL: Current Gold",
            Self::LolKda => "LoL: KDA & Level",
            Self::LolAllyTeam => "LoL: Ally Team Overview",
            Self::LolEnemyTeam => "LoL: Enemy Team Overview",
            Self::LolAlly0 => "LoL: Ally 1 (TOP)",
            Self::LolAlly1 => "LoL: Ally 2 (JNG)",
            Self::LolAlly2 => "LoL: Ally 3 (MID)",
            Self::LolAlly3 => "LoL: Ally 4 (BOT)",
            Self::LolAlly4 => "LoL: Ally 5 (SUP)",
            Self::LolEnemy0 => "LoL: Enemy 1 (TOP)",
            Self::LolEnemy1 => "LoL: Enemy 2 (JNG)",
            Self::LolEnemy2 => "LoL: Enemy 3 (MID)",
            Self::LolEnemy3 => "LoL: Enemy 4 (BOT)",
            Self::LolEnemy4 => "LoL: Enemy 5 (SUP)",
        }
    }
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
        #[serde(default = "default_true")]
        focus_if_running: bool,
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
    /// Toggle between active dynamic screens (or return to an active dynamic screen from a regular page)
    ToggleDynamic,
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
    pub fn resolved_icon_name(&self) -> Option<String> {
        self.icon.clone().or_else(|| match &self.action {
            ActionConfig::Back => Some("back".into()),
            ActionConfig::Folder { .. } => Some("folder".into()),
            ActionConfig::NextPage => Some("next_page".into()),
            ActionConfig::PrevPage => Some("prev_page".into()),
            ActionConfig::GotoPage { .. } => Some("apps".into()),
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
            ActionConfig::ToggleDynamic => Some("bolt".into()),
            ActionConfig::Url { .. } => Some("web".into()),
            ActionConfig::Shell { .. } => Some("terminal".into()),
            ActionConfig::Hotkey { .. } => Some("hotkey".into()),
            ActionConfig::Text { .. } => Some("text".into()),
            ActionConfig::Open { .. } => Some("open".into()),
            _ => None,
        })
    }

    pub fn resolved_icon_rgb(&self, default_icon_color: [u8; 3]) -> [u8; 3] {
        self.icon_color
            .as_deref()
            .map(|s| parse_hex_color(s, default_icon_color))
            .unwrap_or(default_icon_color)
    }

    pub fn to_tile_spec(&self, pressed: bool, default_icon_color: [u8; 3]) -> TileSpec {
        let default_icon = self.resolved_icon_name();
        let icon_color = self.resolved_icon_rgb(default_icon_color);

        let bg = self
            .bg
            .as_deref()
            .map(|s| parse_hex_color(s, [0, 0, 0]))
            .unwrap_or_else(|| {
                if self.image.is_some() {
                    [0, 0, 0]
                } else {
                    [0, 0, 0]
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

        let app_icon_path = if self.image.is_none() && self.icon.is_none() {
            match &self.action {
                ActionConfig::Open { path, .. } if !path.trim().is_empty() => Some(path.clone()),
                _ => None,
            }
        } else {
            None
        };

        let favicon_path = if self.image.is_none() && self.icon.is_none() {
            match &self.action {
                ActionConfig::Url { url, .. } => crate::favicon::ensure_for_url(url)
                    .map(|p| p.to_string_lossy().into_owned()),
                _ => None,
            }
        } else {
            None
        };

        TileSpec {
            bg,
            image_path: self.image.clone(),
            app_icon_path,
            favicon_path,
            icon: default_icon,
            icon_color,
            title: self.title.clone(),
            title_color,
            title_align,
            font_size_x10: (font_size * 10.0).round() as u16,
            outline: true,
            pressed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageTarget {
    Page(usize),
    Folder(String),
    Dynamic(String),
}

impl DeckConfig {
    pub fn default_icon_rgb(&self) -> [u8; 3] {
        self.icon_color
            .as_deref()
            .map(|s| parse_hex_color(s, DEFAULT_ICON_COLOR))
            .unwrap_or(DEFAULT_ICON_COLOR)
    }

    #[allow(dead_code)]
    pub fn page_mut(&mut self, target: &PageTarget) -> Option<&mut PageConfig> {
        match target {
            PageTarget::Page(idx) => self.pages.get_mut(*idx),
            PageTarget::Folder(fid) => self
                .folders
                .iter_mut()
                .find(|f| f.id.eq_ignore_ascii_case(fid)),
            PageTarget::Dynamic(_) => None,
        }
    }

    pub fn page_ref(&self, target: &PageTarget) -> Option<&PageConfig> {
        match target {
            PageTarget::Page(idx) => self.pages.get(*idx),
            PageTarget::Folder(fid) => self
                .folders
                .iter()
                .find(|f| f.id.eq_ignore_ascii_case(fid)),
            PageTarget::Dynamic(_) => None,
        }
    }

    pub fn dynamic_page_ref(&self, id: &str) -> Option<&DynamicPageConfig> {
        self.dynamic_pages
            .iter()
            .find(|d| d.id.eq_ignore_ascii_case(id))
    }

    pub fn dynamic_page_mut(&mut self, id: &str) -> Option<&mut DynamicPageConfig> {
        self.dynamic_pages
            .iter_mut()
            .find(|d| d.id.eq_ignore_ascii_case(id))
    }

    pub fn keys_ref(&self, target: &PageTarget) -> Option<&[KeyConfig]> {
        match target {
            PageTarget::Page(idx) => self.pages.get(*idx).map(|p| p.keys.as_slice()),
            PageTarget::Folder(fid) => self
                .folders
                .iter()
                .find(|f| f.id.eq_ignore_ascii_case(fid))
                .map(|f| f.keys.as_slice()),
            PageTarget::Dynamic(did) => self
                .dynamic_page_ref(did)
                .map(|d| d.keys.as_slice()),
        }
    }

    pub fn keys_mut(&mut self, target: &PageTarget) -> Option<&mut Vec<KeyConfig>> {
        match target {
            PageTarget::Page(idx) => self.pages.get_mut(*idx).map(|p| &mut p.keys),
            PageTarget::Folder(fid) => self
                .folders
                .iter_mut()
                .find(|f| f.id.eq_ignore_ascii_case(fid))
                .map(|f| &mut f.keys),
            PageTarget::Dynamic(did) => self
                .dynamic_page_mut(did)
                .map(|d| &mut d.keys),
        }
    }

    /// Returns all enabled dynamic pages that match the current foreground window or running processes,
    /// ordered by priority (highest first). If `include_running_for_all` is true, any enabled dynamic page
    /// whose `match_processes` is currently running is included even if its auto-switch mode is `Foreground`.
    pub fn active_dynamic_candidates(
        &self,
        fg_exe_lower: Option<&str>,
        fg_title_lower: Option<&str>,
        running_lower: &[String],
    ) -> Vec<String> {
        let mut matched: Vec<(i32, usize, String)> = self
            .dynamic_pages
            .iter()
            .enumerate()
            .filter(|(_, d)| {
                if !d.enabled {
                    return false;
                }
                if d.matches(fg_exe_lower, fg_title_lower, running_lower) {
                    return true;
                }
                // Also include foreground-mode dynamic pages whose app is currently running
                d.match_processes.iter().any(|p| {
                    let needle = p.trim().to_ascii_lowercase();
                    !needle.is_empty() && running_lower.iter().any(|r| r == &needle)
                })
            })
            .map(|(i, d)| (d.priority, i, d.id.clone()))
            .collect();

        // Sort highest priority first, preserving config order on ties
        matched.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        matched.into_iter().map(|(_, _, id)| id).collect()
    }

    /// Finds the highest-priority enabled Dynamic Page matching the current foreground/running apps.
    pub fn find_matching_dynamic_page(
        &self,
        fg_exe_lower: Option<&str>,
        fg_title_lower: Option<&str>,
        running_lower: &[String],
    ) -> Option<&DynamicPageConfig> {
        if !self.dynamic_auto_switch {
            return None;
        }
        self.dynamic_pages
            .iter()
            .filter(|d| d.matches(fg_exe_lower, fg_title_lower, running_lower))
            .max_by_key(|d| d.priority)
    }

    pub fn page_display_name(&self, target: &PageTarget) -> String {
        match target {
            PageTarget::Page(idx) => self
                .pages
                .get(*idx)
                .map(|p| {
                    if p.name.is_empty() {
                        if *idx == 0 {
                            "Home".into()
                        } else {
                            format!("Page {}", idx + 1)
                        }
                    } else {
                        p.name.clone()
                    }
                })
                .unwrap_or_else(|| format!("Page {}", idx + 1)),
            PageTarget::Folder(fid) => self
                .folders
                .iter()
                .find(|f| f.id.eq_ignore_ascii_case(fid))
                .map(|f| {
                    if f.name.is_empty() {
                        f.id.clone()
                    } else {
                        f.name.clone()
                    }
                })
                .unwrap_or_else(|| fid.clone()),
            PageTarget::Dynamic(did) => self
                .dynamic_page_ref(did)
                .map(DynamicPageConfig::display_name)
                .unwrap_or_else(|| did.clone()),
        }
    }

    /// Moves key at `src_idx` from `src` into the first empty slot (`0..key_count`) on `dst`.
    /// Returns `Ok(dest_slot)` on success, or `Err(reason)` leaving config unchanged.
    pub fn move_key_to_first_empty(
        &mut self,
        src: &PageTarget,
        src_idx: usize,
        dst: &PageTarget,
        key_count: usize,
    ) -> Result<usize, &'static str> {
        if src == dst {
            return Err("Source and destination are the same");
        }
        let has_src = self
            .keys_ref(src)
            .is_some_and(|keys| keys.iter().any(|k| k.index == src_idx));
        if !has_src {
            return Err("Source key is empty");
        }
        let dst_slot = {
            let dst_keys = self.keys_ref(dst).ok_or("Destination page not found")?;
            (0..key_count)
                .find(|slot| !dst_keys.iter().any(|k| k.index == *slot))
                .ok_or("Destination page is full")?
        };
        let mut key = {
            let src_keys = self.keys_mut(src).ok_or("Source page not found")?;
            let pos = src_keys
                .iter()
                .position(|k| k.index == src_idx)
                .ok_or("Source key is empty")?;
            src_keys.remove(pos)
        };
        key.index = dst_slot;
        let dst_keys = self.keys_mut(dst).ok_or("Destination page not found")?;
        dst_keys.push(key);
        dst_keys.sort_by_key(|k| k.index);
        Ok(dst_slot)
    }

    /// Moves key at `src_idx` on `src` to exact slot `dst_idx` on `dst`.
    /// If `dst_idx` is already occupied on `dst`, swaps the two keys across pages.
    /// Returns `Ok(swapped)` where `swapped` is `true` if a key was swapped back to `src`.
    pub fn move_or_swap_key_across(
        &mut self,
        src: &PageTarget,
        src_idx: usize,
        dst: &PageTarget,
        dst_idx: usize,
    ) -> Result<bool, &'static str> {
        if src == dst {
            if src_idx == dst_idx {
                return Ok(false);
            }
            let keys = self.keys_mut(src).ok_or("Page not found")?;
            let ka = keys.iter().find(|k| k.index == src_idx).cloned();
            let kb = keys.iter().find(|k| k.index == dst_idx).cloned();
            let swapped = ka.is_some() && kb.is_some();
            keys.retain(|k| k.index != src_idx && k.index != dst_idx);
            if let Some(mut k) = ka {
                k.index = dst_idx;
                keys.push(k);
            }
            if let Some(mut k) = kb {
                k.index = src_idx;
                keys.push(k);
            }
            keys.sort_by_key(|k| k.index);
            return Ok(swapped);
        }

        let has_src = self
            .keys_ref(src)
            .is_some_and(|keys| keys.iter().any(|k| k.index == src_idx));
        if !has_src {
            return Err("Source key is empty");
        }
        if self.keys_ref(dst).is_none() {
            return Err("Destination page not found");
        }

        let mut src_key = {
            let src_keys = self.keys_mut(src).ok_or("Source page not found")?;
            let pos = src_keys
                .iter()
                .position(|k| k.index == src_idx)
                .ok_or("Source key is empty")?;
            src_keys.remove(pos)
        };
        let dst_existing = {
            let dst_keys = self.keys_mut(dst).ok_or("Destination page not found")?;
            let existing = dst_keys
                .iter()
                .position(|k| k.index == dst_idx)
                .map(|pos| dst_keys.remove(pos));
            src_key.index = dst_idx;
            dst_keys.push(src_key);
            dst_keys.sort_by_key(|k| k.index);
            existing
        };
        let swapped = if let Some(mut back_key) = dst_existing {
            back_key.index = src_idx;
            if let Some(src_keys) = self.keys_mut(src) {
                src_keys.push(back_key);
                src_keys.sort_by_key(|k| k.index);
            }
            true
        } else {
            false
        };
        Ok(swapped)
    }

    pub fn load_toml(path: &Path) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        let mut cfg: Self = toml::from_str(&text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("TOML parse error: {e}")))?;
        cfg.migrate_legacy_backgrounds();
        Ok(cfg)
    }

    /// Older builds defaulted key backgrounds to `#1f1f23` and live widgets to `#0e1016`.
    /// Both defaults are now pure black, so convert any key still using them.
    fn migrate_legacy_backgrounds(&mut self) {
        let fix = |keys: &mut Vec<KeyConfig>| {
            for kc in keys.iter_mut() {
                if let Some(bg) = kc.bg.as_deref() {
                    let bg = bg.trim().to_ascii_lowercase();
                    if bg == "#1f1f23" || bg == "#0e1016" {
                        kc.bg = Some("#000000".into());
                    }
                }
            }
        };
        for p in self.pages.iter_mut().chain(self.folders.iter_mut()) {
            fix(&mut p.keys);
        }
        for p in self.dynamic_pages.iter_mut() {
            fix(&mut p.keys);
        }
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

    /// The layout shipped with FastDeck (`assets/default.toml`), prepared for this PC:
    /// `%VAR%` paths in Open actions are expanded, and keys whose app is not installed are removed.
    pub fn bundled_default() -> Self {
        let mut cfg: Self = toml::from_str(BUNDLED_DEFAULT_TOML)
            .expect("assets/default.toml must parse as a DeckConfig");
        cfg.migrate_legacy_backgrounds();
        let prune = |keys: &mut Vec<KeyConfig>| {
            keys.retain_mut(|kc| match &mut kc.action {
                ActionConfig::Open { path, .. } => match resolve_bundled_path(path) {
                    Some(found) => {
                        *path = found;
                        true
                    }
                    None => false,
                },
                _ => true,
            });
        };
        for p in cfg.pages.iter_mut().chain(cfg.folders.iter_mut()) {
            prune(&mut p.keys);
        }
        for p in cfg.dynamic_pages.iter_mut() {
            prune(&mut p.keys);
        }
        cfg
    }

    /// Small built-in deck used as a fixture by the tests.
    #[cfg(test)]
    pub fn default_demo() -> Self {
        let make_key = |index: usize,
                        title: &str,
                        icon: &str,
                        widget: Option<WidgetKind>,
                        action: ActionConfig| KeyConfig {
            index,
            title: Some(title.into()),
            title_color: Some("#ffffff".into()),
            title_align: Some("bottom".into()),
            font_size: Some(13.0),
            bg: Some("#000000".into()),
            image: None,
            icon: Some(icon.into()),
            icon_color: None,
            usage: Default::default(),
            gpu: None,
            net: Default::default(),
            widget,
            action,
        };

        let back_key = || make_key(0, "Back", "back", None, ActionConfig::Back);

        Self {
            brightness: 100,
            sleep_timeout_secs: 0,
            web_port: 47321,
            dynamic_auto_switch: true,
            icon_color: None,
            pages: vec![
                PageConfig {
                    id: "home".into(),
                    name: "Home".into(),
                    keys: vec![
                        make_key(
                            0,
                            "Streaming",
                            "folder",
                            None,
                            ActionConfig::Folder {
                                folder_id: "streaming".into(),
                            },
                        ),
                        make_key(
                            1,
                            "Screenshot",
                            "screenshot",
                            None,
                            ActionConfig::Hotkey {
                                modifiers: vec!["Win".into(), "Shift".into()],
                                key: Some("S".into()),
                                vk: None,
                            },
                        ),
                        make_key(
                            2,
                            "Show desktop",
                            "desktop",
                            None,
                            ActionConfig::Hotkey {
                                modifiers: vec!["Win".into()],
                                key: Some("D".into()),
                                vk: None,
                            },
                        ),
                        make_key(
                            3,
                            "Mute",
                            "mute",
                            None,
                            ActionConfig::Media {
                                command: MediaCommand::Mute,
                            },
                        ),
                        make_key(
                            4,
                            "Audio",
                            "audio",
                            None,
                            ActionConfig::Folder {
                                folder_id: "audio".into(),
                            },
                        ),
                        make_key(5, "Clock", "clock", Some(WidgetKind::Clock), ActionConfig::None),
                        make_key(6, "CPU", "cpu", Some(WidgetKind::Cpu), ActionConfig::None),
                        make_key(
                            7,
                            "Volume down",
                            "vol_down",
                            None,
                            ActionConfig::Media {
                                command: MediaCommand::VolumeDown,
                            },
                        ),
                        make_key(
                            8,
                            "Volume up",
                            "vol_up",
                            None,
                            ActionConfig::Media {
                                command: MediaCommand::VolumeUp,
                            },
                        ),
                        make_key(
                            9,
                            "Play/Pause",
                            "play_pause",
                            None,
                            ActionConfig::Media {
                                command: MediaCommand::PlayPause,
                            },
                        ),
                        make_key(14, "Next page", "next_page", None, ActionConfig::NextPage),
                    ],
                },
                PageConfig {
                    id: "page-2".into(),
                    name: "Page 2".into(),
                    keys: vec![make_key(
                        0,
                        "Prev page",
                        "prev_page",
                        None,
                        ActionConfig::PrevPage,
                    )],
                },
            ],
            folders: vec![
                PageConfig {
                    id: "streaming".into(),
                    name: "Streaming".into(),
                    keys: vec![back_key()],
                },
                PageConfig {
                    id: "audio".into(),
                    name: "Audio".into(),
                    keys: vec![back_key()],
                },
                PageConfig {
                    id: "editing".into(),
                    name: "Editing".into(),
                    keys: vec![back_key()],
                },
                PageConfig {
                    id: "tools".into(),
                    name: "Tools".into(),
                    keys: vec![back_key()],
                },
            ],
            dynamic_pages: default_dynamic_pages(),
        }
    }
}

const BUNDLED_DEFAULT_TOML: &str = include_str!("../assets/default.toml");

/// Program roots an app may live under. A bundled path under one root is also
/// tried under the others, since e.g. Brave installs per-user or per-machine.
const APP_ROOTS: [&str; 3] = ["%ProgramFiles%", "%ProgramFiles(x86)%", "%LOCALAPPDATA%"];

fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match std::env::var(name) {
                    Ok(val) if !name.is_empty() => out.push_str(&val),
                    _ => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Expands a bundled Open path and returns it if the target exists on this PC.
fn resolve_bundled_path(raw: &str) -> Option<String> {
    let mut candidates = vec![raw.to_string()];
    if let Some(root) = APP_ROOTS.iter().find(|r| raw.starts_with(*r)) {
        let tail = &raw[root.len()..];
        candidates.extend(APP_ROOTS.iter().filter(|r| *r != root).map(|r| format!("{r}{tail}")));
    }
    candidates
        .into_iter()
        .map(|c| expand_env_vars(&c))
        .find(|p| !p.contains('%') && Path::new(p).exists())
}

pub fn default_dynamic_pages() -> Vec<DynamicPageConfig> {
    vec![
        preset_discord_dynamic_page(),
        preset_league_dynamic_page(),
    ]
}

fn make_dynamic_key(
    index: usize,
    title: Option<&str>,
    bg: &str,
    icon: Option<&str>,
    widget: Option<WidgetKind>,
    action: ActionConfig,
) -> KeyConfig {
    KeyConfig {
        index,
        title: title.map(|s| s.to_string()),
        title_color: Some("#ffffff".into()),
        title_align: Some("bottom".into()),
        font_size: Some(12.0),
        bg: Some(bg.into()),
        image: None,
        icon: icon.map(|s| s.to_string()),
        icon_color: None,
        usage: Default::default(),
        gpu: None,
        net: Default::default(),
        widget,
        action,
    }
}

pub fn preset_discord_dynamic_page() -> DynamicPageConfig {
    DynamicPageConfig {
        id: "dynamic-discord".into(),
        name: "Discord".into(),
        match_processes: vec![
            "Discord.exe".into(),
            "DiscordPTB.exe".into(),
            "DiscordCanary.exe".into(),
        ],
        match_titles: vec!["Discord".into()],
        enabled: true,
        match_mode: DynamicMatchMode::Foreground,
        priority: 10,
        preset: Some("discord".into()),
        keys: vec![
            make_dynamic_key(
                0,
                Some("Home"),
                "#000000",
                Some("discord_home"),
                None,
                ActionConfig::Back,
            ),
            make_dynamic_key(
                1,
                Some("Mute"),
                "#000000",
                None,
                Some(WidgetKind::DiscordMute),
                ActionConfig::Hotkey {
                    modifiers: vec!["Ctrl".into(), "Shift".into()],
                    key: Some("M".into()),
                    vk: None,
                },
            ),
            make_dynamic_key(
                2,
                Some("Deafen"),
                "#000000",
                None,
                Some(WidgetKind::DiscordDeafen),
                ActionConfig::Hotkey {
                    modifiers: vec!["Ctrl".into(), "Shift".into()],
                    key: Some("D".into()),
                    vk: None,
                },
            ),
            make_dynamic_key(
                3,
                Some("Share"),
                "#000000",
                None,
                Some(WidgetKind::DiscordScreenShare),
                ActionConfig::Hotkey {
                    modifiers: vec!["Ctrl".into(), "Shift".into()],
                    key: Some("S".into()),
                    vk: None,
                },
            ),
            make_dynamic_key(
                4,
                Some("Leave"),
                "#000000",
                None,
                Some(WidgetKind::DiscordLeaveCall),
                ActionConfig::Hotkey {
                    modifiers: vec!["Ctrl".into(), "Shift".into()],
                    key: Some("E".into()),
                    vk: None,
                },
            ),
            make_dynamic_key(
                5,
                Some("Voice"),
                "#000000",
                None,
                Some(WidgetKind::DiscordStatus),
                ActionConfig::None,
            ),
            make_dynamic_key(
                6,
                Some("Soundboard"),
                "#000000",
                None,
                Some(WidgetKind::DiscordSoundboard),
                ActionConfig::Hotkey {
                    modifiers: vec!["Ctrl".into(), "Shift".into()],
                    key: Some("B".into()),
                    vk: None,
                },
            ),
            make_dynamic_key(
                7,
                Some("Settings"),
                "#000000",
                Some("discord_settings"),
                None,
                ActionConfig::Hotkey {
                    modifiers: vec!["Ctrl".into()],
                    key: Some("Comma".into()),
                    vk: None,
                },
            ),
            make_dynamic_key(
                10,
                Some("Vol -"),
                "#181b22",
                Some("vol_down"),
                None,
                ActionConfig::Media {
                    command: MediaCommand::VolumeDown,
                },
            ),
            make_dynamic_key(
                11,
                Some("Vol +"),
                "#181b22",
                Some("vol_up"),
                None,
                ActionConfig::Media {
                    command: MediaCommand::VolumeUp,
                },
            ),
            make_dynamic_key(
                12,
                Some("Play/Pause"),
                "#181b22",
                Some("play_pause"),
                None,
                ActionConfig::Media {
                    command: MediaCommand::PlayPause,
                },
            ),
            make_dynamic_key(
                14,
                Some("Clock"),
                "#000000",
                Some("clock"),
                Some(WidgetKind::Clock),
                ActionConfig::None,
            ),
        ],
    }
}

pub fn preset_league_dynamic_page() -> DynamicPageConfig {
    let mut keys = Vec::with_capacity(15);
    // Row 0 (Keys 0-4): Enemy team death timers + small ultimate timers
    for (slot, widget) in [
        WidgetKind::LolEnemy0,
        WidgetKind::LolEnemy1,
        WidgetKind::LolEnemy2,
        WidgetKind::LolEnemy3,
        WidgetKind::LolEnemy4,
    ]
    .into_iter()
    .enumerate()
    {
        keys.push(make_dynamic_key(
            slot,
            None,
            "#000000",
            None,
            Some(widget),
            ActionConfig::None,
        ));
    }
    // Row 1 (Keys 5-9): Ally team death timers + small ultimate timers
    for (slot, widget) in [
        WidgetKind::LolAlly0,
        WidgetKind::LolAlly1,
        WidgetKind::LolAlly2,
        WidgetKind::LolAlly3,
        WidgetKind::LolAlly4,
    ]
    .into_iter()
    .enumerate()
    {
        keys.push(make_dynamic_key(
            5 + slot,
            None,
            "#000000",
            None,
            Some(widget),
            ActionConfig::None,
        ));
    }
    // Row 2 (Keys 10-14): Objectives, Nexus, Inhibitors, CS, Current Gold
    keys.push(make_dynamic_key(
        10,
        None,
        "#000000",
        None,
        Some(WidgetKind::LolObjectives),
        ActionConfig::None,
    ));
    keys.push(make_dynamic_key(
        11,
        None,
        "#000000",
        None,
        Some(WidgetKind::LolNexus),
        ActionConfig::None,
    ));
    keys.push(make_dynamic_key(
        12,
        None,
        "#000000",
        None,
        Some(WidgetKind::LolInhibitors),
        ActionConfig::None,
    ));
    keys.push(make_dynamic_key(
        13,
        None,
        "#000000",
        None,
        Some(WidgetKind::LolCs),
        ActionConfig::None,
    ));
    keys.push(make_dynamic_key(
        14,
        None,
        "#000000",
        None,
        Some(WidgetKind::LolGold),
        ActionConfig::None,
    ));

    DynamicPageConfig {
        id: "dynamic-league".into(),
        name: "League of Legends".into(),
        match_processes: vec!["League of Legends.exe".into()],
        match_titles: vec!["League of Legends (TM) Client".into()],
        enabled: true,
        match_mode: DynamicMatchMode::Running,
        priority: 50,
        preset: Some("league".into()),
        keys,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn bundled_default_parses_and_is_portable() {
        let cfg = DeckConfig::bundled_default();
        assert_eq!(cfg.pages.len(), 2);
        assert_eq!(cfg.dynamic_pages.len(), 2);
        let all_keys = cfg
            .pages
            .iter()
            .chain(cfg.folders.iter())
            .flat_map(|p| p.keys.iter())
            .chain(cfg.dynamic_pages.iter().flat_map(|p| p.keys.iter()));
        for kc in all_keys {
            assert!(kc.image.is_none(), "bundled keys must not reference local image files");
            if let ActionConfig::Open { path, .. } = &kc.action {
                assert!(!path.contains('%'), "unexpanded path {path}");
                assert!(std::path::Path::new(path).exists(), "missing app kept: {path}");
            }
            if let ActionConfig::Hotkey { key: Some(k), .. } = &kc.action {
                assert!(!matches!(k.as_str(), "F15" | "F16" | "F18"), "personal hotkey {k}");
            }
        }
    }

    #[test]
    fn bundled_paths_fall_back_across_program_roots() {
        assert_eq!(resolve_bundled_path(r"%LOCALAPPDATA%\definitely-not-here\x.exe"), None);
        let win = std::env::var("WINDIR").unwrap();
        assert_eq!(
            resolve_bundled_path(r"%WINDIR%\explorer.exe").as_deref(),
            Some(format!(r"{win}\explorer.exe").as_str())
        );
    }

    use super::*;

    #[test]
    fn move_key_to_other_page_and_folder() {
        let mut cfg = DeckConfig::default_demo();
        // Page 0 has key 6 ("CPU"); Page 1 has key 0 ("Prev page") occupied.
        let slot = cfg
            .move_key_to_first_empty(&PageTarget::Page(0), 6, &PageTarget::Page(1), 15)
            .expect("move should succeed");
        assert_eq!(slot, 1, "should skip occupied slot 0 on Page 2");
        assert!(cfg.pages[0].keys.iter().all(|k| k.index != 6));
        assert_eq!(
            cfg.pages[1]
                .keys
                .iter()
                .find(|k| k.index == 1)
                .and_then(|k| k.widget),
            Some(WidgetKind::Cpu)
        );

        // Move from Page 1 into folder "tools" (slot 0 has Back -> lands on slot 1)
        let fslot = cfg
            .move_key_to_first_empty(
                &PageTarget::Page(1),
                1,
                &PageTarget::Folder("tools".into()),
                15,
            )
            .expect("move to folder should succeed");
        assert_eq!(fslot, 1);
        let tools = cfg.page_ref(&PageTarget::Folder("tools".into())).unwrap();
        assert_eq!(
            tools.keys.iter().find(|k| k.index == 1).and_then(|k| k.widget),
            Some(WidgetKind::Cpu)
        );
    }

    #[test]
    fn move_to_full_page_preserves_source() {
        let mut cfg = DeckConfig::default_demo();
        // Fill Page 1 slots 0..2 with key_count=2
        let mut extra = cfg.pages[0].keys[0].clone();
        extra.index = 1;
        cfg.pages[1].keys.push(extra);
        let err = cfg
            .move_key_to_first_empty(&PageTarget::Page(0), 5, &PageTarget::Page(1), 2)
            .unwrap_err();
        assert!(err.contains("full"));
        assert!(cfg.pages[0].keys.iter().any(|k| k.index == 5));
    }

    #[test]
    fn move_or_swap_across_pages_exact_slot() {
        let mut cfg = DeckConfig::default_demo();
        // Swap Home key 5 (Clock) with Page 2 key 0 (Prev page)
        let swapped = cfg
            .move_or_swap_key_across(&PageTarget::Page(0), 5, &PageTarget::Page(1), 0)
            .expect("swap should succeed");
        assert!(swapped);
        assert_eq!(
            cfg.pages[1].keys.iter().find(|k| k.index == 0).and_then(|k| k.widget),
            Some(WidgetKind::Clock)
        );
        assert!(matches!(
            cfg.pages[0].keys.iter().find(|k| k.index == 5).map(|k| &k.action),
            Some(ActionConfig::PrevPage)
        ));
    }

    #[test]
    fn dynamic_pages_default_migration_and_matching() {
        // Loading a legacy fastdeck.toml without dynamic_pages populates Discord + League presets
        let legacy_toml = r#"
brightness = 80
sleep_timeout_secs = 0
web_port = 47321

[[pages]]
id = "home"
name = "Home"
"#;
        let mut cfg: DeckConfig = toml::from_str(legacy_toml).expect("legacy TOML should parse");
        assert!(cfg.dynamic_auto_switch);
        assert_eq!(cfg.dynamic_pages.len(), 2);
        assert_eq!(cfg.dynamic_pages[0].name, "Discord");
        assert_eq!(cfg.dynamic_pages[1].name, "League of Legends");

        // Foreground Discord matches Discord page
        let m1 = cfg
            .find_matching_dynamic_page(Some("discord.exe"), Some("#general - discord"), &[])
            .expect("should match Discord");
        assert_eq!(m1.id, "dynamic-discord");

        // Running League of Legends beats foreground Discord due to higher priority (50 > 10)
        let running = vec!["discord.exe".to_string(), "league of legends.exe".to_string()];
        let m2 = cfg
            .find_matching_dynamic_page(Some("discord.exe"), Some("discord"), &running)
            .expect("should match League");
        assert_eq!(m2.id, "dynamic-league");

        // Active dynamic candidates returns both League and Discord ordered by priority
        let cands = cfg.active_dynamic_candidates(Some("notepad.exe"), None, &running);
        assert_eq!(cands, vec!["dynamic-league", "dynamic-discord"]);

        // Unmatched foreground + no running League returns None
        assert!(
            cfg.find_matching_dynamic_page(Some("notepad.exe"), Some("Untitled"), &[])
                .is_none()
        );

        // Disabling global auto-switch returns None even when Discord is focused
        cfg.dynamic_auto_switch = false;
        assert!(
            cfg.find_matching_dynamic_page(Some("discord.exe"), Some("discord"), &running)
                .is_none()
        );
    }

    #[test]
    fn move_key_into_dynamic_page() {
        let mut cfg = DeckConfig::default_demo();
        let slot = cfg
            .move_key_to_first_empty(
                &PageTarget::Page(0),
                6,
                &PageTarget::Dynamic("dynamic-discord".into()),
                15,
            )
            .expect("move into dynamic page should succeed");
        let dp = cfg.dynamic_page_ref("dynamic-discord").unwrap();
        assert_eq!(
            dp.keys.iter().find(|k| k.index == slot).and_then(|k| k.widget),
            Some(WidgetKind::Cpu)
        );
    }
}
