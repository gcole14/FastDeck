use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, CursorIcon, FontData, FontDefinitions,
    FontFamily, FontId, Frame, Layout, Margin, Rect, ResizeDirection, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2, ViewportCommand, pos2, vec2,
};

use crate::config::{
    ActionConfig, BrightnessOp, DEFAULT_ICON_COLOR, DEFAULT_ICON_COLOR_HEX, DeckConfig,
    DynamicMatchMode, DynamicPageConfig, KeyConfig, MediaCommand, MultiStep, PageConfig,
    PageTarget, WidgetKind, preset_discord_dynamic_page, preset_league_dynamic_page,
};
use crate::engine::{EngineCmd, SharedState};
use crate::marketplace::{self, ItemKind, LibraryItem};
use crate::render::{Renderer, parse_hex_color};
use crate::sysmon::local_clock_strings;
#[allow(unused_imports)]
use crate::ui_icons::{
    Icon, Theme, badge, bold_text, card_frame, draw_icon, field_label, h_divider, icon_button, mint_slider,
    outlined_icon_button, page_title, primary_button, quick_chip,
    secondary_button, section_heading, settings_row, sidebar_managed_item, sidebar_nav_item,
    semibold, tab_strip, toggle_switch, v_divider,
};
use crate::updater::{self, CURRENT_VERSION, REPO_URL, ReleaseInfo, UpdateStatus};
use crate::win_dialogs::{
    extract_app_icon_rgba, is_autostart_enabled, open_shell, pick_app_file, pick_image_file,
    pick_package_file, set_autostart_enabled, stop_elgato_app,
};

mod app_picker;
mod canvas;
mod inspector;
mod pages_manager;
mod plugins;
mod profiles;
mod settings;
mod devices;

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
            apply_light_theme(&cc.egui_ctx);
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
    // Allo Clean (bundled, SIL OFL — see assets/fonts/OFL.txt): Allo instanced at
    // text optical size and sharp roundness, with the tailed `l` and tabular figures
    // baked in so `Il1` stay distinct and live numbers don't jitter.
    fonts.font_data.insert(
        "allo".into(),
        Arc::new(FontData::from_static(crate::render::ALLO_REGULAR)),
    );
    fonts.font_data.insert(
        "allo_semibold".into(),
        Arc::new(FontData::from_static(crate::render::ALLO_SEMIBOLD)),
    );
    // System fonts stay behind Allo as glyph fallbacks (symbols, CJK, etc.).
    let mut fallback: Vec<String> = Vec::new();
    for (name, path) in [
        ("system_ui", r"C:\Windows\Fonts\segoeui.ttf"),
        ("system_symbols", r"C:\Windows\Fonts\seguisym.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            fallback.push(name.into());
        }
    }
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    for (i, name) in std::iter::once("allo".to_string()).chain(fallback).enumerate() {
        proportional.insert(i, name);
    }
    // Semibold face for headings, nav and buttons (see `ui_icons::semibold`).
    let mut bold_family: Vec<String> = vec!["allo_semibold".into()];
    bold_family.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts
        .families
        .insert(FontFamily::Name(crate::ui_icons::SEMIBOLD.into()), bold_family);
    ctx.set_fonts(fonts);
}

