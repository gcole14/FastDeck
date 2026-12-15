use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::actions::{DeckEffect, execute_action};
use crate::config::{
    BrightnessOp, DeckConfig, DynamicMatchMode, KeyConfig, PageConfig, WidgetKind,
};
use crate::elgato_import::{default_elgato_profiles_dir, import_from_elgato};
use crate::netmon::{self, NetAdapterInfo};
use crate::protocol::{DeckEvent, DeviceSpec, StreamDeck};
use crate::render::{Renderer, parse_hex_color};
use crate::sysmon::{
    self, GpuInfo, current_process_working_set_mb, local_clock_strings,
};
use crate::win_dialogs::{
    get_foreground_app, is_elgato_app_running, list_running_process_names,
};

#[derive(Debug)]
pub enum EngineCmd {
    ReloadConfig,
    UpdateConfig(DeckConfig),
    SetBrightness(u8),
    SetSleepTimeout(u32),
    SetDefaultIconColor(Option<String>),
    ToggleSleep,
    SelectPage(usize),
    #[allow(dead_code)]
    OpenFolder(String),
    SwitchFolder(String),
    SelectDynamic(String),
    ReturnFromDynamic,
    ToggleLolDemo,
    BackFolder,
    SimulateKey(usize),
    ImportElgato,
    ForceRefresh,
    Quit,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceStatus {
    pub connected: bool,
    pub name: String,
    pub model_code: String,
    pub serial: String,
    pub firmware: String,
    pub cols: usize,
    pub rows: usize,
    pub key_width: u32,
    pub key_height: u32,
}

impl Default for DeviceStatus {
    fn default() -> Self {
        Self {
            connected: false,
            name: "Disconnected".into(),
            model_code: String::new(),
            serial: String::new(),
            firmware: String::new(),
            cols: 5,
            rows: 3,
            key_width: 72,
            key_height: 72,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SharedState {
    pub revision: u64,
    pub device: DeviceStatus,
    pub config: DeckConfig,
    pub config_path: String,
    pub current_page_index: usize,
    pub folder_stack: Vec<String>,
    pub active_dynamic_id: Option<String>,
    pub dynamic_auto_active: bool,
    pub detected_dynamic_id: Option<String>,
    pub foreground_process: String,
    pub lol_connected: bool,
    pub lol_demo_mode: bool,
    pub brightness: u8,
    pub sleeping: bool,
    pub elgato_conflict: bool,
    pub ram_mb: f64,
    pub uptime_secs: u64,
    pub cpu_pct: f32,
    pub cpu_history: Vec<f32>,
    pub sys_ram_pct: f32,
    pub sys_ram_history: Vec<f32>,
    pub gpus: Vec<GpuInfo>,
    pub net_adapters: Vec<NetAdapterInfo>,
    pub timers: HashMap<usize, (u64, bool)>,
}

struct TimerState {
    running: bool,
    elapsed_secs: u64,
}

pub struct Engine {
    config_path: PathBuf,
    config: DeckConfig,
    last_mtime: Option<SystemTime>,
    deck: Option<StreamDeck>,
    renderer: Renderer,
    current_page_index: usize,
    folder_stack: Vec<String>,
    active_dynamic_id: Option<String>,
    dynamic_auto_active: bool,
    detected_dynamic_id: Option<String>,
    manual_dismissed_dynamic: Option<String>,
    foreground_process: String,
    running_procs_cache: Vec<String>,
    last_proc_scan: Instant,
    brightness: u8,
    sleeping: bool,
    elgato_conflict: bool,
    suppress_next_keyup: Option<usize>,
    timers: HashMap<usize, TimerState>,
    shared: Arc<Mutex<SharedState>>,
    running: Arc<AtomicBool>,
    started_at: Instant,
    revision: u64,
    last_favicon_gen: u64,
}

impl Engine {
    pub fn new(
        config_path: PathBuf,
        config: DeckConfig,
        shared: Arc<Mutex<SharedState>>,
        running: Arc<AtomicBool>,
    ) -> Self {
        let last_mtime = std::fs::metadata(&config_path)
            .and_then(|m| m.modified())
            .ok();
        let brightness = config.brightness;
        Self {
            config_path,
            config,
            last_mtime,
            deck: None,
            renderer: Renderer::new(),
            current_page_index: 0,
            folder_stack: Vec::new(),
            active_dynamic_id: None,
            dynamic_auto_active: false,
            detected_dynamic_id: None,
            manual_dismissed_dynamic: None,
            foreground_process: String::new(),
            running_procs_cache: Vec::new(),
            last_proc_scan: Instant::now() - Duration::from_secs(10),
            brightness,
            sleeping: false,
            elgato_conflict: is_elgato_app_running(),
            suppress_next_keyup: None,
            timers: HashMap::new(),
            shared,
            running,
            started_at: Instant::now(),
            revision: 1,
            last_favicon_gen: crate::favicon::generation(),
        }
    }

    pub fn run(&mut self, rx: Receiver<EngineCmd>) {
        self.try_connect();

        let mut next_frame = HashMap::<usize, Instant>::new();
        let mut last_widget_tick = Instant::now();
        let mut last_config_check = Instant::now();
        let mut last_reconnect_try = Instant::now();
        let mut last_app_check = Instant::now();

        while self.running.load(Ordering::Relaxed) {
            // 1. Drain commands from GUI / tray / web UI
            loop {
                match rx.try_recv() {
                    Ok(cmd) => self.handle_cmd(cmd),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.running.store(false, Ordering::Relaxed);
                        break;
                    }
                }
            }
            if !self.running.load(Ordering::Relaxed) {
                break;
            }

            // Re-render when a background website favicon download completes
            let favicon_gen = crate::favicon::generation();
            if favicon_gen != self.last_favicon_gen {
                self.last_favicon_gen = favicon_gen;
                if self.deck.is_some() && !self.sleeping {
                    self.render_all_keys();
                }
            }

            // 1b. Check foreground/running apps for Dynamic Pages auto-switching (~350ms)
            if last_app_check.elapsed() >= Duration::from_millis(350) {
                last_app_check = Instant::now();
                self.poll_dynamic_app_context();
            }

            // 2. Ensure connected (auto-reconnect every 1.5s if unplugged)
            if self.deck.is_none() {
                if last_reconnect_try.elapsed() >= Duration::from_millis(1500) {
                    last_reconnect_try = Instant::now();
                    self.try_connect();
                }
                if last_widget_tick.elapsed() >= Duration::from_secs(1) {
                    last_widget_tick = Instant::now();
                    self.sync_shared_state(false);
                }
                std::thread::sleep(Duration::from_millis(40));
                continue;
            }

            // 3. Poll HID input reports (15ms timeout keeps CPU ~0% and GUI saves instant!)
            let poll_res = {
                let deck = self.deck.as_mut().unwrap();
                deck.poll_events(15)
            };

            match poll_res {
                Ok(events) => {
                    for ev in events {
                        self.handle_deck_event(ev);
                    }
                }
                Err(e) => {
                    eprintln!("[fastdeck] HID read error (device disconnected?): {e}");
                    self.deck = None;
                    self.sync_shared_state(true);
                    continue;
                }
            }

            if !self.sleeping {
                let now = Instant::now();
                let mut due = Vec::new();
                if let Some(keys) = self.active_keys() {
                    for key in keys {
                        let period = if let Some(provider) = key.widget.and_then(WidgetKind::provider) {
                            self.renderer.liquid_period(provider, key.usage)
                        } else if let Some(metric) = key.widget.and_then(WidgetKind::sys_metric) {
                            self.renderer
                                .sys_graph_period(metric, key.gpu.as_deref(), key.usage.fps)
                        } else if let Some(metric) = key.widget.and_then(WidgetKind::net_metric) {
                            self.renderer
                                .net_graph_period(metric, &key.net, key.usage.fps)
                        } else {
                            continue;
                        };
                        let deadline = next_frame.entry(key.index).or_insert(now);
                        if now >= *deadline {
                            *deadline = (*deadline + period).max(now + period / 2);
                            due.push(key.index);
                        }
                    }
                }
                for index in due {
                    self.render_single_key(index, false);
                }
            }

            // 4. Tick live widgets (Clock, Timer) and sync shared state every 1 second
            if last_widget_tick.elapsed() >= Duration::from_secs(1) {
                last_widget_tick = Instant::now();
                self.elgato_conflict = is_elgato_app_running();
                for t in self.timers.values_mut() {
                    if t.running {
                        t.elapsed_secs += 1;
                    }
                }
                if !self.sleeping {
                    self.refresh_live_widgets();
                }
                self.sync_shared_state(false);
            }

            // 5. Hot-reload fastdeck.toml if modified externally
            if last_config_check.elapsed() >= Duration::from_millis(500) {
                last_config_check = Instant::now();
                if let Ok(meta) = std::fs::metadata(&self.config_path) {
                    if let Ok(mtime) = meta.modified() {
                        if self.last_mtime.map(|old| mtime > old).unwrap_or(true) {
                            self.last_mtime = Some(mtime);
                            if let Ok(new_cfg) = DeckConfig::load_toml(&self.config_path) {
                                println!("[fastdeck] Hot-reloaded {}", self.config_path.display());
                                self.apply_new_config(new_cfg);
                            }
                        }
                    }
                }
            }
        }
    }

    fn try_connect(&mut self) {
        match StreamDeck::open_first() {
            Ok(deck) => {
                let serial = deck.get_serial_number().unwrap_or_default();
                let fw = deck.get_firmware_version().unwrap_or_default();
                println!(
                    "[fastdeck] Connected: {} (Serial: {}, FW: {}, {}x{} keys)",
                    deck.spec.name, serial, fw, deck.spec.cols, deck.spec.rows
                );
                let _ = deck.set_brightness(self.brightness);
                if self.config.sleep_timeout_secs > 0 {
                    let _ = deck.set_sleep_timeout_secs(self.config.sleep_timeout_secs);
                }
                self.deck = Some(deck);
                self.sleeping = false;
                self.render_all_keys();
                self.sync_shared_state(true);
            }
            Err(_) => {
                self.sync_shared_state(false);
            }
        }
    }

    fn handle_cmd(&mut self, cmd: EngineCmd) {
        match cmd {
            EngineCmd::ReloadConfig => match DeckConfig::load_toml(&self.config_path) {
                Ok(cfg) => {
                    self.last_mtime = std::fs::metadata(&self.config_path)
                        .and_then(|m| m.modified())
                        .ok();
                    self.apply_new_config(cfg);
                }
                Err(e) => eprintln!("[fastdeck] Reload failed: {e}"),
            },
            EngineCmd::UpdateConfig(cfg) => {
                if let Err(e) = cfg.save_toml(&self.config_path) {
                    eprintln!("[fastdeck] Failed saving config: {e}");
                } else {
                    self.last_mtime = std::fs::metadata(&self.config_path)
                        .and_then(|m| m.modified())
                        .ok();
                }
                self.apply_new_config(cfg);
            }
            EngineCmd::SetBrightness(pct) => {
                self.brightness = pct.min(100);
                self.config.brightness = self.brightness;
                self.sleeping = false;
                if let Some(ref deck) = self.deck {
                    let _ = deck.set_brightness(self.brightness);
                }
                self.sync_shared_state(true);
            }
            EngineCmd::SetSleepTimeout(secs) => {
                self.config.sleep_timeout_secs = secs;
                if let Some(ref deck) = self.deck {
                    let _ = deck.set_sleep_timeout_secs(secs);
                }
                let _ = self.config.save_toml(&self.config_path);
                self.last_mtime = std::fs::metadata(&self.config_path)
                    .and_then(|m| m.modified())
                    .ok();
                self.sync_shared_state(true);
            }
            EngineCmd::SetDefaultIconColor(color) => {
                self.config.icon_color = color;
                let _ = self.config.save_toml(&self.config_path);
                self.last_mtime = std::fs::metadata(&self.config_path)
                    .and_then(|m| m.modified())
                    .ok();
                self.renderer.clear_caches();
                self.render_all_keys();
                self.sync_shared_state(true);
            }
            EngineCmd::ToggleSleep => {
                self.toggle_sleep();
            }
            EngineCmd::SelectPage(idx) => {
                if idx < self.config.pages.len() {
                    self.active_dynamic_id = None;
                    self.dynamic_auto_active = false;
                    self.folder_stack.clear();
                    self.current_page_index = idx;
                    self.render_all_keys();
                    self.sync_shared_state(true);
                }
            }
            EngineCmd::OpenFolder(fid) => {
                if self
                    .config
                    .folders
                    .iter()
                    .any(|f| f.id.eq_ignore_ascii_case(&fid))
                {
                    self.active_dynamic_id = None;
                    self.dynamic_auto_active = false;
                    if self
                        .folder_stack
                        .last()
                        .map(|s| !s.eq_ignore_ascii_case(&fid))
                        .unwrap_or(true)
                    {
                        self.folder_stack.push(fid);
                    }
                    self.render_all_keys();
                    self.sync_shared_state(true);
                }
            }
            EngineCmd::SwitchFolder(fid) => {
                if self
                    .config
                    .folders
                    .iter()
                    .any(|f| f.id.eq_ignore_ascii_case(&fid))
                {
                    self.active_dynamic_id = None;
                    self.dynamic_auto_active = false;
                    self.folder_stack.clear();
                    self.folder_stack.push(fid);
                    self.render_all_keys();
                    self.sync_shared_state(true);
                }
            }
            EngineCmd::SelectDynamic(did) => {
                if self.config.dynamic_page_ref(&did).is_some() {
                    self.active_dynamic_id = Some(did);
                    self.dynamic_auto_active = false;
                    self.manual_dismissed_dynamic = None;
                    self.render_all_keys();
                    self.sync_shared_state(true);
                }
            }
            EngineCmd::ReturnFromDynamic => {
                if let Some(prev_id) = self.active_dynamic_id.take() {
                    self.manual_dismissed_dynamic = Some(prev_id);
                    self.dynamic_auto_active = false;
                    self.render_all_keys();
                    self.sync_shared_state(true);
                }
            }
            EngineCmd::ToggleLolDemo => {
                crate::lolmon::toggle_demo_mode();
                if !self.sleeping {
                    self.render_all_keys();
                }
                self.sync_shared_state(true);
            }
            EngineCmd::BackFolder => {
                if let Some(prev_id) = self.active_dynamic_id.take() {
                    self.manual_dismissed_dynamic = Some(prev_id);
                    self.dynamic_auto_active = false;
                    self.render_all_keys();
                    self.sync_shared_state(true);
                } else if self.folder_stack.pop().is_some() {
                    self.render_all_keys();
                    self.sync_shared_state(true);
                }
            }
            EngineCmd::SimulateKey(key_idx) => {
                self.handle_deck_event(DeckEvent::KeyDown(key_idx));
                self.handle_deck_event(DeckEvent::KeyUp(key_idx));
            }
            EngineCmd::ImportElgato => {
                let cols = self.deck.as_ref().map(|d| d.spec.cols).unwrap_or(5);
                if let Some(dir) = default_elgato_profiles_dir() {
                    match import_from_elgato(&dir, cols) {
                        Ok(cfg) => {
                            let _ = cfg.save_toml(&self.config_path);
                            self.last_mtime = std::fs::metadata(&self.config_path)
                                .and_then(|m| m.modified())
                                .ok();
                            self.apply_new_config(cfg);
                        }
                        Err(e) => eprintln!("[fastdeck] Elgato import failed: {e}"),
                    }
                }
            }
            EngineCmd::ForceRefresh => {
                self.elgato_conflict = is_elgato_app_running();
                self.renderer.clear_caches();
                if !self.sleeping {
                    self.render_all_keys();
                }
                self.sync_shared_state(true);
            }
            EngineCmd::Quit => {
                self.running.store(false, Ordering::Relaxed);
            }
        }
    }

    fn apply_new_config(&mut self, cfg: DeckConfig) {
        self.brightness = cfg.brightness;
        self.config = cfg;
        if self.config.pages.is_empty() {
            self.config.pages.push(PageConfig {
                id: "page-1".into(),
                name: "Page 1".into(),
                keys: Vec::new(),
            });
        }
        if self.current_page_index >= self.config.pages.len() {
            self.current_page_index = 0;
        }
        self.folder_stack.retain(|fid| {
            self.config
                .folders
                .iter()
                .any(|f| f.id.eq_ignore_ascii_case(fid))
        });
        if let Some(ref did) = self.active_dynamic_id {
            if self.config.dynamic_page_ref(did).is_none() {
                self.active_dynamic_id = None;
                self.dynamic_auto_active = false;
            }
        }
        self.renderer.clear_caches();
        if let Some(ref deck) = self.deck {
            let _ = deck.set_brightness(self.brightness);
            let _ = deck.set_sleep_timeout_secs(self.config.sleep_timeout_secs);
        }
        if !self.sleeping {
            self.render_all_keys();
        }
        self.sync_shared_state(true);
    }

    fn poll_dynamic_app_context(&mut self) {
        let my_pid = std::process::id();
        let fg = get_foreground_app();
        let fg_is_self = fg.as_ref().is_some_and(|f| f.pid == my_pid);

        let needs_running_scan = self
            .config
            .dynamic_pages
            .iter()
            .any(|d| d.enabled && d.match_mode == DynamicMatchMode::Running)
            || self
                .config
                .dynamic_pages
                .iter()
                .any(|d| d.preset.as_deref() == Some("discord"));

        if needs_running_scan && self.last_proc_scan.elapsed() >= Duration::from_secs(1) {
            self.last_proc_scan = Instant::now();
            self.running_procs_cache = list_running_process_names();
        }

        let fg_exe_lower = fg.as_ref().map(|f| f.exe_name.to_ascii_lowercase());
        let fg_title_lower = fg.as_ref().map(|f| f.window_title.to_ascii_lowercase());

        // Update Discord presence
        let discord_focused = fg_exe_lower.as_deref().is_some_and(|e| {
            e == "discord.exe" || e == "discordptb.exe" || e == "discordcanary.exe"
        });
        let discord_running = discord_focused
            || self.running_procs_cache.iter().any(|p| {
                p == "discord.exe" || p == "discordptb.exe" || p == "discordcanary.exe"
            });
        crate::discord::update_presence(
            discord_running,
            discord_focused,
            fg.as_ref().filter(|_| discord_focused).map(|f| f.window_title.as_str()),
        );

        // Keep League Live Client polling active whenever League of Legends is running
        if self
            .running_procs_cache
            .iter()
            .any(|p| p == "league of legends.exe")
        {
            crate::lolmon::mark_needed();
        }

        // Do not hijack the page while the user is interacting with FastDeck's own GUI window
        if fg_is_self {
            return;
        }

        if let Some(ref f) = fg {
            self.foreground_process = f.exe_name.clone();
        }

        let matched_id = self
            .config
            .find_matching_dynamic_page(
                fg_exe_lower.as_deref(),
                fg_title_lower.as_deref(),
                &self.running_procs_cache,
            )
            .map(|d| d.id.clone());

        let detected_changed = self.detected_dynamic_id != matched_id;
        self.detected_dynamic_id = matched_id.clone();

        let mut switched = false;
        if let Some(ref mid) = matched_id {
            let dismissed = self
                .manual_dismissed_dynamic
                .as_deref()
                .is_some_and(|d| d.eq_ignore_ascii_case(mid));
            if !dismissed
                && self
                    .active_dynamic_id
                    .as_deref()
                    .map(|cur| !cur.eq_ignore_ascii_case(mid))
                    .unwrap_or(true)
            {
                self.active_dynamic_id = Some(mid.clone());
                self.dynamic_auto_active = true;
                switched = true;
            }
        } else {
            self.manual_dismissed_dynamic = None;
            if self.dynamic_auto_active && self.active_dynamic_id.is_some() {
                self.active_dynamic_id = None;
                self.dynamic_auto_active = false;
                switched = true;
            }
        }

        if switched {
            if !self.sleeping {
                self.render_all_keys();
            }
            self.sync_shared_state(true);
        } else if detected_changed {
            self.sync_shared_state(false);
        }
    }

    fn active_keys(&self) -> Option<&[KeyConfig]> {
        if let Some(ref did) = self.active_dynamic_id {
            if let Some(dp) = self.config.dynamic_page_ref(did) {
                return Some(dp.keys.as_slice());
            }
        }
        if let Some(fid) = self.folder_stack.last() {
            self.config
                .folders
                .iter()
                .find(|f| f.id.eq_ignore_ascii_case(fid))
                .map(|f| f.keys.as_slice())
        } else {
            self.config
                .pages
                .get(self.current_page_index)
                .map(|p| p.keys.as_slice())
        }
    }

    fn find_key(&self, key_index: usize) -> Option<KeyConfig> {
        self.active_keys()?
            .iter()
            .find(|k| k.index == key_index)
            .cloned()
    }

    fn handle_deck_event(&mut self, event: DeckEvent) {
        match event {
            DeckEvent::KeyDown(idx) => {
                if self.sleeping {
                    self.sleeping = false;
                    if let Some(ref deck) = self.deck {
                        let _ = deck.set_brightness(self.brightness);
                    }
                    self.render_all_keys();
                    self.sync_shared_state(true);
                    return;
                }

                self.render_single_key(idx, true);

                let Some(kc) = self.find_key(idx) else {
                    return;
                };

                if kc.widget == Some(WidgetKind::Timer) {
                    let entry = self.timers.entry(idx).or_insert(TimerState {
                        running: false,
                        elapsed_secs: 0,
                    });
                    entry.running = !entry.running;
                    self.render_single_key(idx, false);
                    self.sync_shared_state(false);
                    return;
                }

                // Interactive League of Legends champion ultimate timer toggle on press
                if let Some((is_enemy, slot)) = kc.widget.and_then(WidgetKind::lol_player_slot) {
                    crate::lolmon::toggle_ult_timer(is_enemy, slot);
                    self.refresh_live_widgets();
                    self.sync_shared_state(false);
                }

                // Interactive Discord live widget state toggle on press (in addition to configured hotkey)
                if let Some(kind) = kc.widget.filter(|w| w.is_discord()) {
                    if crate::discord::handle_widget_press(kind) {
                        self.refresh_live_widgets();
                        self.sync_shared_state(false);
                    }
                }

                let effect = execute_action(&kc.action);
                if matches!(
                    effect,
                    DeckEffect::OpenFolder(_)
                        | DeckEffect::Back
                        | DeckEffect::NextPage
                        | DeckEffect::PrevPage
                        | DeckEffect::GotoPage(_)
                        | DeckEffect::Sleep
                        | DeckEffect::ToggleDynamic
                ) {
                    self.suppress_next_keyup = Some(idx);
                }
                self.apply_effect(effect);
            }
            DeckEvent::KeyUp(idx) => {
                if self.suppress_next_keyup == Some(idx) {
                    self.suppress_next_keyup = None;
                    return;
                }
                if !self.sleeping {
                    self.render_single_key(idx, false);
                }
            }
        }
    }

    fn apply_effect(&mut self, effect: DeckEffect) {
        match effect {
            DeckEffect::None => {}
            DeckEffect::OpenFolder(fid) => {
                if self
                    .config
                    .folders
                    .iter()
                    .any(|f| f.id.eq_ignore_ascii_case(&fid))
                {
                    self.active_dynamic_id = None;
                    self.dynamic_auto_active = false;
                    self.folder_stack.push(fid);
                    self.render_all_keys();
                    self.sync_shared_state(true);
                }
            }
            DeckEffect::Back => {
                if let Some(prev_id) = self.active_dynamic_id.take() {
                    self.manual_dismissed_dynamic = Some(prev_id);
                    self.dynamic_auto_active = false;
                    self.render_all_keys();
                    self.sync_shared_state(true);
                } else if self.folder_stack.pop().is_some() {
                    self.render_all_keys();
                    self.sync_shared_state(true);
                }
            }
            DeckEffect::NextPage => {
                if !self.config.pages.is_empty() {
                    self.active_dynamic_id = None;
                    self.dynamic_auto_active = false;
                    self.folder_stack.clear();
                    self.current_page_index = (self.current_page_index + 1) % self.config.pages.len();
                    self.render_all_keys();
                    self.sync_shared_state(true);
                }
            }
            DeckEffect::PrevPage => {
                if !self.config.pages.is_empty() {
                    self.active_dynamic_id = None;
                    self.dynamic_auto_active = false;
                    self.folder_stack.clear();
                    self.current_page_index = if self.current_page_index == 0 {
                        self.config.pages.len() - 1
                    } else {
                        self.current_page_index - 1
                    };
                    self.render_all_keys();
                    self.sync_shared_state(true);
                }
            }
            DeckEffect::GotoPage(idx) => {
                if idx < self.config.pages.len() {
                    self.active_dynamic_id = None;
                    self.dynamic_auto_active = false;
                    self.folder_stack.clear();
                    self.current_page_index = idx;
                    self.render_all_keys();
                    self.sync_shared_state(true);
                }
            }
            DeckEffect::Brightness(op) => {
                self.brightness = match op {
                    BrightnessOp::Increase => self.brightness.saturating_add(15).min(100),
                    BrightnessOp::Decrease => self.brightness.saturating_sub(15).max(5),
                    BrightnessOp::Set(v) => v.min(100),
                    BrightnessOp::Cycle => match self.brightness {
                        0..=25 => 50,
                        26..=55 => 80,
                        56..=85 => 100,
                        _ => 20,
                    },
                };
                if let Some(ref deck) = self.deck {
                    let _ = deck.set_brightness(self.brightness);
                }
                self.sync_shared_state(true);
            }
            DeckEffect::Sleep => {
                self.toggle_sleep();
            }
            DeckEffect::ToggleDynamic => {
                self.toggle_dynamic_screen();
            }
        }
    }

    fn toggle_dynamic_screen(&mut self) {
        self.running_procs_cache = list_running_process_names();
        self.last_proc_scan = Instant::now();

        let fg = get_foreground_app();
        let fg_exe_lower = fg.as_ref().map(|f| f.exe_name.to_ascii_lowercase());
        let fg_title_lower = fg.as_ref().map(|f| f.window_title.to_ascii_lowercase());

        let mut candidates = self.config.active_dynamic_candidates(
            fg_exe_lower.as_deref(),
            fg_title_lower.as_deref(),
            &self.running_procs_cache,
        );

        // If no matched app is currently running, fall back to all enabled dynamic pages
        if candidates.is_empty() {
            let mut all: Vec<(i32, usize, String)> = self
                .config
                .dynamic_pages
                .iter()
                .enumerate()
                .filter(|(_, d)| d.enabled)
                .map(|(i, d)| (d.priority, i, d.id.clone()))
                .collect();
            all.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            candidates = all.into_iter().map(|(_, _, id)| id).collect();
        }

        if candidates.is_empty() {
            return;
        }

        match self.active_dynamic_id.clone() {
            None => {
                // Re-enter the dynamic screen we left (if still active), otherwise top active dynamic page
                let target = self
                    .manual_dismissed_dynamic
                    .as_ref()
                    .filter(|d| candidates.iter().any(|c| c.eq_ignore_ascii_case(d)))
                    .cloned()
                    .unwrap_or_else(|| candidates[0].clone());
                self.active_dynamic_id = Some(target);
                self.manual_dismissed_dynamic = None;
                self.dynamic_auto_active = false;
            }
            Some(cur) => {
                if candidates.len() >= 2 {
                    let next = if let Some(pos) =
                        candidates.iter().position(|c| c.eq_ignore_ascii_case(&cur))
                    {
                        candidates[(pos + 1) % candidates.len()].clone()
                    } else {
                        candidates[0].clone()
                    };
                    let suppressed = self
                        .detected_dynamic_id
                        .as_ref()
                        .filter(|det| !det.eq_ignore_ascii_case(&next))
                        .cloned();
                    self.active_dynamic_id = Some(next);
                    self.manual_dismissed_dynamic = suppressed;
                    self.dynamic_auto_active = false;
                } else if cur.eq_ignore_ascii_case(&candidates[0]) {
                    self.active_dynamic_id = None;
                    self.manual_dismissed_dynamic = Some(cur);
                    self.dynamic_auto_active = false;
                } else {
                    self.active_dynamic_id = Some(candidates[0].clone());
                    self.manual_dismissed_dynamic = None;
                    self.dynamic_auto_active = false;
                }
            }
        }

        if !self.sleeping {
            self.render_all_keys();
        }
        self.sync_shared_state(true);
    }

    fn toggle_sleep(&mut self) {
        self.sleeping = !self.sleeping;
        if let Some(ref deck) = self.deck {
            if self.sleeping {
                let _ = deck.set_brightness(0);
            } else {
                let _ = deck.set_brightness(self.brightness);
                self.render_all_keys();
            }
        }
        self.sync_shared_state(true);
    }

    fn render_all_keys(&mut self) {
        let Some(spec) = self.deck.as_ref().map(|d| d.spec) else {
            return;
        };
        let count = spec.key_count();
        for idx in 0..count {
            self.render_single_key(idx, false);
        }
    }

    fn refresh_live_widgets(&mut self) {
        let Some(keys) = self.active_keys().map(|k| k.to_vec()) else {
            return;
        };
        for kc in keys {
            if kc.widget.is_some_and(|kind| {
                kind.provider().is_none()
                    && kind.sys_metric().is_none()
                    && kind.net_metric().is_none()
            }) {
                self.render_single_key(kc.index, false);
            }
        }
    }

    fn render_single_key(&mut self, key_index: usize, pressed: bool) {
        let Some(spec) = self.deck.as_ref().map(|d| d.spec) else {
            return;
        };
        if key_index >= spec.key_count() {
            return;
        }
        let bytes = match self.find_key(key_index) {
            Some(kc) => self.encode_key(&kc, pressed, spec),
            None => self.renderer.blank_encoded(spec),
        };
        if let Some(ref deck) = self.deck {
            if let Err(e) = deck.write_key_image(key_index, &bytes) {
                eprintln!("[fastdeck] write_key_image({key_index}) error: {e}");
            }
        }
    }

    fn encode_key(&mut self, kc: &KeyConfig, pressed: bool, spec: DeviceSpec) -> Vec<u8> {
        let bg = kc
            .bg
            .as_deref()
            .map(|s| parse_hex_color(s, [16, 20, 30]))
            .unwrap_or([16, 20, 30]);

        match kc.widget {
            Some(WidgetKind::Clock) => {
                let (t, sub) = local_clock_strings();
                self.renderer
                    .render_clock_encoded(&t, &sub, bg, [95, 200, 255], spec)
            }
            Some(WidgetKind::Cpu | WidgetKind::Gpu | WidgetKind::Ram) => {
                let metric = kc.widget.unwrap().sys_metric().unwrap();
                let image = self.renderer.sys_graph(
                    metric,
                    kc.gpu.as_deref(),
                    kc.usage.icon_scale,
                    spec.key_width,
                    spec.key_height,
                );
                crate::render::encode_for_device(image, spec)
            }
            Some(WidgetKind::Ping | WidgetKind::Download | WidgetKind::Upload) => {
                let metric = kc.widget.unwrap().net_metric().unwrap();
                let image = self.renderer.net_graph(
                    metric,
                    &kc.net,
                    kc.usage.icon_scale,
                    spec.key_width,
                    spec.key_height,
                );
                crate::render::encode_for_device(image, spec)
            }
            Some(WidgetKind::Timer) => {
                let st = self.timers.get(&kc.index);
                let secs = st.map(|s| s.elapsed_secs).unwrap_or(0);
                let running = st.map(|s| s.running).unwrap_or(false);
                let t = format!("{:02}:{:02}", secs / 60, secs % 60);
                let sub = if running { "RUNNING" } else { "TAP" };
                let accent = if running { [90, 235, 140] } else { [245, 185, 70] };
                self.renderer.render_clock_encoded(&t, sub, bg, accent, spec)
            }
            Some(kind) if kind.is_discord() || kind.is_lol() => {
                let default_icon_color = self.config.default_icon_rgb();
                let image = crate::dynamic_render::render_dynamic_widget(
                    kind,
                    kc.title.as_deref(),
                    bg,
                    kc.resolved_icon_rgb(default_icon_color),
                    spec.key_width,
                    spec.key_height,
                );
                crate::render::encode_for_device(image, spec)
            }
            Some(kind) => {
                let image = self.renderer.liquid(
                    kind.provider().unwrap(), kc.usage, spec.key_width, spec.key_height,
                );
                crate::render::encode_for_device(image, spec)
            }
            None => {
                let tile = kc.to_tile_spec(pressed, self.config.default_icon_rgb());
                self.renderer.render_tile_encoded(&tile, spec)
            }
        }
    }

    fn sync_shared_state(&mut self, bump_rev: bool) {
        if bump_rev {
            self.revision = self.revision.wrapping_add(1);
        }
        let device = if let Some(ref deck) = self.deck {
            DeviceStatus {
                connected: true,
                name: deck.spec.name.to_string(),
                model_code: deck.spec.model_code.to_string(),
                serial: deck.get_serial_number().unwrap_or_default(),
                firmware: deck.get_firmware_version().unwrap_or_default(),
                cols: deck.spec.cols,
                rows: deck.spec.rows,
                key_width: deck.spec.key_width,
                key_height: deck.spec.key_height,
            }
        } else {
            DeviceStatus::default()
        };

        let timers_snap: HashMap<usize, (u64, bool)> = self
            .timers
            .iter()
            .map(|(&k, v)| (k, (v.elapsed_secs, v.running)))
            .collect();

        let sys = sysmon::shared_snapshot();
        let net = netmon::shared_snapshot();
        let lol_connected = crate::lolmon::is_live_connected() || crate::lolmon::is_demo_mode();
        let lol_demo_mode = crate::lolmon::is_demo_mode();
        if let Ok(mut guard) = self.shared.lock() {
            guard.revision = self.revision;
            guard.device = device;
            guard.config = self.config.clone();
            guard.current_page_index = self.current_page_index;
            guard.folder_stack = self.folder_stack.clone();
            guard.active_dynamic_id = self.active_dynamic_id.clone();
            guard.dynamic_auto_active = self.dynamic_auto_active;
            guard.detected_dynamic_id = self.detected_dynamic_id.clone();
            guard.foreground_process = self.foreground_process.clone();
            guard.lol_connected = lol_connected;
            guard.lol_demo_mode = lol_demo_mode;
            guard.brightness = self.brightness;
            guard.sleeping = self.sleeping;
            guard.elgato_conflict = self.elgato_conflict;
            guard.ram_mb = current_process_working_set_mb();
            guard.uptime_secs = self.started_at.elapsed().as_secs();
            guard.cpu_pct = sys.cpu_pct.unwrap_or(0.0);
            guard.cpu_history = sys.cpu_history;
            guard.sys_ram_pct = sys.ram_pct.unwrap_or(0.0);
            guard.sys_ram_history = sys.ram_history;
            guard.gpus = sys.gpus;
            guard.net_adapters = net.adapters;
            guard.timers = timers_snap;
        }
    }
}
