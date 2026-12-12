use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, CursorIcon, FontData, FontDefinitions,
    FontFamily, FontId, Frame, Layout, Margin, Rect, ResizeDirection, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2, ViewportCommand, pos2, vec2,
};

use crate::config::{
    ActionConfig, BrightnessOp, DeckConfig, DynamicMatchMode, DynamicPageConfig, KeyConfig,
    MediaCommand, MultiStep, PageConfig, PageTarget, WidgetKind, preset_discord_dynamic_page,
    preset_league_dynamic_page,
};
use crate::engine::{EngineCmd, SharedState};
use crate::render::{Renderer, parse_hex_color};
use crate::sysmon::local_clock_strings;
use crate::ui_icons::{
    Icon, Theme, draw_icon, h_divider, icon_button, mint_slider, outlined_icon_button,
    primary_mint_button, quick_chip, sidebar_managed_item, sidebar_nav_item, v_divider,
};
use crate::updater::{self, CURRENT_VERSION, REPO_URL, ReleaseInfo, UpdateStatus};
use crate::win_dialogs::{
    extract_app_icon_rgba, is_autostart_enabled, open_shell, pick_app_file, pick_image_file,
    set_autostart_enabled, stop_elgato_app,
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
    egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
    start_minimized: bool,
) -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("FastDeck")
        .with_inner_size([1180.0, 740.0])
        .with_min_inner_size([940.0, 580.0])
        .with_decorations(false);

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
            if let Ok(mut slot) = egui_ctx_slot.lock() {
                *slot = Some(cc.egui_ctx.clone());
            }
            configure_fonts(&cc.egui_ctx);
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

fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let candidates = [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("system_ui".into(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "system_ui".into());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

fn apply_dark_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = vec2(8.0, 6.0);
    style.spacing.button_padding = vec2(10.0, 5.0);
    style.spacing.combo_height = 240.0;
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 6.0,
        ..egui::style::ScrollStyle::thin()
    };

    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = Theme::BG_SURFACE;
    visuals.window_stroke = Stroke::new(1.0_f32, Theme::BORDER_CONTROL);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.panel_fill = Theme::BG_WINDOW;
    visuals.extreme_bg_color = Theme::BG_INPUT;
    visuals.faint_bg_color = Theme::BG_CHIP;
    visuals.override_text_color = Some(Theme::TEXT_PRIMARY);
    visuals.hyperlink_color = Theme::ACCENT;
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(130),
    };

    visuals.widgets.noninteractive.bg_fill = Theme::BG_SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = Theme::BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Theme::BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Theme::TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(7);

    visuals.widgets.inactive.bg_fill = Theme::BG_INPUT;
    visuals.widgets.inactive.weak_bg_fill = Theme::BG_INPUT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Theme::BORDER_CONTROL);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Theme::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(7);

    visuals.widgets.hovered.bg_fill = Theme::BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = Theme::BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Theme::BORDER_HOVER);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Theme::TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(7);
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = Theme::ACCENT_SOFT;
    visuals.widgets.active.weak_bg_fill = Theme::ACCENT_SOFT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, Theme::ACCENT_BORDER);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Theme::ACCENT);
    visuals.widgets.active.corner_radius = CornerRadius::same(7);
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = Theme::BG_HOVER;
    visuals.widgets.open.weak_bg_fill = Theme::BG_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, Theme::ACCENT_BORDER);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, Theme::TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = CornerRadius::same(7);

    visuals.selection.bg_fill = Theme::ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0_f32, Theme::ACCENT);

    style.visuals = visuals;
    ctx.set_style(style);
}

#[derive(Clone)]
struct InspectorDraft {
    key_index: usize,
    title: String,
    title_color: [u8; 3],
    title_hex: String,
    title_align: String,
    font_size: f32,
    bg_color: [u8; 3],
    bg_hex: String,
    image_path: String,
    icon: String,
    usage: crate::usage::UsageOptions,
    gpu: String,
    net: crate::netmon::NetworkOptions,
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
    open_focus_if_running: bool,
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
            title_hex: "#FFFFFF".into(),
            title_align: "bottom".into(),
            font_size: 13.0,
            bg_color: [31, 31, 35],
            bg_hex: "#1F1F23".into(),
            image_path: String::new(),
            icon: String::new(),
            usage: Default::default(),
            gpu: String::new(),
            net: Default::default(),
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
            open_focus_if_running: true,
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
        d.title = kc.title.clone().unwrap_or_default().replace('\n', "\\n");
        d.title_color = kc
            .title_color
            .as_deref()
            .map(|s| parse_hex_color(s, [255, 255, 255]))
            .unwrap_or([255, 255, 255]);
        d.title_hex = rgb_to_hex_upper(d.title_color);
        d.title_align = kc.title_align.clone().unwrap_or_else(|| "bottom".into());
        d.font_size = kc.font_size.unwrap_or(13.0);
        d.bg_color = kc
            .bg
            .as_deref()
            .map(|s| parse_hex_color(s, [31, 31, 35]))
            .unwrap_or([31, 31, 35]);
        d.bg_hex = rgb_to_hex_upper(d.bg_color);
        d.image_path = kc.image.clone().unwrap_or_default();
        d.icon = kc.icon.clone().unwrap_or_default();
        d.usage = kc.usage;
        d.gpu = kc.gpu.clone().unwrap_or_default();
        d.net = kc.net.clone();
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
            ActionConfig::Open {
                path,
                args,
                focus_if_running,
            } => {
                d.action_type = "open".into();
                d.open_path = path.clone();
                d.open_args = args.clone().unwrap_or_default();
                d.open_focus_if_running = *focus_if_running;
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
                focus_if_running: self.open_focus_if_running,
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

        let resolved_title = self.title.replace("\\n", "\n");
        KeyConfig {
            index: self.key_index,
            title: if resolved_title.is_empty() {
                None
            } else {
                Some(resolved_title)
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
            usage: self.usage,
            gpu: if self.gpu.trim().is_empty() {
                None
            } else {
                Some(self.gpu.trim().to_string())
            },
            net: self.net.clone(),
            widget: self.widget,
            action,
        }
    }
}

#[derive(Clone)]
struct DragState {
    origin: PageTarget,
    origin_index: usize,
    label: String,
    hover_target: Option<PageTarget>,
    hover_since: Option<Instant>,
}

struct FastDeckApp {
    shared: Arc<Mutex<SharedState>>,
    tx: Sender<EngineCmd>,
    running: Arc<AtomicBool>,
    show_window_flag: Arc<AtomicBool>,
    renderer: Renderer,
    logo_tex: Option<TextureHandle>,
    textures: HashMap<usize, TextureHandle>,
    app_icon_textures: HashMap<String, Option<TextureHandle>>,
    last_revision: u64,
    last_widget_refresh: Instant,
    selected_key: usize,
    preview: Option<(crate::render::liquid::LiquidUsageWidget, f32, TextureHandle)>,
    sys_preview: Option<(crate::render::liquid::SystemGraphWidget, f32, TextureHandle)>,
    net_preview: Option<(crate::render::liquid::NetworkGraphWidget, f32, TextureHandle)>,
    speed_cal: Arc<Mutex<crate::netmon::CalibrationState>>,
    draft: InspectorDraft,
    drag_state: Option<DragState>,
    show_settings: bool,
    close_to_tray: bool,
    autostart: bool,
    rename_page_buf: String,
    renaming_page: bool,
    renaming_folder_id: Option<String>,
    rename_folder_buf: String,
    rename_folder_needs_focus: bool,
    confirm_delete_folder: Option<(String, String)>,
    creating_folder: bool,
    new_folder_name: String,
    renaming_dynamic_id: Option<String>,
    rename_dynamic_buf: String,
    rename_dynamic_needs_focus: bool,
    confirm_delete_dynamic: Option<(String, String)>,
    creating_dynamic: bool,
    new_dynamic_name: String,
    new_dynamic_proc: String,
    dynamic_proc_edit_id: Option<String>,
    dynamic_proc_edit_buf: String,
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
            app_icon_textures: HashMap::new(),
            last_revision: 0,
            last_widget_refresh: Instant::now() - Duration::from_secs(2),
            selected_key: 0,
            preview: None,
            sys_preview: None,
            net_preview: None,
            speed_cal: Arc::new(Mutex::new(crate::netmon::CalibrationState::Idle)),
            draft: InspectorDraft::default(),
            drag_state: None,
            show_settings: false,
            close_to_tray: true,
            autostart: is_autostart_enabled(),
            rename_page_buf: String::new(),
            renaming_page: false,
            renaming_folder_id: None,
            rename_folder_buf: String::new(),
            rename_folder_needs_focus: false,
            confirm_delete_folder: None,
            creating_folder: false,
            new_folder_name: String::new(),
            renaming_dynamic_id: None,
            rename_dynamic_buf: String::new(),
            rename_dynamic_needs_focus: false,
            confirm_delete_dynamic: None,
            creating_dynamic: false,
            new_dynamic_name: String::new(),
            new_dynamic_proc: String::new(),
            dynamic_proc_edit_id: None,
            dynamic_proc_edit_buf: String::new(),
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
        let keys = active_keys_ref(&snap);
        let kc = keys.and_then(|ks| ks.iter().find(|k| k.index == self.selected_key));
        self.draft = InspectorDraft::from_key(self.selected_key, kc);
    }

    fn refresh_textures(&mut self, ctx: &egui::Context, snap: &SharedState) {
        let cols = snap.device.cols.max(1);
        let rows = snap.device.rows.max(1);
        let count = cols * rows;
        let w = snap.device.key_width.max(72);
        let h = snap.device.key_height.max(72);
        let keys = active_keys_ref(snap);

        for i in 0..count {
            let kc_opt = keys.and_then(|ks| ks.iter().find(|k| k.index == i));
            let Some(kc) = kc_opt else {
                self.textures.remove(&i);
                continue;
            };
            let has_bundled_png = kc
                .icon
                .as_deref()
                .and_then(crate::dynamic_render::bundled_discord_icon)
                .is_some();
            // Only generate full-tile raster textures for custom images, bundled PNG icons, or live widgets;
            // built-in vector keys and Windows app icons are rendered at crisp native DPI!
            if kc.image.is_none() && kc.widget.is_none() && !has_bundled_png {
                self.textures.remove(&i);
                if kc.icon.is_none() {
                    if let ActionConfig::Open { ref path, .. } = kc.action {
                        let key = path.trim().to_ascii_lowercase();
                        if !key.is_empty() && !self.app_icon_textures.contains_key(&key) {
                            let tex_opt = extract_app_icon_rgba(path, 96).map(|rgba| {
                                let (iw, ih) = rgba.dimensions();
                                let ci = ColorImage::from_rgba_unmultiplied(
                                    [iw as usize, ih as usize],
                                    rgba.as_raw(),
                                );
                                ctx.load_texture(
                                    format!("app_icon_{key}"),
                                    ci,
                                    TextureOptions::LINEAR,
                                )
                            });
                            if self.app_icon_textures.len() > 256 {
                                self.app_icon_textures.clear();
                            }
                            self.app_icon_textures.insert(key, tex_opt);
                        }
                    }
                }
                continue;
            }
            let bg = kc
                .bg
                .as_deref()
                .map(|s| parse_hex_color(s, [31, 31, 35]))
                .unwrap_or([31, 31, 35]);
            let rgb = match kc.widget {
                Some(WidgetKind::Clock) => {
                    let (t, sub) = local_clock_strings();
                    self.renderer
                        .render_clock_rgb(&t, &sub, bg, [122, 228, 196], w, h)
                }
                Some(WidgetKind::Cpu | WidgetKind::Gpu | WidgetKind::Ram) => {
                    let metric = kc.widget.unwrap().sys_metric().unwrap();
                    self.renderer
                        .sys_graph(metric, kc.gpu.as_deref(), kc.usage.icon_scale, w, h)
                }
                Some(WidgetKind::Ping | WidgetKind::Download | WidgetKind::Upload) => {
                    let metric = kc.widget.unwrap().net_metric().unwrap();
                    self.renderer
                        .net_graph(metric, &kc.net, kc.usage.icon_scale, w, h)
                }
                Some(WidgetKind::Timer) => {
                    let (secs, running) = snap.timers.get(&i).copied().unwrap_or((0, false));
                    let t = format!("{:02}:{:02}", secs / 60, secs % 60);
                    let sub = if running { "RUNNING" } else { "TAP" };
                    let accent = if running {
                        [122, 228, 196]
                    } else {
                        [240, 185, 80]
                    };
                    self.renderer.render_clock_rgb(&t, sub, bg, accent, w, h)
                }
                Some(kind) if kind.is_discord() || kind.is_lol() => {
                    crate::dynamic_render::render_dynamic_widget(
                        kind,
                        kc.title.as_deref(),
                        bg,
                        w,
                        h,
                    )
                }
                Some(kind) => self.renderer.liquid(kind.provider().unwrap(), kc.usage, w, h),
                None => self.renderer.render_tile_rgb(&kc.to_tile_spec(false), w, h),
            };

            let color_img = ColorImage::from_rgb([w as usize, h as usize], rgb.as_raw());
            let tex = ctx.load_texture(format!("key_{i}"), color_img, TextureOptions::LINEAR);
            self.textures.insert(i, tex);
        }
    }

    fn mutate_active_keys<F: FnOnce(&mut Vec<KeyConfig>)>(&mut self, snap: &SharedState, f: F) {
        let mut cfg = snap.config.clone();
        if let Some(ref did) = snap.active_dynamic_id {
            if let Some(dp) = cfg.dynamic_page_mut(did) {
                f(&mut dp.keys);
            }
        } else if let Some(fid) = snap.folder_stack.last() {
            if let Some(folder) = cfg
                .folders
                .iter_mut()
                .find(|x| x.id.eq_ignore_ascii_case(fid))
            {
                f(&mut folder.keys);
            }
        } else if let Some(page) = cfg.pages.get_mut(snap.current_page_index) {
            f(&mut page.keys);
        }
        self.push_config(cfg);
    }

