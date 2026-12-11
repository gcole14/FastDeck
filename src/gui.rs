use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, FontId, Frame, Layout, Margin, RichText,
    ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Vec2, ViewportCommand,
};

use crate::config::{
    ActionConfig, BrightnessOp, DeckConfig, KeyConfig, MediaCommand, MultiStep, PageConfig,
    WidgetKind,
};
use crate::engine::{EngineCmd, SharedState};
use crate::render::{Renderer, parse_hex_color};
use crate::sysmon::local_clock_strings;
use crate::updater::{
    self, CURRENT_VERSION, REPO_URL, ReleaseInfo, UpdateStatus,
};
use crate::win_dialogs::{
    is_autostart_enabled, open_shell, pick_app_file, pick_image_file, set_autostart_enabled,
    stop_elgato_app,
};

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon_128.png");

fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

pub fn run_desktop_app(
    shared: Arc<Mutex<SharedState>>,
    tx: Sender<EngineCmd>,
    running: Arc<AtomicBool>,
    show_window_flag: Arc<AtomicBool>,
    start_minimized: bool,
) -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("FastDeck — Stream Deck Controller")
        .with_inner_size([1120.0, 720.0])
        .with_min_inner_size([860.0, 560.0]);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    if start_minimized {
        viewport = viewport.with_visible(false);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "FastDeck",
        options,
        Box::new(move |cc| {
            apply_dark_theme(&cc.egui_ctx);
            Ok(Box::new(FastDeckApp::new(
                &cc.egui_ctx,
                shared,
                tx,
                running,
                show_window_flag,
            )))
        }),
    )
}

fn apply_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = Color32::from_rgb(13, 16, 23);
    visuals.panel_fill = Color32::from_rgb(13, 16, 23);
    visuals.extreme_bg_color = Color32::from_rgb(9, 11, 16);
    visuals.faint_bg_color = Color32::from_rgb(20, 24, 34);
    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(20, 24, 34);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(38, 46, 64));
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(26, 32, 46);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(44, 54, 74));
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(35, 44, 64);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(82, 184, 255));
    visuals.widgets.active.bg_fill = Color32::from_rgb(25, 105, 168);
    visuals.selection.bg_fill = Color32::from_rgb(25, 105, 168);
    visuals.selection.stroke = Stroke::new(1.5_f32, Color32::from_rgb(82, 184, 255));
    ctx.set_visuals(visuals);
}

#[derive(Clone)]
struct InspectorDraft {
    key_index: usize,
    title: String,
    title_color: [u8; 3],
    title_align: String,
    font_size: f32,
    bg_color: [u8; 3],
    image_path: String,
    icon: String,
    widget: Option<WidgetKind>,
    action_type: String,
    // Action fields
    hk_ctrl: bool,
    hk_shift: bool,
    hk_alt: bool,
    hk_win: bool,
    hk_key: String,
    hk_vk: Option<u16>,
    recording_hotkey: bool,
    media_cmd: MediaCommand,
    open_path: String,
    open_args: String,
    url: String,
    url_open_in_browser: bool,
    shell_cmd: String,
    text_body: String,
    text_paste_mode: bool,
    text_send_enter: bool,
    folder_id: String,
    goto_page_index: usize,
    brightness_mode: String,
    brightness_set_val: u8,
    multi_steps: Vec<MultiStep>,
}

impl Default for InspectorDraft {
    fn default() -> Self {
        Self {
            key_index: 0,
            title: String::new(),
            title_color: [255, 255, 255],
            title_align: "bottom".into(),
            font_size: 13.0,
            bg_color: [18, 20, 26],
            image_path: String::new(),
            icon: String::new(),
            widget: None,
            action_type: "none".into(),
            hk_ctrl: false,
            hk_shift: false,
            hk_alt: false,
            hk_win: false,
            hk_key: String::new(),
            hk_vk: None,
            recording_hotkey: false,
            media_cmd: MediaCommand::PlayPause,
            open_path: String::new(),
            open_args: String::new(),
            url: String::new(),
            url_open_in_browser: true,
            shell_cmd: String::new(),
            text_body: String::new(),
            text_paste_mode: true,
            text_send_enter: false,
            folder_id: String::new(),
            goto_page_index: 0,
            brightness_mode: "cycle".into(),
            brightness_set_val: 80,
            multi_steps: Vec::new(),
        }
    }
}

impl InspectorDraft {
    fn from_key(index: usize, kc: Option<&KeyConfig>) -> Self {
        let mut d = Self {
            key_index: index,
            ..Default::default()
        };
        let Some(kc) = kc else { return d };
        d.title = kc.title.clone().unwrap_or_default();
        d.title_color = kc
            .title_color
            .as_deref()
            .map(|s| parse_hex_color(s, [255, 255, 255]))
            .unwrap_or([255, 255, 255]);
        d.title_align = kc.title_align.clone().unwrap_or_else(|| "bottom".into());
        d.font_size = kc.font_size.unwrap_or(13.0);
        d.bg_color = kc
            .bg
            .as_deref()
            .map(|s| parse_hex_color(s, [18, 20, 26]))
            .unwrap_or([18, 20, 26]);
        d.image_path = kc.image.clone().unwrap_or_default();
        d.icon = kc.icon.clone().unwrap_or_default();
        d.widget = kc.widget;

        match &kc.action {
            ActionConfig::None => d.action_type = "none".into(),
            ActionConfig::Hotkey { modifiers, key, vk } => {
                d.action_type = "hotkey".into();
                for m in modifiers {
                    match m.to_ascii_lowercase().as_str() {
                        "ctrl" | "lctrl" | "rctrl" | "control" => d.hk_ctrl = true,
                        "shift" | "lshift" | "rshift" => d.hk_shift = true,
                        "alt" | "lalt" | "ralt" | "opt" | "option" => d.hk_alt = true,
                        "win" | "lwin" | "rwin" | "cmd" | "super" => d.hk_win = true,
                        _ => {}
                    }
                }
                d.hk_key = key
                    .clone()
                    .or_else(|| vk.and_then(vk_to_label))
                    .unwrap_or_default();
                d.hk_vk = *vk;
            }
            ActionConfig::Media { command } => {
                d.action_type = "media".into();
                d.media_cmd = *command;
            }
            ActionConfig::Open { path, args } => {
                d.action_type = "open".into();
                d.open_path = path.clone();
                d.open_args = args.clone().unwrap_or_default();
            }
            ActionConfig::Url {
                url,
                open_in_browser,
            } => {
                d.action_type = "url".into();
                d.url = url.clone();
                d.url_open_in_browser = *open_in_browser;
            }
            ActionConfig::Shell { command } => {
                d.action_type = "shell".into();
                d.shell_cmd = command.clone();
            }
            ActionConfig::Text {
                text,
                send_enter,
                paste_mode,
            } => {
                d.action_type = "text".into();
                d.text_body = text.clone();
                d.text_send_enter = *send_enter;
                d.text_paste_mode = *paste_mode;
            }
            ActionConfig::Folder { folder_id } => {
                d.action_type = "folder".into();
                d.folder_id = folder_id.clone();
            }
            ActionConfig::Back => d.action_type = "back".into(),
            ActionConfig::NextPage => d.action_type = "next_page".into(),
            ActionConfig::PrevPage => d.action_type = "prev_page".into(),
            ActionConfig::GotoPage { page_index } => {
                d.action_type = "goto_page".into();
                d.goto_page_index = *page_index;
            }
            ActionConfig::Brightness { mode } => {
                d.action_type = "brightness".into();
                match mode {
                    BrightnessOp::Increase => d.brightness_mode = "increase".into(),
                    BrightnessOp::Decrease => d.brightness_mode = "decrease".into(),
                    BrightnessOp::Cycle => d.brightness_mode = "cycle".into(),
                    BrightnessOp::Set(v) => {
                        d.brightness_mode = "set".into();
                        d.brightness_set_val = *v;
                    }
                }
            }
            ActionConfig::Sleep => d.action_type = "sleep".into(),
            ActionConfig::Multi { steps } => {
                d.action_type = "multi".into();
                d.multi_steps = steps.clone();
            }
        }
        d
    }

