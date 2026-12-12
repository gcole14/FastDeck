use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::config::{DeckConfig, WidgetKind};
use crate::engine::{EngineCmd, SharedState};
use crate::render::{Renderer, parse_hex_color};
use crate::sysmon::local_clock_strings;

const UI_HTML: &str = include_str!("ui.html");
const FAVICON_ICO: &[u8] = include_bytes!("../assets/fastdeck.ico");
const ICON_PNG: &[u8] = include_bytes!("../assets/icon_128.png");

pub fn spawn_web_server(
    port: u16,
    shared: Arc<Mutex<SharedState>>,
    tx: Sender<EngineCmd>,
    running: Arc<AtomicBool>,
) -> Option<thread::JoinHandle<()>> {
    let addr = format!("127.0.0.1:{port}");
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("[fastdeck] Could not bind web UI on {addr}: {e}");
            return None;
        }
    };
    let _ = listener.set_nonblocking(true);
    println!("[fastdeck] Local Web Configurator ready at http://{addr}");

    Some(thread::spawn(move || {
        let mut preview_renderer = Renderer::new();
        while running.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
                    handle_client(stream, &shared, &tx, &mut preview_renderer);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(30));
                }
                Err(_) => {
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }))
}

fn handle_client(
    mut stream: TcpStream,
    shared: &Arc<Mutex<SharedState>>,
    tx: &Sender<EngineCmd>,
    renderer: &mut Renderer,
) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }
    let method = parts[0];
    let full_path = parts[1];
    let path = full_path.split('?').next().unwrap_or(full_path);

    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
        }
    }

    let mut body = Vec::new();
    if content_length > 0 && content_length < 2 * 1024 * 1024 {
        body.resize(content_length, 0);
        let _ = reader.read_exact(&mut body);
    }

    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => {
            respond(&mut stream, "200 OK", "text/html; charset=utf-8", UI_HTML.as_bytes());
        }
        ("GET", "/favicon.ico") => {
            respond(&mut stream, "200 OK", "image/x-icon", FAVICON_ICO);
        }
        ("GET", "/icon.png") => {
            respond(&mut stream, "200 OK", "image/png", ICON_PNG);
        }
        ("GET", "/api/state") => {
            let json = {
                let guard = shared.lock().unwrap();
                serde_json::to_vec(&*guard).unwrap_or_else(|_| b"{}".to_vec())
            };
            respond(&mut stream, "200 OK", "application/json", &json);
        }
        ("GET", p) if p.starts_with("/api/tile/") => {
            // /api/tile/<key_index>
            let idx_str = p.trim_start_matches("/api/tile/");
            let idx: usize = idx_str.parse().unwrap_or(999);
            let png = render_preview_png(shared, renderer, idx);
            respond(&mut stream, "200 OK", "image/png", &png);
        }
        ("POST", p) if p.starts_with("/api/press/") => {
            if let Ok(idx) = p.trim_start_matches("/api/press/").parse::<usize>() {
                let _ = tx.send(EngineCmd::SimulateKey(idx));
            }
            respond(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#);
        }
        ("POST", "/api/brightness") => {
            if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                if let Some(pct) = v.get("brightness").and_then(|x| x.as_u64()) {
                    let _ = tx.send(EngineCmd::SetBrightness(pct.min(100) as u8));
                }
            }
            respond(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#);
        }
        ("POST", "/api/page") => {
            if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                if let Some(idx) = v.get("index").and_then(|x| x.as_u64()) {
                    let _ = tx.send(EngineCmd::SelectPage(idx as usize));
                }
            }
            respond(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#);
        }
        ("POST", "/api/folder") => {
            if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                if let Some(fid) = v.get("id").and_then(|x| x.as_str()) {
                    let _ = tx.send(EngineCmd::SwitchFolder(fid.to_string()));
                } else if v.get("back").and_then(|x| x.as_bool()).unwrap_or(false) {
                    let _ = tx.send(EngineCmd::BackFolder);
                }
            }
            respond(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#);
        }
        ("POST", "/api/dynamic") => {
            if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                if let Some(did) = v.get("id").and_then(|x| x.as_str()) {
                    let _ = tx.send(EngineCmd::SelectDynamic(did.to_string()));
                } else if v.get("back").and_then(|x| x.as_bool()).unwrap_or(false) {
                    let _ = tx.send(EngineCmd::ReturnFromDynamic);
                }
            }
            respond(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#);
        }
        ("POST", "/api/refresh") => {
            let _ = tx.send(EngineCmd::ForceRefresh);
            respond(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#);
        }
        ("POST", "/api/sleep") => {
            let _ = tx.send(EngineCmd::ToggleSleep);
            respond(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#);
        }
        ("POST", "/api/import-elgato") => {
            let _ = tx.send(EngineCmd::ImportElgato);
            respond(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#);
        }
        ("POST", "/api/config") => {
            match serde_json::from_slice::<DeckConfig>(&body) {
                Ok(cfg) => {
                    let _ = tx.send(EngineCmd::UpdateConfig(cfg));
                    respond(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#);
                }
                Err(e) => {
                    let msg = format!(r#"{{"ok":false,"error":"{}"}}"#, e.to_string().replace('"', "'"));
                    respond(&mut stream, "400 Bad Request", "application/json", msg.as_bytes());
                }
            }
        }
        _ => {
            respond(&mut stream, "404 Not Found", "text/plain", b"Not Found");
        }
    }
}

fn render_preview_png(
    shared: &Arc<Mutex<SharedState>>,
    renderer: &mut Renderer,
    key_index: usize,
) -> Vec<u8> {
    let (kc_opt, default_icon_color, w, h) = {
        let guard = shared.lock().unwrap();
        let keys = if let Some(ref did) = guard.active_dynamic_id {
            guard.config.dynamic_page_ref(did).map(|d| d.keys.as_slice())
        } else if let Some(fid) = guard.folder_stack.last() {
            guard
                .config
                .folders
                .iter()
                .find(|f| f.id.eq_ignore_ascii_case(fid))
                .map(|f| f.keys.as_slice())
        } else {
            guard
                .config
                .pages
                .get(guard.current_page_index)
                .map(|p| p.keys.as_slice())
        };
        let kc = keys
            .and_then(|ks| ks.iter().find(|k| k.index == key_index))
            .cloned();
        let default_icon_color = guard.config.default_icon_rgb();
        (
            kc,
            default_icon_color,
            guard.device.key_width.max(72),
            guard.device.key_height.max(72),
        )
    };

    match kc_opt {
        Some(kc) => {
            let bg = kc
                .bg
                .as_deref()
                .map(|s| parse_hex_color(s, [0, 0, 0]))
                .unwrap_or([0, 0, 0]);
            match kc.widget {
                Some(WidgetKind::Clock) => {
                    let (t, sub) = local_clock_strings();
                    let img = renderer.render_clock_rgb(&t, &sub, bg, [122, 228, 196], w, h);
                    encode_png(img)
                }
                Some(WidgetKind::Cpu | WidgetKind::Gpu | WidgetKind::Ram) => {
                    let metric = kc.widget.unwrap().sys_metric().unwrap();
                    encode_png(renderer.sys_graph(
                        metric,
                        kc.gpu.as_deref(),
                        kc.usage.icon_scale,
                        w,
                        h,
                    ))
                }
                Some(WidgetKind::Ping | WidgetKind::Download | WidgetKind::Upload) => {
                    let metric = kc.widget.unwrap().net_metric().unwrap();
                    encode_png(renderer.net_graph(metric, &kc.net, kc.usage.icon_scale, w, h))
                }
                Some(WidgetKind::Timer) => {
                    let img = renderer.render_clock_rgb("00:00", "TIMER", bg, [240, 185, 80], w, h);
                    encode_png(img)
                }
                Some(kind) if kind.is_discord() || kind.is_lol() => {
                    encode_png(crate::dynamic_render::render_dynamic_widget(
                        kind,
                        kc.title.as_deref(),
                        bg,
                        kc.resolved_icon_rgb(default_icon_color),
                        w,
                        h,
                    ))
                }
                Some(kind) => encode_png(renderer.liquid(kind.provider().unwrap(), kc.usage, w, h)),
                None => renderer.render_tile_png(&kc.to_tile_spec(false, default_icon_color), w, h),
            }
        }
        None => {
            let blank = image::RgbImage::from_pixel(w, h, image::Rgb([0, 0, 0]));
            encode_png(blank)
        }
    }
}

fn encode_png(img: image::RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = image::DynamicImage::ImageRgb8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png);
    out
}

fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}