    fn push_config(&mut self, cfg: DeckConfig) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.config = cfg.clone();
            if guard.current_page_index >= guard.config.pages.len() {
                guard.current_page_index = 0;
            }
            guard.folder_stack.retain(|fid| {
                cfg.folders
                    .iter()
                    .any(|f| f.id.eq_ignore_ascii_case(fid))
            });
            if let Some(ref did) = guard.active_dynamic_id {
                if cfg.dynamic_page_ref(did).is_none() {
                    guard.active_dynamic_id = None;
                    guard.dynamic_auto_active = false;
                }
            }
            guard.revision = guard.revision.wrapping_add(1);
        }
        let _ = self.tx.send(EngineCmd::UpdateConfig(cfg));
    }

    fn rename_dynamic_page(&mut self, snap: &SharedState, dynamic_id: &str, new_name: &str) {
        let clean = new_name.trim();
        if clean.is_empty() {
            return;
        }
        let mut cfg = snap.config.clone();
        if let Some(dp) = cfg.dynamic_page_mut(dynamic_id) {
            dp.name = clean.to_string();
            self.push_config(cfg);
            self.set_toast(format!("Renamed dynamic page to '{clean}'"));
        }
    }

    fn delete_dynamic_page(&mut self, snap: &SharedState, dynamic_id: &str) {
        let mut cfg = snap.config.clone();
        let display = cfg
            .dynamic_page_ref(dynamic_id)
            .map(DynamicPageConfig::display_name)
            .unwrap_or_else(|| dynamic_id.to_string());
        let before = cfg.dynamic_pages.len();
        cfg.dynamic_pages
            .retain(|d| !d.id.eq_ignore_ascii_case(dynamic_id));
        if cfg.dynamic_pages.len() == before {
            return;
        }
        if self
            .renaming_dynamic_id
            .as_deref()
            .is_some_and(|id| id.eq_ignore_ascii_case(dynamic_id))
        {
            self.renaming_dynamic_id = None;
        }
        self.push_config(cfg);
        self.set_toast(format!("Deleted dynamic page '{display}'"));
    }

    fn create_custom_dynamic_page(&mut self, snap: &SharedState, name: &str, proc_csv: &str) {
        let clean = if name.trim().is_empty() {
            format!("Dynamic {}", snap.config.dynamic_pages.len() + 1)
        } else {
            name.trim().to_string()
        };
        let procs: Vec<String> = proc_csv
            .split([',', ';'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let slug: String = clean
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let id = format!("dynamic-{}-{}", slug, snap.config.dynamic_pages.len() + 1);
        let mut cfg = snap.config.clone();
        cfg.dynamic_pages.push(DynamicPageConfig {
            id: id.clone(),
            name: clean.clone(),
            match_processes: procs,
            match_titles: Vec::new(),
            enabled: true,
            match_mode: DynamicMatchMode::Foreground,
            priority: 10,
            preset: None,
            keys: vec![KeyConfig {
                index: 0,
                title: Some("Back".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.5),
                bg: Some("#1f1f23".into()),
                image: None,
                icon: Some("back".into()),
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: None,
                action: ActionConfig::Back,
            }],
        });
        self.push_config(cfg);
        let _ = self.tx.send(EngineCmd::SelectDynamic(id));
        self.set_toast(format!("Created dynamic page '{clean}'"));
    }

    fn add_preset_dynamic_page(&mut self, snap: &SharedState, preset: &str) {
        let mut page = match preset {
            "discord" => preset_discord_dynamic_page(),
            "league" => preset_league_dynamic_page(),
            _ => return,
        };
        let mut cfg = snap.config.clone();
        if cfg.dynamic_page_ref(&page.id).is_some() {
            let suffix = cfg.dynamic_pages.len() + 1;
            page.id = format!("{}-{suffix}", page.id);
            page.name = format!("{} {suffix}", page.name);
        }
        let id = page.id.clone();
        let name = page.name.clone();
        cfg.dynamic_pages.push(page);
        self.push_config(cfg);
        let _ = self.tx.send(EngineCmd::SelectDynamic(id));
        self.set_toast(format!("Added '{name}' dynamic page"));
    }

    fn rename_folder(&mut self, snap: &SharedState, folder_id: &str, new_name: &str) {
        let clean = new_name.trim();
        if clean.is_empty() {
            return;
        }
        let mut cfg = snap.config.clone();
        let old_display = folder_display_name(&cfg, folder_id);
        let mut found = false;
        if let Some(f) = cfg
            .folders
            .iter_mut()
            .find(|x| x.id.eq_ignore_ascii_case(folder_id))
        {
            f.name = clean.to_string();
            found = true;
        }
        if !found {
            return;
        }
        // Keep folder-link key labels in sync if they still used the previous folder name
        for p in cfg.pages.iter_mut().chain(cfg.folders.iter_mut()) {
            for k in &mut p.keys {
                if let ActionConfig::Folder { folder_id: fid } = &k.action {
                    if fid.eq_ignore_ascii_case(folder_id) {
                        let matches_old = k
                            .title
                            .as_deref()
                            .map(|t| {
                                let norm = t.replace('\n', " ");
                                norm.trim().is_empty() || norm.eq_ignore_ascii_case(&old_display)
                            })
                            .unwrap_or(true);
                        if matches_old {
                            k.title = Some(clean.to_string());
                        }
                    }
                }
            }
        }
        self.push_config(cfg);
        self.set_toast(format!("Renamed folder to '{clean}'"));
    }

    fn delete_folder(&mut self, snap: &SharedState, folder_id: &str) {
        let mut cfg = snap.config.clone();
        let display = folder_display_name(&cfg, folder_id);
        let before = cfg.folders.len();
        cfg.folders.retain(|f| !f.id.eq_ignore_ascii_case(folder_id));
        if cfg.folders.len() == before {
            return;
        }
        // Clear dangling folder actions pointing to the deleted folder
        for p in cfg.pages.iter_mut().chain(cfg.folders.iter_mut()) {
            for k in &mut p.keys {
                if let ActionConfig::Folder { folder_id: fid } = &k.action {
                    if fid.eq_ignore_ascii_case(folder_id) {
                        k.action = ActionConfig::None;
                    }
                }
            }
        }
        if self
            .renaming_folder_id
            .as_deref()
            .map(|id| id.eq_ignore_ascii_case(folder_id))
            .unwrap_or(false)
        {
            self.renaming_folder_id = None;
        }
        self.push_config(cfg);
        self.set_toast(format!("Deleted folder '{display}'"));
    }

    fn save_draft_to_deck(&mut self, snap: &SharedState) {
        let kc = self.draft.to_key_config();
        let idx = kc.index;
        self.mutate_active_keys(snap, |keys| {
            keys.retain(|k| k.index != idx);
            keys.push(kc);
            keys.sort_by_key(|k| k.index);
        });
        self.set_toast(format!("Saved Key {idx} to deck"));
    }

    fn clear_selected_key(&mut self, snap: &SharedState) {
        let idx = self.selected_key;
        self.mutate_active_keys(snap, |keys| {
            keys.retain(|k| k.index != idx);
        });
        self.draft = InspectorDraft::from_key(idx, None);
        self.set_toast(format!("Cleared Key {idx}"));
    }

    fn swap_keys(&mut self, snap: &SharedState, a: usize, b: usize) {
        if a == b {
            return;
        }
        self.mutate_active_keys(snap, |keys| {
            let ka = keys.iter().find(|k| k.index == a).cloned();
            let kb = keys.iter().find(|k| k.index == b).cloned();
            keys.retain(|k| k.index != a && k.index != b);
            if let Some(mut k) = ka {
                k.index = b;
                keys.push(k);
            }
            if let Some(mut k) = kb {
                k.index = a;
                keys.push(k);
            }
            keys.sort_by_key(|k| k.index);
        });
        self.selected_key = b;
        self.set_toast(format!("Swapped Key {a} and Key {b}"));
    }

    fn move_key_to_target(
        &mut self,
        snap: &SharedState,
        origin: PageTarget,
        origin_index: usize,
        dst: PageTarget,
        label: &str,
    ) {
        let key_count = (snap.device.cols.max(1) * snap.device.rows.max(1)).max(15);
        let mut cfg = snap.config.clone();
        let dst_name = cfg.page_display_name(&dst);
        match cfg.move_key_to_first_empty(&origin, origin_index, &dst, key_count) {
            Ok(dest_slot) => {
                let viewing_origin = active_page_target(snap) == origin;
                self.push_config(cfg);
                if viewing_origin && self.selected_key == origin_index {
                    self.draft = InspectorDraft::from_key(origin_index, None);
                }
                self.set_toast(format!("Moved {label} to {dst_name} (Key {dest_slot})"));
            }
            Err(reason) => {
                self.set_toast(format!("{dst_name}: {reason}"));
            }
        }
    }

    fn drop_key_on_slot(
        &mut self,
        snap: &SharedState,
        origin: PageTarget,
        origin_index: usize,
        dst_index: usize,
        label: &str,
    ) {
        let current = active_page_target(snap);
        if origin == current {
            self.swap_keys(snap, origin_index, dst_index);
            return;
        }
        let mut cfg = snap.config.clone();
        let dst_name = cfg.page_display_name(&current);
        match cfg.move_or_swap_key_across(&origin, origin_index, &current, dst_index) {
            Ok(swapped) => {
                let moved = cfg
                    .keys_ref(&current)
                    .and_then(|ks| ks.iter().find(|k| k.index == dst_index))
                    .cloned();
                self.push_config(cfg);
                self.selected_key = dst_index;
                self.draft = InspectorDraft::from_key(dst_index, moved.as_ref());
                if swapped {
                    self.set_toast(format!("Swapped {label} with {dst_name} Key {dst_index}"));
                } else {
                    self.set_toast(format!("Moved {label} to {dst_name} (Key {dst_index})"));
                }
            }
            Err(reason) => {
                self.set_toast(format!("{dst_name}: {reason}"));
            }
        }
    }

    fn apply_preset(&mut self, snap: &SharedState, preset: &str) {
        let idx = self.selected_key;
        let kc = match preset {
            "codex" | "claude" | "antigravity" | "cpu" | "gpu" | "ram" | "ping" | "download"
            | "upload" => KeyConfig {
                index: idx,
                title: None,
                title_color: None,
                title_align: None,
                font_size: None,
                bg: None,
                image: None,
                icon: None,
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: Some(match preset {
                    "codex" => WidgetKind::Codex,
                    "claude" => WidgetKind::Claude,
                    "antigravity" => WidgetKind::Antigravity,
                    "cpu" => WidgetKind::Cpu,
                    "gpu" => WidgetKind::Gpu,
                    "ram" => WidgetKind::Ram,
                    "ping" => WidgetKind::Ping,
                    "download" => WidgetKind::Download,
                    _ => WidgetKind::Upload,
                }),
                action: ActionConfig::None,
            },
            "clock" => KeyConfig {
                index: idx,
                title: Some("Clock".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.5),
                bg: Some("#1f1f23".into()),
                image: None,
                icon: Some("clock".into()),
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: Some(WidgetKind::Clock),
                action: ActionConfig::None,
            },
            "timer" => KeyConfig {
                index: idx,
                title: Some("Timer".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.5),
                bg: Some("#1f1f23".into()),
                image: None,
                icon: Some("timer".into()),
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: Some(WidgetKind::Timer),
                action: ActionConfig::None,
            },
            "screenshot" => KeyConfig {
                index: idx,
                title: Some("Screenshot".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.5),
                bg: Some("#1f1f23".into()),
                image: None,
                icon: Some("screenshot".into()),
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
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
                font_size: Some(12.5),
                bg: Some("#1f1f23".into()),
                image: None,
                icon: Some("mute".into()),
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: None,
                action: ActionConfig::Media {
                    command: MediaCommand::Mute,
                },
            },
            "vol_down" => KeyConfig {
                index: idx,
                title: Some("Volume down".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#1f1f23".into()),
                image: None,
                icon: Some("vol_down".into()),
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: None,
                action: ActionConfig::Media {
                    command: MediaCommand::VolumeDown,
                },
            },
            "vol_up" => KeyConfig {
                index: idx,
                title: Some("Volume up".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#1f1f23".into()),
                image: None,
                icon: Some("vol_up".into()),
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: None,
                action: ActionConfig::Media {
                    command: MediaCommand::VolumeUp,
                },
            },
            "play_pause" => KeyConfig {
                index: idx,
                title: Some("Play/Pause".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.5),
                bg: Some("#1f1f23".into()),
                image: None,
                icon: Some("play_pause".into()),
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: None,
                action: ActionConfig::Media {
                    command: MediaCommand::PlayPause,
                },
            },
            "discord_mute" => KeyConfig {
                index: idx,
                title: Some("Mute".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#0e1016".into()),
                image: None,
                icon: None,
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: Some(WidgetKind::DiscordMute),
                action: ActionConfig::Hotkey {
                    modifiers: vec!["Ctrl".into(), "Shift".into()],
                    key: Some("M".into()),
                    vk: None,
                },
            },
            "discord_deafen" => KeyConfig {
                index: idx,
                title: Some("Deafen".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#0e1016".into()),
                image: None,
                icon: None,
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: Some(WidgetKind::DiscordDeafen),
                action: ActionConfig::Hotkey {
                    modifiers: vec!["Ctrl".into(), "Shift".into()],
                    key: Some("D".into()),
                    vk: None,
                },
            },
            "discord_share" => KeyConfig {
                index: idx,
                title: Some("Share".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#0e1016".into()),
                image: None,
                icon: None,
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: Some(WidgetKind::DiscordScreenShare),
                action: ActionConfig::Hotkey {
                    modifiers: vec!["Ctrl".into(), "Shift".into()],
                    key: Some("S".into()),
                    vk: None,
                },
            },
            "discord_leave" => KeyConfig {
                index: idx,
                title: Some("Leave".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#0e1016".into()),
                image: None,
                icon: None,
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: Some(WidgetKind::DiscordLeaveCall),
                action: ActionConfig::Hotkey {
                    modifiers: vec!["Ctrl".into(), "Shift".into()],
                    key: Some("E".into()),
                    vk: None,
                },
            },
            "discord_soundboard" => KeyConfig {
                index: idx,
                title: Some("Soundboard".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#0e1016".into()),
                image: None,
                icon: None,
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: Some(WidgetKind::DiscordSoundboard),
                action: ActionConfig::Hotkey {
                    modifiers: vec!["Ctrl".into(), "Shift".into()],
                    key: Some("B".into()),
                    vk: None,
                },
            },
            "discord_status" => KeyConfig {
                index: idx,
                title: Some("Voice".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.0),
                bg: Some("#0e1016".into()),
                image: None,
                icon: None,
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: Some(WidgetKind::DiscordStatus),
                action: ActionConfig::None,
            },
            "lol_objectives" | "lol_dragon" | "lol_baron" | "lol_nexus" | "lol_inhibitors"
            | "lol_cs" | "lol_gold" | "lol_kda" | "lol_ally_team" | "lol_enemy_team" => {
                let w = match preset {
                    "lol_objectives" => WidgetKind::LolObjectives,
                    "lol_dragon" => WidgetKind::LolDragon,
                    "lol_baron" => WidgetKind::LolBaron,
                    "lol_nexus" => WidgetKind::LolNexus,
                    "lol_inhibitors" => WidgetKind::LolInhibitors,
                    "lol_cs" => WidgetKind::LolCs,
                    "lol_gold" => WidgetKind::LolGold,
                    "lol_kda" => WidgetKind::LolKda,
                    "lol_ally_team" => WidgetKind::LolAllyTeam,
                    _ => WidgetKind::LolEnemyTeam,
                };
                KeyConfig {
                    index: idx,
                    title: None,
                    title_color: None,
                    title_align: None,
                    font_size: None,
                    bg: Some("#0e1016".into()),
                    image: None,
                    icon: None,
                    usage: Default::default(),
                    gpu: None,
                    net: Default::default(),
                    widget: Some(w),
                    action: ActionConfig::None,
                }
            }
            "sleep" => KeyConfig {
                index: idx,
                title: Some("Sleep".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.5),
                bg: Some("#1f1f23".into()),
                image: None,
                icon: Some("sleep".into()),
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: None,
                action: ActionConfig::Sleep,
            },
            _ => return,
        };
        self.draft = InspectorDraft::from_key(idx, Some(&kc));
        self.mutate_active_keys(snap, |keys| {
            keys.retain(|k| k.index != idx);
            keys.push(kc);
            keys.sort_by_key(|k| k.index);
        });
        self.set_toast(format!("Assigned {preset} to Key {idx}"));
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
                font_size: Some(12.5),
                bg: Some("#1f1f23".into()),
                image: None,
                icon: Some("back".into()),
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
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
                font_size: Some(13.0),
                bg: Some("#1f1f23".into()),
                image: None,
                icon: Some("folder".into()),
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: None,
                action: ActionConfig::Folder {
                    folder_id: id.clone(),
                },
            };
            if let Some(fid) = snap.folder_stack.last() {
                if let Some(f) = cfg
                    .folders
                    .iter_mut()
                    .find(|x| x.id.eq_ignore_ascii_case(fid))
                {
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

        // Intercept close request -> hide to tray when enabled
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.close_to_tray && !self.force_quit {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            } else {
                let _ = self.tx.send(EngineCmd::Quit);
            }
        }

        // Frameless window edge resize handles
        handle_frameless_resize(ctx);

        let snap = self.snapshot();

        // Sync draft & textures whenever backend state revision changes
        if snap.revision != self.last_revision {
            self.last_revision = snap.revision;
            self.renderer.clear_caches();
            self.refresh_textures(ctx, &snap);
            let keys = active_keys_ref(&snap);
            let kc = keys.and_then(|ks| ks.iter().find(|k| k.index == self.selected_key));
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
                            self.draft.hk_win =
                                modifiers.mac_cmd || (modifiers.command && !modifiers.ctrl);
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

        // === TOP CUSTOM TITLEBAR & TOOLBAR ===
        self.ui_top_bar(ctx, &snap);

        // === ELGATO CONFLICT WARNING BANNER ===
        if snap.elgato_conflict {
            egui::TopBottomPanel::top("conflict_banner")
                .frame(
                    Frame::new()
                        .fill(Color32::from_rgb(56, 22, 22))
                        .inner_margin(Margin::symmetric(16, 7))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(138, 52, 48))),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Official Elgato StreamDeck.exe is running and may overwrite keys.")
                                .size(12.5)
                                .color(Color32::from_rgb(255, 210, 204)),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Stop Elgato & Refresh").clicked() {
                                let n = stop_elgato_app();
                                let _ = self.tx.send(EngineCmd::ForceRefresh);
                                self.set_toast(format!("Stopped Elgato ({n} proc) & refreshed deck"));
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
                            .fill(Theme::ACCENT_SOFT)
                            .inner_margin(Margin::symmetric(16, 7))
                            .stroke(Stroke::new(1.0_f32, Theme::ACCENT_BORDER)),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "FastDeck v{} is available (current v{})",
                                    info.version, CURRENT_VERSION
                                ))
                                .size(12.5)
                                .color(Theme::ACCENT),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Dismiss").clicked() {
                                    self.update_dismissed = true;
                                }
                                if ui.small_button("Release Notes").clicked() {
                                    open_shell(&info.html_url);
                                }
                                if primary_mint_button(
                                    ui,
                                    Icon::Download,
                                    "Update & Restart",
                                    vec2(130.0, 26.0),
                                )
                                .clicked()
                                {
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
                            .fill(Theme::ACCENT_SOFT)
                            .inner_margin(Margin::symmetric(16, 7))
                            .stroke(Stroke::new(1.0_f32, Theme::ACCENT_BORDER)),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Downloading FastDeck v{version}... {:.0}%",
                                    progress * 100.0
                                ))
                                .color(Theme::ACCENT),
                            );
                            ui.add(egui::ProgressBar::new(progress).desired_width(220.0));
                        });
                    });
            }
            UpdateStatus::Installing { version } => {
                egui::TopBottomPanel::top("update_banner")
                    .frame(
                        Frame::new()
                            .fill(Theme::ACCENT_SOFT)
                            .inner_margin(Margin::symmetric(16, 7))
                            .stroke(Stroke::new(1.0_f32, Theme::ACCENT_BORDER)),
                    )
                    .show(ctx, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "Installing FastDeck v{version} and restarting..."
                            ))
                            .color(Theme::ACCENT),
                        );
                    });
            }
            _ => {}
        }

        // === BOTTOM STATUS BAR ===
        self.ui_bottom_bar(ctx, &snap);

        // === LEFT NAVIGATION SIDEBAR ===
        self.ui_left_sidebar(ctx, &snap);

        // === RIGHT INSPECTOR PANEL ===
        egui::SidePanel::right("inspector")
            .resizable(true)
            .default_width(356.0)
            .min_width(330.0)
            .max_width(440.0)
            .frame(
                Frame::new()
                    .fill(Theme::BG_SURFACE)
                    .inner_margin(Margin {
                        left: 18,
                        right: 18,
                        top: 16,
                        bottom: 14,
                    })
                    .stroke(Stroke::new(1.0_f32, Theme::BORDER_SUBTLE)),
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
            .frame(
                Frame::new()
                    .fill(Theme::BG_WINDOW)
                    .inner_margin(Margin {
                        left: 26,
                        right: 26,
                        top: 18,
                        bottom: 16,
                    }),
            )
            .show(ctx, |ui| {
                self.ui_center_canvas(ui, &snap);
            });

        // Floating drag ghost pill & drag cleanup after all panels processed drops
        if let Some(ref drag) = self.drag_state {
            if ctx.input(|i| i.pointer.any_released() || i.key_pressed(egui::Key::Escape)) {
                self.drag_state = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(16));
                if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
                    let painter = ctx.layer_painter(egui::LayerId::new(
                        egui::Order::Tooltip,
                        egui::Id::new("key_drag_ghost"),
                    ));
                    let subtitle = if drag.hover_target.is_some() {
                        "Drop to move · Hold to open"
                    } else {
                        "Drop on a key or sidebar page"
                    };
                    let title_txt = format!("Moving: {}", drag.label);
                    let pill_w = (title_txt.len() as f32 * 7.2 + 28.0).clamp(155.0, 230.0);
                    let pill_rect =
                        Rect::from_min_size(pos + vec2(14.0, 14.0), vec2(pill_w, 42.0));
                    painter.rect_filled(
                        pill_rect,
                        CornerRadius::same(8),
                        Color32::from_rgba_unmultiplied(20, 24, 31, 240),
                    );
                    painter.rect_stroke(
                        pill_rect,
                        CornerRadius::same(8),
                        Stroke::new(1.25_f32, Theme::ACCENT),
                        StrokeKind::Inside,
                    );
                    painter.text(
                        pos2(pill_rect.left() + 10.0, pill_rect.top() + 13.0),
                        egui::Align2::LEFT_CENTER,
                        title_txt,
                        FontId::proportional(12.0),
                        Theme::TEXT_PRIMARY,
                    );
                    painter.text(
                        pos2(pill_rect.left() + 10.0, pill_rect.top() + 29.0),
                        egui::Align2::LEFT_CENTER,
                        subtitle,
                        FontId::proportional(10.5),
                        Theme::ACCENT,
                    );
                }
            }
        }

        // Crisp 1px window border when not maximized
        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if !is_maximized {
            let screen = ctx.screen_rect();
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("window_border"),
            ))
            .rect_stroke(
                screen,
                CornerRadius::ZERO,
                Stroke::new(1.0_f32, Theme::BORDER_CONTROL),
                StrokeKind::Inside,
            );
        }
    }
}

