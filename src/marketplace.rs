//! Elgato Marketplace support for personal testing.
//!
//! `fastdeck marketplace` opens Elgato's own Marketplace site in a WebView2
//! window. You sign in with your Elgato account there; pressing
//! "Open in Stream Deck" on an item you have gotten or bought asks Elgato for
//! that item's download link and installs it into FastDeck's library instead
//! of handing it to the official app. Elgato's server decides what the account
//! may download, so this never reaches items you don't own.
//!
//! The library lives in `%APPDATA%\FastDeck\Marketplace`, indexed by
//! `library.json`. Icon packs feed the key icon picker and profiles can be
//! added as pages. Plugins are stored for a future plugin host.

use std::collections::HashSet;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::PageConfig;

pub const MARKETPLACE_URL: &str = "https://marketplace.elgato.com/stream-deck";
const WINDOW_TITLE: &str = "FastDeck · Elgato Marketplace";
const IMAGE_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];
const PACKAGE_EXTS: [&str; 6] = [
    ".streamdeckplugin",
    ".streamdeckiconpack",
    ".streamdeckprofile",
    ".streamdeckaudio",
    ".streamdeckaction",
    ".zip",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    IconPack,
    Profile,
    Plugin,
    Other,
}

impl ItemKind {
    pub const ALL: [ItemKind; 4] = [Self::IconPack, Self::Profile, Self::Plugin, Self::Other];

    pub fn label(self) -> &'static str {
        match self {
            Self::IconPack => "Icon packs",
            Self::Profile => "Profiles",
            Self::Plugin => "Plugins",
            Self::Other => "Other downloads",
        }
    }

    fn folder(self) -> &'static str {
        match self {
            Self::IconPack => "IconPacks",
            Self::Profile => "Profiles",
            Self::Plugin => "Plugins",
            Self::Other => "Other",
        }
    }

    fn from_bundle(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".sdplugin") {
            Some(Self::Plugin)
        } else if lower.ends_with(".sdiconpack") {
            Some(Self::IconPack)
        } else if lower.ends_with(".sdprofile") {
            Some(Self::Profile)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryItem {
    pub id: String,
    pub name: String,
    pub kind: ItemKind,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub product_id: Option<String>,
    /// Folder the package was extracted into.
    pub path: PathBuf,
    /// Folder holding the package's own manifest (inside `path`).
    #[serde(default)]
    pub bundle: PathBuf,
    #[serde(default)]
    pub icon: Option<PathBuf>,
    #[serde(default)]
    pub installed_at: u64,
}

#[derive(Debug, Clone)]
pub struct PackIcon {
    pub name: String,
    pub path: PathBuf,
    pub tags: Vec<String>,
}

// ---------------------------------------------------------------------------
// Library storage
// ---------------------------------------------------------------------------

pub fn library_root() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(|a| PathBuf::from(a).join("FastDeck"))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Marketplace")
}

fn index_path() -> PathBuf {
    library_root().join("library.json")
}

fn webview_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(|a| PathBuf::from(a).join("FastDeck"))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("MarketplaceWebView")
}

/// Changes whenever the library index is rewritten; cheap enough to poll.
pub fn library_stamp() -> Option<SystemTime> {
    fs::metadata(index_path()).and_then(|m| m.modified()).ok()
}

pub fn load_library() -> Vec<LibraryItem> {
    fs::read_to_string(index_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<LibraryItem>>(&t).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|i| i.path.exists())
        .collect()
}