    fn to_key_config(&self) -> KeyConfig {
        let action = match self.action_type.as_str() {
            "hotkey" => {
                let mut modifiers = Vec::new();
                if self.hk_ctrl {
                    modifiers.push("Ctrl".into());
                }
                if self.hk_shift {
                    modifiers.push("Shift".into());
                }
                if self.hk_alt {
                    modifiers.push("Alt".into());
                }
                if self.hk_win {
                    modifiers.push("Win".into());
                }
                let trimmed = self.hk_key.trim();
                let key = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
                // Only keep raw vk if key string wasn't changed
                let vk = if key.is_some() { None } else { self.hk_vk };
                ActionConfig::Hotkey { modifiers, key, vk }
            }
            "media" => ActionConfig::Media {
                command: self.media_cmd,
            },
            "open" => ActionConfig::Open {
                path: self.open_path.trim().to_string(),
                args: if self.open_args.trim().is_empty() {
                    None
                } else {
                    Some(self.open_args.trim().to_string())
                },
            },
            "url" => ActionConfig::Url {
                url: self.url.trim().to_string(),
                open_in_browser: self.url_open_in_browser,
            },
            "shell" => ActionConfig::Shell {
                command: self.shell_cmd.clone(),
            },
            "text" => ActionConfig::Text {
                text: self.text_body.clone(),
                send_enter: self.text_send_enter,
                paste_mode: self.text_paste_mode,
            },
            "folder" => ActionConfig::Folder {
                folder_id: self.folder_id.clone(),
            },
            "back" => ActionConfig::Back,
            "next_page" => ActionConfig::NextPage,
            "prev_page" => ActionConfig::PrevPage,
            "goto_page" => ActionConfig::GotoPage {
                page_index: self.goto_page_index,
            },
            "brightness" => {
                let mode = match self.brightness_mode.as_str() {
                    "increase" => BrightnessOp::Increase,
                    "decrease" => BrightnessOp::Decrease,
                    "set" => BrightnessOp::Set(self.brightness_set_val),
                    _ => BrightnessOp::Cycle,
                };
                ActionConfig::Brightness { mode }
            }
            "sleep" => ActionConfig::Sleep,
            "multi" => ActionConfig::Multi {
                steps: self.multi_steps.clone(),
            },
            _ => ActionConfig::None,
        };

        KeyConfig {
            index: self.key_index,
            title: if self.title.is_empty() {
                None
            } else {
                Some(self.title.clone())
            },
            title_color: Some(rgb_to_hex(self.title_color)),
            title_align: Some(self.title_align.clone()),
            font_size: Some(self.font_size),
            bg: Some(rgb_to_hex(self.bg_color)),
            image: if self.image_path.trim().is_empty() {
                None
            } else {
                Some(self.image_path.trim().to_string())
            },
            icon: if self.icon.is_empty() {
                None
            } else {
                Some(self.icon.clone())
            },
            widget: self.widget,
            action,
        }
    }
}

struct FastDeckApp {
    shared: Arc<Mutex<SharedState>>,
    tx: Sender<EngineCmd>,
    running: Arc<AtomicBool>,
    show_window_flag: Arc<AtomicBool>,
    renderer: Renderer,
    logo_tex: Option<TextureHandle>,
    textures: HashMap<usize, TextureHandle>,
    last_revision: u64,
    last_widget_refresh: Instant,
    selected_key: usize,
    draft: InspectorDraft,
    drag_source_key: Option<usize>,
    show_settings: bool,
    close_to_tray: bool,
    autostart: bool,
    rename_page_buf: String,
    renaming_page: bool,
    new_folder_name: String,
    toast: Option<(String, Instant)>,
    force_quit: bool,
    update_state: Arc<Mutex<UpdateStatus>>,
    update_dismissed: bool,
}

impl FastDeckApp {
    fn new(
        ctx: &egui::Context,
        shared: Arc<Mutex<SharedState>>,
        tx: Sender<EngineCmd>,
        running: Arc<AtomicBool>,
        show_window_flag: Arc<AtomicBool>,
    ) -> Self {
        let logo_tex = image::load_from_memory(APP_ICON_PNG).ok().map(|img| {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let ci = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
            ctx.load_texture("app_logo", ci, TextureOptions::LINEAR)
        });
        let update_state = Arc::new(Mutex::new(UpdateStatus::Idle));
        updater::spawn_check_for_updates(Arc::clone(&update_state));

        let mut app = Self {
            shared,
            tx,
            running,
            show_window_flag,
            renderer: Renderer::new(),
            logo_tex,
            textures: HashMap::new(),
            last_revision: 0,
            last_widget_refresh: Instant::now() - Duration::from_secs(2),
            selected_key: 0,
            draft: InspectorDraft::default(),
            drag_source_key: None,
            show_settings: false,
            close_to_tray: true,
            autostart: is_autostart_enabled(),
            rename_page_buf: String::new(),
            renaming_page: false,
            new_folder_name: String::new(),
            toast: None,
            force_quit: false,
            update_state,
            update_dismissed: false,
        };
        app.reload_draft_from_shared();
        app
    }