impl FastDeckApp {
    fn ui_top_bar(&mut self, ctx: &egui::Context, snap: &SharedState) {
        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

        egui::TopBottomPanel::top("top_bar")
            .exact_height(48.0)
            .frame(
                Frame::new()
                    .fill(Theme::BG_SURFACE)
                    .inner_margin(Margin {
                        left: 16,
                        right: 10,
                        top: 6,
                        bottom: 6,
                    })
                    .stroke(Stroke::new(1.0_f32, Theme::BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                // Background drag area covering the whole top bar (underneath widgets)
                let bar_rect = ui.max_rect();
                let drag_resp = ui.interact(
                    bar_rect,
                    egui::Id::new("titlebar_drag"),
                    Sense::click_and_drag(),
                );
                if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if drag_resp.double_clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                }

                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;

                    // Brand logo + title
                    if let Some(ref logo) = self.logo_tex {
                        ui.add(
                            egui::Image::new((logo.id(), Vec2::splat(24.0)))
                                .corner_radius(CornerRadius::same(5)),
                        );
                    }
                    ui.label(
                        RichText::new("FastDeck")
                            .strong()
                            .size(16.5)
                            .color(Theme::TEXT_PRIMARY),
                    );

                    v_divider(ui, 22.0);

                    // Device selector dropdown pill
                    let dev_popup_id = ui.make_persistent_id("device_info_popup");
                    let (dot_color, dev_label) = if snap.device.connected {
                        (Theme::ACCENT, snap.device.name.clone())
                    } else {
                        (Theme::WARN_AMBER, "Waiting for Stream Deck...".into())
                    };
                    let pill_w = 238.0_f32;
                    let (pill_rect, pill_resp) =
                        ui.allocate_exact_size(vec2(pill_w, 30.0), Sense::click());
                    if ui.is_rect_visible(pill_rect) {
                        let p = ui.painter();
                        let fill = if pill_resp.hovered() {
                            Theme::BG_HOVER
                        } else {
                            Theme::BG_INPUT
                        };
                        let border = if pill_resp.hovered() {
                            Theme::BORDER_HOVER
                        } else {
                            Theme::BORDER_CONTROL
                        };
                        p.rect_filled(pill_rect, CornerRadius::same(8), fill);
                        p.rect_stroke(
                            pill_rect,
                            CornerRadius::same(8),
                            Stroke::new(1.0_f32, border),
                            StrokeKind::Inside,
                        );
                        p.circle_filled(
                            pos2(pill_rect.left() + 14.0, pill_rect.center().y),
                            4.0,
                            dot_color,
                        );
                        let text_rect = Rect::from_min_max(
                            pos2(pill_rect.left() + 25.0, pill_rect.top()),
                            pos2(pill_rect.right() - 26.0, pill_rect.bottom()),
                        );
                        let clipped = p.with_clip_rect(text_rect);
                        clipped.text(
                            pos2(text_rect.left(), pill_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &dev_label,
                            FontId::proportional(12.5),
                            Theme::TEXT_PRIMARY,
                        );
                        let chev_rect = Rect::from_center_size(
                            pos2(pill_rect.right() - 14.0, pill_rect.center().y),
                            Vec2::splat(13.0),
                        );
                        draw_icon(p, chev_rect, Icon::ChevronDown, Theme::TEXT_MUTED, 1.5);
                    }
                    if pill_resp.clicked() {
                        ui.memory_mut(|mem| mem.toggle_popup(dev_popup_id));
                    }
                    egui::popup_below_widget(
                        ui,
                        dev_popup_id,
                        &pill_resp,
                        egui::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.set_min_width(250.0);
                            if snap.device.connected {
                                ui.label(
                                    RichText::new(&snap.device.name)
                                        .strong()
                                        .color(Theme::TEXT_PRIMARY),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!("Serial: {}", snap.device.serial))
                                        .size(12.0)
                                        .color(Theme::TEXT_SECONDARY),
                                );
                                ui.label(
                                    RichText::new(format!("Firmware: {}", snap.device.firmware))
                                        .size(12.0)
                                        .color(Theme::TEXT_SECONDARY),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "Layout: {}x{} keys ({}x{} px)",
                                        snap.device.cols,
                                        snap.device.rows,
                                        snap.device.key_width,
                                        snap.device.key_height
                                    ))
                                    .size(12.0)
                                    .color(Theme::TEXT_SECONDARY),
                                );
                            } else {
                                ui.label(
                                    RichText::new("No Stream Deck detected")
                                        .strong()
                                        .color(Theme::WARN_AMBER),
                                );
                                ui.label(
                                    RichText::new("Connect an Elgato Stream Deck via USB. Auto-reconnecting...")
                                        .size(12.0)
                                        .color(Theme::TEXT_MUTED),
                                );
                            }
                            ui.add_space(6.0);
                            h_divider(ui);
                            ui.add_space(6.0);
                            if ui.button("Re-push all keys to hardware").clicked() {
                                let _ = self.tx.send(EngineCmd::ForceRefresh);
                                self.set_toast("Refreshed all keys on Stream Deck");
                                ui.memory_mut(|m| m.close_popup());
                            }
                        },
                    );

                    v_divider(ui, 22.0);