fn apply_light_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = vec2(8.0, 6.0);
    style.spacing.button_padding = vec2(10.0, 5.0);
    style.spacing.combo_height = 240.0;
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 6.0,
        ..egui::style::ScrollStyle::thin()
    };

    let mut visuals = egui::Visuals::light();
    visuals.window_fill = Theme::BG_SURFACE;
    visuals.window_stroke = Stroke::new(1.0_f32, Theme::BORDER_CONTROL);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.panel_fill = Theme::BG_WINDOW;
    visuals.extreme_bg_color = Theme::BG_INPUT;
    visuals.faint_bg_color = Theme::BG_CHIP;
    visuals.code_bg_color = Theme::BG_CHIP;
    visuals.override_text_color = Some(Theme::TEXT_PRIMARY);
    visuals.hyperlink_color = Theme::ACCENT;
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(36),
    };

    visuals.widgets.noninteractive.bg_fill = Theme::BG_SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = Theme::BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Theme::BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Theme::TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = Theme::BG_INPUT;
    visuals.widgets.inactive.weak_bg_fill = Theme::BG_INPUT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Theme::BORDER_CONTROL);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Theme::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = Theme::BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = Theme::BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Theme::BORDER_HOVER);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Theme::TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = Theme::ACCENT_SOFT;
    visuals.widgets.active.weak_bg_fill = Theme::ACCENT_SOFT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, Theme::ACCENT_BORDER);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Theme::ACCENT_TEXT);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = Theme::BG_HOVER;
    visuals.widgets.open.weak_bg_fill = Theme::BG_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, Theme::ACCENT_BORDER);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, Theme::TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    visuals.selection.bg_fill = Theme::ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0_f32, Theme::ACCENT_TEXT);
    visuals.text_cursor.stroke = Stroke::new(1.5_f32, Theme::ACCENT);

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
    icon_color: Option<[u8; 3]>,
    icon_hex: String,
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
            bg_color: [0, 0, 0],
            bg_hex: "#000000".into(),
            image_path: String::new(),
            icon: String::new(),
            icon_color: None,
            icon_hex: DEFAULT_ICON_COLOR_HEX.into(),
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
    fn from_key(index: usize, kc: Option<&KeyConfig>, default_icon_color: [u8; 3]) -> Self {
        let mut d = Self {
            key_index: index,
            icon_hex: rgb_to_hex_upper(default_icon_color),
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
            .map(|s| parse_hex_color(s, [0, 0, 0]))
            .unwrap_or([0, 0, 0]);
        d.bg_hex = rgb_to_hex_upper(d.bg_color);
        d.image_path = kc.image.clone().unwrap_or_default();
        d.icon = kc.icon.clone().unwrap_or_default();
        d.icon_color = kc
            .icon_color
            .as_deref()
            .map(|s| parse_hex_color(s, default_icon_color));
        d.icon_hex = rgb_to_hex_upper(d.icon_color.unwrap_or(default_icon_color));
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
            ActionConfig::ToggleDynamic => d.action_type = "toggle_dynamic".into(),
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
            "toggle_dynamic" => ActionConfig::ToggleDynamic,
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
            icon_color: self.icon_color.map(rgb_to_hex),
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

/// Top-level section selected in the left navigation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Decks,
    Devices,
    Profiles,
    Plugins,
    Settings,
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
    favicon_preview: Option<(PathBuf, TextureHandle)>,
    app_picker: app_picker::AppPickerState,
    last_revision: u64,
    last_widget_refresh: Instant,
    selected_key: usize,
    preview: Option<(crate::render::liquid::LiquidUsageWidget, f32, TextureHandle)>,
    sys_preview: Option<(crate::render::liquid::SystemGraphWidget, f32, TextureHandle)>,
    net_preview: Option<(crate::render::liquid::NetworkGraphWidget, f32, TextureHandle)>,
    speed_cal: Arc<Mutex<crate::netmon::CalibrationState>>,
    draft: InspectorDraft,
    default_icon_color: [u8; 3],
    default_icon_hex: String,
    drag_state: Option<DragState>,
    view: View,
    /// Decks view tab (0 Layout, 1 Pages, 2 Quick assign, 3 Appearance).
    deck_tab: usize,
    /// Settings view tab (0 General, 1 Appearance, 2 Devices, 3 Advanced).
    settings_tab: usize,
    /// Plugins view tab (0 Marketplace, 1 Installed).
    plugins_tab: usize,
    /// Plugins category filter; None = all.
    plugin_category: Option<ItemKind>,
    plugin_query: String,
    market: MarketState,
    profiles: profiles::ProfilesState,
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
    preview_frames: u32,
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
            favicon_preview: None,
            app_picker: Default::default(),
            last_revision: 0,
            last_widget_refresh: Instant::now() - Duration::from_secs(2),
            selected_key: 0,
            preview: None,
            sys_preview: None,
            net_preview: None,
            speed_cal: Arc::new(Mutex::new(crate::netmon::CalibrationState::Idle)),
            draft: InspectorDraft::default(),
            default_icon_color: DEFAULT_ICON_COLOR,
            default_icon_hex: DEFAULT_ICON_COLOR_HEX.into(),
            drag_state: None,
            view: match std::env::var("FASTDECK_VIEW").as_deref() {
                Ok("devices") => View::Devices,
                Ok("profiles") => View::Profiles,
                Ok("plugins") => View::Plugins,
                Ok("settings") => View::Settings,
                _ => View::Decks,
            },
            deck_tab: 0,
            settings_tab: 0,
            plugins_tab: 0,
            plugin_category: None,
            plugin_query: String::new(),
            market: MarketState::default(),
            profiles: profiles::ProfilesState::default(),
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
            preview_frames: 0,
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
        let default_icon_color = snap.config.default_icon_rgb();
        self.default_icon_color = default_icon_color;
        self.default_icon_hex = rgb_to_hex_upper(default_icon_color);
        let keys = active_keys_ref(&snap);
        let kc = keys.and_then(|ks| ks.iter().find(|k| k.index == self.selected_key));
        self.draft = InspectorDraft::from_key(self.selected_key, kc, default_icon_color);
    }

    fn refresh_textures(&mut self, ctx: &egui::Context, snap: &SharedState) {
        let cols = snap.device.cols.max(1);
        let rows = snap.device.rows.max(1);
        let count = cols * rows;
        let w = snap.device.key_width.max(72);
        let h = snap.device.key_height.max(72);
        let keys = active_keys_ref(snap);
        let default_icon_color = snap.config.default_icon_rgb();

        for i in 0..count {
            let kc_opt = keys.and_then(|ks| ks.iter().find(|k| k.index == i));
            let Some(kc) = kc_opt else {
                self.textures.remove(&i);
                continue;
            };
            let has_app_icon = kc.image.is_none()
                && kc.icon.is_none()
                && matches!(&kc.action, ActionConfig::Open { path, .. } if !path.trim().is_empty());
            let has_bundled_png = !has_app_icon
                && kc
                    .resolved_icon_name()
                    .as_deref()
                    .and_then(crate::dynamic_render::bundled_icon)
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
                .map(|s| parse_hex_color(s, [0, 0, 0]))
                .unwrap_or([0, 0, 0]);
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
                        kc.resolved_icon_rgb(default_icon_color),
                        w,
                        h,
                    )
                }
                Some(kind) => self.renderer.liquid(kind.provider().unwrap(), kc.usage, w, h),
                None => self
                    .renderer
                    .render_tile_rgb(&kc.to_tile_spec(false, default_icon_color), w, h),
            };

            let color_img = ColorImage::from_rgb([w as usize, h as usize], rgb.as_raw());
            let tex = ctx.load_texture(format!("key_{i}"), color_img, TextureOptions::LINEAR);
            self.textures.insert(i, tex);
        }
    }

    fn favicon_preview_texture(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
    ) -> Option<TextureHandle> {
        if let Some((cached_path, tex)) = &self.favicon_preview {
            if cached_path == &path {
                return Some(tex.clone());
            }
        }
        let img = image::open(&path).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        let ci = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
        let tex = ctx.load_texture(
            format!("draft_favicon_{}", path.display()),
            ci,
            TextureOptions::LINEAR,
        );
        self.favicon_preview = Some((path, tex.clone()));
        Some(tex)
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
                bg: Some("#000000".into()),
                image: None,
                icon: Some("back".into()),
                icon_color: None,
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
        self.draft = InspectorDraft::from_key(idx, None, snap.config.default_icon_rgb());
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
                    self.draft = InspectorDraft::from_key(
                        origin_index,
                        None,
                        snap.config.default_icon_rgb(),
                    );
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
                self.draft = InspectorDraft::from_key(
                    dst_index,
                    moved.as_ref(),
                    snap.config.default_icon_rgb(),
                );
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
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: Some("clock".into()),
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: Some("timer".into()),
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: Some("screenshot".into()),
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: Some("mute".into()),
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: Some("vol_down".into()),
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: Some("vol_up".into()),
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: Some("play_pause".into()),
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: None,
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: None,
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: None,
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: None,
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: None,
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: None,
                icon_color: None,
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
                    bg: Some("#000000".into()),
                    image: None,
                    icon: None,
                    icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: Some("sleep".into()),
                icon_color: None,
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: None,
                action: ActionConfig::Sleep,
            },
            "toggle_dynamic" => KeyConfig {
                index: idx,
                title: Some("Dynamic".into()),
                title_color: Some("#ffffff".into()),
                title_align: Some("bottom".into()),
                font_size: Some(12.5),
                bg: Some("#000000".into()),
                image: None,
                icon: Some("bolt".into()),
                icon_color: None,
                usage: Default::default(),
                gpu: None,
                net: Default::default(),
                widget: None,
                action: ActionConfig::ToggleDynamic,
            },
            _ => return,
        };
        self.draft = InspectorDraft::from_key(idx, Some(&kc), snap.config.default_icon_rgb());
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
                bg: Some("#000000".into()),
                image: None,
                icon: Some("back".into()),
                icon_color: None,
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
                bg: Some("#000000".into()),
                image: None,
                icon: Some("folder".into()),
                icon_color: None,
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

        // Design-review capture for `fastdeck ui-preview`: FASTDECK_SCREENSHOT=out.png
        self.preview_capture(ctx);

        let snap = self.snapshot();
        self.poll_market();
        self.ui_icon_picker(ctx);

        // Sync draft & textures whenever backend state revision changes
        if snap.revision != self.last_revision {
            self.last_revision = snap.revision;
            let default_icon_color = snap.config.default_icon_rgb();
            if self.default_icon_color != default_icon_color {
                self.default_icon_color = default_icon_color;
                self.default_icon_hex = rgb_to_hex_upper(default_icon_color);
            }
            self.renderer.clear_caches();
            self.refresh_textures(ctx, &snap);
            let keys = active_keys_ref(&snap);
            let kc = keys.and_then(|ks| ks.iter().find(|k| k.index == self.selected_key));
            if !self.draft.recording_hotkey {
                self.draft = InspectorDraft::from_key(self.selected_key, kc, default_icon_color);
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

        // === LEFT NAVIGATION SIDEBAR (full height) ===
        self.ui_nav_sidebar(ctx, &snap);

        // === WINDOW TITLE STRIP (drag area + window controls) ===
        self.ui_title_strip(ctx);

        // === ELGATO CONFLICT WARNING BANNER ===
        if snap.elgato_conflict {
            egui::TopBottomPanel::top("conflict_banner")
                .frame(
                    Frame::new()
                        .fill(Theme::DANGER_BG)
                        .inner_margin(Margin::symmetric(16, 7))
                        .stroke(Stroke::new(1.0_f32, Theme::DANGER_BORDER)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Official Elgato StreamDeck.exe is running and may overwrite keys.")
                                .size(12.5)
                                .color(Theme::DANGER_RED),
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
                                .color(Theme::ACCENT_TEXT),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Dismiss").clicked() {
                                    self.update_dismissed = true;
                                }
                                if ui.small_button("Release Notes").clicked() {
                                    open_shell(&info.html_url);
                                }
                                if primary_button(
                                    ui,
                                    Some(Icon::Download),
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
                                .color(Theme::ACCENT_TEXT),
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
                            .color(Theme::ACCENT_TEXT),
                        );
                    });
            }
            _ => {}
        }

        // === MAIN VIEW ===
        match self.view {
            View::Decks => {
                egui::SidePanel::right("inspector")
                    .resizable(true)
                    .default_width(380.0)
                    .min_width(340.0)
                    .max_width(460.0)
                    .show_separator_line(false)
                    .frame(Frame::new().fill(Theme::BG_WINDOW).inner_margin(Margin {
                        left: 4,
                        right: 24,
                        top: 4,
                        bottom: 20,
                    }))
                    .show(ctx, |ui| {
                        self.ui_inspector_panel(ui, &snap);
                    });
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(Theme::BG_WINDOW).inner_margin(Margin {
                        left: 40,
                        right: 24,
                        top: 4,
                        bottom: 20,
                    }))
                    .show(ctx, |ui| {
                        self.ui_center_canvas(ui, &snap);
                    });
            }
            View::Devices | View::Profiles | View::Plugins | View::Settings => {
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(Theme::BG_WINDOW).inner_margin(Margin {
                        left: 40,
                        right: 36,
                        top: 4,
                        bottom: 20,
                    }))
                    .show(ctx, |ui| match self.view {
                        View::Devices => self.ui_devices_view(ui, &snap),
                        View::Profiles => self.ui_profiles_view(ui, &snap),
                        View::Plugins => self.ui_marketplace_panel(ui, &snap),
                        _ => self.ui_settings_panel(ui, &snap),
                    });
            }
        }

        // === TOAST OVERLAY ===
        self.ui_toast_overlay(ctx);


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
                        Theme::TEXT_PRIMARY,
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
                        Color32::WHITE,
                    );
                    painter.text(
                        pos2(pill_rect.left() + 10.0, pill_rect.top() + 29.0),
                        egui::Align2::LEFT_CENTER,
                        subtitle,
                        FontId::proportional(10.5),
                        Theme::ACCENT_BORDER,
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
    /// Full-height left navigation: brand, primary sections, device footer.
    fn ui_nav_sidebar(&mut self, ctx: &egui::Context, snap: &SharedState) {
        egui::SidePanel::left("nav_sidebar")
            .resizable(false)
            .exact_width(236.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(Theme::BG_SIDEBAR)
                    .inner_margin(Margin {
                        left: 16,
                        right: 16,
                        top: 18,
                        bottom: 16,
                    }),
            )
            .show(ctx, |ui| {
                let full = ui.max_rect().expand2(vec2(16.0, 18.0));
                ui.painter().line_segment(
                    [pos2(full.right() - 0.5, full.top()), pos2(full.right() - 0.5, full.bottom() + 2.0)],
                    Stroke::new(1.0_f32, Theme::BORDER_SUBTLE),
                );
                // Brand row doubles as a window drag handle.
                let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                let brand_rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 56.0));
                let drag = ui.interact(brand_rect, egui::Id::new("brand_drag"), Sense::click_and_drag());
                if drag.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if let Some(ref logo) = self.logo_tex {
                        ui.add(
                            egui::Image::new((logo.id(), Vec2::splat(34.0)))
                                .corner_radius(CornerRadius::same(8)),
                        );
                    }
                    ui.label(bold_text("FastDeck", 21.0));
                });
                ui.add_space(26.0);

                let has_update = matches!(
                    *self.update_state.lock().unwrap(),
                    UpdateStatus::Available(_)
                );
                ui.spacing_mut().item_spacing.y = 6.0;
                for (view, icon, label) in [
                    (View::Decks, Icon::Grid, "Decks"),
                    (View::Devices, Icon::Device, "Devices"),
                    (View::Profiles, Icon::Layers, "Profiles"),
                    (View::Plugins, Icon::Puzzle, "Plugins"),
                    (View::Settings, Icon::Settings, "Settings"),
                ] {
                    let resp = sidebar_nav_item(ui, icon, label, self.view == view);
                    if view == View::Settings && has_update {
                        ui.painter().circle_filled(
                            pos2(resp.rect.right() - 16.0, resp.rect.center().y),
                            4.0,
                            Theme::ACCENT,
                        );
                    }
                    if resp.clicked() {
                        self.view = view;
                    }
                }

                // Footer: device connection + RAM
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("FastDeck v{CURRENT_VERSION} · {:.1} MB RAM", snap.ram_mb))
                                .size(11.5)
                                .color(Theme::TEXT_MUTED),
                        );
                    });
                    let (dot, name) = if snap.device.connected {
                        (Theme::SUCCESS, snap.device.name.clone())
                    } else {
                        (Theme::WARN_AMBER, "No device connected".to_string())
                    };
                    let resp = ui
                        .horizontal(|ui| {
                            ui.add_space(6.0);
                            let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                            ui.painter().circle_filled(r.center(), 4.0, dot);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(name).size(12.5).color(Theme::TEXT_SECONDARY),
                                )
                                .truncate(),
                            );
                        })
                        .response
                        .interact(Sense::click());
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.view = View::Devices;
                    }
                });
            });
    }

    /// Thin strip above the main content: window drag area plus minimize /
    /// maximize / close controls on the right.
    fn ui_title_strip(&mut self, ctx: &egui::Context) {
        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        egui::TopBottomPanel::top("title_strip")
            .exact_height(38.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(Theme::BG_WINDOW).inner_margin(Margin {
                left: 12,
                right: 8,
                top: 6,
                bottom: 2,
            }))
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect();
                let drag_resp =
                    ui.interact(bar_rect, egui::Id::new("titlebar_drag"), Sense::click_and_drag());
                if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if drag_resp.double_clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if icon_button(ui, Icon::Close, vec2(36.0, 28.0), 13.0, false, true)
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
                    if icon_button(ui, Icon::Maximize, vec2(36.0, 28.0), 12.0, false, false)
                        .on_hover_text(if is_maximized { "Restore" } else { "Maximize" })
                        .clicked()
                    {
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                    }
                    if icon_button(ui, Icon::Minimize, vec2(36.0, 28.0), 13.0, false, false)
                        .on_hover_text("Minimize")
                        .clicked()
                    {
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                    }
                });
            });
    }

    /// Saves one framebuffer capture to `FASTDECK_SCREENSHOT` after a few
    /// frames, then exits. Only used by `fastdeck ui-preview` for design review.
    fn preview_capture(&mut self, ctx: &egui::Context) {
        let Ok(out) = std::env::var("FASTDECK_SCREENSHOT") else {
            return;
        };
        self.preview_frames += 1;
        ctx.request_repaint();
        if self.preview_frames == 20 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            let [w, h] = img.size;
            let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                let _ = buf.save(&out);
            }
            self.force_quit = true;
            self.close_to_tray = false;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if self.preview_frames > 400 {
            std::process::exit(1);
        }
    }

    /// Floating confirmation pill at the bottom center of the window.
    fn ui_toast_overlay(&mut self, ctx: &egui::Context) {
        let Some((msg, ts)) = self.toast.as_ref() else {
            return;
        };
        let age = ts.elapsed();
        if age >= Duration::from_secs(4) {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("toast_overlay"),
        ));
        let galley = painter.layout_no_wrap(msg.clone(), FontId::proportional(13.0), Color32::WHITE);
        let size = vec2(galley.size().x + 52.0, 38.0);
        let screen = ctx.screen_rect();
        let rect = Rect::from_center_size(
            pos2(screen.center().x + 118.0, screen.bottom() - 40.0),
            size,
        );
        painter.rect_filled(
            rect.translate(vec2(0.0, 3.0)),
            CornerRadius::same(19),
            Color32::from_black_alpha(30),
        );
        painter.rect_filled(rect, CornerRadius::same(19), Theme::TEXT_PRIMARY);
        draw_icon(
            &painter,
            Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), Vec2::splat(15.0)),
            Icon::Check,
            Theme::ACCENT_BORDER,
            2.0,
        );
        painter.galley(
            pos2(rect.left() + 38.0, rect.center().y - galley.size().y * 0.5),
            galley,
            Color32::WHITE,
        );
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