fn save_library(items: &[LibraryItem]) -> Result<(), String> {
    let root = library_root();
    fs::create_dir_all(&root).map_err(|e| format!("Can't create {}: {e}", root.display()))?;
    let json = serde_json::to_string_pretty(items).map_err(|e| e.to_string())?;
    let tmp = root.join("library.json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("Can't write library index: {e}"))?;
    fs::rename(&tmp, index_path()).map_err(|e| format!("Can't update library index: {e}"))
}

pub fn remove_item(id: &str, kind: ItemKind) -> Result<(), String> {
    let mut items = load_library();
    if let Some(pos) = items.iter().position(|i| i.id == id && i.kind == kind) {
        let item = items.remove(pos);
        // Only ever delete inside our own library folder.
        if item.path.starts_with(library_root()) {
            let _ = fs::remove_dir_all(&item.path);
        }
        save_library(&items)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Installing packages
// ---------------------------------------------------------------------------

pub fn download_and_install(
    url: &str,
    name: &str,
    product_id: Option<&str>,
) -> Result<Vec<LibraryItem>, String> {
    if !url.starts_with("https://") {
        return Err("Elgato returned an unexpected download link.".into());
    }
    let (status, body) = crate::updater::winhttp_get_bytes(url, false, None)?;
    if !(200..300).contains(&status) {
        return Err(format!("Download failed (HTTP {status})."));
    }
    install_bytes(&body, name, product_id)
}

pub fn install_file(path: &Path) -> Result<Vec<LibraryItem>, String> {
    let bytes = fs::read(path).map_err(|e| format!("Can't read {}: {e}", path.display()))?;
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported item")
        .to_string();
    install_bytes(&bytes, &name, None)
}

/// Installs every Stream Deck package found in `bytes` (bundles can nest
/// several, e.g. a profile shipped together with the plugins it needs).
pub fn install_bytes(
    bytes: &[u8],
    name_hint: &str,
    product_id: Option<&str>,
) -> Result<Vec<LibraryItem>, String> {
    let mut packages = Vec::new();
    collect_packages(bytes.to_vec(), 0, &mut packages)?;
    if packages.is_empty() {
        return Err("That file isn't a Stream Deck package.".into());
    }
    let single = packages.len() == 1;
    let mut library = load_library();
    let mut installed = Vec::new();
    for (kind, prefix, data) in packages {
        let mut item = extract(&data, kind, &prefix, name_hint)?;
        if single {
            item.product_id = product_id.map(str::to_string);
        }
        library.retain(|i| !(i.id == item.id && i.kind == item.kind));
        library.push(item.clone());
        installed.push(item);
    }
    library.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    save_library(&library)?;
    Ok(installed)
}

type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

fn entry_names(archive: &mut Archive) -> Vec<String> {
    (0..archive.len())
        .filter_map(|i| archive.by_index(i).ok().and_then(|f| f.name().ok().map(|n| n.replace('\\', "/"))))
        .collect()
}

/// Finds the package bundle (`*.sdPlugin`, `*.sdIconPack`, `*.sdProfile`)
/// in an archive, or recurses into nested package files.
fn collect_packages(
    bytes: Vec<u8>,
    depth: usize,
    out: &mut Vec<(ItemKind, String, Vec<u8>)>,
) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes.as_slice()))
        .map_err(|_| "That file isn't a Stream Deck package (not a zip archive).".to_string())?;
    let names = entry_names(&mut archive);

    let mut bundles: Vec<(ItemKind, String)> = Vec::new();
    for name in &names {
        let mut prefix = String::new();
        for part in name.split('/') {
            if let Some(kind) = ItemKind::from_bundle(part) {
                let full = format!("{prefix}{part}");
                if !bundles.iter().any(|(_, p)| *p == full) {
                    bundles.push((kind, full));
                }
                break;
            }
            prefix.push_str(part);
            prefix.push('/');
        }
    }
    // Icon packs are sometimes zipped without their .sdIconPack folder.
    if bundles.is_empty() && names.iter().any(|n| n.eq_ignore_ascii_case("icons.json")) {
        bundles.push((ItemKind::IconPack, String::new()));
    }
    if !bundles.is_empty() {
        for (kind, prefix) in bundles {
            out.push((kind, prefix, bytes.clone()));
        }
        return Ok(());
    }

    let nested: Vec<String> = names
        .iter()
        .filter(|n| {
            let lower = n.to_ascii_lowercase();
            PACKAGE_EXTS.iter().any(|ext| lower.ends_with(ext))
        })
        .cloned()
        .collect();
    if depth < 3 && !nested.is_empty() {
        for name in nested {
            let mut data = Vec::new();
            if let Ok(mut file) = archive.by_name(&name) {
                file.read_to_end(&mut data).map_err(|e| e.to_string())?;
            }
            let before = out.len();
            if collect_packages(data, depth + 1, out).is_err() {
                out.truncate(before);
            }
        }
        if !out.is_empty() {
            return Ok(());
        }
    }

    // Unknown layout (sound packs, wallpapers...): keep the files anyway.
    if !names.is_empty() {
        out.push((ItemKind::Other, String::new(), bytes));
    }
    Ok(())
}

fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '-' || c == '.');
    if trimmed.is_empty() {
        "item".into()
    } else {
        trimmed.chars().take(80).collect()
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

fn extract(data: &[u8], kind: ItemKind, prefix: &str, name_hint: &str) -> Result<LibraryItem, String> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(data)).map_err(|e| format!("Bad package: {e}"))?;
    let bundle_name = prefix.rsplit('/').next().unwrap_or_default();
    let id = if bundle_name.is_empty() {
        sanitize(name_hint)
    } else {
        // "com.example.icons.sdIconPack" -> "com.example.icons"
        let stem = bundle_name
            .rsplit_once('.')
            .map(|(s, _)| s)
            .unwrap_or(bundle_name);
        sanitize(stem)
    };

    let dest = library_root().join(kind.folder()).join(&id);
    if dest.exists() {
        fs::remove_dir_all(&dest).map_err(|e| format!("Can't replace old copy: {e}"))?;
    }
    fs::create_dir_all(&dest).map_err(|e| format!("Can't create {}: {e}", dest.display()))?;

    // A bundle inside a multi-package archive only takes its own files.
    let scope = if prefix.is_empty() {
        None
    } else {
        Some(format!("{}/", prefix.trim_end_matches('/')))
    };
    let bundle_root_prefix = prefix.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = file.name().map_err(|e| e.to_string())?.replace('\\', "/");
        if let Some(scope) = &scope {
            if !name.starts_with(scope.as_str()) {
                continue;
            }
        }
        let Some(rel) = file.enclosed_name() else {
            continue; // skip unsafe paths
        };
        // Drop any wrapper folders above the bundle so `dest/<bundle>/...` is uniform.
        let rel = if bundle_root_prefix.is_empty() {
            rel
        } else {
            rel.strip_prefix(bundle_root_prefix)
                .map(Path::to_path_buf)
                .unwrap_or(rel)
        };
        let out = dest.join(&rel);
        if file.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut buf = Vec::with_capacity(file.size() as usize);
        file.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        fs::write(&out, buf).map_err(|e| format!("Can't write {}: {e}", out.display()))?;
    }

    let bundle = if bundle_name.is_empty() {
        dest.clone()
    } else {
        dest.join(bundle_name)
    };
    let manifest = read_json(&bundle.join("manifest.json")).unwrap_or(Value::Null);
    let text = |key: &str| {
        manifest
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let name = text("Name").unwrap_or_else(|| name_hint.trim().to_string());
    let icon = text("Icon").and_then(|rel| find_image(&bundle, &rel));
    Ok(LibraryItem {
        id,
        name: if name.is_empty() { bundle_name.to_string() } else { name },
        kind,
        version: text("Version").unwrap_or_default(),
        author: text("Author").unwrap_or_default(),
        product_id: None,
        path: dest,
        bundle,
        icon,
        installed_at: now_secs(),
    })
}