                    // Brightness sun icon + mint slider + percentage + sleep moon icon
                    let (sun_rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    draw_icon(
                        ui.painter(),
                        sun_rect,
                        Icon::Sun,
                        Theme::TEXT_SECONDARY,
                        1.5,
                    );

                    let mut bright = snap.brightness as f32;
                    if mint_slider(ui, &mut bright, 0.0, 100.0, 122.0).changed() {
                        let _ = self
                            .tx
                            .send(EngineCmd::SetBrightness(bright.round() as u8));
                    }

                    ui.add_sized(
                        vec2(38.0, 20.0),
                        egui::Label::new(
                            RichText::new(format!("{}%", snap.brightness))
                                .size(12.5)
                                .color(Theme::TEXT_PRIMARY),
                        ),
                    );

                    let moon_tip = if snap.sleeping {
                        "Wake display"
                    } else {
                        "Sleep display"
                    };
                    if icon_button(ui, Icon::Moon, vec2(28.0, 28.0), 16.0, snap.sleeping, false)
                        .on_hover_text(moon_tip)
                        .clicked()
                    {
                        let _ = self.tx.send(EngineCmd::ToggleSleep);
                    }

                    v_divider(ui, 22.0);

                    // Refresh & Settings icon buttons
                    if icon_button(ui, Icon::Refresh, vec2(28.0, 28.0), 16.0, false, false)
                        .on_hover_text("Re-push all key icons to Stream Deck")
                        .clicked()
                    {
                        let _ = self.tx.send(EngineCmd::ForceRefresh);
                        self.set_toast("Refreshed all keys on Stream Deck");
                    }

                    let has_update = matches!(
                        *self.update_state.lock().unwrap(),
                        UpdateStatus::Available(_)
                    );
                    let settings_resp = icon_button(
                        ui,
                        Icon::Settings,
                        vec2(28.0, 28.0),
                        16.5,
                        self.show_settings,
                        false,
                    )
                    .on_hover_text(if has_update {
                        "Settings (Update available)"
                    } else {
                        "Settings"
                    });
                    if has_update {
                        ui.painter().circle_filled(
                            settings_resp.rect.right_top() + vec2(-5.0, 5.0),
                            3.5,
                            Theme::ACCENT,
                        );
                    }
                    if settings_resp.clicked() {
                        self.show_settings = !self.show_settings;
                    }

                    // Window controls pinned to right
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;

                        if icon_button(ui, Icon::Close, vec2(32.0, 28.0), 13.5, false, true)
                            .on_hover_text(if self.close_to_tray {
                                "Hide to tray"
                            } else {
                                "Quit FastDeck"
                            })
                            .clicked()
                        {
                            if self.close_to_tray {
                                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                            } else {
                                self.force_quit = true;
                                let _ = self.tx.send(EngineCmd::Quit);
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }
                        }

                        if icon_button(ui, Icon::Maximize, vec2(32.0, 28.0), 12.5, false, false)
                            .on_hover_text(if is_maximized { "Restore" } else { "Maximize" })
                            .clicked()
                        {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                        }

                        if icon_button(ui, Icon::Minimize, vec2(32.0, 28.0), 13.5, false, false)
                            .on_hover_text("Minimize")
                            .clicked()
                        {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }
                    });
                });
            });
    }

    fn ui_bottom_bar(&mut self, ctx: &egui::Context, snap: &SharedState) {
        egui::TopBottomPanel::bottom("bottom_bar")
            .exact_height(32.0)
            .frame(
                Frame::new()
                    .fill(Theme::BG_SURFACE)
                    .inner_margin(Margin::symmetric(16, 4))
                    .stroke(Stroke::new(1.0_f32, Theme::BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let show_toast = self
                        .toast
                        .as_ref()
                        .filter(|(_, ts)| ts.elapsed() < Duration::from_secs(4));

                    if let Some((msg, _)) = show_toast {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        draw_icon(ui.painter(), ic_r, Icon::Check, Theme::ACCENT, 1.8);
                        ui.label(RichText::new(msg).color(Theme::ACCENT).size(12.0));
                    } else {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let draw_hint = |ui: &mut egui::Ui, icon: Icon, text: &str| {
                            let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                            draw_icon(ui.painter(), r, icon, Theme::TEXT_MUTED, 1.35);
                            ui.label(RichText::new(text).color(Theme::TEXT_SECONDARY).size(11.8));
                        };
                        draw_hint(ui, Icon::MoveArrows, "Drag keys to swap or move to pages");
                        ui.label(RichText::new("·").color(Theme::TEXT_MUTED).size(12.0));
                        draw_hint(ui, Icon::MouseClick, "Click to edit");
                        ui.label(RichText::new("·").color(Theme::TEXT_MUTED).size(12.0));
                        draw_hint(ui, Icon::MouseDouble, "Double-click to trigger");
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui.label(
                            RichText::new(format!("{:.1} MB", snap.ram_mb))
                                .size(12.0)
                                .color(Theme::ACCENT),
                        );
                        ui.label(RichText::new("RAM").size(12.0).color(Theme::TEXT_MUTED));
                        let (chip_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        draw_icon(ui.painter(), chip_r, Icon::Cpu, Theme::TEXT_SECONDARY, 1.4);
                    });
                });
            });
    }

    fn ui_left_sidebar(&mut self, ctx: &egui::Context, snap: &SharedState) {
        egui::SidePanel::left("left_sidebar")
            .resizable(false)
            .exact_width(196.0)
            .frame(
                Frame::new()
                    .fill(Theme::BG_SURFACE)
                    .inner_margin(Margin {
                        left: 12,
                        right: 12,
                        top: 14,
                        bottom: 14,
                    })
                    .stroke(Stroke::new(1.0_f32, Theme::BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                // Bottom-pinned "Import Elgato" button, with Pages & Folders filling top
                egui::TopBottomPanel::bottom("sidebar_import_footer")
                    .frame(Frame::NONE)
                    .show_inside(ui, |ui| {
                        ui.add_space(6.0);
                        let btn = outlined_icon_button(
                            ui,
                            Icon::Download,
                            "Import Elgato",
                            vec2(ui.available_width(), 34.0),
                            false,
                        );
                        if btn.clicked() {
                            let _ = self.tx.send(EngineCmd::ImportElgato);
                            self.set_toast("Imported Elgato ProfilesV3");
                        }
                    });

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // === PAGES SECTION ===
                        ui.horizontal(|ui| {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Pages")
                                    .strong()
                                    .size(13.0)
                                    .color(Theme::TEXT_PRIMARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, Icon::Plus, vec2(22.0, 22.0), 13.0, false, false)
                                    .on_hover_text("Add new page")
                                    .clicked()
                                {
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
                            });
                        });
                        ui.add_space(4.0);

                        let pointer_pos = ui.input(|i| i.pointer.hover_pos());
                        let pointer_released = ui.input(|i| i.pointer.any_released());
                        let is_dragging = self.drag_state.is_some();
                        let mut hovered_sidebar_target: Option<PageTarget> = None;
                        let mut drop_sidebar_target: Option<PageTarget> = None;

                        for (idx, p) in snap.config.pages.iter().enumerate() {
                            let active = snap.active_dynamic_id.is_none()
                                && snap.folder_stack.is_empty()
                                && idx == snap.current_page_index;
                            let label = if p.name.is_empty() {
                                if idx == 0 {
                                    "Home".into()
                                } else {
                                    format!("Page {}", idx + 1)
                                }
                            } else {
                                p.name.clone()
                            };
                            let icon = if idx == 0 { Icon::Home } else { Icon::Page };
                            let resp = sidebar_nav_item(ui, icon, &label, active);
                            let target = PageTarget::Page(idx);
                            let can_drop = is_dragging && !active;
                            if can_drop && pointer_pos.is_some_and(|pt| resp.rect.contains(pt)) {
                                ui.painter().rect_filled(
                                    resp.rect,
                                    CornerRadius::same(7),
                                    Theme::ACCENT_SOFT,
                                );
                                ui.painter().rect_stroke(
                                    resp.rect,
                                    CornerRadius::same(7),
                                    Stroke::new(1.5_f32, Theme::ACCENT),
                                    StrokeKind::Inside,
                                );
                                hovered_sidebar_target = Some(target.clone());
                                if pointer_released {
                                    drop_sidebar_target = Some(target);
                                }
                            } else if resp.clicked() && !is_dragging {
                                self.renaming_page = false;
                                let _ = self.tx.send(EngineCmd::SelectPage(idx));
                            }
                        }

                        ui.add_space(18.0);

                        // === FOLDERS SECTION ===
                        ui.horizontal(|ui| {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Folders")
                                    .strong()
                                    .size(13.0)
                                    .color(Theme::TEXT_PRIMARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(
                                    ui,
                                    Icon::Plus,
                                    vec2(22.0, 22.0),
                                    13.0,
                                    self.creating_folder,
                                    false,
                                )
                                .on_hover_text("Create new folder")
                                .clicked()
                                {
                                    self.creating_folder = !self.creating_folder;
                                    self.new_folder_name.clear();
                                }
                            });
                        });
                        ui.add_space(4.0);

                        if self.creating_folder {
                            ui.horizontal(|ui| {
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.new_folder_name)
                                        .hint_text("Folder name...")
                                        .desired_width(ui.available_width() - 32.0),
                                );
                                if icon_button(ui, Icon::Check, vec2(26.0, 26.0), 14.0, true, false)
                                    .clicked()
                                    || (resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                {
                                    let name = self.new_folder_name.clone();
                                    self.new_folder_name.clear();
                                    self.creating_folder = false;
                                    self.create_new_folder(snap, &name, false);
                                }
                            });
                            ui.add_space(4.0);
                        }

                        if snap.config.folders.is_empty() && !self.creating_folder {
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("No folders yet")
                                        .size(12.0)
                                        .color(Theme::TEXT_MUTED),
                                );
                            });
                        }

                        let active_folder_id = if snap.active_dynamic_id.is_none() {
                            snap.folder_stack.last().map(|s| s.as_str())
                        } else {
                            None
                        };
                        for f in &snap.config.folders {
                            let fname = folder_display_name(&snap.config, &f.id);
                            let active = active_folder_id
                                .map(|cur| cur.eq_ignore_ascii_case(&f.id))
                                .unwrap_or(false);
                            let is_renaming = self
                                .renaming_folder_id
                                .as_deref()
                                .map(|id| id.eq_ignore_ascii_case(&f.id))
                                .unwrap_or(false);

                            if is_renaming {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let te = ui.add(
                                        egui::TextEdit::singleline(&mut self.rename_folder_buf)
                                            .desired_width((ui.available_width() - 52.0).max(70.0))
                                            .hint_text("Folder name..."),
                                    );
                                    if self.rename_folder_needs_focus {
                                        te.request_focus();
                                        self.rename_folder_needs_focus = false;
                                    }
                                    let pressed_enter = ui.input(|i| i.key_pressed(egui::Key::Enter))
                                        && (te.has_focus() || te.lost_focus());
                                    let pressed_esc = ui.input(|i| i.key_pressed(egui::Key::Escape));

                                    if icon_button(
                                        ui,
                                        Icon::Check,
                                        vec2(22.0, 24.0),
                                        13.0,
                                        true,
                                        false,
                                    )
                                    .on_hover_text("Save name")
                                    .clicked()
                                        || pressed_enter
                                    {
                                        let new_name = self.rename_folder_buf.clone();
                                        self.renaming_folder_id = None;
                                        self.rename_folder(snap, &f.id, &new_name);
                                    }
                                    if icon_button(
                                        ui,
                                        Icon::Close,
                                        vec2(22.0, 24.0),
                                        11.0,
                                        false,
                                        false,
                                    )
                                    .on_hover_text("Cancel")
                                    .clicked()
                                        || pressed_esc
                                    {
                                        self.renaming_folder_id = None;
                                    }
                                });
                            } else {
                                let row = sidebar_managed_item(
                                    ui,
                                    &format!("folder_row_{}", f.id),
                                    Icon::Folder,
                                    &fname,
                                    active,
                                    true,
                                );
                                let ftarget = PageTarget::Folder(f.id.clone());
                                let can_drop = is_dragging && !active;
                                if can_drop
                                    && pointer_pos.is_some_and(|pt| row.row_resp.rect.contains(pt))
                                {
                                    ui.painter().rect_filled(
                                        row.row_resp.rect,
                                        CornerRadius::same(7),
                                        Theme::ACCENT_SOFT,
                                    );
                                    ui.painter().rect_stroke(
                                        row.row_resp.rect,
                                        CornerRadius::same(7),
                                        Stroke::new(1.5_f32, Theme::ACCENT),
                                        StrokeKind::Inside,
                                    );
                                    hovered_sidebar_target = Some(ftarget.clone());
                                    if pointer_released {
                                        drop_sidebar_target = Some(ftarget);
                                    }
                                } else if row.clicked && !is_dragging {
                                    self.renaming_page = false;
                                    let _ = self.tx.send(EngineCmd::SwitchFolder(f.id.clone()));
                                }
                                if row.rename_clicked || row.row_resp.double_clicked() {
                                    self.renaming_folder_id = Some(f.id.clone());
                                    self.rename_folder_buf = fname.clone();
                                    self.rename_folder_needs_focus = true;
                                    self.confirm_delete_folder = None;
                                }
                                if row.delete_clicked {
                                    self.confirm_delete_folder = Some((f.id.clone(), fname.clone()));
                                    self.renaming_folder_id = None;
                                }
                                row.row_resp.context_menu(|ui| {
                                    if ui.button("Rename folder").clicked() {
                                        self.renaming_folder_id = Some(f.id.clone());
                                        self.rename_folder_buf = fname.clone();
                                        self.rename_folder_needs_focus = true;
                                        self.confirm_delete_folder = None;
                                        ui.close_menu();
                                    }
                                    if ui
                                        .button(
                                            RichText::new("Delete folder")
                                                .color(Theme::DANGER_RED),
                                        )
                                        .clicked()
                                    {
                                        self.confirm_delete_folder =
                                            Some((f.id.clone(), fname.clone()));
                                        self.renaming_folder_id = None;
                                        ui.close_menu();
                                    }
                                });
                            }

                            // Inline delete confirmation right under the folder row
                            if self
                                .confirm_delete_folder
                                .as_ref()
                                .map(|(id, _)| id.eq_ignore_ascii_case(&f.id))
                                .unwrap_or(false)
                            {
                                Frame::new()
                                    .fill(Theme::DANGER_BG)
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .stroke(Stroke::new(1.0_f32, Theme::DANGER_BORDER))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(format!("Delete '{fname}'?"))
                                                .size(11.5)
                                                .color(Color32::from_rgb(255, 200, 200)),
                                        );
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            let del_btn = egui::Button::new(
                                                RichText::new("Delete")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(Color32::from_rgb(190, 56, 62))
                                            .corner_radius(CornerRadius::same(5));
                                            if ui.add(del_btn).clicked() {
                                                self.confirm_delete_folder = None;
                                                self.delete_folder(snap, &f.id);
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("Cancel").size(11.5),
                                                    )
                                                    .corner_radius(CornerRadius::same(5)),
                                                )
                                                .clicked()
                                            {
                                                self.confirm_delete_folder = None;
                                            }
                                        });
                                    });
                                ui.add_space(3.0);
                            }
                        }

                        ui.add_space(18.0);

                        // === DYNAMIC PAGES SECTION (3rd sidebar section) ===
                        ui.horizontal(|ui| {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Dynamic")
                                    .strong()
                                    .size(13.0)
                                    .color(Theme::TEXT_PRIMARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let add_dyn_popup_id = ui.make_persistent_id("add_dynamic_popup");
                                let plus_resp = icon_button(
                                    ui,
                                    Icon::Plus,
                                    vec2(22.0, 22.0),
                                    13.0,
                                    self.creating_dynamic,
                                    false,
                                )
                                .on_hover_text("Add dynamic page");
                                if plus_resp.clicked() {
                                    ui.memory_mut(|m| m.toggle_popup(add_dyn_popup_id));
                                }
                                egui::popup_below_widget(
                                    ui,
                                    add_dyn_popup_id,
                                    &plus_resp,
                                    egui::PopupCloseBehavior::CloseOnClickOutside,
                                    |ui| {
                                        ui.set_min_width(176.0);
                                        if ui.button("Discord preset").clicked() {
                                            self.add_preset_dynamic_page(snap, "discord");
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                        if ui.button("League of Legends preset").clicked() {
                                            self.add_preset_dynamic_page(snap, "league");
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                        h_divider(ui);
                                        if ui.button("Custom dynamic page...").clicked() {
                                            self.creating_dynamic = true;
                                            self.new_dynamic_name.clear();
                                            self.new_dynamic_proc.clear();
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    },
                                );

                                // Global Auto-Switch quick toggle dot
                                let auto_on = snap.config.dynamic_auto_switch;
                                let (ar, aresp) =
                                    ui.allocate_exact_size(vec2(38.0, 20.0), Sense::click());
                                if ui.is_rect_visible(ar) {
                                    let p = ui.painter();
                                    let (bg, border, fg) = if auto_on {
                                        (Theme::ACCENT_SOFT, Theme::ACCENT_BORDER, Theme::ACCENT)
                                    } else {
                                        (Theme::BG_INPUT, Theme::BORDER_CONTROL, Theme::TEXT_MUTED)
                                    };
                                    p.rect_filled(ar, CornerRadius::same(10), bg);
                                    p.rect_stroke(
                                        ar,
                                        CornerRadius::same(10),
                                        Stroke::new(1.0_f32, border),
                                        StrokeKind::Inside,
                                    );
                                    p.text(
                                        ar.center(),
                                        egui::Align2::CENTER_CENTER,
                                        if auto_on { "Auto" } else { "Off" },
                                        FontId::proportional(10.5),
                                        fg,
                                    );
                                }
                                if aresp
                                    .on_hover_text(if auto_on {
                                        "Auto-switch enabled (click to pause)"
                                    } else {
                                        "Auto-switch paused (click to enable)"
                                    })
                                    .clicked()
                                {
                                    let mut cfg = snap.config.clone();
                                    cfg.dynamic_auto_switch = !cfg.dynamic_auto_switch;
                                    let enabled_now = cfg.dynamic_auto_switch;
                                    self.push_config(cfg);
                                    self.set_toast(if enabled_now {
                                        "Dynamic auto-switch enabled"
                                    } else {
                                        "Dynamic auto-switch paused"
                                    });
                                }
                            });
                        });
                        ui.add_space(4.0);

                        if self.creating_dynamic {
                            Frame::new()
                                .fill(Theme::BG_INPUT)
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::same(6))
                                .stroke(Stroke::new(1.0_f32, Theme::BORDER_CONTROL))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.new_dynamic_name)
                                            .hint_text("Page name...")
                                            .desired_width(ui.available_width()),
                                    );
                                    ui.add_space(4.0);
                                    let proc_resp = ui.add(
                                        egui::TextEdit::singleline(&mut self.new_dynamic_proc)
                                            .hint_text("Process (e.g. Spotify.exe)")
                                            .desired_width(ui.available_width()),
                                    );
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        if primary_mint_button(
                                            ui,
                                            Icon::Check,
                                            "Add",
                                            vec2(72.0, 24.0),
                                        )
                                        .clicked()
                                            || (proc_resp.lost_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                        {
                                            let n = self.new_dynamic_name.clone();
                                            let pr = self.new_dynamic_proc.clone();
                                            self.creating_dynamic = false;
                                            self.new_dynamic_name.clear();
                                            self.new_dynamic_proc.clear();
                                            self.create_custom_dynamic_page(snap, &n, &pr);
                                        }
                                        if ui.small_button("Cancel").clicked() {
                                            self.creating_dynamic = false;
                                        }
                                    });
                                });
                            ui.add_space(4.0);
                        }

                        if snap.config.dynamic_pages.is_empty() && !self.creating_dynamic {
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("No dynamic pages")
                                        .size(12.0)
                                        .color(Theme::TEXT_MUTED),
                                );
                            });
                        }

                        for d in &snap.config.dynamic_pages {
                            let dname = d.display_name();
                            let active = snap
                                .active_dynamic_id
                                .as_deref()
                                .is_some_and(|cur| cur.eq_ignore_ascii_case(&d.id));
                            let detected = snap
                                .detected_dynamic_id
                                .as_deref()
                                .is_some_and(|det| det.eq_ignore_ascii_case(&d.id));
                            let is_renaming = self
                                .renaming_dynamic_id
                                .as_deref()
                                .is_some_and(|id| id.eq_ignore_ascii_case(&d.id));

                            if is_renaming {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let te = ui.add(
                                        egui::TextEdit::singleline(&mut self.rename_dynamic_buf)
                                            .desired_width((ui.available_width() - 52.0).max(70.0))
                                            .hint_text("Dynamic page name..."),
                                    );
                                    if self.rename_dynamic_needs_focus {
                                        te.request_focus();
                                        self.rename_dynamic_needs_focus = false;
                                    }
                                    let pressed_enter = ui.input(|i| i.key_pressed(egui::Key::Enter))
                                        && (te.has_focus() || te.lost_focus());
                                    let pressed_esc = ui.input(|i| i.key_pressed(egui::Key::Escape));

                                    if icon_button(
                                        ui,
                                        Icon::Check,
                                        vec2(22.0, 24.0),
                                        13.0,
                                        true,
                                        false,
                                    )
                                    .on_hover_text("Save name")
                                    .clicked()
                                        || pressed_enter
                                    {
                                        let new_name = self.rename_dynamic_buf.clone();
                                        self.renaming_dynamic_id = None;
                                        self.rename_dynamic_page(snap, &d.id, &new_name);
                                    }
                                    if icon_button(
                                        ui,
                                        Icon::Close,
                                        vec2(22.0, 24.0),
                                        11.0,
                                        false,
                                        false,
                                    )
                                    .on_hover_text("Cancel")
                                    .clicked()
                                        || pressed_esc
                                    {
                                        self.renaming_dynamic_id = None;
                                    }
                                });
                            } else {
                                let row = sidebar_managed_item(
                                    ui,
                                    &format!("dyn_row_{}", d.id),
                                    Icon::Bolt,
                                    &dname,
                                    active,
                                    true,
                                );
                                // Live detection status dot on the left edge of the bolt icon
                                if detected || !d.enabled {
                                    let dot_col = if detected {
                                        Color32::from_rgb(80, 228, 152)
                                    } else {
                                        Theme::TEXT_MUTED
                                    };
                                    ui.painter().circle_filled(
                                        pos2(row.row_resp.rect.left() + 6.0, row.row_resp.rect.center().y),
                                        2.8,
                                        dot_col,
                                    );
                                }
                                let dtarget = PageTarget::Dynamic(d.id.clone());
                                let can_drop = is_dragging && !active;
                                if can_drop
                                    && pointer_pos.is_some_and(|pt| row.row_resp.rect.contains(pt))
                                {
                                    ui.painter().rect_filled(
                                        row.row_resp.rect,
                                        CornerRadius::same(7),
                                        Theme::ACCENT_SOFT,
                                    );
                                    ui.painter().rect_stroke(
                                        row.row_resp.rect,
                                        CornerRadius::same(7),
                                        Stroke::new(1.5_f32, Theme::ACCENT),
                                        StrokeKind::Inside,
                                    );
                                    hovered_sidebar_target = Some(dtarget.clone());
                                    if pointer_released {
                                        drop_sidebar_target = Some(dtarget);
                                    }
                                } else if row.clicked && !is_dragging {
                                    self.renaming_page = false;
                                    let _ = self.tx.send(EngineCmd::SelectDynamic(d.id.clone()));
                                }
                                if row.rename_clicked || row.row_resp.double_clicked() {
                                    self.renaming_dynamic_id = Some(d.id.clone());
                                    self.rename_dynamic_buf = dname.clone();
                                    self.rename_dynamic_needs_focus = true;
                                    self.confirm_delete_dynamic = None;
                                }
                                if row.delete_clicked {
                                    self.confirm_delete_dynamic = Some((d.id.clone(), dname.clone()));
                                    self.renaming_dynamic_id = None;
                                }
                                row.row_resp.context_menu(|ui| {
                                    if ui
                                        .button(if d.enabled {
                                            "Disable auto-switch"
                                        } else {
                                            "Enable auto-switch"
                                        })
                                        .clicked()
                                    {
                                        let mut cfg = snap.config.clone();
                                        if let Some(dp) = cfg.dynamic_page_mut(&d.id) {
                                            dp.enabled = !dp.enabled;
                                        }
                                        self.push_config(cfg);
                                        ui.close_menu();
                                    }
                                    if ui.button("Rename dynamic page").clicked() {
                                        self.renaming_dynamic_id = Some(d.id.clone());
                                        self.rename_dynamic_buf = dname.clone();
                                        self.rename_dynamic_needs_focus = true;
                                        self.confirm_delete_dynamic = None;
                                        ui.close_menu();
                                    }
                                    if ui
                                        .button(
                                            RichText::new("Delete dynamic page")
                                                .color(Theme::DANGER_RED),
                                        )
                                        .clicked()
                                    {
                                        self.confirm_delete_dynamic =
                                            Some((d.id.clone(), dname.clone()));
                                        self.renaming_dynamic_id = None;
                                        ui.close_menu();
                                    }
                                });
                            }

                            // Inline delete confirmation right under the dynamic page row
                            if self
                                .confirm_delete_dynamic
                                .as_ref()
                                .is_some_and(|(id, _)| id.eq_ignore_ascii_case(&d.id))
                            {
                                Frame::new()
                                    .fill(Theme::DANGER_BG)
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .stroke(Stroke::new(1.0_f32, Theme::DANGER_BORDER))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(format!("Delete '{dname}'?"))
                                                .size(11.5)
                                                .color(Color32::from_rgb(255, 200, 200)),
                                        );
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            let del_btn = egui::Button::new(
                                                RichText::new("Delete")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(Color32::from_rgb(190, 56, 62))
                                            .corner_radius(CornerRadius::same(5));
                                            if ui.add(del_btn).clicked() {
                                                self.confirm_delete_dynamic = None;
                                                self.delete_dynamic_page(snap, &d.id);
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("Cancel").size(11.5),
                                                    )
                                                    .corner_radius(CornerRadius::same(5)),
                                                )
                                                .clicked()
                                            {
                                                self.confirm_delete_dynamic = None;
                                            }
                                        });
                                    });
                                ui.add_space(3.0);
                            }
                        }

                        // Apply direct sidebar drop or hover-to-open page switching
                        if let Some(dst) = drop_sidebar_target {
                            if let Some(drag) = self.drag_state.take() {
                                self.move_key_to_target(
                                    snap,
                                    drag.origin,
                                    drag.origin_index,
                                    dst,
                                    &drag.label,
                                );
                            }
                        } else if let Some(drag) = self.drag_state.as_mut() {
                            if hovered_sidebar_target == drag.hover_target {
                                if let Some(ref target) = drag.hover_target {
                                    if drag
                                        .hover_since
                                        .is_some_and(|t| t.elapsed() >= Duration::from_millis(600))
                                    {
                                        match target {
                                            PageTarget::Page(idx) => {
                                                let _ = self.tx.send(EngineCmd::SelectPage(*idx));
                                            }
                                            PageTarget::Folder(fid) => {
                                                let _ = self
                                                    .tx
                                                    .send(EngineCmd::SwitchFolder(fid.clone()));
                                            }
                                            PageTarget::Dynamic(did) => {
                                                let _ = self
                                                    .tx
                                                    .send(EngineCmd::SelectDynamic(did.clone()));
                                            }
                                        }
                                        drag.hover_target = None;
                                        drag.hover_since = None;
                                    }
                                }
                            } else {
                                drag.hover_target = hovered_sidebar_target;
                                drag.hover_since =
                                    drag.hover_target.as_ref().map(|_| Instant::now());
                            }
                        }
                    });
            });
    }

    fn ui_center_canvas(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        // === PAGE / FOLDER / DYNAMIC TITLE HEADER ===
        let active_dyn = snap
            .active_dynamic_id
            .as_deref()
            .and_then(|id| snap.config.dynamic_page_ref(id))
            .cloned();
        let in_dynamic = active_dyn.is_some();
        let in_folder = !in_dynamic && !snap.folder_stack.is_empty();
        let current_title = if let Some(ref dp) = active_dyn {
            dp.display_name()
        } else if let Some(fid) = snap.folder_stack.last() {
            folder_display_name(&snap.config, fid)
        } else {
            snap.config
                .pages
                .get(snap.current_page_index)
                .map(|p| {
                    if p.name.is_empty() {
                        if snap.current_page_index == 0 {
                            "Home".into()
                        } else {
                            format!("Page {}", snap.current_page_index + 1)
                        }
                    } else {
                        p.name.clone()
                    }
                })
                .unwrap_or_else(|| "Home".into())
        };

        ui.horizontal(|ui| {
            if in_dynamic {
                if icon_button(ui, Icon::Back, vec2(28.0, 28.0), 16.0, false, false)
                    .on_hover_text("Return to regular page")
                    .clicked()
                {
                    let _ = self.tx.send(EngineCmd::ReturnFromDynamic);
                }
            } else if in_folder {
                if icon_button(ui, Icon::Back, vec2(28.0, 28.0), 16.0, false, false)
                    .on_hover_text("Back to parent")
                    .clicked()
                {
                    let _ = self.tx.send(EngineCmd::BackFolder);
                }
            }

            if self.renaming_page {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.rename_page_buf)
                        .font(FontId::proportional(17.0))
                        .desired_width(200.0),
                );
                if icon_button(ui, Icon::Check, vec2(28.0, 28.0), 15.0, true, false).clicked()
                    || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    let new_name = self.rename_page_buf.trim().to_string();
                    if !new_name.is_empty() {
                        if let Some(ref dp) = active_dyn {
                            self.rename_dynamic_page(snap, &dp.id, &new_name);
                        } else if let Some(fid) = snap.folder_stack.last() {
                            self.rename_folder(snap, fid, &new_name);
                        } else {
                            let mut cfg = snap.config.clone();
                            if let Some(p) = cfg.pages.get_mut(snap.current_page_index) {
                                p.name = new_name;
                            }
                            self.push_config(cfg);
                        }
                    }
                    self.renaming_page = false;
                }
                if icon_button(ui, Icon::Close, vec2(26.0, 26.0), 13.0, false, false).clicked() {
                    self.renaming_page = false;
                }
            } else {
                if in_dynamic {
                    let (br, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    draw_icon(ui.painter(), br, Icon::Bolt, Theme::ACCENT, 1.8);
                }
                ui.label(
                    RichText::new(&current_title)
                        .strong()
                        .size(22.0)
                        .color(Theme::TEXT_PRIMARY),
                );

                let menu_id = ui.make_persistent_id("page_more_menu");
                let dots_resp = icon_button(ui, Icon::MoreDots, vec2(28.0, 28.0), 16.0, false, false)
                    .on_hover_text("Page options");
                if dots_resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(menu_id));
                }

                egui::popup_below_widget(
                    ui,
                    menu_id,
                    &dots_resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(160.0);
                        let kind = if in_dynamic {
                            "Dynamic Page"
                        } else if in_folder {
                            "Folder"
                        } else {
                            "Page"
                        };
                        if ui.button(format!("Rename {kind}")).clicked() {
                            self.rename_page_buf = current_title.clone();
                            self.renaming_page = true;
                            ui.memory_mut(|m| m.close_popup());
                        }
                        if let Some(ref dp) = active_dyn {
                            if let Some(ref preset) = dp.preset {
                                if ui.button("Reset keys to preset").clicked() {
                                    let fresh = match preset.as_str() {
                                        "discord" => Some(preset_discord_dynamic_page()),
                                        "league" => Some(preset_league_dynamic_page()),
                                        _ => None,
                                    };
                                    if let Some(fresh_dp) = fresh {
                                        let mut cfg = snap.config.clone();
                                        if let Some(cur) = cfg.dynamic_page_mut(&dp.id) {
                                            cur.keys = fresh_dp.keys;
                                            cur.match_processes = fresh_dp.match_processes;
                                        }
                                        self.push_config(cfg);
                                        self.set_toast("Reset dynamic page keys to default preset");
                                    }
                                    ui.memory_mut(|m| m.close_popup());
                                }
                            }
                            if ui
                                .button(
                                    RichText::new("Delete Dynamic Page").color(Theme::DANGER_RED),
                                )
                                .clicked()
                            {
                                self.confirm_delete_dynamic =
                                    Some((dp.id.clone(), current_title.clone()));
                                ui.memory_mut(|m| m.close_popup());
                            }
                        } else if in_folder {
                            if ui
                                .button(RichText::new("Delete Folder").color(Theme::DANGER_RED))
                                .clicked()
                            {
                                if let Some(fid) = snap.folder_stack.last() {
                                    self.confirm_delete_folder =
                                        Some((fid.clone(), current_title.clone()));
                                }
                                ui.memory_mut(|m| m.close_popup());
                            }
                        } else if snap.config.pages.len() > 1 {
                            if ui.button("Delete Page").clicked() {
                                let mut cfg = snap.config.clone();
                                cfg.pages.remove(snap.current_page_index);
                                self.push_config(cfg);
                                self.set_toast("Deleted page");
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    },
                );

                // Right-aligned Push / Demo Match actions for Dynamic Pages
                if let Some(ref dp) = active_dyn {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_mint_button(ui, Icon::Refresh, "Push to Deck", vec2(114.0, 28.0))
                            .on_hover_text("Push this dynamic page to your Stream Deck immediately")
                            .clicked()
                        {
                            let _ = self.tx.send(EngineCmd::SelectDynamic(dp.id.clone()));
                            let _ = self.tx.send(EngineCmd::ForceRefresh);
                            self.set_toast(format!("Pushed '{}' to Stream Deck", dp.display_name()));
                        }

                        let has_lol = dp.preset.as_deref() == Some("league")
                            || dp.keys.iter().any(|k| k.widget.is_some_and(WidgetKind::is_lol));
                        if has_lol {
                            let demo_lbl = if snap.lol_demo_mode {
                                "Stop Demo"
                            } else {
                                "Demo Match"
                            };
                            if outlined_icon_button(
                                ui,
                                Icon::Play,
                                demo_lbl,
                                vec2(102.0, 28.0),
                                snap.lol_demo_mode,
                            )
                            .on_hover_text("Preview live ticking League widgets out of game (tap champion keys to test ult timers!)")
                            .clicked()
                            {
                                let _ = self.tx.send(EngineCmd::ToggleLolDemo);
                            }
                        }
                    });
                }
            }
        });

        // === DYNAMIC PAGE RULE BAR ===
        if let Some(ref dp) = active_dyn {
            ui.add_space(8.0);
            if self.dynamic_proc_edit_id.as_deref() != Some(dp.id.as_str()) {
                self.dynamic_proc_edit_id = Some(dp.id.clone());
                self.dynamic_proc_edit_buf = dp.match_processes.join(", ");
            }
            Frame::new()
                .fill(Theme::BG_SURFACE)
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(12, 7))
                .stroke(Stroke::new(1.0_f32, Theme::BORDER_SUBTLE))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);

                        let mut en = dp.enabled;
                        if ui.checkbox(&mut en, "Auto-switch").changed() {
                            let mut cfg = snap.config.clone();
                            if let Some(cur) = cfg.dynamic_page_mut(&dp.id) {
                                cur.enabled = en;
                            }
                            self.push_config(cfg);
                        }

                        v_divider(ui, 16.0);

                        let mode_lbl = match dp.match_mode {
                            DynamicMatchMode::Foreground => "When focused",
                            DynamicMatchMode::Running => "While running",
                        };
                        if ui
                            .small_button(mode_lbl)
                            .on_hover_text("Click to toggle between Foreground window match and Background Running process match")
                            .clicked()
                        {
                            let mut cfg = snap.config.clone();
                            if let Some(cur) = cfg.dynamic_page_mut(&dp.id) {
                                cur.match_mode = match cur.match_mode {
                                    DynamicMatchMode::Foreground => DynamicMatchMode::Running,
                                    DynamicMatchMode::Running => DynamicMatchMode::Foreground,
                                };
                            }
                            self.push_config(cfg);
                        }

                        v_divider(ui, 16.0);

                        ui.label(RichText::new("Apps:").size(11.5).color(Theme::TEXT_MUTED));
                        let te = ui.add(
                            egui::TextEdit::singleline(&mut self.dynamic_proc_edit_buf)
                                .desired_width(185.0)
                                .hint_text("Discord.exe, ..."),
                        );
                        if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            || ui.small_button("Set").clicked()
                        {
                            let parsed: Vec<String> = self
                                .dynamic_proc_edit_buf
                                .split([',', ';'])
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                            let mut cfg = snap.config.clone();
                            if let Some(cur) = cfg.dynamic_page_mut(&dp.id) {
                                cur.match_processes = parsed;
                            }
                            self.push_config(cfg);
                            self.set_toast("Updated dynamic page app trigger");
                        }

                        // Live match / detection status pill
                        let is_detected = snap
                            .detected_dynamic_id
                            .as_deref()
                            .is_some_and(|id| id.eq_ignore_ascii_case(&dp.id));
                        let is_league = dp.preset.as_deref() == Some("league")
                            || dp.keys.iter().any(|k| k.widget.is_some_and(WidgetKind::is_lol));
                        let (status_txt, status_col) = if is_league && snap.lol_demo_mode {
                            ("DEMO MATCH", Theme::WARN_AMBER)
                        } else if is_league && snap.lol_connected {
                            ("LIVE MATCH", Theme::ACCENT)
                        } else if is_detected {
                            ("MATCHED", Theme::ACCENT)
                        } else if !dp.enabled || !snap.config.dynamic_auto_switch {
                            ("PAUSED", Theme::TEXT_MUTED)
                        } else {
                            ("STANDBY", Theme::TEXT_SECONDARY)
                        };
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(status_txt)
                                    .size(11.0)
                                    .strong()
                                    .color(status_col),
                            );
                        });
                    });
                });
        }

        ui.add_space(if in_dynamic { 10.0 } else { 16.0 });

        // === STREAM DECK BEZEL & KEY GRID ===
        self.ui_deck_grid(ui, snap);

        ui.add_space(16.0);
        h_divider(ui);
        ui.add_space(12.0);

        // === QUICK ASSIGN BAR ===
        self.ui_presets_bar(ui, snap);
    }

    fn ui_deck_grid(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        let cols = snap.device.cols.max(1);
        let rows = snap.device.rows.max(1);
        let spacing = 12.0_f32;
        let bezel_pad = 18.0_f32;

        // Compute ideal responsive key size to fit available space cleanly
        let avail_w = (ui.available_width() - bezel_pad * 2.0 - spacing * (cols - 1) as f32).max(120.0);
        let avail_h = (ui.available_height() - 150.0 - bezel_pad * 2.0 - spacing * (rows - 1) as f32).max(120.0);
        let key_side = (avail_w / cols as f32)
            .min(avail_h / rows as f32)
            .clamp(68.0, 112.0);
        let key_size = Vec2::splat(key_side);

        let keys = active_keys_ref(snap);
        let current_target = active_page_target(snap);
        let pointer_pos = ui.input(|i| i.pointer.hover_pos());
        let pointer_released = ui.input(|i| i.pointer.any_released());
        let mut drop_slot: Option<usize> = None;

        ui.vertical_centered(|ui| {
            Frame::new()
                .fill(Theme::BG_BEZEL)
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin::same(bezel_pad as i8))
                .stroke(Stroke::new(1.0_f32, Theme::BORDER_SUBTLE))
                .show(ui, |ui| {
                    egui::Grid::new("stream_deck_grid")
                        .spacing(Vec2::splat(spacing))
                        .show(ui, |ui| {
                            for r in 0..rows {
                                for c in 0..cols {
                                    let idx = r * cols + c;
                                    let kc_opt =
                                        keys.and_then(|ks| ks.iter().find(|k| k.index == idx));
                                    let is_selected = idx == self.selected_key;

                                    let (rect, resp) =
                                        ui.allocate_exact_size(key_size, Sense::click_and_drag());

                                    let is_hovered = resp.hovered();
                                    let is_drag_origin_here = self.drag_state.as_ref().is_some_and(
                                        |d| d.origin == current_target && d.origin_index == idx,
                                    );
                                    let is_drag_target = self.drag_state.is_some()
                                        && !is_drag_origin_here
                                        && pointer_pos.is_some_and(|pt| rect.contains(pt));

                                    let radius = CornerRadius::same(12);
                                    let painter = ui.painter();

                                    if let Some(kc) = kc_opt {
                                        let bg_rgb = kc
                                            .bg
                                            .as_deref()
                                            .map(|s| parse_hex_color(s, [31, 31, 35]))
                                            .unwrap_or([31, 31, 35]);
                                        let bg_col =
                                            Color32::from_rgb(bg_rgb[0], bg_rgb[1], bg_rgb[2]);
                                        painter.rect_filled(rect, radius, bg_col);

                                        if let Some(tex) = self.textures.get(&idx) {
                                            // Custom image or live widget texture
                                            let inner = rect.shrink(2.0);
                                            egui::Image::new((tex.id(), inner.size()))
                                                .corner_radius(CornerRadius::same(10))
                                                .paint_at(ui, inner);
                                        } else {
                                            // Crisp native Windows app icon or vector icon + title
                                            let title_str = kc.title.as_deref().unwrap_or("");
                                            let has_title = !title_str.trim().is_empty();
                                            let app_tex = if kc.icon.is_none() {
                                                if let ActionConfig::Open { ref path, .. } = kc.action {
                                                    let key = path.trim().to_ascii_lowercase();
                                                    self.app_icon_textures
                                                        .get(&key)
                                                        .and_then(|o| o.as_ref())
                                                } else {
                                                    None
                                                }
                                            } else {
                                                None
                                            };

                                            if let Some(app_icon) = app_tex {
                                                let icon_size = if has_title {
                                                    key_side * 0.46
                                                } else {
                                                    key_side * 0.60
                                                };
                                                let align = kc.title_align.as_deref().unwrap_or("bottom");
                                                let icon_cy = if has_title {
                                                    match align {
                                                        "top" => rect.bottom() - key_side * 0.36,
                                                        "middle" | "center" => rect.center().y,
                                                        _ => rect.top() + key_side * 0.39,
                                                    }
                                                } else {
                                                    rect.center().y
                                                };
                                                let icon_rect = Rect::from_center_size(
                                                    pos2(rect.center().x, icon_cy),
                                                    Vec2::splat(icon_size),
                                                );
                                                egui::Image::new((app_icon.id(), icon_rect.size()))
                                                    .paint_at(ui, icon_rect);
                                            } else if let Some(icon) = resolve_key_icon(kc) {
                                                let icon_size = key_side * 0.38;
                                                let icon_cy = if has_title {
                                                    rect.top() + key_side * 0.39
                                                } else {
                                                    rect.center().y
                                                };
                                                let icon_rect = Rect::from_center_size(
                                                    pos2(rect.center().x, icon_cy),
                                                    Vec2::splat(icon_size),
                                                );
                                                let icon_color = if is_selected {
                                                    Theme::ACCENT
                                                } else {
                                                    Theme::TEXT_PRIMARY
                                                };
                                                draw_icon(
                                                    painter,
                                                    icon_rect,
                                                    icon,
                                                    icon_color,
                                                    2.0,
                                                );
                                            }

                                            if has_title {
                                                let tc_rgb = kc
                                                    .title_color
                                                    .as_deref()
                                                    .map(|s| parse_hex_color(s, [255, 255, 255]))
                                                    .unwrap_or([255, 255, 255]);
                                                let tc = Color32::from_rgb(
                                                    tc_rgb[0], tc_rgb[1], tc_rgb[2],
                                                );
                                                let fsize =
                                                    (kc.font_size.unwrap_or(13.0) * (key_side / 106.0))
                                                        .clamp(9.5, 18.0);
                                                let align = kc
                                                    .title_align
                                                    .as_deref()
                                                    .unwrap_or("bottom");
                                                let (anchor, pos) = match align {
                                                    "top" => (
                                                        egui::Align2::CENTER_TOP,
                                                        pos2(rect.center().x, rect.top() + 8.0),
                                                    ),
                                                    "middle" | "center" => (
                                                        egui::Align2::CENTER_CENTER,
                                                        rect.center(),
                                                    ),
                                                    _ => (
                                                        egui::Align2::CENTER_BOTTOM,
                                                        pos2(rect.center().x, rect.bottom() - 10.0),
                                                    ),
                                                };
                                                let clip = painter.with_clip_rect(rect.shrink(4.0));
                                                clip.text(
                                                    pos,
                                                    anchor,
                                                    title_str,
                                                    FontId::proportional(fsize),
                                                    tc,
                                                );
                                            }
                                        }
                                    } else {
                                        // Empty slot with clean centered '+'
                                        let fill = if is_hovered {
                                            Color32::from_rgb(33, 35, 41)
                                        } else {
                                            Theme::BG_TILE_EMPTY
                                        };
                                        painter.rect_filled(rect, radius, fill);
                                        let plus_col = if is_selected {
                                            Theme::ACCENT
                                        } else if is_hovered {
                                            Theme::TEXT_SECONDARY
                                        } else {
                                            Theme::TEXT_MUTED
                                        };
                                        let plus_rect = Rect::from_center_size(
                                            rect.center(),
                                            Vec2::splat(key_side * 0.28),
                                        );
                                        draw_icon(painter, plus_rect, Icon::Plus, plus_col, 1.8);
                                    }

                                    // Tile border
                                    let (border_w, border_col): (f32, Color32) = if is_drag_target || is_selected {
                                        (2.0, Theme::ACCENT)
                                    } else if is_hovered {
                                        (1.2, Theme::BORDER_HOVER)
                                    } else {
                                        (1.0, Theme::BORDER_TILE)
                                    };
                                    painter.rect_stroke(
                                        rect,
                                        radius,
                                        Stroke::new(border_w, border_col),
                                        StrokeKind::Inside,
                                    );

                                    // Interactions
                                    if resp.clicked() {
                                        self.selected_key = idx;
                                        self.show_settings = false;
                                        self.draft = InspectorDraft::from_key(idx, kc_opt);
                                    }
                                    if resp.double_clicked() {
                                        let _ = self.tx.send(EngineCmd::SimulateKey(idx));
                                    }
                                    if resp.drag_started() {
                                        if let Some(kc) = kc_opt {
                                            self.drag_state = Some(DragState {
                                                origin: current_target.clone(),
                                                origin_index: idx,
                                                label: key_drag_label(idx, Some(kc)),
                                                hover_target: None,
                                                hover_since: None,
                                            });
                                        }
                                    }
                                    if is_drag_target && pointer_released {
                                        drop_slot = Some(idx);
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
        });

        if let Some(dst_idx) = drop_slot {
            if let Some(drag) = self.drag_state.take() {
                self.drop_key_on_slot(
                    snap,
                    drag.origin,
                    drag.origin_index,
                    dst_idx,
                    &drag.label,
                );
            }
        }
    }

    fn ui_presets_bar(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        let active_preset = snap
            .active_dynamic_id
            .as_deref()
            .and_then(|id| snap.config.dynamic_page_ref(id))
            .and_then(|d| d.preset.as_deref());

        ui.label(
            RichText::new("Quick assign")
                .strong()
                .size(13.0)
                .color(Theme::TEXT_PRIMARY),
        );
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(7.0, 7.0);
            let mut chips: Vec<(Icon, &str, &str)> = Vec::new();
            if active_preset == Some("discord") {
                chips.extend_from_slice(&[
                    (Icon::Mute, "Mute", "discord_mute"),
                    (Icon::Headphones, "Deafen", "discord_deafen"),
                    (Icon::Desktop, "Share", "discord_share"),
                    (Icon::Close, "Leave", "discord_leave"),
                    (Icon::Waveform, "Soundboard", "discord_soundboard"),
                    (Icon::Bolt, "Voice", "discord_status"),
                ]);
            } else if active_preset == Some("league") {
                chips.extend_from_slice(&[
                    (Icon::Timer, "Objectives", "lol_objectives"),
                    (Icon::Bolt, "Dragon", "lol_dragon"),
                    (Icon::Bolt, "Baron", "lol_baron"),
                    (Icon::Home, "Nexus", "lol_nexus"),
                    (Icon::Settings, "Inhibs", "lol_inhibitors"),
                    (Icon::Waveform, "CS", "lol_cs"),
                    (Icon::Sun, "Gold", "lol_gold"),
                    (Icon::Cpu, "KDA", "lol_kda"),
                    (Icon::Bolt, "Ally Team", "lol_ally_team"),
                    (Icon::Bolt, "Enemy Team", "lol_enemy_team"),
                ]);
            }
            chips.extend_from_slice(&[
                (Icon::Clock, "Clock", "clock"),
                (Icon::Cpu, "CPU", "cpu"),
                (Icon::Cpu, "GPU", "gpu"),
                (Icon::Ram, "RAM", "ram"),
                (Icon::Web, "Ping", "ping"),
                (Icon::Web, "Download", "download"),
                (Icon::Web, "Upload", "upload"),
                (Icon::Timer, "Timer", "timer"),
                (Icon::Waveform, "Codex", "codex"),
                (Icon::Waveform, "Claude", "claude"),
                (Icon::Waveform, "Antigravity", "antigravity"),
                (Icon::Screenshot, "Screenshot", "screenshot"),
                (Icon::Mute, "Mute", "mute"),
                (Icon::VolumeDown, "Vol -", "vol_down"),
                (Icon::VolumeUp, "Vol +", "vol_up"),
                (Icon::PlayPause, "Play/Pause", "play_pause"),
                (Icon::Moon, "Sleep", "sleep"),
            ]);
            for (icon, lbl, id) in chips {
                if quick_chip(ui, icon, lbl).clicked() {
                    self.apply_preset(snap, id);
                }
            }
        });
    }

    fn ui_inspector_panel(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        // === HEADER: Key 0 + Test press ===
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Key {}", self.selected_key))
                    .strong()
                    .size(17.5)
                    .color(Theme::TEXT_PRIMARY),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outlined_icon_button(ui, Icon::Play, "Test press", vec2(96.0, 29.0), false)
                    .clicked()
                {
                    let _ = self.tx.send(EngineCmd::SimulateKey(self.selected_key));
                }
            });
        });

        ui.add_space(12.0);

        // Bottom-pinned Save / Clear bar
        egui::TopBottomPanel::bottom("inspector_footer")
            .frame(Frame::NONE)
            .show_inside(ui, |ui| {
                ui.add_space(8.0);
                h_divider(ui);
                ui.add_space(12.0);
                let avail = ui.available_width();
                let clear_w = 104.0_f32;
                let save_w = (avail - clear_w - 8.0).max(120.0);
                ui.horizontal(|ui| {
                    if primary_mint_button(ui, Icon::Check, "Save to deck", vec2(save_w, 36.0))
                        .clicked()
                    {
                        self.save_draft_to_deck(snap);
                    }
                    if outlined_icon_button(ui, Icon::Trash, "Clear key", vec2(clear_w, 36.0), true)
                        .clicked()
                    {
                        self.clear_selected_key(snap);
                    }
                });
            });

        // Scrollable body
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // === ACTION SECTION ===
                ui.label(
                    RichText::new("Action")
                        .strong()
                        .size(12.5)
                        .color(Theme::TEXT_SECONDARY),
                );
                ui.add_space(4.0);

                let act_icon = action_type_icon(&self.draft.action_type);
                let act_label = action_type_label(&self.draft.action_type);
                let act_id = ui.make_persistent_id("action_dropdown_popup");
                let act_resp =
                    styled_select_trigger(ui, Some(act_icon), act_label, ui.available_width());
                if act_resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(act_id));
                }
                egui::popup_below_widget(
                    ui,
                    act_id,
                    &act_resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(act_resp.rect.width().max(220.0));
                        ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                            for (id, lbl) in [
                                ("none", "None"),
                                ("folder", "Open folder"),
                                ("hotkey", "Keyboard hotkey"),
                                ("media", "Multimedia control"),
                                ("open", "Open app / file"),
                                ("url", "Open URL / webhook"),
                                ("shell", "PowerShell command"),
                                ("text", "Type / paste text"),
                                ("back", "Back to parent"),
                                ("next_page", "Next page"),
                                ("prev_page", "Previous page"),
                                ("goto_page", "Go to page"),
                                ("brightness", "LCD brightness"),
                                ("sleep", "Sleep display"),
                                ("multi", "Multi-action sequence"),
                            ] {
                                let selected = self.draft.action_type == id;
                                if sidebar_nav_item(ui, action_type_icon(id), lbl, selected)
                                    .clicked()
                                {
                                    self.draft.action_type = id.into();
                                    ui.memory_mut(|m| m.close_popup());
                                }
                            }
                        });
                    },
                );

                // Contextual action fields (Destination, Hotkey, URL, etc.)
                self.ui_action_fields(ui, snap);

                ui.add_space(14.0);
                h_divider(ui);
                ui.add_space(12.0);

                // === APPEARANCE SECTION ===
                ui.label(
                    RichText::new("Appearance")
                        .strong()
                        .size(13.5)
                        .color(Theme::TEXT_PRIMARY),
                );
                ui.add_space(10.0);

                let label_w = 72.0_f32;
                let ctrl_w = (ui.available_width() - label_w - 8.0).max(120.0);

                // Row 1: Title
                ui.horizontal(|ui| {
                    form_label(ui, label_w, 30.0, "Title");
                    ui.add_sized(
                        vec2(ctrl_w, 30.0),
                        egui::TextEdit::singleline(&mut self.draft.title)
                            .hint_text("Key label (use \\n for 2 lines)")
                            .margin(Margin::symmetric(8, 6))
                            .vertical_align(Align::Center),
                    );
                });
                ui.add_space(6.0);

                // Row 2: Icon dropdown + Upload button
                ui.horizontal(|ui| {
                    form_label(ui, label_w, 32.0, "Icon");
                    let upload_w = 32.0_f32;
                    let drop_w = (ctrl_w - upload_w - 6.0).max(90.0);

                    let icon_lbl = builtin_icon_label(&self.draft.icon);
                    let cur_ic = if self.draft.icon.is_empty() {
                        Some(action_type_icon(&self.draft.action_type))
                    } else {
                        Icon::from_builtin_name(&self.draft.icon)
                    };
                    let icon_popup_id = ui.make_persistent_id("icon_dropdown_popup");
                    let ic_resp = styled_select_trigger(ui, cur_ic, icon_lbl, drop_w);
                    if ic_resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(icon_popup_id));
                    }
                    egui::popup_below_widget(
                        ui,
                        icon_popup_id,
                        &ic_resp,
                        egui::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.set_min_width(180.0);
                            ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                                for (id, lbl) in BUILTIN_ICONS {
                                    let ic = if id.is_empty() {
                                        Icon::Settings
                                    } else {
                                        Icon::from_builtin_name(id).unwrap_or(Icon::Folder)
                                    };
                                    let sel = self.draft.icon == *id;
                                    if sidebar_nav_item(ui, ic, lbl, sel).clicked() {
                                        self.draft.icon = (*id).into();
                                        ui.memory_mut(|m| m.close_popup());
                                    }
                                }
                            });
                        },
                    );

                    // Square upload image button
                    let (up_rect, up_resp) =
                        ui.allocate_exact_size(vec2(upload_w, 32.0), Sense::click());
                    if ui.is_rect_visible(up_rect) {
                        let p = ui.painter();
                        let fill = if up_resp.hovered() {
                            Theme::BG_HOVER
                        } else {
                            Theme::BG_INPUT
                        };
                        let border = if !self.draft.image_path.is_empty() {
                            Theme::ACCENT_BORDER
                        } else if up_resp.hovered() {
                            Theme::BORDER_HOVER
                        } else {
                            Theme::BORDER_CONTROL
                        };
                        p.rect_filled(up_rect, CornerRadius::same(7), fill);
                        p.rect_stroke(
                            up_rect,
                            CornerRadius::same(7),
                            Stroke::new(1.0_f32, border),
                            StrokeKind::Inside,
                        );
                        let ir = Rect::from_center_size(up_rect.center(), Vec2::splat(15.0));
                        draw_icon(
                            p,
                            ir,
                            Icon::Upload,
                            if !self.draft.image_path.is_empty() {
                                Theme::ACCENT
                            } else {
                                Theme::TEXT_SECONDARY
                            },
                            1.5,
                        );
                    }
                    if up_resp
                        .on_hover_text("Upload custom icon image (PNG/JPG/WebP)")
                        .clicked()
                    {
                        if let Some(p) = pick_image_file() {
                            self.draft.image_path = p;
                        }
                    }
                });

                // Custom image badge if an image path is set
                if !self.draft.image_path.trim().is_empty() {
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.add_space(label_w + 8.0);
                        let fname = Path::new(&self.draft.image_path)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or(&self.draft.image_path)
                            .to_string();
                        Frame::new()
                            .fill(Theme::BG_CHIP)
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(8, 3))
                            .stroke(Stroke::new(1.0_f32, Theme::BORDER_CONTROL))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(fname).size(11.5).color(Theme::ACCENT),
                                    );
                                    if icon_button(
                                        ui,
                                        Icon::Close,
                                        vec2(16.0, 16.0),
                                        10.0,
                                        false,
                                        true,
                                    )
                                    .on_hover_text("Remove custom image")
                                    .clicked()
                                    {
                                        self.draft.image_path.clear();
                                    }
                                });
                            });
                    });
                }

                ui.add_space(6.0);

                // Row 3: Background & Text color swatch + hex boxes
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    form_label(ui, label_w, 28.0, "Background");
                    color_swatch_hex(
                        ui,
                        "bg_color_pick",
                        &mut self.draft.bg_color,
                        &mut self.draft.bg_hex,
                    );
                    ui.label(
                        RichText::new("Text")
                            .size(12.0)
                            .color(Theme::TEXT_SECONDARY),
                    );
                    color_swatch_hex(
                        ui,
                        "txt_color_pick",
                        &mut self.draft.title_color,
                        &mut self.draft.title_hex,
                    );
                });

                ui.add_space(8.0);

                // Row 4: Alignment segmented control (Top / Middle / Bottom)
                ui.horizontal(|ui| {
                    form_label(ui, label_w, 28.0, "Alignment");
                    let seg_w = ((ctrl_w - 16.0) / 3.0).max(42.0);
                    for (val, icon, tip) in [
                        ("top", Icon::AlignTop, "Align top"),
                        ("middle", Icon::AlignMiddle, "Align center"),
                        ("bottom", Icon::AlignBottom, "Align bottom"),
                    ] {
                        let active = self.draft.title_align == val
                            || (val == "middle" && self.draft.title_align == "center");
                        let (r, resp) =
                            ui.allocate_exact_size(vec2(seg_w, 28.0), Sense::click());
                        if ui.is_rect_visible(r) {
                            let p = ui.painter();
                            let (fill, border, fg) = if active {
                                (Theme::ACCENT_SOFT, Theme::ACCENT_BORDER, Theme::ACCENT)
                            } else if resp.hovered() {
                                (Theme::BG_HOVER, Theme::BORDER_HOVER, Theme::TEXT_PRIMARY)
                            } else {
                                (Theme::BG_INPUT, Theme::BORDER_CONTROL, Theme::TEXT_SECONDARY)
                            };
                            p.rect_filled(r, CornerRadius::same(7), fill);
                            p.rect_stroke(
                                r,
                                CornerRadius::same(7),
                                Stroke::new(1.0_f32, border),
                                StrokeKind::Inside,
                            );
                            let ir = Rect::from_center_size(r.center(), Vec2::splat(15.0));
                            draw_icon(p, ir, icon, fg, 1.5);
                        }
                        if resp.on_hover_text(tip).clicked() {
                            self.draft.title_align = val.into();
                        }
                    }
                });

                ui.add_space(8.0);

                // Row 5: Font size mint slider + "13 px" readout badge
                ui.horizontal(|ui| {
                    form_label(ui, label_w, 26.0, "Font size");
                    let badge_w = 50.0_f32;
                    let slider_w = (ctrl_w - badge_w - 8.0).max(70.0);
                    let mut fs = self.draft.font_size;
                    if mint_slider(ui, &mut fs, 9.0, 24.0, slider_w).changed() {
                        self.draft.font_size = (fs * 2.0).round() / 2.0;
                    }
                    let (br, _) = ui.allocate_exact_size(vec2(badge_w, 26.0), Sense::hover());
                    if ui.is_rect_visible(br) {
                        let p = ui.painter();
                        p.rect_filled(br, CornerRadius::same(6), Theme::BG_INPUT);
                        p.rect_stroke(
                            br,
                            CornerRadius::same(6),
                            Stroke::new(1.0_f32, Theme::BORDER_CONTROL),
                            StrokeKind::Inside,
                        );
                        let txt = if (self.draft.font_size.fract()).abs() < 0.01 {
                            format!("{:.0} px", self.draft.font_size)
                        } else {
                            format!("{:.1} px", self.draft.font_size)
                        };
                        p.text(
                            br.center(),
                            egui::Align2::CENTER_CENTER,
                            txt,
                            FontId::proportional(12.0),
                            Theme::TEXT_PRIMARY,
                        );
                    }
                });

                ui.add_space(8.0);

                // Row 6: Live widget dropdown (categorized)
                ui.horizontal(|ui| {
                    form_label(ui, label_w, 32.0, "Live widget");
                    let w_lbl = self
                        .draft
                        .widget
                        .map(WidgetKind::display_label)
                        .unwrap_or("None");
                    let wid = ui.make_persistent_id("widget_dropdown_popup");
                    let w_resp = styled_select_trigger(ui, Some(Icon::Waveform), w_lbl, ctrl_w);
                    if w_resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(wid));
                    }
                    egui::popup_below_widget(
                        ui,
                        wid,
                        &w_resp,
                        egui::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.set_min_width(ctrl_w.max(210.0));
                            ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                                if sidebar_nav_item(ui, Icon::Waveform, "None", self.draft.widget.is_none())
                                    .clicked()
                                {
                                    self.draft.widget = None;
                                    ui.memory_mut(|m| m.close_popup());
                                }
                                let categories: &[(&str, &[(WidgetKind, Icon)])] = &[
                                    (
                                        "Discord",
                                        &[
                                            (WidgetKind::DiscordMute, Icon::Mute),
                                            (WidgetKind::DiscordDeafen, Icon::Headphones),
                                            (WidgetKind::DiscordScreenShare, Icon::Desktop),
                                            (WidgetKind::DiscordLeaveCall, Icon::Close),
                                            (WidgetKind::DiscordSoundboard, Icon::Waveform),
                                            (WidgetKind::DiscordStatus, Icon::Bolt),
                                        ],
                                    ),
                                    (
                                        "League of Legends",
                                        &[
                                            (WidgetKind::LolObjectives, Icon::Timer),
                                            (WidgetKind::LolDragon, Icon::Bolt),
                                            (WidgetKind::LolBaron, Icon::Bolt),
                                            (WidgetKind::LolNexus, Icon::Home),
                                            (WidgetKind::LolInhibitors, Icon::Settings),
                                            (WidgetKind::LolCs, Icon::Waveform),
                                            (WidgetKind::LolGold, Icon::Sun),
                                            (WidgetKind::LolKda, Icon::Cpu),
                                            (WidgetKind::LolAllyTeam, Icon::Bolt),
                                            (WidgetKind::LolEnemyTeam, Icon::Bolt),
                                            (WidgetKind::LolEnemy0, Icon::Bolt),
                                            (WidgetKind::LolEnemy1, Icon::Bolt),
                                            (WidgetKind::LolEnemy2, Icon::Bolt),
                                            (WidgetKind::LolEnemy3, Icon::Bolt),
                                            (WidgetKind::LolEnemy4, Icon::Bolt),
                                            (WidgetKind::LolAlly0, Icon::Bolt),
                                            (WidgetKind::LolAlly1, Icon::Bolt),
                                            (WidgetKind::LolAlly2, Icon::Bolt),
                                            (WidgetKind::LolAlly3, Icon::Bolt),
                                            (WidgetKind::LolAlly4, Icon::Bolt),
                                        ],
                                    ),
                                    (
                                        "System Monitoring",
                                        &[
                                            (WidgetKind::Cpu, Icon::Cpu),
                                            (WidgetKind::Gpu, Icon::Cpu),
                                            (WidgetKind::Ram, Icon::Ram),
                                        ],
                                    ),
                                    (
                                        "Network Monitoring",
                                        &[
                                            (WidgetKind::Ping, Icon::Web),
                                            (WidgetKind::Download, Icon::Web),
                                            (WidgetKind::Upload, Icon::Web),
                                        ],
                                    ),
                                    (
                                        "AI Usage",
                                        &[
                                            (WidgetKind::Codex, Icon::Waveform),
                                            (WidgetKind::Claude, Icon::Waveform),
                                            (WidgetKind::Antigravity, Icon::Waveform),
                                        ],
                                    ),
                                    (
                                        "Utilities",
                                        &[
                                            (WidgetKind::Clock, Icon::Clock),
                                            (WidgetKind::Timer, Icon::Timer),
                                        ],
                                    ),
                                ];
                                for (cat_name, items) in categories {
                                    ui.add_space(5.0);
                                    ui.label(
                                        RichText::new(*cat_name)
                                            .size(11.0)
                                            .strong()
                                            .color(Theme::TEXT_MUTED),
                                    );
                                    for &(val, icon) in *items {
                                        if sidebar_nav_item(
                                            ui,
                                            icon,
                                            val.display_label(),
                                            self.draft.widget == Some(val),
                                        )
                                        .clicked()
                                        {
                                            self.draft.widget = Some(val);
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    }
                                }
                            });
                        },
                    );
                });

                if let Some(metric) = self.draft.widget.and_then(WidgetKind::sys_metric) {
                    if metric == crate::render::liquid::SysMetric::Gpu {
                        crate::sysmon::mark_gpu_needed();
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            form_label(ui, label_w, 32.0, "GPU");
                            let selected_label = if self.draft.gpu.is_empty() {
                                snap.gpus
                                    .first()
                                    .map(|g| format!("Auto ({})", g.name))
                                    .unwrap_or_else(|| "Auto (No GPU detected)".into())
                            } else {
                                snap.gpus
                                    .iter()
                                    .find(|g| g.id.eq_ignore_ascii_case(&self.draft.gpu))
                                    .map(|g| g.name.clone())
                                    .unwrap_or_else(|| format!("Unavailable ({})", self.draft.gpu))
                            };
                            let gid = ui.make_persistent_id("gpu_select_popup");
                            let g_resp =
                                styled_select_trigger(ui, Some(Icon::Cpu), &selected_label, ctrl_w);
                            if g_resp.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(gid));
                            }
                            egui::popup_below_widget(
                                ui,
                                gid,
                                &g_resp,
                                egui::PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    ui.set_min_width(ctrl_w.max(220.0));
                                    let auto_lbl = snap
                                        .gpus
                                        .first()
                                        .map(|g| format!("Auto ({})", g.name))
                                        .unwrap_or_else(|| "Auto".into());
                                    if sidebar_nav_item(
                                        ui,
                                        Icon::Cpu,
                                        &auto_lbl,
                                        self.draft.gpu.is_empty(),
                                    )
                                    .clicked()
                                    {
                                        self.draft.gpu.clear();
                                        ui.memory_mut(|m| m.close_popup());
                                    }
                                    for gpu in &snap.gpus {
                                        let active = self.draft.gpu.eq_ignore_ascii_case(&gpu.id);
                                        if sidebar_nav_item(ui, Icon::Cpu, &gpu.name, active)
                                            .clicked()
                                        {
                                            self.draft.gpu = gpu.id.clone();
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    }
                                },
                            );
                        });
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        form_label(ui, label_w, 32.0, "Icon size");
                        let mut pct = (self.draft.usage.icon_scale * 100.0).round();
                        if ui
                            .add(
                                egui::Slider::new(&mut pct, 50.0..=160.0)
                                    .step_by(5.0)
                                    .suffix("%"),
                            )
                            .changed()
                        {
                            self.draft.usage.icon_scale = (pct / 100.0).clamp(0.5, 1.6);
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        form_label(ui, label_w, 32.0, "Frame rate");
                        ui.add(egui::Slider::new(&mut self.draft.usage.fps, 1..=20).suffix(" FPS"));
                    });
                    ui.collapsing("Development preview", |ui| {
                        let (widget, pct, texture) = self.sys_preview.get_or_insert_with(|| {
                            (
                                crate::render::liquid::SystemGraphWidget::new(metric),
                                58.0,
                                ui.ctx().load_texture(
                                    "sys-preview",
                                    ColorImage::from_rgb([1, 1], &[14, 16, 22]),
                                    TextureOptions::LINEAR,
                                ),
                            )
                        });
                        if widget.metric != metric {
                            *widget = crate::render::liquid::SystemGraphWidget::new(metric);
                        }
                        ui.add(egui::Slider::new(pct, 0.0..=100.0).suffix("%"));
                        let rgb = widget.render_preview(
                            180,
                            180,
                            Some(*pct),
                            self.draft.usage.icon_scale,
                        );
                        texture.set(
                            ColorImage::from_rgb([180, 180], rgb.as_raw()),
                            TextureOptions::LINEAR,
                        );
                        ui.image((texture.id(), egui::vec2(180.0, 180.0)));
                        ui.ctx().request_repaint_after(Duration::from_millis(
                            1000 / self.draft.usage.fps.clamp(1, 20) as u64,
                        ));
                    });
                }

                if let Some(net_metric) = self.draft.widget.and_then(WidgetKind::net_metric) {
                    use crate::render::liquid::NetMetric;
                    match net_metric {
                        NetMetric::Ping => {
                            crate::netmon::mark_ping_needed(&self.draft.net.normalized_host());
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                form_label(ui, label_w, 30.0, "Host");
                                ui.add_sized(
                                    vec2(ctrl_w, 30.0),
                                    egui::TextEdit::singleline(&mut self.draft.net.host)
                                        .hint_text("1.1.1.1")
                                        .margin(Margin::symmetric(8, 6)),
                                );
                            });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                form_label(ui, label_w, 32.0, "Max scale");
                                ui.add(
                                    egui::Slider::new(&mut self.draft.net.ping_max_ms, 20..=500)
                                        .suffix(" ms"),
                                );
                            });
                        }
                        NetMetric::Download | NetMetric::Upload => {
                            crate::netmon::mark_throughput_needed();
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                form_label(ui, label_w, 32.0, "Adapter");
                                let cur_id = self.draft.net.adapter.as_deref().unwrap_or("");
                                let selected_label = if cur_id.is_empty() {
                                    snap.net_adapters
                                        .iter()
                                        .find(|a| a.up)
                                        .map(|a| format!("Auto ({})", a.name))
                                        .unwrap_or_else(|| "Auto (Offline)".into())
                                } else {
                                    snap.net_adapters
                                        .iter()
                                        .find(|a| a.id.eq_ignore_ascii_case(cur_id))
                                        .map(|a| {
                                            if a.up {
                                                a.name.clone()
                                            } else {
                                                format!("{} (Offline)", a.name)
                                            }
                                        })
                                        .unwrap_or_else(|| format!("Unavailable ({cur_id})"))
                                };
                                let nid = ui.make_persistent_id("net_adapter_select_popup");
                                let n_resp =
                                    styled_select_trigger(ui, Some(Icon::Web), &selected_label, ctrl_w);
                                if n_resp.clicked() {
                                    ui.memory_mut(|m| m.toggle_popup(nid));
                                }
                                egui::popup_below_widget(
                                    ui,
                                    nid,
                                    &n_resp,
                                    egui::PopupCloseBehavior::CloseOnClickOutside,
                                    |ui| {
                                        ui.set_min_width(ctrl_w.max(220.0));
                                        let auto_lbl = snap
                                            .net_adapters
                                            .iter()
                                            .find(|a| a.up)
                                            .map(|a| format!("Auto ({})", a.name))
                                            .unwrap_or_else(|| "Auto".into());
                                        if sidebar_nav_item(
                                            ui,
                                            Icon::Web,
                                            &auto_lbl,
                                            self.draft.net.adapter.is_none(),
                                        )
                                        .clicked()
                                        {
                                            self.draft.net.adapter = None;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                        for adapter in &snap.net_adapters {
                                            let active = self
                                                .draft
                                                .net
                                                .adapter
                                                .as_deref()
                                                .is_some_and(|id| id.eq_ignore_ascii_case(&adapter.id));
                                            let lbl = if adapter.up {
                                                adapter.name.clone()
                                            } else {
                                                format!("{} (Down)", adapter.name)
                                            };
                                            if sidebar_nav_item(ui, Icon::Web, &lbl, active)
                                                .clicked()
                                            {
                                                self.draft.net.adapter = Some(adapter.id.clone());
                                                ui.memory_mut(|m| m.close_popup());
                                            }
                                        }
                                    },
                                );
                            });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                form_label(ui, label_w, 32.0, "Max Mbps");
                                let mut max_v = self.draft.net.max_mbps;
                                if ui
                                    .add(
                                        egui::Slider::new(&mut max_v, 0.0..=2500.0)
                                            .step_by(10.0)
                                            .custom_formatter(|v, _| {
                                                if v < 0.5 {
                                                    "Adaptive".into()
                                                } else {
                                                    format!("{v:.0} Mbps")
                                                }
                                            }),
                                    )
                                    .changed()
                                {
                                    self.draft.net.max_mbps = if max_v < 0.5 { 0.0 } else { max_v };
                                }
                            });
                            if net_metric == NetMetric::Download {
                                let cal = self.speed_cal.lock().unwrap().clone();
                                ui.horizontal(|ui| {
                                    form_label(ui, label_w, 26.0, "Calibrate");
                                    match cal {
                                        crate::netmon::CalibrationState::Running => {
                                            ui.small("Measuring peak speed...");
                                        }
                                        crate::netmon::CalibrationState::Done(mbps) => {
                                            if ui.small_button(format!("Use {mbps:.0} Mbps")).clicked()
                                            {
                                                self.draft.net.max_mbps = mbps;
                                                *self.speed_cal.lock().unwrap() =
                                                    crate::netmon::CalibrationState::Idle;
                                            }
                                            if ui.small_button("Retest").clicked() {
                                                crate::netmon::spawn_speed_calibration(Arc::clone(
                                                    &self.speed_cal,
                                                ));
                                            }
                                        }
                                        crate::netmon::CalibrationState::Error(ref err) => {
                                            if ui.small_button("Run Speed Test").clicked() {
                                                crate::netmon::spawn_speed_calibration(Arc::clone(
                                                    &self.speed_cal,
                                                ));
                                            }
                                            ui.small(err);
                                        }
                                        crate::netmon::CalibrationState::Idle => {
                                            if ui.small_button("Run Speed Test").clicked() {
                                                crate::netmon::spawn_speed_calibration(Arc::clone(
                                                    &self.speed_cal,
                                                ));
                                            }
                                        }
                                    }
                                });
                            }
                        }
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        form_label(ui, label_w, 32.0, "Icon size");
                        let mut pct = (self.draft.usage.icon_scale * 100.0).round();
                        if ui
                            .add(
                                egui::Slider::new(&mut pct, 50.0..=160.0)
                                    .step_by(5.0)
                                    .suffix("%"),
                            )
                            .changed()
                        {
                            self.draft.usage.icon_scale = (pct / 100.0).clamp(0.5, 1.6);
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        form_label(ui, label_w, 32.0, "Frame rate");
                        ui.add(egui::Slider::new(&mut self.draft.usage.fps, 1..=20).suffix(" FPS"));
                    });
                    ui.collapsing("Development preview", |ui| {
                        let (default_val, max_val, suffix, ceil) = match net_metric {
                            NetMetric::Ping => (
                                28.0_f32,
                                (self.draft.net.ping_max_ms.max(150) as f32 * 1.2),
                                " ms",
                                self.draft.net.ping_max_ms.max(20) as f32,
                            ),
                            NetMetric::Download => (
                                245.0_f32,
                                1500.0_f32,
                                " Mbps",
                                self.draft.net.max_mbps,
                            ),
                            NetMetric::Upload => (
                                42.0_f32,
                                500.0_f32,
                                " Mbps",
                                self.draft.net.max_mbps,
                            ),
                        };
                        let (widget, val, texture) = self.net_preview.get_or_insert_with(|| {
                            (
                                crate::render::liquid::NetworkGraphWidget::new(net_metric),
                                default_val,
                                ui.ctx().load_texture(
                                    "net-preview",
                                    ColorImage::from_rgb([1, 1], &[14, 16, 22]),
                                    TextureOptions::LINEAR,
                                ),
                            )
                        });
                        if widget.metric != net_metric {
                            *widget = crate::render::liquid::NetworkGraphWidget::new(net_metric);
                            *val = default_val;
                        }
                        ui.add(egui::Slider::new(val, 0.0..=max_val).suffix(suffix));
                        let rgb = widget.render_preview(
                            180,
                            180,
                            Some(*val),
                            ceil,
                            self.draft.usage.icon_scale,
                        );
                        texture.set(
                            ColorImage::from_rgb([180, 180], rgb.as_raw()),
                            TextureOptions::LINEAR,
                        );
                        ui.image((texture.id(), egui::vec2(180.0, 180.0)));
                        ui.ctx().request_repaint_after(Duration::from_millis(
                            1000 / self.draft.usage.fps.clamp(1, 20) as u64,
                        ));
                    });
                }

                if let Some(provider) = self.draft.widget.and_then(WidgetKind::provider) {
                    ui.horizontal(|ui| {
                        form_label(ui, label_w, 32.0, "Window");
                        ui.selectable_value(&mut self.draft.usage.weekly, false, "5 hours");
                        ui.selectable_value(&mut self.draft.usage.weekly, true, "Weekly");
                    });
                    ui.horizontal(|ui| {
                        form_label(ui, label_w, 32.0, "Icon size");
                        let mut pct = (self.draft.usage.icon_scale * 100.0).round();
                        if ui
                            .add(
                                egui::Slider::new(&mut pct, 50.0..=160.0)
                                    .step_by(5.0)
                                    .suffix("%"),
                            )
                            .changed()
                        {
                            self.draft.usage.icon_scale = (pct / 100.0).clamp(0.5, 1.6);
                        }
                    });
                    ui.horizontal(|ui| {
                        form_label(ui, label_w, 32.0, "Frame rate");
                        ui.add(egui::Slider::new(&mut self.draft.usage.fps, 1..=20).suffix(" FPS"));
                    });
                    if provider == crate::usage::Provider::Claude {
                        ui.small("Uses your signed-in Claude Code account automatically (optional statusLine for instant TUI updates).");
                        if ui.button("Copy Claude settings snippet").clicked() {
                            if let Ok(exe) = std::env::current_exe() {
                                let path = exe.to_string_lossy().replace('\\', "/");
                                let command = format!("\"{path}\" claude-statusline");
                                let settings = serde_json::json!({"statusLine":{"type":"command","command":command}});
                                ui.ctx().copy_text(settings.to_string());
                            }
                        }
                    }
                    ui.collapsing("Development preview", |ui| {
                        let (widget, pct, texture) = self.preview.get_or_insert_with(|| (
                            crate::render::liquid::LiquidUsageWidget::new(provider, false), 58.0,
                            ui.ctx().load_texture("liquid-preview", ColorImage::from_rgb([1, 1], &[14, 16, 22]), TextureOptions::LINEAR)
                        ));
                        if widget.provider != provider {
                            *widget = crate::render::liquid::LiquidUsageWidget::new(provider, false);
                        }
                        ui.add(egui::Slider::new(pct, 0.0..=100.0).suffix("%"));
                        let rgb = widget.render(180, 180, Some(*pct), self.draft.usage.icon_scale);
                        texture.set(ColorImage::from_rgb([180,180], rgb.as_raw()), TextureOptions::LINEAR);
                        ui.image((texture.id(), egui::vec2(180.0,180.0)));
                        ui.ctx().request_repaint_after(Duration::from_millis(1000 / self.draft.usage.fps.clamp(1,20) as u64));
                    });
                }
                ui.add_space(8.0);
            });
    }

    fn ui_action_fields(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        match self.draft.action_type.as_str() {
            "folder" => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Destination")
                        .strong()
                        .size(12.5)
                        .color(Theme::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                let current_name = if self.draft.folder_id.is_empty() {
                    "Select a folder...".into()
                } else {
                    folder_display_name(&snap.config, &self.draft.folder_id)
                };
                let fid = ui.make_persistent_id("dest_folder_popup");
                let resp = styled_select_trigger(
                    ui,
                    Some(Icon::Folder),
                    &current_name,
                    ui.available_width(),
                );
                if resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(fid));
                }
                egui::popup_below_widget(
                    ui,
                    fid,
                    &resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(resp.rect.width().max(200.0));
                        for f in &snap.config.folders {
                            let lbl = folder_display_name(&snap.config, &f.id);
                            let sel = self.draft.folder_id.eq_ignore_ascii_case(&f.id);
                            if sidebar_nav_item(ui, Icon::Folder, &lbl, sel).clicked() {
                                self.draft.folder_id = f.id.clone();
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                        ui.add_space(4.0);
                        h_divider(ui);
                        ui.add_space(4.0);
                        if sidebar_nav_item(ui, Icon::Plus, "Create new folder & link", false)
                            .clicked()
                        {
                            let title = self.draft.title.clone();
                            self.create_new_folder(snap, &title, true);
                            ui.memory_mut(|m| m.close_popup());
                        }
                    },
                );
            }
            "hotkey" => {
                ui.add_space(10.0);
                let rec_lbl = if self.draft.recording_hotkey {
                    "Press key combo... (cancel)"
                } else {
                    "Record shortcut"
                };
                if outlined_icon_button(
                    ui,
                    Icon::Hotkey,
                    rec_lbl,
                    vec2(ui.available_width(), 30.0),
                    false,
                )
                .clicked()
                {
                    self.draft.recording_hotkey = !self.draft.recording_hotkey;
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.draft.hk_ctrl, "Ctrl");
                    ui.checkbox(&mut self.draft.hk_shift, "Shift");
                    ui.checkbox(&mut self.draft.hk_alt, "Alt");
                    ui.checkbox(&mut self.draft.hk_win, "Win");
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Key").size(12.5).color(Theme::TEXT_SECONDARY));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.hk_key)
                            .desired_width(ui.available_width())
                            .hint_text("S, F5, Space, Period..."),
                    );
                });
            }
            "media" => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Command")
                        .strong()
                        .size(12.5)
                        .color(Theme::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                let mid = ui.make_persistent_id("media_cmd_popup");
                let resp = styled_select_trigger(
                    ui,
                    Some(Icon::PlayPause),
                    media_label(self.draft.media_cmd),
                    ui.available_width(),
                );
                if resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(mid));
                }
                egui::popup_below_widget(
                    ui,
                    mid,
                    &resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(resp.rect.width().max(200.0));
                        for cmd in [
                            MediaCommand::PlayPause,
                            MediaCommand::Mute,
                            MediaCommand::VolumeUp,
                            MediaCommand::VolumeDown,
                            MediaCommand::NextTrack,
                            MediaCommand::PrevTrack,
                            MediaCommand::Stop,
                        ] {
                            if sidebar_nav_item(
                                ui,
                                Icon::PlayPause,
                                media_label(cmd),
                                self.draft.media_cmd == cmd,
                            )
                            .clicked()
                            {
                                self.draft.media_cmd = cmd;
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    },
                );
            }
            "open" => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Target path")
                        .strong()
                        .size(12.5)
                        .color(Theme::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.open_path)
                            .desired_width(ui.available_width() - 76.0)
                            .hint_text("notepad or C:\\Program Files\\..."),
                    );
                    if ui.button("Browse").clicked() {
                        if let Some(p) = pick_app_file() {
                            if self.draft.title.trim().is_empty() {
                                if let Some(stem) = Path::new(&p).file_stem().and_then(|s| s.to_str()) {
                                    let mut chars = stem.chars();
                                    if let Some(first) = chars.next() {
                                        self.draft.title = format!(
                                            "{}{}",
                                            first.to_uppercase(),
                                            chars.as_str()
                                        );
                                    }
                                }
                            }
                            self.draft.open_path = p;
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Arguments (optional)")
                        .size(12.0)
                        .color(Theme::TEXT_MUTED),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.draft.open_args)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                ui.checkbox(
                    &mut self.draft.open_focus_if_running,
                    "Switch to app if already running",
                );
            }
            "url" => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("URL or URI")
                        .strong()
                        .size(12.5)
                        .color(Theme::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.draft.url)
                        .desired_width(f32::INFINITY)
                        .hint_text("https://github.com"),
                );
                ui.add_space(4.0);
                ui.checkbox(
                    &mut self.draft.url_open_in_browser,
                    "Open in browser (unchecked = silent webhook)",
                );
            }
            "shell" => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("PowerShell command")
                        .strong()
                        .size(12.5)
                        .color(Theme::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.draft.shell_cmd)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("Start-Process wt"),
                );
            }
            "text" => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Text or emoji")
                        .strong()
                        .size(12.5)
                        .color(Theme::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.draft.text_body)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                ui.checkbox(&mut self.draft.text_paste_mode, "Paste via clipboard");
                ui.checkbox(&mut self.draft.text_send_enter, "Press Enter after text");
            }
            "goto_page" => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Target page")
                        .strong()
                        .size(12.5)
                        .color(Theme::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                let lbl = snap
                    .config
                    .pages
                    .get(self.draft.goto_page_index)
                    .map(|p| {
                        if p.name.is_empty() {
                            format!("Page {}", self.draft.goto_page_index + 1)
                        } else {
                            p.name.clone()
                        }
                    })
                    .unwrap_or_else(|| format!("Page {}", self.draft.goto_page_index + 1));
                let pid = ui.make_persistent_id("goto_page_popup");
                let resp = styled_select_trigger(ui, Some(Icon::Page), &lbl, ui.available_width());
                if resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(pid));
                }
                egui::popup_below_widget(
                    ui,
                    pid,
                    &resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(resp.rect.width().max(180.0));
                        for (i, p) in snap.config.pages.iter().enumerate() {
                            let name = if p.name.is_empty() {
                                format!("Page {}", i + 1)
                            } else {
                                p.name.clone()
                            };
                            if sidebar_nav_item(
                                ui,
                                if i == 0 { Icon::Home } else { Icon::Page },
                                &name,
                                self.draft.goto_page_index == i,
                            )
                            .clicked()
                            {
                                self.draft.goto_page_index = i;
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    },
                );
            }
            "brightness" => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Mode")
                        .strong()
                        .size(12.5)
                        .color(Theme::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                let mode_lbl = match self.draft.brightness_mode.as_str() {
                    "increase" => "Increase (+15%)",
                    "decrease" => "Decrease (-15%)",
                    "set" => "Set fixed level",
                    _ => "Cycle (20 / 50 / 80 / 100%)",
                };
                let bid = ui.make_persistent_id("bright_mode_popup");
                let resp =
                    styled_select_trigger(ui, Some(Icon::Sun), mode_lbl, ui.available_width());
                if resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(bid));
                }
                egui::popup_below_widget(
                    ui,
                    bid,
                    &resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(resp.rect.width().max(200.0));
                        for (id, lbl) in [
                            ("cycle", "Cycle (20 / 50 / 80 / 100%)"),
                            ("increase", "Increase (+15%)"),
                            ("decrease", "Decrease (-15%)"),
                            ("set", "Set fixed level"),
                        ] {
                            if sidebar_nav_item(
                                ui,
                                Icon::Sun,
                                lbl,
                                self.draft.brightness_mode == id,
                            )
                            .clicked()
                            {
                                self.draft.brightness_mode = id.into();
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    },
                );
                if self.draft.brightness_mode == "set" {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let mut v = self.draft.brightness_set_val as f32;
                        if mint_slider(ui, &mut v, 0.0, 100.0, ui.available_width() - 44.0)
                            .changed()
                        {
                            self.draft.brightness_set_val = v.round() as u8;
                        }
                        ui.label(
                            RichText::new(format!("{}%", self.draft.brightness_set_val))
                                .size(12.0),
                        );
                    });
                }
            }
            "multi" => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Sequence steps")
                        .strong()
                        .size(12.5)
                        .color(Theme::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                let mut remove_idx = None;
                for (i, step) in self.draft.multi_steps.iter_mut().enumerate() {
                    Frame::new()
                        .fill(Theme::BG_INPUT)
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::same(8))
                        .stroke(Stroke::new(1.0_f32, Theme::BORDER_CONTROL))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("#{}", i + 1))
                                        .strong()
                                        .color(Theme::ACCENT),
                                );
                                ui.label(
                                    RichText::new("Delay ms")
                                        .size(11.5)
                                        .color(Theme::TEXT_MUTED),
                                );
                                let mut d = step.delay_ms as i64;
                                ui.add(egui::DragValue::new(&mut d).range(0..=60000).speed(50));
                                step.delay_ms = d.max(0) as u64;
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if icon_button(
                                        ui,
                                        Icon::Close,
                                        vec2(20.0, 20.0),
                                        11.0,
                                        false,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        remove_idx = Some(i);
                                    }
                                });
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
                ui.horizontal_wrapped(|ui| {
                    if quick_chip(ui, Icon::Terminal, "+ Shell").clicked() {
                        self.draft.multi_steps.push(MultiStep {
                            delay_ms: 0,
                            action: ActionConfig::Shell {
                                command: String::new(),
                            },
                        });
                    }
                    if quick_chip(ui, Icon::OpenApp, "+ App").clicked() {
                        self.draft.multi_steps.push(MultiStep {
                            delay_ms: 0,
                            action: ActionConfig::Open {
                                path: String::new(),
                                args: None,
                                focus_if_running: true,
                            },
                        });
                    }
                    if quick_chip(ui, Icon::Web, "+ URL").clicked() {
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
            ui.label(
                RichText::new("Settings")
                    .strong()
                    .size(17.5)
                    .color(Theme::TEXT_PRIMARY),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outlined_icon_button(ui, Icon::Back, "Back", vec2(74.0, 28.0), false).clicked() {
                    self.show_settings = false;
                }
            });
        });

        ui.add_space(12.0);
        h_divider(ui);
        ui.add_space(12.0);

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Hardware
                ui.label(
                    RichText::new("Hardware")
                        .strong()
                        .size(13.0)
                        .color(Theme::TEXT_PRIMARY),
                );
                ui.add_space(6.0);
                let mut timeout = snap.config.sleep_timeout_secs as i32;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Auto-sleep timeout (s, 0 = off)")
                            .size(12.5)
                            .color(Theme::TEXT_SECONDARY),
                    );
                    if ui
                        .add(egui::DragValue::new(&mut timeout).range(0..=7200).speed(10))
                        .changed()
                    {
                        let _ = self
                            .tx
                            .send(EngineCmd::SetSleepTimeout(timeout.max(0) as u32));
                    }
                });

                ui.add_space(14.0);
                h_divider(ui);
                ui.add_space(12.0);

                // Desktop app
                ui.label(
                    RichText::new("Desktop app")
                        .strong()
                        .size(13.0)
                        .color(Theme::TEXT_PRIMARY),
                );
                ui.add_space(6.0);
                ui.checkbox(
                    &mut self.close_to_tray,
                    "Minimize to system tray when closing",
                );

                let mut auto = self.autostart;
                if ui
                    .checkbox(&mut auto, "Start automatically with Windows")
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

                ui.add_space(14.0);
                h_divider(ui);
                ui.add_space(12.0);

                // Config & web UI
                ui.label(
                    RichText::new("Configuration")
                        .strong()
                        .size(13.0)
                        .color(Theme::TEXT_PRIMARY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&snap.config_path)
                        .size(11.5)
                        .color(Theme::TEXT_MUTED),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Edit fastdeck.toml").clicked() {
                        open_shell(&snap.config_path);
                    }
                    if ui.button("Reload config").clicked() {
                        let _ = self.tx.send(EngineCmd::ReloadConfig);
                        self.set_toast("Reloaded config from disk");
                    }
                });
                ui.add_space(6.0);
                let web_url = format!("http://127.0.0.1:{}", snap.config.web_port);
                if outlined_icon_button(
                    ui,
                    Icon::Web,
                    &format!("Open Web UI (:{})", snap.config.web_port),
                    vec2(ui.available_width(), 32.0),
                    false,
                )
                .clicked()
                {
                    open_shell(&web_url);
                }

                ui.add_space(14.0);
                h_divider(ui);
                ui.add_space(12.0);

                // Updates
                ui.label(
                    RichText::new("Updates")
                        .strong()
                        .size(13.0)
                        .color(Theme::TEXT_PRIMARY),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("FastDeck v{CURRENT_VERSION}"))
                            .size(12.5)
                            .color(Theme::TEXT_SECONDARY),
                    );
                    if ui.small_button("GitHub").clicked() {
                        open_shell(REPO_URL);
                    }
                });

                let upd = self.update_state.lock().unwrap().clone();
                ui.add_space(4.0);
                match upd {
                    UpdateStatus::Idle => {
                        ui.label(
                            RichText::new("Check GitHub Releases for newer builds.")
                                .size(11.5)
                                .color(Theme::TEXT_MUTED),
                        );
                    }
                    UpdateStatus::Checking => {
                        ui.label(
                            RichText::new("Checking GitHub Releases...")
                                .size(12.0)
                                .color(Theme::ACCENT),
                        );
                    }
                    UpdateStatus::UpToDate { latest } => {
                        ui.label(
                            RichText::new(format!("Up to date (latest v{latest})"))
                                .size(12.0)
                                .color(Theme::ACCENT),
                        );
                    }
                    UpdateStatus::Available(info) => {
                        ui.label(
                            RichText::new(format!("Update available: v{}", info.version))
                                .strong()
                                .color(Theme::ACCENT),
                        );
                        if !info.notes.trim().is_empty() {
                            Frame::new()
                                .fill(Theme::BG_INPUT)
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::same(8))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(info.notes.trim())
                                            .size(11.5)
                                            .color(Theme::TEXT_SECONDARY),
                                    );
                                });
                        }
                        ui.add_space(6.0);
                        if primary_mint_button(
                            ui,
                            Icon::Download,
                            &format!("Install v{}", info.version),
                            vec2(ui.available_width(), 34.0),
                        )
                        .clicked()
                        {
                            self.start_install_update(info.clone());
                        }
                    }
                    UpdateStatus::Downloading { version, progress } => {
                        ui.label(format!("Downloading v{version}... {:.0}%", progress * 100.0));
                        ui.add(egui::ProgressBar::new(progress));
                    }
                    UpdateStatus::Installing { version } => {
                        ui.label(format!("Installing v{version} and restarting..."));
                    }
                    UpdateStatus::Error(err) => {
                        ui.label(
                            RichText::new(err)
                                .size(11.5)
                                .color(Theme::DANGER_RED),
                        );
                    }
                }

                ui.add_space(8.0);
                if ui.button("Check for updates").clicked() {
                    self.update_dismissed = false;
                    updater::spawn_check_for_updates(Arc::clone(&self.update_state));
                }

                ui.add_space(16.0);
                h_divider(ui);
                ui.add_space(12.0);
                if outlined_icon_button(
                    ui,
                    Icon::Close,
                    "Quit FastDeck",
                    vec2(ui.available_width(), 34.0),
                    true,
                )
                .clicked()
                {
                    self.force_quit = true;
                    let _ = self.tx.send(EngineCmd::Quit);
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
            });
    }
}