    fn start_install_update(&mut self, info: ReleaseInfo) {
        let running = Arc::clone(&self.running);
        let tx = self.tx.clone();
        self.force_quit = true;
        updater::spawn_download_and_install(
            info,
            Arc::clone(&self.update_state),
            move || {
                running.store(false, Ordering::SeqCst);
                let _ = tx.send(EngineCmd::Quit);
            },
        );
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn snapshot(&self) -> SharedState {
        self.shared.lock().unwrap().clone()
    }

    fn reload_draft_from_shared(&mut self) {
        let snap = self.snapshot();
        let page = active_page_ref(&snap);
        let kc = page.and_then(|p| p.keys.iter().find(|k| k.index == self.selected_key));
        self.draft = InspectorDraft::from_key(self.selected_key, kc);
    }

    fn refresh_textures(&mut self, ctx: &egui::Context, snap: &SharedState) {
        let cols = snap.device.cols.max(1);
        let rows = snap.device.rows.max(1);
        let count = cols * rows;
        let w = snap.device.key_width.max(72);
        let h = snap.device.key_height.max(72);
        let page = active_page_ref(snap);

        for i in 0..count {
            let kc_opt = page.and_then(|p| p.keys.iter().find(|k| k.index == i));
            let rgb = match kc_opt {
                Some(kc) => {
                    let bg = kc
                        .bg
                        .as_deref()
                        .map(|s| parse_hex_color(s, [16, 20, 30]))
                        .unwrap_or([16, 20, 30]);
                    match kc.widget {
                        Some(WidgetKind::Clock) => {
                            let (t, sub) = local_clock_strings();
                            self.renderer.render_clock_rgb(&t, &sub, bg, [95, 200, 255], w, h)
                        }
                        Some(WidgetKind::Cpu) => {
                            let val = format!("{:.0}%", snap.cpu_pct);
                            let accent = if snap.cpu_pct > 80.0 {
                                [255, 95, 95]
                            } else if snap.cpu_pct > 50.0 {
                                [255, 195, 75]
                            } else {
                                [80, 230, 145]
                            };
                            self.renderer.render_meter_rgb(
                                "CPU",
                                &val,
                                snap.cpu_pct,
                                &snap.cpu_history,
                                bg,
                                accent,
                                w,
                                h,
                            )
                        }
                        Some(WidgetKind::Ram) => {
                            let val = format!("{:.0}%", snap.sys_ram_pct);
                            self.renderer.render_meter_rgb(
                                "RAM",
                                &val,
                                snap.sys_ram_pct,
                                &snap.sys_ram_history,
                                bg,
                                [175, 130, 255],
                                w,
                                h,
                            )
                        }
                        Some(WidgetKind::Timer) => {
                            let (secs, running) = snap.timers.get(&i).copied().unwrap_or((0, false));
                            let t = format!("{:02}:{:02}", secs / 60, secs % 60);
                            let sub = if running { "RUNNING" } else { "TAP" };
                            let accent = if running { [90, 235, 140] } else { [245, 185, 70] };
                            self.renderer.render_clock_rgb(&t, sub, bg, accent, w, h)
                        }
                        None => self.renderer.render_tile_rgb(&kc.to_tile_spec(false), w, h),
                    }
                }
                None => image::RgbImage::from_pixel(w, h, image::Rgb([15, 18, 26])),
            };

            let color_img = ColorImage::from_rgb([w as usize, h as usize], rgb.as_raw());
            let tex = ctx.load_texture(
                format!("key_{i}"),
                color_img,
                TextureOptions::LINEAR,
            );
            self.textures.insert(i, tex);
        }
    }

    fn mutate_active_page<F: FnOnce(&mut PageConfig)>(&mut self, snap: &SharedState, f: F) {
        let mut cfg = snap.config.clone();
        if let Some(fid) = snap.folder_stack.last() {
            if let Some(folder) = cfg.folders.iter_mut().find(|x| x.id.eq_ignore_ascii_case(fid)) {
                f(folder);
            }
        } else if let Some(page) = cfg.pages.get_mut(snap.current_page_index) {
            f(page);
        }
        self.push_config(cfg);
    }

    fn push_config(&mut self, cfg: DeckConfig) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.config = cfg.clone();
            guard.revision = guard.revision.wrapping_add(1);
        }
        let _ = self.tx.send(EngineCmd::UpdateConfig(cfg));
    }

    fn save_draft_to_deck(&mut self, snap: &SharedState) {
        let kc = self.draft.to_key_config();
        let idx = kc.index;
        self.mutate_active_page(snap, |page| {
            page.keys.retain(|k| k.index != idx);
            page.keys.push(kc);
            page.keys.sort_by_key(|k| k.index);
        });
        self.set_toast(format!("Saved Key #{idx} to fastdeck.toml & Stream Deck"));
    }

    fn clear_selected_key(&mut self, snap: &SharedState) {
        let idx = self.selected_key;
        self.mutate_active_page(snap, |page| {
            page.keys.retain(|k| k.index != idx);
        });
        self.draft = InspectorDraft::from_key(idx, None);
        self.set_toast(format!("Cleared Key #{idx}"));
    }

    fn swap_keys(&mut self, snap: &SharedState, a: usize, b: usize) {
        if a == b {
            return;
        }
        self.mutate_active_page(snap, |page| {
            let ka = page.keys.iter().find(|k| k.index == a).cloned();
            let kb = page.keys.iter().find(|k| k.index == b).cloned();
            page.keys.retain(|k| k.index != a && k.index != b);
            if let Some(mut k) = ka {
                k.index = b;
                page.keys.push(k);
            }
            if let Some(mut k) = kb {
                k.index = a;
                page.keys.push(k);
            }
            page.keys.sort_by_key(|k| k.index);
        });
        self.selected_key = b;
        self.set_toast(format!("Swapped Key #{a} ↔ Key #{b}"));
    }

    fn apply_preset(&mut self, snap: &SharedState, preset: &str) {
        let idx = self.selected_key;
        let kc = match preset {
            "clock" => KeyConfig {
                index: idx,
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
            "cpu" => KeyConfig {
                index: idx,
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
            "ram" => KeyConfig {
                index: idx,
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
            "timer" => KeyConfig {
                index: idx,
                title: None,
                title_color: None,
                title_align: None,
                font_size: None,
                bg: Some("#1d1810".into()),
                image: None,
                icon: None,
                widget: Some(WidgetKind::Timer),
                action: ActionConfig::None,
            },
            "screenshot" => KeyConfig {
                index: idx,
                title: Some("Screen\nShot".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#162234".into()),
                image: None,
                icon: Some("hotkey".into()),
                widget: None,
                action: ActionConfig::Hotkey {
                    modifiers: vec!["Win".into(), "Shift".into()],
                    key: Some("S".into()),
                    vk: None,
                },
            },
            "mute" => KeyConfig {
                index: idx,
                title: Some("Mute".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#281418".into()),
                image: None,
                icon: Some("mute".into()),
                widget: None,
                action: ActionConfig::Media {
                    command: MediaCommand::Mute,
                },
            },
            "vol_down" => KeyConfig {
                index: idx,
                title: Some("Vol -".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#12202c".into()),
                image: None,
                icon: Some("vol_down".into()),
                widget: None,
                action: ActionConfig::Media {
                    command: MediaCommand::VolumeDown,
                },
            },
            "vol_up" => KeyConfig {
                index: idx,
                title: Some("Vol +".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#12202c".into()),
                image: None,
                icon: Some("vol_up".into()),
                widget: None,
                action: ActionConfig::Media {
                    command: MediaCommand::VolumeUp,
                },
            },
            "play_pause" => KeyConfig {
                index: idx,
                title: Some("Play".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#11261a".into()),
                image: None,
                icon: Some("play_pause".into()),
                widget: None,
                action: ActionConfig::Media {
                    command: MediaCommand::PlayPause,
                },
            },
            "sleep" => KeyConfig {
                index: idx,
                title: Some("Sleep".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#1a152a".into()),
                image: None,
                icon: Some("sleep".into()),
                widget: None,
                action: ActionConfig::Sleep,
            },
            _ => return,
        };
        self.draft = InspectorDraft::from_key(idx, Some(&kc));
        self.mutate_active_page(snap, |page| {
            page.keys.retain(|k| k.index != idx);
            page.keys.push(kc);
            page.keys.sort_by_key(|k| k.index);
        });
        self.set_toast(format!("Applied '{preset}' preset to Key #{idx}"));
    }

    fn create_new_folder(&mut self, snap: &SharedState, name: &str, link_to_selected: bool) {
        let clean = if name.trim().is_empty() {
            format!("Folder {}", snap.config.folders.len() + 1)
        } else {
            name.trim().to_string()
        };
        let id = format!(
            "folder-{}-{}",
            clean
                .to_ascii_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>(),
            snap.config.folders.len() + 1
        );
        let mut cfg = snap.config.clone();
        cfg.folders.push(PageConfig {
            id: id.clone(),
            name: clean.clone(),
            keys: vec![KeyConfig {
                index: 0,
                title: Some("Back".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#141b28".into()),
                image: None,
                icon: Some("back".into()),
                widget: None,
                action: ActionConfig::Back,
            }],
        });

        if link_to_selected {
            let idx = self.selected_key;
            let link_key = KeyConfig {
                index: idx,
                title: Some(clean.clone()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.5),
                bg: Some("#211c12".into()),
                image: None,
                icon: Some("folder".into()),
                widget: None,
                action: ActionConfig::Folder {
                    folder_id: id.clone(),
                },
            };
            if let Some(fid) = snap.folder_stack.last() {
                if let Some(f) = cfg.folders.iter_mut().find(|x| x.id.eq_ignore_ascii_case(fid)) {
                    f.keys.retain(|k| k.index != idx);
                    f.keys.push(link_key);
                }
            } else if let Some(p) = cfg.pages.get_mut(snap.current_page_index) {
                p.keys.retain(|k| k.index != idx);
                p.keys.push(link_key);
            }
        }
        self.push_config(cfg);
        self.set_toast(format!("Created folder '{clean}'"));
    }
}

impl eframe::App for FastDeckApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Wake up from system tray double-click / "Show Window"
        if self.show_window_flag.swap(false, Ordering::SeqCst) {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }

        // Shutdown cleanly if tray requested Quit
        if !self.running.load(Ordering::Relaxed) {
            self.force_quit = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        // Intercept window X button -> hide to tray when enabled
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.close_to_tray && !self.force_quit {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            } else {
                let _ = self.tx.send(EngineCmd::Quit);
            }
        }

        let snap = self.snapshot();

        // Sync draft & textures whenever backend state revision changes
        if snap.revision != self.last_revision {
            self.last_revision = snap.revision;
            self.renderer.clear_caches();
            self.refresh_textures(ctx, &snap);
            let page = active_page_ref(&snap);
            let kc = page.and_then(|p| p.keys.iter().find(|k| k.index == self.selected_key));
            if !self.draft.recording_hotkey {
                self.draft = InspectorDraft::from_key(self.selected_key, kc);
            }
        } else if self.last_widget_refresh.elapsed() >= Duration::from_secs(1) {
            self.last_widget_refresh = Instant::now();
            self.refresh_textures(ctx, &snap);
        }

        // Capture interactive hotkey recording when active
        if self.draft.recording_hotkey {
            ctx.input(|i| {
                for ev in &i.events {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } = ev
                    {
                        if let Some(name) = egui_key_to_name(*key) {
                            self.draft.hk_ctrl = modifiers.ctrl;
                            self.draft.hk_shift = modifiers.shift;
                            self.draft.hk_alt = modifiers.alt;
                            self.draft.hk_win = modifiers.mac_cmd || modifiers.command && !modifiers.ctrl;
                            self.draft.hk_key = name.to_string();
                            self.draft.hk_vk = None;
                            self.draft.recording_hotkey = false;
                        }
                    }
                }
            });
        }

        // Gentle 250ms tick so tray wakeups & live widgets stay responsive with ~0% idle CPU
        ctx.request_repaint_after(Duration::from_millis(250));

        // === TOP BAR ===
        egui::TopBottomPanel::top("top_bar")
            .frame(
                Frame::new()
                    .fill(Color32::from_rgb(18, 22, 32))
                    .inner_margin(Margin::symmetric(16, 10))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(35, 42, 58))),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(ref logo) = self.logo_tex {
                        ui.add(egui::Image::new((logo.id(), Vec2::splat(24.0))));
                    }
                    ui.label(
                        RichText::new("FastDeck")
                            .strong()
                            .size(18.0)
                            .color(Color32::from_rgb(235, 242, 255)),
                    );
                    ui.add_space(6.0);

                    // Hardware status pill
                    let (dot_color, status_text) = if snap.device.connected {
                        (
                            Color32::from_rgb(78, 224, 142),
                            format!(
                                "{} · {} · FW {}",
                                snap.device.name, snap.device.serial, snap.device.firmware
                            ),
                        )
                    } else {
                        (
                            Color32::from_rgb(245, 170, 75),
                            "Waiting for Stream Deck USB...".into(),
                        )
                    };
                    Frame::new()
                        .fill(Color32::from_rgb(24, 30, 44))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(10, 4))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(42, 52, 72)))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(dot_color).size(11.0));
                                ui.label(RichText::new(status_text).size(12.0));
                            });
                        });

                    // RAM badge
                    Frame::new()
                        .fill(Color32::from_rgb(17, 38, 28))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(9, 4))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(36, 74, 56)))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("RAM {:.1} MB", snap.ram_mb))
                                    .size(12.0)
                                    .color(Color32::from_rgb(95, 235, 155)),
                            );
                        });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Quit").clicked() {
                            self.force_quit = true;
                            let _ = self.tx.send(EngineCmd::Quit);
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                        let has_update = matches!(
                            *self.update_state.lock().unwrap(),
                            UpdateStatus::Available(_)
                        );
                        let settings_lbl = if has_update {
                            "Settings ●"
                        } else {
                            "Settings"
                        };
                        if ui.selectable_label(self.show_settings, settings_lbl).clicked() {
                            self.show_settings = !self.show_settings;
                        }
                        if ui.button("Refresh").on_hover_text("Re-push all key icons to the Stream Deck").clicked() {
                            let _ = self.tx.send(EngineCmd::ForceRefresh);
                            self.set_toast("Refreshed all keys on Stream Deck");
                        }
                        if ui.button("Import Elgato").clicked() {
                            let _ = self.tx.send(EngineCmd::ImportElgato);
                            self.set_toast("Imported Elgato ProfilesV3");
                        }
                        let sleep_lbl = if snap.sleeping { "Wake" } else { "Sleep" };
                        if ui.button(sleep_lbl).clicked() {
                            let _ = self.tx.send(EngineCmd::ToggleSleep);
                        }

                        // Brightness slider
                        let mut bright = snap.brightness as i32;
                        ui.label(RichText::new(format!("{}%", bright)).size(12.0));
                        let slider = ui.add(
                            egui::Slider::new(&mut bright, 0..=100)
                                .show_value(false)
                                .trailing_fill(true),
                        );
                        if slider.changed() {
                            let _ = self.tx.send(EngineCmd::SetBrightness(bright as u8));
                        }
                        ui.label(RichText::new("Brightness").size(12.0).color(Color32::GRAY));
                    });
                });
            });

        // === ELGATO CONFLICT WARNING BANNER ===
        if snap.elgato_conflict {
            egui::TopBottomPanel::top("conflict_banner")
                .frame(
                    Frame::new()
                        .fill(Color32::from_rgb(78, 28, 22))
                        .inner_margin(Margin::symmetric(16, 8))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(175, 65, 52))),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("⚠ Official Elgato StreamDeck.exe is running and will overwrite/glitch keys!")
                                .strong()
                                .color(Color32::from_rgb(255, 220, 210)),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Stop Elgato App & Refresh Deck").clicked() {
                                let n = stop_elgato_app();
                                let _ = self.tx.send(EngineCmd::ForceRefresh);
                                self.set_toast(format!("Stopped Elgato StreamDeck ({n} proc) & refreshed deck"));
                            }
                        });
                    });
                });
        }

        // === UPDATE AVAILABLE / PROGRESS BANNER ===
        let upd_snap = self.update_state.lock().unwrap().clone();
        match upd_snap {
            UpdateStatus::Available(info) if !self.update_dismissed => {
                egui::TopBottomPanel::top("update_banner")
                    .frame(
                        Frame::new()
                            .fill(Color32::from_rgb(14, 44, 52))
                            .inner_margin(Margin::symmetric(16, 8))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(46, 210, 185))),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "✨ FastDeck v{} is available! (current: v{})",
                                    info.version, CURRENT_VERSION
                                ))
                                .strong()
                                .color(Color32::from_rgb(175, 255, 240)),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Dismiss").clicked() {
                                    self.update_dismissed = true;
                                }
                                if ui.small_button("Release Notes").clicked() {
                                    open_shell(&info.html_url);
                                }
                                let upd_btn = egui::Button::new(
                                    RichText::new("Update & Restart")
                                        .strong()
                                        .color(Color32::from_rgb(8, 22, 26)),
                                )
                                .fill(Color32::from_rgb(55, 232, 198));
                                if ui.add(upd_btn).clicked() {
                                    self.start_install_update(info.clone());
                                }
                            });
                        });
                    });
            }
            UpdateStatus::Downloading { version, progress } => {
                egui::TopBottomPanel::top("update_banner")
                    .frame(
                        Frame::new()
                            .fill(Color32::from_rgb(14, 44, 52))
                            .inner_margin(Margin::symmetric(16, 8))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(46, 210, 185))),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Downloading FastDeck v{version}... {:.0}%",
                                    progress * 100.0
                                ))
                                .strong()
                                .color(Color32::from_rgb(175, 255, 240)),
                            );
                            ui.add(egui::ProgressBar::new(progress).desired_width(220.0));
                        });
                    });
            }
            UpdateStatus::Installing { version } => {
                egui::TopBottomPanel::top("update_banner")
                    .frame(
                        Frame::new()
                            .fill(Color32::from_rgb(14, 44, 52))
                            .inner_margin(Margin::symmetric(16, 8))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(46, 210, 185))),
                    )
                    .show(ctx, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "Installing FastDeck v{version} and restarting..."
                            ))
                            .strong()
                            .color(Color32::from_rgb(175, 255, 240)),
                        );
                    });
            }
            _ => {}
        }

        // === BOTTOM STATUS / TOAST BAR ===
        egui::TopBottomPanel::bottom("bottom_bar")
            .frame(
                Frame::new()
                    .fill(Color32::from_rgb(16, 19, 28))
                    .inner_margin(Margin::symmetric(16, 6))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(32, 38, 52))),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some((ref msg, ts)) = self.toast {
                        if ts.elapsed() < Duration::from_secs(4) {
                            ui.label(
                                RichText::new(format!("✓ {msg}"))
                                    .color(Color32::from_rgb(90, 235, 150))
                                    .size(12.0),
                            );
                        } else {
                            ui.label(
                                RichText::new("Drag keys to swap · Click to edit · Double-click to trigger")
                                    .color(Color32::from_rgb(130, 142, 168))
                                    .size(12.0),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("Drag keys to swap · Click to edit · Double-click to trigger")
                                .color(Color32::from_rgb(130, 142, 168))
                                .size(12.0),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("Config: {}", snap.config_path))
                                .color(Color32::from_rgb(115, 125, 148))
                                .size(11.5),
                        );
                    });
                });
            });

        // === RIGHT INSPECTOR PANEL ===
        egui::SidePanel::right("inspector")
            .resizable(true)
            .default_width(370.0)
            .min_width(320.0)
            .frame(
                Frame::new()
                    .fill(Color32::from_rgb(18, 22, 32))
                    .inner_margin(Margin::same(16))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(35, 42, 58))),
            )
            .show(ctx, |ui| {
                if self.show_settings {
                    self.ui_settings_panel(ui, &snap);
                } else {
                    self.ui_inspector_panel(ui, &snap);
                }
            });

        // === CENTER DECK CANVAS ===
        egui::CentralPanel::default()
            .frame(Frame::new().fill(Color32::from_rgb(13, 16, 23)).inner_margin(Margin::same(20)))
            .show(ctx, |ui| {
                self.ui_pages_and_folders_bar(ui, &snap);
                ui.add_space(16.0);
                self.ui_deck_grid(ui, &snap);
                ui.add_space(18.0);
                self.ui_presets_bar(ui, &snap);
            });
    }
}

