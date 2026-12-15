#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod app_scan;
mod config;
mod discord;
mod dynamic_render;
mod elgato_import;
mod engine;
mod favicon;
mod gui;
mod hid;
mod lolmon;
mod marketplace;
mod netmon;
mod profiles;
mod protocol;
mod render;
mod sysmon;
mod tray;
mod ui_icons;
mod updater;
mod usage;
mod webui;
mod win_dialogs;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Instant;

use config::DeckConfig;
use elgato_import::{default_elgato_profiles_dir, import_from_elgato};
use engine::{DeviceStatus, Engine, SharedState};
use protocol::{ELGATO_VID, StreamDeck};
use render::Renderer;
use sysmon::current_process_working_set_mb;

fn attach_parent_console_if_cli() {
    #[cfg(not(debug_assertions))]
    unsafe {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Handle seamless post-update handoff before acquiring the single-instance lock
    if let Some(pid_str) = parse_flag(&args, "--post-update") {
        if let Ok(old_pid) = pid_str.parse::<u32>() {
            updater::wait_for_old_process(old_pid);
        }
    } else {
        updater::cleanup_old_exe();
    }

    let first = args.get(1).map(|s| s.as_str()).unwrap_or("gui");
    let rest: &[String] = if args.len() > 2 { &args[2..] } else { &[] };

    match first {
        "claude-statusline" => {
            if let Some(line) = usage::capture_claude() {
                println!("{line}");
            }
        }
        "gui" => cmd_gui(rest),
        "ui-preview" => cmd_ui_preview(rest),
        "--minimized" | "--config" | "--no-tray" | "--no-web" | "--post-update" => {
            cmd_gui(&args[1..])
        }
        "check-update" => {
            attach_parent_console_if_cli();
            cmd_check_update();
        }
        "run" | "daemon" => {
            if args.iter().any(|a| a == "--headless") || first == "daemon" {
                attach_parent_console_if_cli();
                cmd_daemon(rest);
            } else {
                cmd_gui(rest);
            }
        }
        "marketplace" => {
            if rest.first().map(String::as_str) == Some("install") {
                attach_parent_console_if_cli();
                cmd_marketplace_install(&rest[1..]);
            } else if let Err(e) = marketplace::run_window() {
                win_dialogs::show_error("FastDeck Marketplace", &e);
            }
        }
        "probe" => {
            attach_parent_console_if_cli();
            cmd_probe();
        }
        "import-elgato" => {
            attach_parent_console_if_cli();
            cmd_import_elgato(rest);
        }
        "brightness" => {
            attach_parent_console_if_cli();
            cmd_brightness(rest);
        }
        "reset" => {
            attach_parent_console_if_cli();
            cmd_reset();
        }
        "bench" => {
            attach_parent_console_if_cli();
            cmd_bench(rest);
        }
        "-h" | "--help" | "help" => {
            attach_parent_console_if_cli();
            print_help();
        }
        other => {
            attach_parent_console_if_cli();
            eprintln!("Unknown command: {other}\n");
            print_help();
            std::process::exit(1);
        }
    }
}

fn print_help() {
    println!(
        "FastDeck — Ultra-lightweight native Rust desktop app for Elgato Stream Deck\n\
         \n\
         USAGE:\n\
           fastdeck [COMMAND] [OPTIONS]\n\
         \n\
         COMMANDS:\n\
           (default) / gui [--config <path>] [--minimized] [--no-tray] [--no-web]\n\
                                                          Launch native desktop configurator + HID engine\n\
           daemon [--config <path>] [--no-tray] [--no-web]\n\
                                                          Run headless background daemon (no GUI window)\n\
           probe                                          Probe USB HID descriptors & feature reports\n\
           import-elgato [--out <path>]                   Convert Elgato ProfilesV3 to fastdeck.toml\n\
           marketplace                                    Browse the Elgato Marketplace and install items\n\
           marketplace install <file>...                  Install .streamDeckIconPack/Profile/Plugin files\n\
           brightness <0-100>                             Set hardware LCD brightness\n\
           reset                                          Reset display to boot logo\n\
           bench [--write-hw]                             Benchmark render/HID latency & RAM usage\n"
    );
}

fn resolve_config_path(args: &[String]) -> PathBuf {
    if let Some(p) = parse_flag(args, "--config") {
        return PathBuf::from(p);
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("FastDeck").join("fastdeck.toml");
    }
    PathBuf::from("fastdeck.toml")
}

fn make_shared_state(config_path: &PathBuf, cfg: &DeckConfig) -> Arc<Mutex<SharedState>> {
    Arc::new(Mutex::new(SharedState {
        revision: 1,
        device: DeviceStatus::default(),
        config: cfg.clone(),
        config_path: config_path.to_string_lossy().into_owned(),
        current_page_index: 0,
        folder_stack: Vec::new(),
        active_dynamic_id: None,
        dynamic_auto_active: false,
        detected_dynamic_id: None,
        foreground_process: String::new(),
        lol_connected: false,
        lol_demo_mode: false,
        brightness: cfg.brightness,
        sleeping: false,
        elgato_conflict: win_dialogs::is_elgato_app_running(),
        ram_mb: current_process_working_set_mb(),
        uptime_secs: 0,
        cpu_pct: 0.0,
        cpu_history: vec![0.0; 24],
        sys_ram_pct: 0.0,
        sys_ram_history: vec![0.0; 24],
        gpus: sysmon::shared_snapshot().gpus,
        net_adapters: netmon::shared_snapshot().adapters,
        timers: HashMap::new(),
    }))
}

/// Opens the desktop UI for design review without the instance lock, USB
/// engine, tray or web server, so it can run beside a live FastDeck. Reads a
/// copy of the config (pass `--config`) and never touches the hardware.
/// `FASTDECK_VIEW=decks|devices|plugins|settings` picks the first view.
fn cmd_ui_preview(args: &[String]) {
    let config_path = resolve_config_path(args);
    let cfg = load_or_create_config(&config_path);
    let running = Arc::new(AtomicBool::new(true));
    let (tx, _rx) = mpsc::channel();
    let shared = make_shared_state(&config_path, &cfg);
    if let Err(e) = gui::run_desktop_app(
        shared,
        tx,
        running,
        Arc::new(AtomicBool::new(false)),
        Arc::new(Mutex::new(None)),
        false,
    ) {
        eprintln!("[fastdeck] Desktop GUI error: {e}");
    }
}

fn cmd_gui(args: &[String]) {
    let Some(_instance_guard) = win_dialogs::acquire_single_instance() else {
        // Another FastDeck instance is already running and has been brought to front.
        return;
    };

    let config_path = resolve_config_path(args);
    let no_tray = args.iter().any(|a| a == "--no-tray");
    let no_web = args.iter().any(|a| a == "--no-web");
    let start_minimized = args.iter().any(|a| a == "--minimized");

    let cfg = load_or_create_config(&config_path);
    let web_port = cfg.web_port;
    let running = Arc::new(AtomicBool::new(true));
    let show_window_flag = Arc::new(AtomicBool::new(false));
    let egui_ctx_slot = Arc::new(Mutex::new(None));
    let (tx, rx) = mpsc::channel();
    let shared = make_shared_state(&config_path, &cfg);

    if !no_web {
        let _ = webui::spawn_web_server(
            web_port,
            Arc::clone(&shared),
            tx.clone(),
            Arc::clone(&running),
        );
    }

    if !no_tray {
        let url = format!("http://127.0.0.1:{web_port}");
        let _ = tray::spawn_tray(
            tx.clone(),
            url,
            config_path.clone(),
            Arc::clone(&running),
            Some(Arc::clone(&show_window_flag)),
            Some(Arc::clone(&egui_ctx_slot)),
        );
    }

    // Run USB HID Engine on background thread while eframe/egui runs on the main UI thread
    let eng_path = config_path.clone();
    let eng_cfg = cfg;
    let eng_shared = Arc::clone(&shared);
    let eng_running = Arc::clone(&running);
    let eng_handle = thread::spawn(move || {
        let mut engine = Engine::new(eng_path, eng_cfg, eng_shared, eng_running);
        engine.run(rx);
    });

    if let Err(e) = gui::run_desktop_app(
        shared,
        tx.clone(),
        Arc::clone(&running),
        show_window_flag,
        egui_ctx_slot,
        start_minimized,
    ) {
        let msg = format!("[fastdeck] Desktop GUI error: {e}\n");
        let _ = std::fs::write("fastdeck_gui_error.log", &msg);
        eprintln!("{msg}");
    }

    running.store(false, Ordering::SeqCst);
    let _ = tx.send(engine::EngineCmd::Quit);
    let _ = eng_handle.join();
}

fn cmd_daemon(args: &[String]) {
    let Some(_instance_guard) = win_dialogs::acquire_single_instance() else {
        println!("[fastdeck] Another FastDeck instance is already running.");
        return;
    };

    let config_path = resolve_config_path(args);
    let no_tray = args.iter().any(|a| a == "--no-tray");
    let no_web = args.iter().any(|a| a == "--no-web");

    let cfg = load_or_create_config(&config_path);
    let web_port = cfg.web_port;
    let running = Arc::new(AtomicBool::new(true));
    let (tx, rx) = mpsc::channel();
    let shared = make_shared_state(&config_path, &cfg);

    if !no_web {
        let _ = webui::spawn_web_server(
            web_port,
            Arc::clone(&shared),
            tx.clone(),
            Arc::clone(&running),
        );
    }

    if !no_tray {
        let url = format!("http://127.0.0.1:{web_port}");
        let _ = tray::spawn_tray(
            tx.clone(),
            url,
            config_path.clone(),
            Arc::clone(&running),
            None,
            None,
        );
    }

    println!(
        "[fastdeck] Headless daemon running with {} ({:.2} MB RAM).",
        config_path.display(),
        current_process_working_set_mb()
    );

    let mut engine = Engine::new(config_path, cfg, shared, running);
    engine.run(rx);
}

fn cmd_check_update() {
    println!("Current version: v{}", updater::CURRENT_VERSION);
    match updater::check_latest_release() {
        Ok(Some(info)) => {
            if updater::is_newer_version(&info.version, updater::CURRENT_VERSION) {
                println!(
                    "Update available: v{} ({}) — {}",
                    info.version, info.tag, info.download_url
                );
            } else {
                println!("Up to date (latest GitHub Release: v{}).", info.version);
            }
        }
        Ok(None) => println!("No GitHub Releases published yet for {}/{}.", updater::REPO_OWNER, updater::REPO_NAME),
        Err(e) => {
            eprintln!("Update check failed: {e}");
            std::process::exit(1);
        }
    }
}

fn cmd_probe() {
    println!(
        "=== Enumerating Elgato USB HID devices (VID 0x{:04X}) ===",
        ELGATO_VID
    );
    match hid::enumerate_hid(Some(ELGATO_VID)) {
        Ok(devs) => {
            if devs.is_empty() {
                println!("No Elgato HID devices found.");
                return;
            }
            for (i, d) in devs.iter().enumerate() {
                println!(
                    "[{}] {} — {} (VID: 0x{:04X}, PID: 0x{:04X}, Ver: 0x{:04X})",
                    i, d.manufacturer, d.product, d.vendor_id, d.product_id, d.version_number
                );
                println!("    Path:       {}", d.path);
                println!("    Serial:     {}", d.serial_number);
                println!(
                    "    UsagePage:  0x{:04X}, Usage: 0x{:04X}",
                    d.usage_page, d.usage
                );
                println!(
                    "    ReportLens: Input={}B, Output={}B, Feature={}B",
                    d.input_report_len, d.output_report_len, d.feature_report_len
                );
            }
        }
        Err(e) => {
            eprintln!("HID enumeration failed: {e}");
            return;
        }
    }

    println!("\n=== Probing first supported Stream Deck ===");
    match StreamDeck::open_first() {
        Ok(deck) => {
            println!(
                "Opened: {} ({}) [{}x{} keys, {}x{}px {:?}]",
                deck.spec.name,
                deck.spec.model_code,
                deck.spec.cols,
                deck.spec.rows,
                deck.spec.key_width,
                deck.spec.key_height,
                deck.spec.image_format
            );
            println!("  HID Info:       {}", deck.info().path);
            if let Ok(bl) = deck.get_bootloader_version() {
                println!("  Bootloader 0x04: {}", bl);
            }
            if let Ok(fw) = deck.get_firmware_version() {
                println!("  Firmware   0x05: {}", fw);
            }
            if let Ok(sn) = deck.get_serial_number() {
                println!("  Serial     0x06: {}", sn);
            }
            if let Ok(u) = deck.get_unit_info() {
                println!(
                    "  UnitInfo   0x08: {} rows x {} cols, key={}x{}px, LCD={}x{}px",
                    u.rows, u.cols, u.key_width, u.key_height, u.lcd_width, u.lcd_height
                );
            }
            if let Ok(t) = deck.get_sleep_timeout_secs() {
                println!("  SleepTime  0x0A: {}s", t);
            }
            println!("\nRaw Feature Reports:");
            for id in [0x04u8, 0x05, 0x06, 0x07, 0x08, 0x0A] {
                if let Ok(buf) = deck.raw_feature_report(id) {
                    let hex: Vec<String> = buf.iter().map(|b| format!("{:02X}", b)).collect();
                    println!("  0x{:02X} ({}B): {}", id, buf.len(), hex.join(" "));
                }
            }
        }
        Err(e) => eprintln!("Failed to open Stream Deck: {e}"),
    }
}

fn cmd_import_elgato(args: &[String]) {
    let out_path = parse_flag(args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("fastdeck.toml"));

    let Some(dir) = default_elgato_profiles_dir() else {
        eprintln!("Could not locate %APPDATA%\\Elgato\\StreamDeck\\ProfilesV3");
        std::process::exit(1);
    };

    let cols = StreamDeck::open_first().map(|d| d.spec.cols).unwrap_or(5);
    match import_from_elgato(&dir, cols) {
        Ok(cfg) => {
            if let Err(e) = cfg.save_toml(&out_path) {
                eprintln!("Failed to save {}: {e}", out_path.display());
                std::process::exit(1);
            }
            println!(
                "Imported {} page(s) and {} folder(s) from {} -> {}",
                cfg.pages.len(),
                cfg.folders.len(),
                dir.display(),
                out_path.display()
            );
        }
        Err(e) => {
            eprintln!("Import failed: {e}");
            std::process::exit(1);
        }
    }
}

fn cmd_marketplace_install(files: &[String]) {
    if files.is_empty() {
        eprintln!("Usage: fastdeck marketplace install <file>...");
        std::process::exit(1);
    }
    let mut failed = false;
    for file in files {
        match marketplace::install_file(std::path::Path::new(file)) {
            Ok(items) => {
                for item in items {
                    println!("Installed {} ({:?}) -> {}", item.name, item.kind, item.path.display());
                }
            }
            Err(e) => {
                eprintln!("{file}: {e}");
                failed = true;
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
}

fn cmd_brightness(args: &[String]) {
    let pct: u8 = args
        .first()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            eprintln!("Usage: fastdeck brightness <0-100>");
            std::process::exit(1);
        });
    match StreamDeck::open_first() {
        Ok(deck) => {
            if let Err(e) = deck.set_brightness(pct) {
                eprintln!("Failed to set brightness: {e}");
                std::process::exit(1);
            }
            println!("Set {} brightness to {}%", deck.spec.name, pct.min(100));
        }
        Err(e) => {
            eprintln!("Failed to open Stream Deck: {e}");
            std::process::exit(1);
        }
    }
}

fn cmd_reset() {
    match StreamDeck::open_first() {
        Ok(deck) => {
            if let Err(e) = deck.reset() {
                eprintln!("Failed to reset device: {e}");
                std::process::exit(1);
            }
            println!("Reset {} display.", deck.spec.name);
        }
        Err(e) => {
            eprintln!("Failed to open Stream Deck: {e}");
            std::process::exit(1);
        }
    }
}

fn cmd_bench(args: &[String]) {
    let write_hw = args.iter().any(|a| a == "--write-hw");
    let t0 = Instant::now();
    let cfg = load_or_create_config(&resolve_config_path(args));
    let mut renderer = Renderer::new();
    let deck = StreamDeck::open_first().ok();
    let spec = deck
        .as_ref()
        .map(|d| d.spec)
        .unwrap_or_else(|| protocol::DeviceSpec::from_pid(0x00A5).unwrap());

    let startup_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let page = &cfg.pages[0];
    let default_icon_color = cfg.default_icon_rgb();
    let t_cold = Instant::now();
    let mut payloads: Vec<(usize, Vec<u8>)> = Vec::with_capacity(spec.key_count());
    for i in 0..spec.key_count() {
        let bytes = if let Some(kc) = page.keys.iter().find(|k| k.index == i) {
            renderer.render_tile_encoded(&kc.to_tile_spec(false, default_icon_color), spec)
        } else {
            renderer.blank_encoded(spec)
        };
        payloads.push((i, bytes));
    }
    let cold_ms = t_cold.elapsed().as_secs_f64() * 1000.0;

    let t_warm = Instant::now();
    for i in 0..spec.key_count() {
        let _ = if let Some(kc) = page.keys.iter().find(|k| k.index == i) {
            renderer.render_tile_encoded(&kc.to_tile_spec(false, default_icon_color), spec)
        } else {
            renderer.blank_encoded(spec)
        };
    }
    let warm_ms = t_warm.elapsed().as_secs_f64() * 1000.0;

    let avg_kb = payloads.iter().map(|(_, b)| b.len()).sum::<usize>() as f64
        / payloads.len().max(1) as f64
        / 1024.0;

    println!("=== FastDeck Benchmark ===");
    println!("  Startup + Config Load:       {:.2} ms", startup_ms);
    println!(
        "  Cold Render ({} keys):       {:.2} ms ({:.2} ms/key, avg {:.2} KB JPEG)",
        spec.key_count(),
        cold_ms,
        cold_ms / spec.key_count() as f64,
        avg_kb
    );
    println!(
        "  Cached Page Switch ({} keys): {:.3} ms",
        spec.key_count(),
        warm_ms
    );

    if write_hw {
        if let Some(ref d) = deck {
            let t_usb = Instant::now();
            for (idx, bytes) in &payloads {
                if let Err(e) = d.write_key_image(*idx, bytes) {
                    eprintln!("  USB write error on key {idx}: {e}");
                }
            }
            let usb_ms = t_usb.elapsed().as_secs_f64() * 1000.0;
            println!(
                "  Full 15-Key USB HID Push:    {:.2} ms ({:.2} ms/key)",
                usb_ms,
                usb_ms / spec.key_count() as f64
            );
        } else {
            println!("  USB HID Push: skipped (no Stream Deck detected)");
        }
    }

    let ram_mb = current_process_working_set_mb();
    println!("  Process Working Set RAM:     {:.2} MB", ram_mb);
}

fn load_or_create_config(path: &PathBuf) -> DeckConfig {
    if path.exists() {
        match DeckConfig::load_toml(path) {
            Ok(cfg) => return cfg,
            Err(e) => eprintln!("[fastdeck] Error reading {}: {e}", path.display()),
        }
    }

    if let Some(elgato_dir) = default_elgato_profiles_dir() {
        if let Ok(cfg) = import_from_elgato(&elgato_dir, 5) {
            let _ = cfg.save_toml(path);
            return cfg;
        }
    }

    let cfg = DeckConfig::bundled_default();
    let _ = cfg.save_toml(path);
    cfg
}

fn parse_flag(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
}