/// Custom frameless window resize handles along the 5px viewport border.
fn handle_frameless_resize(ctx: &egui::Context) {
    let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if is_maximized {
        return;
    }
    let rect = ctx.screen_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let margin = 5.0_f32;
    let left = pos.x <= rect.left() + margin;
    let right = pos.x >= rect.right() - margin;
    let top = pos.y <= rect.top() + margin;
    let bottom = pos.y >= rect.bottom() - margin;

    let dir = match (left, right, top, bottom) {
        (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        (true, _, _, _) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
        (_, true, _, _) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
        (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
        (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
        _ => None,
    };

    if let Some((resize_dir, cursor)) = dir {
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(resize_dir));
        }
    }
}

/// Styled full-width select box with optional leading vector icon and trailing chevron.
fn styled_select_trigger(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    label: &str,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if resp.hovered() {
            Theme::BG_HOVER
        } else {
            Theme::BG_INPUT
        };
        let border = if resp.hovered() {
            Theme::BORDER_HOVER
        } else {
            Theme::BORDER_CONTROL
        };
        p.rect_filled(rect, CornerRadius::same(7), fill);
        p.rect_stroke(
            rect,
            CornerRadius::same(7),
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let text_left = if let Some(ic) = icon {
            let ir = Rect::from_center_size(
                pos2(rect.left() + 17.0, rect.center().y),
                Vec2::splat(15.0),
            );
            draw_icon(p, ir, ic, Theme::TEXT_SECONDARY, 1.5);
            rect.left() + 32.0
        } else {
            rect.left() + 10.0
        };

        let clip_r = Rect::from_min_max(
            pos2(text_left, rect.top()),
            pos2(rect.right() - 26.0, rect.bottom()),
        );
        p.with_clip_rect(clip_r).text(
            pos2(text_left, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.5),
            Theme::TEXT_PRIMARY,
        );

        let chev = Rect::from_center_size(
            pos2(rect.right() - 14.0, rect.center().y),
            Vec2::splat(13.0),
        );
        draw_icon(p, chev, Icon::ChevronDown, Theme::TEXT_MUTED, 1.5);
    }
    resp
}

/// Left-aligned, vertically centered inspector form label.
fn form_label(ui: &mut egui::Ui, width: f32, height: f32, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().text(
            pos2(rect.left(), rect.center().y),
            egui::Align2::LEFT_CENTER,
            text,
            FontId::proportional(12.0),
            Theme::TEXT_SECONDARY,
        );
    }
}