impl FastDeckApp {
    fn ui_pages_and_folders_bar(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        // Pages row
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Pages:").strong().size(12.5).color(Color32::from_rgb(150, 162, 186)));
            for (idx, p) in snap.config.pages.iter().enumerate() {
                let active = snap.folder_stack.is_empty() && idx == snap.current_page_index;
                let label = if p.name.is_empty() {
                    format!("Page {}", idx + 1)
                } else {
                    p.name.clone()
                };
                if ui.selectable_label(active, label).clicked() {
                    let _ = self.tx.send(EngineCmd::SelectPage(idx));
                }
            }

            if ui.small_button("+ Page").clicked() {
                let mut cfg = snap.config.clone();
                let n = cfg.pages.len() + 1;
                cfg.pages.push(PageConfig {
                    id: format!("page-{n}"),
                    name: format!("Page {n}"),
                    keys: Vec::new(),
                });
                let new_idx = cfg.pages.len() - 1;
                self.push_config(cfg);
                let _ = self.tx.send(EngineCmd::SelectPage(new_idx));
                self.set_toast(format!("Added Page {n}"));
            }

            if snap.folder_stack.is_empty() {
                if self.renaming_page {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.rename_page_buf)
                            .desired_width(110.0),
                    );
                    if ui.small_button("OK").clicked()
                        || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        let mut cfg = snap.config.clone();
                        if let Some(p) = cfg.pages.get_mut(snap.current_page_index) {
                            if !self.rename_page_buf.trim().is_empty() {
                                p.name = self.rename_page_buf.trim().to_string();
                            }
                        }
                        self.push_config(cfg);
                        self.renaming_page = false;
                    }
                } else if ui.small_button("Rename").clicked() {
                    self.rename_page_buf = snap
                        .config
                        .pages
                        .get(snap.current_page_index)
                        .map(|p| p.name.clone())
                        .unwrap_or_default();
                    self.renaming_page = true;
                }

                if snap.config.pages.len() > 1 && ui.small_button("Delete Page").clicked() {
                    let mut cfg = snap.config.clone();
                    cfg.pages.remove(snap.current_page_index);
                    self.push_config(cfg);
                    self.set_toast("Deleted page");
                }
            }
        });

        ui.add_space(6.0);

        // Folders row & breadcrumb
        ui.horizontal_wrapped(|ui| {
            if !snap.folder_stack.is_empty() {
                if ui.button("← Back").clicked() {
                    let _ = self.tx.send(EngineCmd::BackFolder);
                }
                let cur_id = snap.folder_stack.last().unwrap();
                let fname = folder_display_name(&snap.config, cur_id);
                ui.label(
                    RichText::new(format!("Editing Folder: {fname}"))
                        .strong()
                        .color(Color32::from_rgb(245, 195, 85)),
                );
            } else {
                ui.label(RichText::new("Folders:").strong().size(12.5).color(Color32::from_rgb(150, 162, 186)));
                for f in &snap.config.folders {
                    let fname = folder_display_name(&snap.config, &f.id);
                    if ui.small_button(format!("📁 {fname}")).clicked() {
                        let _ = self.tx.send(EngineCmd::OpenFolder(f.id.clone()));
                    }
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_folder_name)
                        .hint_text("New folder...")
                        .desired_width(105.0),
                );
                if ui.small_button("+ Folder").clicked() {
                    let name = self.new_folder_name.clone();
                    self.new_folder_name.clear();
                    self.create_new_folder(snap, &name, false);
                }
            }
        });
    }

    fn ui_deck_grid(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        let cols = snap.device.cols.max(1);
        let rows = snap.device.rows.max(1);
        let key_size = Vec2::splat(102.0);
        let spacing = 14.0;

        let mut drop_pair: Option<(usize, usize)> = None;

        ui.vertical_centered(|ui| {
            Frame::new()
                .fill(Color32::from_rgb(9, 11, 16))
                .corner_radius(CornerRadius::same(22))
                .inner_margin(Margin::same(22))
                .stroke(Stroke::new(2.0_f32, Color32::from_rgb(36, 44, 62)))
                .show(ui, |ui| {
                    egui::Grid::new("stream_deck_grid")
                        .spacing(Vec2::splat(spacing))
                        .show(ui, |ui| {
                            for r in 0..rows {
                                for c in 0..cols {
                                    let idx = r * cols + c;
                                    let is_selected = idx == self.selected_key;
                                    let (rect, resp) =
                                        ui.allocate_exact_size(key_size, Sense::click_and_drag());

                                    let is_hovered = resp.hovered();
                                    let is_drag_target = self.drag_source_key.is_some()
                                        && self.drag_source_key != Some(idx)
                                        && is_hovered;

                                    let border_color = if is_drag_target {
                                        Color32::from_rgb(90, 235, 145)
                                    } else if is_selected {
                                        Color32::from_rgb(82, 184, 255)
                                    } else if is_hovered {
                                        Color32::from_rgb(95, 118, 155)
                                    } else {
                                        Color32::from_rgb(42, 50, 68)
                                    };
                                    let border_width: f32 = if is_selected || is_drag_target { 2.5 } else { 1.5 };

                                    let painter = ui.painter();
                                    painter.rect_filled(
                                        rect,
                                        CornerRadius::same(14),
                                        Color32::from_rgb(16, 19, 28),
                                    );

                                    if let Some(tex) = self.textures.get(&idx) {
                                        let inner = rect.shrink(3.0);
                                        painter.image(
                                            tex.id(),
                                            inner,
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            Color32::WHITE,
                                        );
                                    }

                                    painter.rect_stroke(
                                        rect,
                                        CornerRadius::same(14),
                                        Stroke::new(border_width, border_color),
                                        egui::StrokeKind::Inside,
                                    );

                                    // Subtle key number badge
                                    painter.text(
                                        rect.left_top() + Vec2::new(7.0, 5.0),
                                        egui::Align2::LEFT_TOP,
                                        format!("{idx}"),
                                        FontId::proportional(10.0),
                                        Color32::from_rgba_unmultiplied(255, 255, 255, 120),
                                    );

                                    if resp.clicked() {
                                        self.selected_key = idx;
                                        let page = active_page_ref(snap);
                                        let kc = page.and_then(|p| p.keys.iter().find(|k| k.index == idx));
                                        self.draft = InspectorDraft::from_key(idx, kc);
                                    }
                                    if resp.double_clicked() {
                                        let _ = self.tx.send(EngineCmd::SimulateKey(idx));
                                    }
                                    if resp.drag_started() {
                                        self.drag_source_key = Some(idx);
                                    }
                                    if is_drag_target && ui.input(|i| i.pointer.any_released()) {
                                        if let Some(src) = self.drag_source_key {
                                            drop_pair = Some((src, idx));
                                        }
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
        });

        if ui.input(|i| i.pointer.any_released()) {
            if let Some((a, b)) = drop_pair {
                self.swap_keys(snap, a, b);
            }
            self.drag_source_key = None;
        }
    }

    fn ui_presets_bar(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        Frame::new()
            .fill(Color32::from_rgb(18, 22, 32))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(14, 10))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(35, 42, 58)))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("Quick Assign to Key #{}:", self.selected_key))
                            .strong()
                            .size(12.0)
                            .color(Color32::from_rgb(150, 165, 190)),
                    );
                    for (lbl, id) in [
                        ("🕒 Clock", "clock"),
                        ("📊 CPU", "cpu"),
                        ("🧠 RAM", "ram"),
                        ("⏱ Timer", "timer"),
                        ("📷 Screenshot", "screenshot"),
                        ("🔇 Mute", "mute"),
                        ("🔉 Vol -", "vol_down"),
                        ("🔊 Vol +", "vol_up"),
                        ("⏯ Play/Pause", "play_pause"),
                        ("🌙 Sleep", "sleep"),
                    ] {
                        if ui.small_button(lbl).clicked() {
                            self.apply_preset(snap, id);
                        }
                    }
                });
            });
    }

    fn ui_inspector_panel(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        ui.horizontal(|ui| {
            ui.heading(format!("Key #{}", self.selected_key));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("▶ Test Press").clicked() {
                    let _ = self.tx.send(EngineCmd::SimulateKey(self.selected_key));
                }
            });
        });
        ui.separator();

        ScrollArea::vertical().show(ui, |ui| {
            // === VISUALS ===
            ui.label(RichText::new("VISUALS").strong().size(11.0).color(Color32::from_rgb(130, 145, 175)));
            ui.add_space(4.0);

            ui.label("Title");
            ui.add(
                egui::TextEdit::multiline(&mut self.draft.title)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Optional multi-line title"),
            );

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("BG:");
                ui.color_edit_button_srgb(&mut self.draft.bg_color);
                ui.add_space(8.0);
                ui.label("Text:");
                ui.color_edit_button_srgb(&mut self.draft.title_color);
                ui.add_space(8.0);
                ui.label("Align:");
                egui::ComboBox::from_id_salt("align_cb")
                    .width(72.0)
                    .selected_text(&self.draft.title_align)
                    .show_ui(ui, |ui| {
                        for a in ["top", "middle", "bottom"] {
                            ui.selectable_value(&mut self.draft.title_align, a.into(), a);
                        }
                    });
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Font Size:");
                ui.add(egui::Slider::new(&mut self.draft.font_size, 9.0..=24.0).step_by(0.5));
            });

            ui.add_space(6.0);
            ui.label("Icon Image (PNG/JPG/WebP/BMP/GIF)");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.draft.image_path)
                        .desired_width(ui.available_width() - 125.0)
                        .hint_text("Optional image file..."),
                );
                if ui.button("Browse...").clicked() {
                    if let Some(p) = pick_image_file() {
                        self.draft.image_path = p;
                    }
                }
                if ui.button("×").on_hover_text("Clear image").clicked() {
                    self.draft.image_path.clear();
                }
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Built-in Icon:");
                let icon_label = if self.draft.icon.is_empty() {
                    "Auto"
                } else {
                    &self.draft.icon
                };
                egui::ComboBox::from_id_salt("icon_cb")
                    .width(120.0)
                    .selected_text(icon_label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.icon, String::new(), "Auto");
                        for ic in [
                            "back", "folder", "hotkey", "open", "web", "terminal",
                            "play_pause", "mute", "vol_up", "vol_down", "brightness",
                            "sleep", "text", "next_page", "prev_page",
                        ] {
                            ui.selectable_value(&mut self.draft.icon, ic.into(), ic);
                        }
                    });
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Live Widget:");
                let w_lbl = match self.draft.widget {
                    None => "None",
                    Some(WidgetKind::Clock) => "Clock",
                    Some(WidgetKind::Cpu) => "CPU Sparkline",
                    Some(WidgetKind::Ram) => "RAM Sparkline",
                    Some(WidgetKind::Timer) => "Stopwatch Timer",
                };
                egui::ComboBox::from_id_salt("widget_cb")
                    .width(140.0)
                    .selected_text(w_lbl)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.widget, None, "None");
                        ui.selectable_value(&mut self.draft.widget, Some(WidgetKind::Clock), "Clock");
                        ui.selectable_value(&mut self.draft.widget, Some(WidgetKind::Cpu), "CPU Sparkline");
                        ui.selectable_value(&mut self.draft.widget, Some(WidgetKind::Ram), "RAM Sparkline");
                        ui.selectable_value(&mut self.draft.widget, Some(WidgetKind::Timer), "Stopwatch Timer");
                    });
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(6.0);

            // === ACTION ===
            ui.label(RichText::new("ACTION").strong().size(11.0).color(Color32::from_rgb(130, 145, 175)));
            ui.add_space(4.0);

            egui::ComboBox::from_id_salt("action_type_cb")
                .width(ui.available_width())
                .selected_text(action_type_label(&self.draft.action_type))
                .show_ui(ui, |ui| {
                    for (id, lbl) in [
                        ("none", "None"),
                        ("hotkey", "Keyboard Hotkey"),
                        ("media", "Multimedia Control"),
                        ("open", "Open App / File / Folder"),
                        ("url", "Open URL / Webhook"),
                        ("shell", "Run PowerShell Command"),
                        ("text", "Type / Paste Text or Emoji"),
                        ("folder", "Open Folder"),
                        ("back", "Back to Parent Folder"),
                        ("next_page", "Next Page"),
                        ("prev_page", "Previous Page"),
                        ("goto_page", "Go to Specific Page"),
                        ("brightness", "LCD Brightness"),
                        ("sleep", "Sleep Display"),
                        ("multi", "Multi-Action Sequence"),
                    ] {
                        ui.selectable_value(&mut self.draft.action_type, id.into(), lbl);
                    }
                });

            ui.add_space(8.0);
            self.ui_action_fields(ui, snap);

            ui.add_space(16.0);
            ui.separator();
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                let save_btn = egui::Button::new(RichText::new("Save to Deck").strong().color(Color32::WHITE))
                    .fill(Color32::from_rgb(25, 105, 168))
                    .min_size(Vec2::new(ui.available_width() - 95.0, 34.0));
                if ui.add(save_btn).clicked() {
                    self.save_draft_to_deck(snap);
                }
                let clear_btn = egui::Button::new("Clear Key")
                    .fill(Color32::from_rgb(68, 28, 36))
                    .min_size(Vec2::new(85.0, 34.0));
                if ui.add(clear_btn).clicked() {
                    self.clear_selected_key(snap);
                }
            });
        });
    }

    fn ui_action_fields(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        match self.draft.action_type.as_str() {
            "hotkey" => {
                let rec_lbl = if self.draft.recording_hotkey {
                    "⏺ Press any key combo now... (click to cancel)"
                } else {
                    "🎹 Record Shortcut..."
                };
                if ui.button(rec_lbl).clicked() {
                    self.draft.recording_hotkey = !self.draft.recording_hotkey;
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.draft.hk_ctrl, "Ctrl");
                    ui.checkbox(&mut self.draft.hk_shift, "Shift");
                    ui.checkbox(&mut self.draft.hk_alt, "Alt");
                    ui.checkbox(&mut self.draft.hk_win, "Win");
                });
                ui.horizontal(|ui| {
                    ui.label("Key:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.hk_key)
                            .desired_width(140.0)
                            .hint_text("e.g. S, F5, Space, Period"),
                    );
                });
            }
            "media" => {
                egui::ComboBox::from_id_salt("media_cb")
                    .width(ui.available_width())
                    .selected_text(media_label(self.draft.media_cmd))
                    .show_ui(ui, |ui| {
                        for cmd in [
                            MediaCommand::PlayPause,
                            MediaCommand::Mute,
                            MediaCommand::VolumeUp,
                            MediaCommand::VolumeDown,
                            MediaCommand::NextTrack,
                            MediaCommand::PrevTrack,
                            MediaCommand::Stop,
                        ] {
                            ui.selectable_value(&mut self.draft.media_cmd, cmd, media_label(cmd));
                        }
                    });
            }
            "open" => {
                ui.label("Application, File, or Folder Path");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.open_path)
                            .desired_width(ui.available_width() - 80.0)
                            .hint_text("notepad or C:\\Program Files\\..."),
                    );
                    if ui.button("Browse...").clicked() {
                        if let Some(p) = pick_app_file() {
                            self.draft.open_path = p;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.label("Arguments (optional)");
                ui.add(
                    egui::TextEdit::singleline(&mut self.draft.open_args)
                        .desired_width(f32::INFINITY),
                );
            }
            "url" => {
                ui.label("URL or URI Scheme");
                ui.add(
                    egui::TextEdit::singleline(&mut self.draft.url)
                        .desired_width(f32::INFINITY)
                        .hint_text("https://github.com"),
                );
                ui.checkbox(
                    &mut self.draft.url_open_in_browser,
                    "Open in browser (uncheck for silent HTTP GET webhook)",
                );
            }
            "shell" => {
                ui.label("PowerShell Command (runs hidden)");
                ui.add(
                    egui::TextEdit::multiline(&mut self.draft.shell_cmd)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("e.g. Start-Process wt"),
                );
            }
            "text" => {
                ui.label("Text or Emoji to Send");
                ui.add(
                    egui::TextEdit::multiline(&mut self.draft.text_body)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                ui.checkbox(&mut self.draft.text_paste_mode, "Paste via Clipboard (recommended for emoji)");
                ui.checkbox(&mut self.draft.text_send_enter, "Press Enter after text");
            }
            "folder" => {
                let current_name = if self.draft.folder_id.is_empty() {
                    "Select a folder...".into()
                } else {
                    folder_display_name(&snap.config, &self.draft.folder_id)
                };
                egui::ComboBox::from_id_salt("folder_target_cb")
                    .width(ui.available_width())
                    .selected_text(current_name)
                    .show_ui(ui, |ui| {
                        for f in &snap.config.folders {
                            let lbl = folder_display_name(&snap.config, &f.id);
                            ui.selectable_value(&mut self.draft.folder_id, f.id.clone(), lbl);
                        }
                    });
                ui.add_space(6.0);
                if ui.button("+ Create New Folder & Link Here").clicked() {
                    let title = self.draft.title.clone();
                    self.create_new_folder(snap, &title, true);
                }
            }
            "goto_page" => {
                let lbl = snap
                    .config
                    .pages
                    .get(self.draft.goto_page_index)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| format!("Page {}", self.draft.goto_page_index + 1));
                egui::ComboBox::from_id_salt("goto_page_cb")
                    .width(ui.available_width())
                    .selected_text(lbl)
                    .show_ui(ui, |ui| {
                        for (i, p) in snap.config.pages.iter().enumerate() {
                            let name = if p.name.is_empty() {
                                format!("Page {}", i + 1)
                            } else {
                                p.name.clone()
                            };
                            ui.selectable_value(&mut self.draft.goto_page_index, i, name);
                        }
                    });
            }
            "brightness" => {
                egui::ComboBox::from_id_salt("bright_mode_cb")
                    .width(ui.available_width())
                    .selected_text(&self.draft.brightness_mode)
                    .show_ui(ui, |ui| {
                        for (id, lbl) in [
                            ("cycle", "Cycle (20% / 50% / 80% / 100%)"),
                            ("increase", "Increase (+15%)"),
                            ("decrease", "Decrease (-15%)"),
                            ("set", "Set Fixed Level"),
                        ] {
                            ui.selectable_value(&mut self.draft.brightness_mode, id.into(), lbl);
                        }
                    });
                if self.draft.brightness_mode == "set" {
                    let mut v = self.draft.brightness_set_val as i32;
                    ui.add(egui::Slider::new(&mut v, 0..=100).suffix("%"));
                    self.draft.brightness_set_val = v as u8;
                }
            }
            "multi" => {
                ui.label("Runs steps sequentially on press:");
                let mut remove_idx = None;
                for (i, step) in self.draft.multi_steps.iter_mut().enumerate() {
                    Frame::new()
                        .fill(Color32::from_rgb(24, 29, 42))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(format!("#{}", i + 1));
                                ui.label("Delay ms:");
                                let mut d = step.delay_ms as i64;
                                ui.add(egui::DragValue::new(&mut d).range(0..=60000).speed(50));
                                step.delay_ms = d.max(0) as u64;
                                if ui.small_button("×").clicked() {
                                    remove_idx = Some(i);
                                }
                            });
                            match &mut step.action {
                                ActionConfig::Shell { command } => {
                                    ui.add(
                                        egui::TextEdit::singleline(command)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("PowerShell command"),
                                    );
                                }
                                ActionConfig::Open { path, .. } => {
                                    ui.add(
                                        egui::TextEdit::singleline(path)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("App path"),
                                    );
                                }
                                ActionConfig::Url { url, .. } => {
                                    ui.add(
                                        egui::TextEdit::singleline(url)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("https://..."),
                                    );
                                }
                                _ => {
                                    ui.label(format!("{:?}", step.action));
                                }
                            }
                        });
                    ui.add_space(4.0);
                }
                if let Some(rm) = remove_idx {
                    self.draft.multi_steps.remove(rm);
                }
                ui.horizontal(|ui| {
                    if ui.small_button("+ Shell Step").clicked() {
                        self.draft.multi_steps.push(MultiStep {
                            delay_ms: 0,
                            action: ActionConfig::Shell {
                                command: String::new(),
                            },
                        });
                    }
                    if ui.small_button("+ Open App").clicked() {
                        self.draft.multi_steps.push(MultiStep {
                            delay_ms: 0,
                            action: ActionConfig::Open {
                                path: String::new(),
                                args: None,
                            },
                        });
                    }
                    if ui.small_button("+ Open URL").clicked() {
                        self.draft.multi_steps.push(MultiStep {
                            delay_ms: 0,
                            action: ActionConfig::Url {
                                url: "https://".into(),
                                open_in_browser: true,
                            },
                        });
                    }
                });
            }
            _ => {}
        }
    }

    fn ui_settings_panel(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        ui.horizontal(|ui| {
            ui.heading("Settings");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("← Back to Key").clicked() {
                    self.show_settings = false;
                }
            });
        });
        ui.separator();
        ui.add_space(8.0);

        // Hardware sleep timeout
        ui.label(RichText::new("HARDWARE").strong().size(11.0).color(Color32::from_rgb(130, 145, 175)));
        let mut timeout = snap.config.sleep_timeout_secs as i32;
        ui.horizontal(|ui| {
            ui.label("Auto-sleep timeout (s, 0=never):");
            if ui
                .add(egui::DragValue::new(&mut timeout).range(0..=7200).speed(10))
                .changed()
            {
                let _ = self.tx.send(EngineCmd::SetSleepTimeout(timeout.max(0) as u32));
            }
        });

        ui.add_space(12.0);
        ui.label(RichText::new("DESKTOP APP").strong().size(11.0).color(Color32::from_rgb(130, 145, 175)));
        ui.checkbox(
            &mut self.close_to_tray,
            "Minimize to system tray when closing window",
        );

        let mut auto = self.autostart;
        if ui
            .checkbox(&mut auto, "Start FastDeck automatically with Windows")
            .changed()
        {
            match set_autostart_enabled(auto) {
                Ok(()) => {
                    self.autostart = auto;
                    self.set_toast(if auto {
                        "Enabled Start with Windows"
                    } else {
                        "Disabled Start with Windows"
                    });
                }
                Err(e) => self.set_toast(format!("Autostart error: {e}")),
            }
        }

        ui.add_space(12.0);
        ui.label(RichText::new("CONFIG & INTEGRATIONS").strong().size(11.0).color(Color32::from_rgb(130, 145, 175)));
        ui.label(RichText::new(&snap.config_path).small().color(Color32::GRAY));
        ui.horizontal(|ui| {
            if ui.button("Edit fastdeck.toml").clicked() {
                open_shell(&snap.config_path);
            }
            if ui.button("Reload Config").clicked() {
                let _ = self.tx.send(EngineCmd::ReloadConfig);
                self.set_toast("Reloaded config from disk");
            }
        });
        ui.add_space(8.0);
        let web_url = format!("http://127.0.0.1:{}", snap.config.web_port);
        if ui.button(format!("Open Local Web UI ({web_url})")).clicked() {
            open_shell(&web_url);
        }

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(8.0);

        ui.label(RichText::new("UPDATES").strong().size(11.0).color(Color32::from_rgb(130, 145, 175)));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Installed: v{CURRENT_VERSION}")).strong());
            if ui.small_button("GitHub Repo").clicked() {
                open_shell(REPO_URL);
            }
        });

        let upd = self.update_state.lock().unwrap().clone();
        ui.add_space(4.0);
        match upd {
            UpdateStatus::Idle => {
                ui.label(RichText::new("Click below to check GitHub Releases.").small().color(Color32::GRAY));
            }
            UpdateStatus::Checking => {
                ui.label(RichText::new("Checking GitHub Releases...").color(Color32::from_rgb(120, 200, 255)));
            }
            UpdateStatus::UpToDate { latest } => {
                ui.label(
                    RichText::new(format!("✓ You are up to date (latest: v{latest})"))
                        .color(Color32::from_rgb(90, 235, 150)),
                );
            }
            UpdateStatus::Available(info) => {
                ui.label(
                    RichText::new(format!("✨ Update available: v{}", info.version))
                        .strong()
                        .color(Color32::from_rgb(80, 240, 205)),
                );
                if !info.notes.trim().is_empty() {
                    Frame::new()
                        .fill(Color32::from_rgb(14, 18, 26))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.label(RichText::new(info.notes.trim()).small().color(Color32::LIGHT_GRAY));
                        });
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let btn = egui::Button::new(
                        RichText::new(format!("Download & Install v{}", info.version))
                            .strong()
                            .color(Color32::from_rgb(8, 22, 26)),
                    )
                    .fill(Color32::from_rgb(55, 232, 198));
                    if ui.add(btn).clicked() {
                        self.start_install_update(info.clone());
                    }
                    if ui.button("Notes").clicked() {
                        open_shell(&info.html_url);
                    }
                });
            }
            UpdateStatus::Downloading { version, progress } => {
                ui.label(format!("Downloading v{version}... {:.0}%", progress * 100.0));
                ui.add(egui::ProgressBar::new(progress));
            }
            UpdateStatus::Installing { version } => {
                ui.label(format!("Installing v{version} and restarting..."));
            }
            UpdateStatus::Error(err) => {
                ui.label(RichText::new(err).small().color(Color32::from_rgb(255, 130, 130)));
            }
        }

        ui.add_space(6.0);
        if ui.button("Check for Updates").clicked() {
            self.update_dismissed = false;
            updater::spawn_check_for_updates(Arc::clone(&self.update_state));
        }
    }
}