/// Compact color swatch + editable hex readout box matching `#000000` / `#FFFFFF` in the mockup.
fn color_swatch_hex(
    ui: &mut egui::Ui,
    id_salt: &str,
    rgb: &mut [u8; 3],
    hex_buf: &mut String,
) -> bool {
    let mut changed = false;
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
                            changed = true;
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
                            changed = true;
                        }
                    }
                }
                if te.lost_focus() {
                    *hex_buf = rgb_to_hex_upper(*rgb);
                }
            });
        });
    changed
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
        ActionConfig::ToggleDynamic => Some(Icon::Bolt),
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
    ("folder", "Folder"),
    ("terminal", "Terminal"),
    ("link", "Link"),
    ("apps", "Apps / Grid"),
    ("home", "Home"),
    ("lock", "Lock"),
    ("close", "Close / X"),
    ("web", "Web / Globe"),
    ("settings", "Settings"),
    ("refresh", "Refresh"),
    ("bookmark", "Bookmark"),
    ("arrow_up", "Arrow Up"),
    ("arrow_down", "Arrow Down"),
    ("arrow_left", "Arrow Left"),
    ("arrow_right", "Arrow Right"),
    ("windows", "Windows"),
    ("apple", "Apple"),
    ("linux", "Linux"),
    ("sleep", "Sleep"),
    ("bolt", "Dynamic Bolt"),
    ("mic", "Mic"),
    ("mute", "Muted Mic"),
    ("audio", "Headphones / Audio"),
    ("desktop", "Desktop / Screen"),
    ("screenshot", "Screenshot"),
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
    ("text", "Text"),
    ("brightness", "Brightness"),
    ("discord_mic", "Discord Mic"),
    ("discord_muted", "Discord Muted"),
    ("discord_deafen", "Discord Deafen"),
    ("discord_share", "Discord Share"),
    ("discord_leave", "Discord Leave"),
    ("discord_soundboard", "Discord Soundboard"),
    ("discord_settings", "Discord Settings"),
    ("discord_home", "Discord Home"),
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
        "toggle_dynamic" => "Toggle dynamic screen",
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
        "toggle_dynamic" => Icon::Bolt,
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

#[derive(Default)]
struct MarketState {
    loaded: bool,
    items: Vec<LibraryItem>,
    stamp: Option<SystemTime>,
    checked: Option<Instant>,
    pack_icons: HashMap<String, (Vec<marketplace::PackIcon>, usize)>,
    thumbs: HashMap<PathBuf, Option<TextureHandle>>,
    thumb_budget: usize,
    picker_open: bool,
    picker_pack: String,
    picker_query: String,
}