/// Compact color swatch + editable hex readout box matching `#1F1F23` / `#FFFFFF` in the mockup.
fn color_swatch_hex(
    ui: &mut egui::Ui,
    id_salt: &str,
    rgb: &mut [u8; 3],
    hex_buf: &mut String,
) {
    Frame::new()
        .fill(Theme::BG_INPUT)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(5, 3))
        .stroke(Stroke::new(1.0_f32, Theme::BORDER_CONTROL))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.horizontal(|ui| {
                let popup_id = ui.make_persistent_id(id_salt);
                let (sw_rect, sw_resp) =
                    ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                if ui.is_rect_visible(sw_rect) {
                    let p = ui.painter();
                    let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    p.rect_filled(sw_rect, CornerRadius::same(4), col);
                    p.rect_stroke(
                        sw_rect,
                        CornerRadius::same(4),
                        Stroke::new(1.0_f32, Theme::BORDER_HOVER),
                        StrokeKind::Inside,
                    );
                }
                if sw_resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(popup_id));
                }
                egui::popup_below_widget(
                    ui,
                    popup_id,
                    &sw_resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        let mut c32 = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                        if egui::color_picker::color_picker_color32(
                            ui,
                            &mut c32,
                            egui::color_picker::Alpha::Opaque,
                        ) {
                            *rgb = [c32.r(), c32.g(), c32.b()];
                            *hex_buf = rgb_to_hex_upper(*rgb);
                        }
                    },
                );

                let te = ui.add(
                    egui::TextEdit::singleline(hex_buf)
                        .frame(false)
                        .desired_width(52.0)
                        .font(FontId::monospace(11.0)),
                );
                if te.changed() {
                    let cleaned = hex_buf.trim().trim_start_matches('#');
                    if cleaned.len() == 6 {
                        if let (Ok(r), Ok(g), Ok(b)) = (
                            u8::from_str_radix(&cleaned[0..2], 16),
                            u8::from_str_radix(&cleaned[2..4], 16),
                            u8::from_str_radix(&cleaned[4..6], 16),
                        ) {
                            *rgb = [r, g, b];
                        }
                    }
                }
                if te.lost_focus() {
                    *hex_buf = rgb_to_hex_upper(*rgb);
                }
            });
        });
}