fn active_page_ref(snap: &SharedState) -> Option<&PageConfig> {
    if let Some(fid) = snap.folder_stack.last() {
        snap.config
            .folders
            .iter()
            .find(|f| f.id.eq_ignore_ascii_case(fid))
    } else {
        snap.config.pages.get(snap.current_page_index)
    }
}

fn folder_display_name(cfg: &DeckConfig, folder_id: &str) -> String {
    // Check if any key across all pages links to this folder with a nice Title
    for p in cfg.pages.iter().chain(cfg.folders.iter()) {
        for k in &p.keys {
            if let ActionConfig::Folder { folder_id: fid } = &k.action {
                if fid.eq_ignore_ascii_case(folder_id) {
                    if let Some(ref t) = k.title {
                        if !t.trim().is_empty() {
                            return t.replace('\n', " ");
                        }
                    }
                }
            }
        }
    }
    if let Some(f) = cfg.folders.iter().find(|f| f.id.eq_ignore_ascii_case(folder_id)) {
        if !f.name.is_empty() && !f.name.eq_ignore_ascii_case(&f.id) {
            return f.name.clone();
        }
    }
    folder_id.chars().take(12).collect()
}

fn rgb_to_hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn action_type_label(t: &str) -> &'static str {
    match t {
        "hotkey" => "Keyboard Hotkey",
        "media" => "Multimedia Control",
        "open" => "Open App / File / Folder",
        "url" => "Open URL / Webhook",
        "shell" => "Run PowerShell Command",
        "text" => "Type / Paste Text or Emoji",
        "folder" => "Open Folder",
        "back" => "Back to Parent Folder",
        "next_page" => "Next Page",
        "prev_page" => "Previous Page",
        "goto_page" => "Go to Specific Page",
        "brightness" => "LCD Brightness",
        "sleep" => "Sleep Display",
        "multi" => "Multi-Action Sequence",
        _ => "None",
    }
}