fn read_json(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Manifest icon paths usually omit the extension ("imgs/plugin").
fn find_image(base: &Path, rel: &str) -> Option<PathBuf> {
    let direct = base.join(rel);
    if direct.is_file() && is_image(&direct) {
        return Some(direct);
    }
    ["@2x.png", ".png", ".jpg", ".webp"]
        .iter()
        .map(|suffix| base.join(format!("{rel}{suffix}")))
        .find(|p| p.is_file())
}

// ---------------------------------------------------------------------------
// Using installed items
// ---------------------------------------------------------------------------

/// Icons in an icon pack that FastDeck can draw, plus how many it can't (SVG).
pub fn icon_pack_icons(item: &LibraryItem) -> (Vec<PackIcon>, usize) {
    let bundle = if item.bundle.as_os_str().is_empty() {
        &item.path
    } else {
        &item.bundle
    };
    let mut icons = Vec::new();
    let mut unsupported = 0;
    let mut seen = HashSet::new();

    if let Some(Value::Array(list)) = read_json(&bundle.join("icons.json")) {
        for entry in list {
            let Some(rel) = entry.get("path").and_then(Value::as_str) else {
                continue;
            };
            let path = [bundle.join("icons").join(rel), bundle.join(rel)]
                .into_iter()
                .find(|p| p.is_file());
            let Some(path) = path else { continue };
            if !is_image(&path) {
                unsupported += 1;
                continue;
            }
            if !seen.insert(path.clone()) {
                continue;
            }
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| file_label(&path));
            let tags = entry
                .get("tags")
                .and_then(Value::as_array)
                .map(|t| t.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            icons.push(PackIcon { name, path, tags });
        }
    }

    if icons.is_empty() && unsupported == 0 {
        let mut files: Vec<PathBuf> = fs::read_dir(bundle.join("icons"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        for path in files {
            if is_image(&path) {
                icons.push(PackIcon {
                    name: file_label(&path),
                    path,
                    tags: Vec::new(),
                });
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
            {
                unsupported += 1;
            }
        }
    }
    (icons, unsupported)
}

fn file_label(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .replace(['_', '-'], " ")
}

/// Action names a plugin declares, for display until plugins can run.
pub fn plugin_actions(item: &LibraryItem) -> Vec<String> {
    read_json(&item.bundle.join("manifest.json"))
        .and_then(|m| m.get("Actions").cloned())
        .and_then(|a| a.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|a| a.get("Name").and_then(Value::as_str).map(str::to_string))
        .collect()
}

/// Converts a downloaded profile into FastDeck pages and folders.
pub fn profile_pages(
    item: &LibraryItem,
    cols: usize,
) -> Result<(Vec<PageConfig>, Vec<PageConfig>), String> {
    let cfg = crate::elgato_import::import_from_elgato(&item.path, cols)
        .map_err(|e| format!("Couldn't read this profile: {e}"))?;
    Ok((cfg.pages, cfg.folders))
}

// ---------------------------------------------------------------------------
// Marketplace browser window
// ---------------------------------------------------------------------------

/// Injected into every Marketplace page. Takes over the "Open in Stream Deck"
/// button, asks Elgato for the item's download link with the signed-in
/// session, and passes it to FastDeck.
const BRIDGE_JS: &str = r#"
(() => {
  if (window.top !== window || window.__fastdeck) return;
  const BUTTON = 'button[aria-label="Open in Stream Deck"], a[href^="streamdeck:"]';
  let busy = false;
  function toast(message, tone) {
    let el = document.getElementById('fastdeck-toast');
    if (!el) {
      el = document.createElement('div');
      el.id = 'fastdeck-toast';
      document.documentElement.appendChild(el);
    }
    const bg = tone === 'error' ? '#ff9b9b' : tone === 'busy' ? '#ffd982' : '#7ae4c4';
    el.style.cssText = 'position:fixed;right:20px;bottom:20px;z-index:2147483647;max-width:380px;' +
      'padding:12px 16px;border-radius:10px;font:600 14px/1.4 system-ui,sans-serif;color:#0b0d12;' +
      'box-shadow:0 10px 30px rgba(0,0,0,.4);transition:opacity .4s;opacity:1;background:' + bg;
    el.textContent = message;
    clearTimeout(el._timer);
    if (tone !== 'busy') el._timer = setTimeout(() => { el.style.opacity = '0'; }, 7000);
  }
  async function product() {
    // Client-side navigation leaves window.__NEXT_DATA__ stale, so re-read the page.
    let data = null;
    try {
      const html = await (await fetch(location.href, { credentials: 'include' })).text();
      const m = html.match(/<script id="__NEXT_DATA__"[^>]*>([\s\S]*?)<\/script>/);
      if (m) data = JSON.parse(m[1]);
    } catch (_) {}
    data = data || window.__NEXT_DATA__;
    const content = data && data.props && data.props.pageProps && data.props.pageProps.content;
    if (!content || !Array.isArray(content.variants) || !content.variants.length) {
      throw new Error("Couldn't read this item's details. Open the item's own page and try again.");
    }
    return content;
  }
  async function install(event) {
    const button = event.target instanceof Element && event.target.closest(BUTTON);
    if (!button) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (busy) return;
    busy = true;
    try {
      toast('Getting the download from Elgato...', 'busy');
      const content = await product();
      const session = await (await fetch('/api/auth/session', { credentials: 'include' })).json();
      if (!session || !session.accessToken) throw new Error('Sign in to your Elgato account first (top right).');
      const variant = content.variants[0];
      const res = await fetch('https://mp-gateway.elgato.com/items/' + encodeURIComponent(variant.id) + '/purchase-link', {
        headers: { Authorization: 'Bearer ' + session.accessToken },
      });
      if ([401, 403, 404].includes(res.status)) throw new Error('Add this item to your account first (Get or Buy), then press Open in Stream Deck again.');
      if (!res.ok) throw new Error('Elgato returned HTTP ' + res.status + '.');
      const link = (await res.json()).direct_link;
      if (!link) throw new Error("Elgato didn't return a download link for this item.");
      toast('Installing ' + (content.name || 'item') + ' in FastDeck...', 'busy');
      window.ipc.postMessage(JSON.stringify({
        kind: 'install', url: link, name: content.name || 'Marketplace item',
        productId: String(content.id || variant.id),
      }));
    } catch (e) {
      busy = false;
      toast((e && e.message) || String(e), 'error');
    }
  }
  window.__fastdeck = { done(r) { busy = false; toast(r.message, r.ok ? 'ok' : 'error'); } };
  document.addEventListener('click', install, true);
  addEventListener('DOMContentLoaded', () => {
    try {
      if (sessionStorage.getItem('fastdeck-hint')) return;
      sessionStorage.setItem('fastdeck-hint', '1');
    } catch (_) {}
    toast('Connected to FastDeck. Press Open in Stream Deck on any item you own to install it here.', 'ok');
  });
})();
"#;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IpcInstall {
    kind: String,
    url: String,
    name: String,
    #[serde(default)]
    product_id: Option<String>,
}

fn install_result_js(result: Result<Vec<LibraryItem>, String>) -> String {
    let payload = match result {
        Ok(items) => {
            let names: Vec<String> = items
                .iter()
                .map(|i| format!("{} ({})", i.name, i.kind.label().trim_end_matches('s')))
                .collect();
            serde_json::json!({
                "ok": true,
                "message": format!("Installed in FastDeck: {}", names.join(", ")),
            })
        }
        Err(e) => serde_json::json!({ "ok": false, "message": e }),
    };
    format!("window.__fastdeck && window.__fastdeck.done({payload});")
}

/// Opens the Marketplace window (another FastDeck process, so its event loop
/// stays separate from the configurator's).
pub fn launch_window() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .arg("marketplace")
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't open the Marketplace window: {e}"))
}

/// Brings an already-open Marketplace window forward. Returns false if none.
fn focus_existing_window() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    let title: Vec<u16> = WINDOW_TITLE.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
    true
}

pub fn run_window() -> Result<(), String> {
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::{Icon, WindowBuilder};
    use wry::{WebContext, WebViewBuilder};

    if focus_existing_window() {
        return Ok(());
    }

    enum UserEvent {
        Script(String),
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let icon = image::load_from_memory(include_bytes!("../assets/icon_128.png"))
        .ok()
        .map(|i| i.to_rgba8())
        .and_then(|i| {
            let (w, h) = i.dimensions();
            Icon::from_rgba(i.into_raw(), w, h).ok()
        });
    // Fit comfortably on smaller screens.
    let (mut width, mut height) = (1240.0_f64, 860.0_f64);
    if let Some(monitor) = event_loop.primary_monitor() {
        let size = monitor.size().to_logical::<f64>(monitor.scale_factor());
        width = width.min(size.width * 0.92);
        height = height.min(size.height * 0.86);
    }
    let window = WindowBuilder::new()
        .with_title(WINDOW_TITLE)
        .with_inner_size(LogicalSize::new(width, height))
        .with_window_icon(icon)
        .build(&event_loop)
        .map_err(|e| e.to_string())?;

    // Keep the Elgato sign-in between sessions, next to FastDeck's other data.
    let mut context = WebContext::new(Some(webview_data_dir()));
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(MARKETPLACE_URL)
        .with_initialization_script(BRIDGE_JS)
        // Never hand off to the official app (streamdeck://) or other schemes.
        .with_navigation_handler(|url| {
            ["https://", "http://", "about:", "blob:", "data:"]
                .iter()
                .any(|scheme| url.starts_with(scheme))
        })
        .with_ipc_handler(move |request| {
            let Ok(msg) = serde_json::from_str::<IpcInstall>(request.body()) else {
                return;
            };
            if msg.kind != "install" {
                return;
            }
            let proxy = proxy.clone();
            std::thread::spawn(move || {
                let result = download_and_install(&msg.url, &msg.name, msg.product_id.as_deref());
                let _ = proxy.send_event(UserEvent::Script(install_result_js(result)));
            });
        })
        .build(&window)
        .map_err(|e| format!("Couldn't start WebView2: {e}"))?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _keep_alive = (&window, &context);
        match event {
            Event::UserEvent(UserEvent::Script(js)) => {
                let _ = webview.evaluate_script(&js);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *control_flow = ControlFlow::Exit,
            _ => {}
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            for (name, data) in files {
                w.start_file(*name, opts).unwrap();
                w.write_all(data).unwrap();
            }
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn finds_bundles_and_nested_packages() {
        let pack = zip_of(&[
            ("com.test.icons.sdIconPack/manifest.json", br#"{"Name":"Test Icons"}"#),
            ("com.test.icons.sdIconPack/icons.json", b"[]"),
        ]);
        let mut out = Vec::new();
        collect_packages(pack.clone(), 0, &mut out).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, ItemKind::IconPack);
        assert_eq!(out[0].1, "com.test.icons.sdIconPack");

        let wrapper = zip_of(&[("Test Icons.streamDeckIconPack", &pack)]);
        let mut out = Vec::new();
        collect_packages(wrapper, 0, &mut out).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, ItemKind::IconPack);

        let plugin = zip_of(&[("com.test.plugin.sdPlugin/manifest.json", b"{}")]);
        let mut out = Vec::new();
        collect_packages(plugin, 0, &mut out).unwrap();
        assert_eq!(out[0].0, ItemKind::Plugin);

        assert!(collect_packages(b"not a zip".to_vec(), 0, &mut Vec::new()).is_err());
    }

    #[test]
    fn lists_icon_pack_icons() {
        let dir = std::env::temp_dir().join(format!("fastdeck-pack-test-{}", std::process::id()));
        let bundle = dir.join("com.test.icons.sdIconPack");
        fs::create_dir_all(bundle.join("icons")).unwrap();
        image::RgbaImage::new(4, 4).save(bundle.join("icons/play.png")).unwrap();
        fs::write(bundle.join("icons/logo.svg"), "<svg/>").unwrap();
        fs::write(
            bundle.join("icons.json"),
            r#"[{"path":"play.png","name":"Play","tags":["media"]},{"path":"logo.svg","name":"Logo"}]"#,
        )
        .unwrap();
        let item = LibraryItem {
            id: "com.test.icons".into(),
            name: "Test".into(),
            kind: ItemKind::IconPack,
            version: String::new(),
            author: String::new(),
            product_id: None,
            path: dir.clone(),
            bundle,
            icon: None,
            installed_at: 0,
        };
        let (icons, unsupported) = icon_pack_icons(&item);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].name, "Play");
        assert_eq!(icons[0].tags, vec!["media".to_string()]);
        assert_eq!(unsupported, 1);
    }

    #[test]
    fn sanitizes_ids() {
        assert_eq!(sanitize("com.elgato.icons"), "com.elgato.icons");
        assert_eq!(sanitize("../My Pack!"), "My-Pack");
        assert_eq!(sanitize("***"), "item");
    }
}