fn resolve_key_icon(kc: &KeyConfig) -> Option<Icon> {
    if let Some(ref name) = kc.icon {
        if let Some(ic) = Icon::from_builtin_name(name) {
            return Some(ic);
        }
    }
    // Infer smartly from action or title
    if let Some(ref title) = kc.title {
        let lower = title.to_ascii_lowercase();
        if lower.contains("screenshot") || lower.contains("screen\nshot") {
            return Some(Icon::Screenshot);
        }
        if lower.contains("desktop") {
            return Some(Icon::Desktop);
        }
        if lower.contains("audio") || lower.contains("headphone") {
            return Some(Icon::Headphones);
        }
    }
    match &kc.action {
        ActionConfig::Folder { .. } => Some(Icon::Folder),
        ActionConfig::Back => Some(Icon::Back),
        ActionConfig::NextPage => Some(Icon::ChevronRight),
        ActionConfig::PrevPage => Some(Icon::ChevronLeft),
        ActionConfig::GotoPage { .. } => Some(Icon::Page),
        ActionConfig::Media { command } => Some(match command {
            MediaCommand::Mute => Icon::Mute,
            MediaCommand::VolumeUp => Icon::VolumeUp,
            MediaCommand::VolumeDown => Icon::VolumeDown,
            MediaCommand::PlayPause => Icon::PlayPause,
            MediaCommand::NextTrack => Icon::ChevronRight,
            MediaCommand::PrevTrack => Icon::ChevronLeft,
            MediaCommand::Stop => Icon::PlayPause,
        }),
        ActionConfig::Brightness { .. } => Some(Icon::Sun),
        ActionConfig::Sleep => Some(Icon::Moon),
        ActionConfig::Url { .. } => Some(Icon::Web),
        ActionConfig::Shell { .. } => Some(Icon::Terminal),
        ActionConfig::Hotkey { .. } => Some(Icon::Hotkey),
        ActionConfig::Text { .. } => Some(Icon::Text),
        ActionConfig::Open { .. } => Some(Icon::OpenApp),
        ActionConfig::Multi { .. } => Some(Icon::Multi),
        ActionConfig::None => None,
    }
}