fn media_label(cmd: MediaCommand) -> &'static str {
    match cmd {
        MediaCommand::PrevTrack => "Previous Track",
        MediaCommand::PlayPause => "Play / Pause",
        MediaCommand::NextTrack => "Next Track",
        MediaCommand::Stop => "Stop",
        MediaCommand::Mute => "Mute",
        MediaCommand::VolumeUp => "Volume Up",
        MediaCommand::VolumeDown => "Volume Down",
    }
}

fn vk_to_label(vk: u16) -> Option<String> {
    if (0x30..=0x39).contains(&vk) || (0x41..=0x5A).contains(&vk) {
        return Some((vk as u8 as char).to_string());
    }
    let s = match vk {
        0x70..=0x87 => return Some(format!("F{}", vk - 0x6F)),
        0x0D => "Return",
        0x1B => "Escape",
        0x20 => "Space",
        0x09 => "Tab",
        0x08 => "Backspace",
        0x2E => "Delete",
        0x2D => "Insert",
        0x24 => "Home",
        0x23 => "End",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0xBE => "Period",
        0xBC => "Comma",
        0xBD => "Minus",
        0xBB => "Equal",
        _ => return None,
    };
    Some(s.into())
}

fn egui_key_to_name(key: egui::Key) -> Option<&'static str> {
    use egui::Key::*;
    Some(match key {
        A => "A", B => "B", C => "C", D => "D", E => "E", F => "F", G => "G",
        H => "H", I => "I", J => "J", K => "K", L => "L", M => "M", N => "N",
        O => "O", P => "P", Q => "Q", R => "R", S => "S", T => "T", U => "U",
        V => "V", W => "W", X => "X", Y => "Y", Z => "Z",
        Num0 => "0", Num1 => "1", Num2 => "2", Num3 => "3", Num4 => "4",
        Num5 => "5", Num6 => "6", Num7 => "7", Num8 => "8", Num9 => "9",
        F1 => "F1", F2 => "F2", F3 => "F3", F4 => "F4", F5 => "F5", F6 => "F6",
        F7 => "F7", F8 => "F8", F9 => "F9", F10 => "F10", F11 => "F11", F12 => "F12",
        Enter => "Return", Escape => "Escape", Space => "Space", Tab => "Tab",
        Backspace => "Backspace", Delete => "Delete", Insert => "Insert",
        Home => "Home", End => "End", PageUp => "PageUp", PageDown => "PageDown",
        ArrowLeft => "Left", ArrowRight => "Right", ArrowUp => "Up", ArrowDown => "Down",
        Minus => "Minus", Equals => "Equal", Comma => "Comma", Period => "Period",
        Slash => "Slash", Semicolon => "Semicolon", Backslash => "Backslash",
        OpenBracket => "BracketLeft", CloseBracket => "BracketRight",
        _ => return None,
    })
}