const BUILTIN_ICONS: &[(&str, &str)] = &[
    ("", "Auto"),
    ("discord_mic", "Discord Mic"),
    ("discord_muted", "Discord Muted"),
    ("discord_deafen", "Discord Deafen"),
    ("discord_share", "Discord Share"),
    ("discord_leave", "Discord Leave"),
    ("discord_soundboard", "Discord Soundboard"),
    ("discord_settings", "Discord Settings"),
    ("discord_home", "Discord Home"),
    ("folder", "Folder"),
    ("screenshot", "Screenshot"),
    ("desktop", "Desktop"),
    ("audio", "Audio"),
    ("mute", "Mute"),
    ("vol_down", "Volume down"),
    ("vol_up", "Volume up"),
    ("play_pause", "Play/Pause"),
    ("clock", "Clock"),
    ("cpu", "CPU"),
    ("ram", "RAM"),
    ("timer", "Timer"),
    ("next_page", "Next page"),
    ("prev_page", "Previous page"),
    ("back", "Back"),
    ("hotkey", "Hotkey"),
    ("open", "Open app"),
    ("web", "Web"),
    ("terminal", "Terminal"),
    ("text", "Text"),
    ("brightness", "Brightness"),
    ("sleep", "Sleep"),
];

fn builtin_icon_label(id: &str) -> &'static str {
    BUILTIN_ICONS
        .iter()
        .find(|(k, _)| *k == id)
        .map(|(_, v)| *v)
        .unwrap_or("Auto")
}

fn active_page_target(snap: &SharedState) -> PageTarget {
    if let Some(ref did) = snap.active_dynamic_id {
        PageTarget::Dynamic(did.clone())
    } else if let Some(fid) = snap.folder_stack.last() {
        PageTarget::Folder(fid.clone())
    } else {
        PageTarget::Page(snap.current_page_index)
    }
}

fn key_drag_label(idx: usize, kc: Option<&KeyConfig>) -> String {
    if let Some(k) = kc {
        if let Some(ref t) = k.title {
            let line = t.lines().next().unwrap_or("").trim();
            if !line.is_empty() {
                return line.to_string();
            }
        }
        if let Some(w) = k.widget {
            return w.display_label().to_string();
        }
    }
    format!("Key {idx}")
}

fn active_keys_ref(snap: &SharedState) -> Option<&[KeyConfig]> {
    if let Some(ref did) = snap.active_dynamic_id {
        snap.config
            .dynamic_page_ref(did)
            .map(|d| d.keys.as_slice())
    } else if let Some(fid) = snap.folder_stack.last() {
        snap.config
            .folders
            .iter()
            .find(|f| f.id.eq_ignore_ascii_case(fid))
            .map(|f| f.keys.as_slice())
    } else {
        snap.config
            .pages
            .get(snap.current_page_index)
            .map(|p| p.keys.as_slice())
    }
}

fn folder_display_name(cfg: &DeckConfig, folder_id: &str) -> String {
    if let Some(f) = cfg
        .folders
        .iter()
        .find(|f| f.id.eq_ignore_ascii_case(folder_id))
    {
        if !f.name.is_empty() && !f.name.eq_ignore_ascii_case(&f.id) {
            return f.name.clone();
        }
    }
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
    folder_id.chars().take(14).collect()
}

fn rgb_to_hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn rgb_to_hex_upper(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn action_type_label(t: &str) -> &'static str {
    match t {
        "hotkey" => "Keyboard hotkey",
        "media" => "Multimedia control",
        "open" => "Open app / file",
        "url" => "Open URL / webhook",
        "shell" => "PowerShell command",
        "text" => "Type / paste text",
        "folder" => "Open folder",
        "back" => "Back to parent",
        "next_page" => "Next page",
        "prev_page" => "Previous page",
        "goto_page" => "Go to page",
        "brightness" => "LCD brightness",
        "sleep" => "Sleep display",
        "multi" => "Multi-action sequence",
        _ => "None",
    }
}

fn action_type_icon(t: &str) -> Icon {
    match t {
        "hotkey" => Icon::Hotkey,
        "media" => Icon::PlayPause,
        "open" => Icon::OpenApp,
        "url" => Icon::Web,
        "shell" => Icon::Terminal,
        "text" => Icon::Text,
        "folder" => Icon::Folder,
        "back" => Icon::Back,
        "next_page" => Icon::ChevronRight,
        "prev_page" => Icon::ChevronLeft,
        "goto_page" => Icon::Page,
        "brightness" => Icon::Sun,
        "sleep" => Icon::Moon,
        "multi" => Icon::Multi,
        _ => Icon::Settings,
    }
}

fn media_label(cmd: MediaCommand) -> &'static str {
    match cmd {
        MediaCommand::PrevTrack => "Previous track",
        MediaCommand::PlayPause => "Play / Pause",
        MediaCommand::NextTrack => "Next track",
        MediaCommand::Stop => "Stop",
        MediaCommand::Mute => "Mute",
        MediaCommand::VolumeUp => "Volume up",
        MediaCommand::VolumeDown => "Volume down",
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
