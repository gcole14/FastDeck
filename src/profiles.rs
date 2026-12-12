//! Shareable profiles: save presets locally, export/import `.fdprofile`
//! files (zip with embedded images) and copy/paste text share codes.
//!
//! Formats
//! * `.fdprofile`: zip with `profile.json` plus `assets/<n>.<ext>`. Image paths
//!   inside `profile.json` are the relative `assets/<n>.<ext>` names.
//! * Share code: `FD1-` + base64url(raw deflate(profile JSON)), without images.
//! * Local library: `%APPDATA%\FastDeck\Profiles\<id>.json` with image paths
//!   pointing at `%APPDATA%\FastDeck\Profiles\assets\<id>\`.

use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use serde::{Deserialize, Serialize};

use crate::config::{ActionConfig, DeckConfig, DynamicPageConfig, KeyConfig, PageConfig};

pub const FORMAT_VERSION: u32 = 1;
pub const CODE_PREFIX: &str = "FD1-";
pub const FILE_EXT: &str = "fdprofile";

const MAX_ZIP_BYTES: u64 = 20 * 1024 * 1024;
const MAX_JSON_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ASSET_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TOTAL_UNCOMPRESSED: u64 = 64 * 1024 * 1024;
const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "bmp", "gif", "webp"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProfileKind {
    /// One page's keys.
    Page { page: PageConfig },
    /// Button/page layout only.
    Layout {
        pages: Vec<PageConfig>,
        folders: Vec<PageConfig>,
        dynamic_pages: Vec<DynamicPageConfig>,
    },
    /// The whole configuration.
    Full { config: Box<DeckConfig> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub version: u32,
    pub name: String,
    /// Unix seconds.
    pub created: u64,
    pub kind: ProfileKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyMode {
    /// Page profiles: replace the keys of the page at this index.
    ReplacePage(usize),
    /// Page profiles: add as a new page.
    AddPage,
}

/// A profile saved in the local library.
#[derive(Debug, Clone)]
pub struct StoredProfile {
    pub id: String,
    pub profile: Profile,
}

#[derive(Debug, Clone)]
pub struct ImportReport {
    /// Id under which staged assets live (and under which it is saved).
    pub id: String,
    pub profile: Profile,
    pub pages: usize,
    pub keys: usize,
    pub warnings: Vec<String>,
    pub from_code: bool,
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn profiles_root() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(|a| PathBuf::from(a).join("FastDeck"))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Profiles")
}

// ---------------------------------------------------------------------------
// Profile construction / inspection
// ---------------------------------------------------------------------------

impl Profile {
    fn new(name: &str, kind: ProfileKind) -> Self {
        Self {
            version: FORMAT_VERSION,
            name: name.trim().to_string(),
            created: now_secs(),
            kind,
        }
    }

    pub fn from_page(name: &str, page: &PageConfig) -> Self {
        Self::new(name, ProfileKind::Page { page: page.clone() })
    }

    pub fn from_layout(name: &str, cfg: &DeckConfig) -> Self {
        Self::new(
            name,
            ProfileKind::Layout {
                pages: cfg.pages.clone(),
                folders: cfg.folders.clone(),
                dynamic_pages: cfg.dynamic_pages.clone(),
            },
        )
    }

    pub fn from_full(name: &str, cfg: &DeckConfig) -> Self {
        Self::new(name, ProfileKind::Full { config: Box::new(cfg.clone()) })
    }

    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            ProfileKind::Page { .. } => "Page",
            ProfileKind::Layout { .. } => "Layout",
            ProfileKind::Full { .. } => "Full setup",
        }
    }

    /// Number of pages (pages + folders + dynamic pages) and keys.
    pub fn counts(&self) -> (usize, usize) {
        let mut pages = 0;
        let mut keys = 0;
        for (_, k) in self.key_lists() {
            pages += 1;
            keys += k.len();
        }
        (pages, keys)
    }

    fn key_lists(&self) -> Vec<(String, &Vec<KeyConfig>)> {
        let mut out = Vec::new();
        match &self.kind {
            ProfileKind::Page { page } => out.push((page_label(page), &page.keys)),
            ProfileKind::Layout { pages, folders, dynamic_pages } => {
                lists_of(pages, folders, dynamic_pages, &mut out)
            }
            ProfileKind::Full { config } => {
                lists_of(&config.pages, &config.folders, &config.dynamic_pages, &mut out)
            }
        }
        out
    }

    fn for_each_key_mut(&mut self, mut f: impl FnMut(&mut KeyConfig)) {
        let mut each = |keys: &mut Vec<KeyConfig>| keys.iter_mut().for_each(&mut f);
        match &mut self.kind {
            ProfileKind::Page { page } => each(&mut page.keys),
            ProfileKind::Layout { pages, folders, dynamic_pages } => {
                pages.iter_mut().for_each(|p| each(&mut p.keys));
                folders.iter_mut().for_each(|p| each(&mut p.keys));
                dynamic_pages.iter_mut().for_each(|p| each(&mut p.keys));
            }
            ProfileKind::Full { config } => {
                config.pages.iter_mut().for_each(|p| each(&mut p.keys));
                config.folders.iter_mut().for_each(|p| each(&mut p.keys));
                config.dynamic_pages.iter_mut().for_each(|p| each(&mut p.keys));
            }
        }
    }

    /// Open-action targets that look like file paths but don't exist here.
    pub fn missing_app_warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (page, keys) in self.key_lists() {
            for key in keys {
                let mut paths = Vec::new();
                open_paths(&key.action, &mut paths);
                for p in paths {
                    if looks_like_path(&p) && !Path::new(&expand_env(&p)).exists() {
                        out.push(format!("{page}, key {}: app or file not found on this PC: {p}", key.index));
                    }
                }
            }
        }
        out
    }

    /// Produces the config that results from applying this profile on top of `current`.
    pub fn apply_to(&self, current: &DeckConfig, mode: ApplyMode) -> Result<DeckConfig, String> {
        let mut cfg = current.clone();
        match &self.kind {
            ProfileKind::Page { page } => match mode {
                ApplyMode::ReplacePage(i) => {
                    let target = cfg.pages.get_mut(i).ok_or("That page no longer exists")?;
                    target.keys = page.keys.clone();
                }
                ApplyMode::AddPage => {
                    let mut n = cfg.pages.len() + 1;
                    let taken = |id: &str, cfg: &DeckConfig| {
                        cfg.pages.iter().chain(cfg.folders.iter()).any(|p| p.id.eq_ignore_ascii_case(id))
                    };
                    while taken(&format!("page-{n}"), &cfg) {
                        n += 1;
                    }
                    let name = if self.name.trim().is_empty() { format!("Page {n}") } else { self.name.clone() };
                    cfg.pages.push(PageConfig { id: format!("page-{n}"), name, keys: page.keys.clone() });
                }
            },
            ProfileKind::Layout { pages, folders, dynamic_pages } => {
                if pages.is_empty() {
                    return Err("This layout has no pages".into());
                }
                cfg.pages = pages.clone();
                cfg.folders = folders.clone();
                cfg.dynamic_pages = dynamic_pages.clone();
            }
            ProfileKind::Full { config } => {
                if config.pages.is_empty() {
                    return Err("This setup has no pages".into());
                }
                let mut new = (**config).clone();
                new.web_port = current.web_port; // machine-specific, keep local
                cfg = new;
            }
        }
        Ok(cfg)
    }
}

fn page_label(p: &PageConfig) -> String {
    if p.name.trim().is_empty() { p.id.clone() } else { p.name.clone() }
}

fn lists_of<'a>(
    pages: &'a [PageConfig],
    folders: &'a [PageConfig],
    dynamic: &'a [DynamicPageConfig],
    out: &mut Vec<(String, &'a Vec<KeyConfig>)>,
) {
    for p in pages {
        out.push((page_label(p), &p.keys));
    }
    for p in folders {
        out.push((format!("Folder {}", page_label(p)), &p.keys));
    }
    for p in dynamic {
        out.push((format!("Dynamic {}", p.display_name()), &p.keys));
    }
}

fn open_paths(action: &ActionConfig, out: &mut Vec<String>) {
    match action {
        ActionConfig::Open { path, .. } if !path.trim().is_empty() => out.push(path.clone()),
        ActionConfig::Multi { steps } => steps.iter().for_each(|s| open_paths(&s.action, out)),
        _ => {}
    }
}

fn looks_like_path(p: &str) -> bool {
    let p = p.trim();
    !p.contains("://") && (p.contains('\\') || p.contains('/') || p.as_bytes().get(1) == Some(&b':'))
}

fn expand_env(input: &str) -> String {
    let mut out = String::new();
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                match std::env::var(&after[..end]) {
                    Ok(v) => out.push_str(&v),
                    Err(_) => out.push_str(&rest[start..start + end + 2]),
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

fn image_ext(path: &str) -> Option<String> {
    let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    IMAGE_EXTS.contains(&ext.as_str()).then_some(ext)
}

fn sanitize_stem(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(40)
        .collect();
    if t.is_empty() { "img".into() } else { t }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn new_id(name: &str) -> String {
    let slug: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(20)
        .collect::<String>()
        .to_ascii_lowercase();
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let slug = if slug.is_empty() { "profile".to_string() } else { slug };
    format!("{slug}-{:x}", nanos & 0xFFFF_FFFF_FFFF)
}

/// Human-readable UTC date (YYYY-MM-DD) for a unix timestamp.
pub fn format_date(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

// ---------------------------------------------------------------------------
// JSON + share code
// ---------------------------------------------------------------------------

fn check_version(p: &Profile) -> Result<(), String> {
    if p.version > FORMAT_VERSION {
        return Err(format!(
            "This profile was made by a newer FastDeck (format v{}). Update FastDeck to import it.",
            p.version
        ));
    }
    if p.version == 0 {
        return Err("Unsupported profile version".into());
    }
    Ok(())
}

fn parse_profile_json(bytes: &[u8]) -> Result<Profile, String> {
    // Check the version first so a newer format with unknown fields still gets a clear message.
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) {
        if let Some(ver) = v.get("version").and_then(|x| x.as_u64()) {
            if ver > FORMAT_VERSION as u64 {
                return Err(format!(
                    "This profile was made by a newer FastDeck (format v{ver}). Update FastDeck to import it."
                ));
            }
        }
    }
    let p: Profile = serde_json::from_slice(bytes).map_err(|e| format!("Profile data is invalid: {e}"))?;
    check_version(&p)?;
    Ok(p)
}

/// Share code for the profile. Images are not included.
pub fn to_share_code(profile: &Profile) -> Result<String, String> {
    let mut p = profile.clone();
    p.for_each_key_mut(|k| k.image = None);
    let json = serde_json::to_vec(&p).map_err(|e| e.to_string())?;
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&json).map_err(|e| e.to_string())?;
    let packed = enc.finish().map_err(|e| e.to_string())?;
    Ok(format!("{CODE_PREFIX}{}", URL_SAFE_NO_PAD.encode(packed)))
}

pub fn from_share_code(text: &str) -> Result<Profile, String> {
    let clean: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.is_empty() {
        return Err("Paste a share code first".into());
    }
    let body = match clean.get(..CODE_PREFIX.len()) {
        Some(pre) if pre.eq_ignore_ascii_case(CODE_PREFIX) => &clean[CODE_PREFIX.len()..],
        _ => {
            let b = clean.as_bytes();
            if b.len() > 2 && b[..2].eq_ignore_ascii_case(b"FD") && b[2].is_ascii_digit() {
                return Err("This code is from a newer FastDeck version. Update FastDeck to import it.".into());
            }
            return Err("Not a FastDeck share code (it should start with FD1-)".into());
        }
    };
    let packed = URL_SAFE_NO_PAD
        .decode(body.trim_end_matches('='))
        .map_err(|_| "The share code is corrupt or was cut off when copying".to_string())?;
    let mut json = Vec::new();
    DeflateDecoder::new(packed.as_slice())
        .take(MAX_JSON_BYTES + 1)
        .read_to_end(&mut json)
        .map_err(|_| "The share code is corrupt or was cut off when copying".to_string())?;
    if json.len() as u64 > MAX_JSON_BYTES {
        return Err("The share code is too large".into());
    }
    parse_profile_json(&json)
}

// ---------------------------------------------------------------------------
// Local library
// ---------------------------------------------------------------------------

fn json_path(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{id}.json"))
}

fn assets_dir(root: &Path, id: &str) -> PathBuf {
    root.join("assets").join(id)
}

/// Copies images that live outside `assets/<id>` into it and rewrites paths.
/// Images that are missing or not images are cleared.
fn localize_assets(root: &Path, id: &str, profile: &mut Profile) -> Result<(), String> {
    let dir = assets_dir(root, id);
    let mut done: HashMap<String, Option<String>> = HashMap::new();
    let mut counter = 0usize;
    let mut err: Option<String> = None;
    profile.for_each_key_mut(|k| {
        let Some(img) = k.image.clone() else { return };
        if let Some(r) = done.get(&img) {
            k.image = r.clone();
            return;
        }
        let src = PathBuf::from(&img);
        let result = if src.starts_with(&dir) && src.is_file() {
            Some(img.clone())
        } else if let (Some(ext), true) = (image_ext(&img), src.is_file()) {
            let size_ok = fs::metadata(&src).map(|m| m.len() <= MAX_ASSET_BYTES).unwrap_or(false);
            if size_ok {
                counter += 1;
                let name = format!("{counter}.{ext}");
                let dest = dir.join(&name);
                match fs::create_dir_all(&dir).and_then(|_| fs::copy(&src, &dest)) {
                    Ok(_) => Some(dest.to_string_lossy().into_owned()),
                    Err(e) => {
                        err = Some(format!("Could not copy image: {e}"));
                        None
                    }
                }
            } else {
                None
            }
        } else {
            None
        };
        done.insert(img, result.clone());
        k.image = result;
    });
    err.map_or(Ok(()), Err)
}

pub fn save_local_in(root: &Path, mut profile: Profile) -> Result<StoredProfile, String> {
    let id = new_id(&profile.name);
    save_with_id(root, &id, &mut profile)?;
    Ok(StoredProfile { id, profile })
}

fn save_with_id(root: &Path, id: &str, profile: &mut Profile) -> Result<(), String> {
    if !valid_id(id) {
        return Err("Invalid profile id".into());
    }
    fs::create_dir_all(root).map_err(|e| format!("Could not create profiles folder: {e}"))?;
    localize_assets(root, id, profile)?;
    let json = serde_json::to_vec_pretty(profile).map_err(|e| e.to_string())?;
    fs::write(json_path(root, id), json).map_err(|e| format!("Could not save profile: {e}"))
}

pub fn save_local(profile: Profile) -> Result<StoredProfile, String> {
    save_local_in(&profiles_root(), profile)
}

/// Saves an imported profile under the id its assets were staged with.
pub fn save_imported(report: &ImportReport) -> Result<StoredProfile, String> {
    let root = profiles_root();
    let mut p = report.profile.clone();
    save_with_id(&root, &report.id, &mut p)?;
    Ok(StoredProfile { id: report.id.clone(), profile: p })
}

pub fn list_local_in(root: &Path) -> Vec<StoredProfile> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(root) else { return out };
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
        if !valid_id(&id) {
            continue;
        }
        if let Ok(bytes) = fs::read(&path) {
            if let Ok(profile) = parse_profile_json(&bytes) {
                out.push(StoredProfile { id, profile });
            }
        }
    }
    out.sort_by(|a, b| b.profile.created.cmp(&a.profile.created).then(a.id.cmp(&b.id)));
    out
}

pub fn list_local() -> Vec<StoredProfile> {
    list_local_in(&profiles_root())
}

pub fn delete_local_in(root: &Path, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err("Invalid profile id".into());
    }
    let _ = fs::remove_file(json_path(root, id));
    let _ = fs::remove_dir_all(assets_dir(root, id));
    Ok(())
}

pub fn delete_local(id: &str) -> Result<(), String> {
    delete_local_in(&profiles_root(), id)
}

/// Removes staged assets of an import that was never saved.
pub fn discard_staged(id: &str) {
    let root = profiles_root();
    if valid_id(id) && !json_path(&root, id).exists() {
        let _ = fs::remove_dir_all(assets_dir(&root, id));
    }
}

pub fn rename_local(id: &str, new_name: &str) -> Result<(), String> {
    let root = profiles_root();
    let mut stored = list_local_in(&root)
        .into_iter()
        .find(|s| s.id == id)
        .ok_or("Profile not found")?;
    stored.profile.name = new_name.trim().to_string();
    let json = serde_json::to_vec_pretty(&stored.profile).map_err(|e| e.to_string())?;
    fs::write(json_path(&root, id), json).map_err(|e| e.to_string())
}

/// Before applying, move a profile's images out of its library folder into a
/// shared `in-use` folder so deleting the profile later cannot break the live
/// config.
pub fn prepare_for_apply(profile: &Profile) -> Profile {
    prepare_for_apply_in(&profiles_root(), profile)
}

fn prepare_for_apply_in(root: &Path, profile: &Profile) -> Profile {
    let mut p = profile.clone();
    let assets = root.join("assets");
    let in_use = assets.join("in-use");
    p.for_each_key_mut(|k| {
        let Some(img) = k.image.clone() else { return };
        let src = PathBuf::from(&img);
        let Ok(rel) = src.strip_prefix(&assets) else { return };
        let mut comps = rel.components();
        let (Some(first), Some(_)) = (comps.next(), comps.next()) else { return };
        if first.as_os_str() == "in-use" {
            return;
        }
        let name = format!(
            "{}_{}",
            sanitize_stem(&first.as_os_str().to_string_lossy()),
            src.file_name().and_then(|n| n.to_str()).unwrap_or("img.png")
        );
        let dest = in_use.join(name);
        if (dest.is_file() || fs::create_dir_all(&in_use).and_then(|_| fs::copy(&src, &dest)).is_ok())
            && dest.is_file()
        {
            k.image = Some(dest.to_string_lossy().into_owned());
        }
    });
    p
}

// ---------------------------------------------------------------------------
// .fdprofile files
// ---------------------------------------------------------------------------

/// Builds the zip bytes: profile.json + embedded images.
pub fn to_file_bytes(profile: &Profile) -> Result<Vec<u8>, String> {
    let mut p = profile.clone();
    let mut assets: Vec<(String, Vec<u8>)> = Vec::new();
    let mut seen: HashMap<String, Option<String>> = HashMap::new();
    p.for_each_key_mut(|k| {
        let Some(img) = k.image.clone() else { return };
        if let Some(r) = seen.get(&img) {
            k.image = r.clone();
            return;
        }
        let mapped = (|| {
            let ext = image_ext(&img)?;
            let meta = fs::metadata(&img).ok()?;
            if !meta.is_file() || meta.len() > MAX_ASSET_BYTES {
                return None;
            }
            let data = fs::read(&img).ok()?;
            let name = format!("assets/{}.{ext}", assets.len() + 1);
            assets.push((name.clone(), data));
            Some(name)
        })();
        seen.insert(img, mapped.clone());
        k.image = mapped;
    });

    let mut buf = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("profile.json", opts).map_err(|e| e.to_string())?;
        w.write_all(&serde_json::to_vec_pretty(&p).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        for (name, data) in &assets {
            w.start_file(name.as_str(), opts).map_err(|e| e.to_string())?;
            w.write_all(data).map_err(|e| e.to_string())?;
        }
        w.finish().map_err(|e| e.to_string())?;
    }
    Ok(buf.into_inner())
}

pub fn export_to_file(profile: &Profile, path: &Path) -> Result<(), String> {
    let bytes = to_file_bytes(profile)?;
    fs::write(path, bytes).map_err(|e| format!("Could not write file: {e}"))
}

fn entry_name_ok(name: &str) -> bool {
    if name.is_empty() || name.starts_with('/') || name.starts_with('\\') || name.contains(':') {
        return false;
    }
    !name.split(['/', '\\']).any(|seg| seg == "..")
}

pub fn import_from_file(path: &Path) -> Result<ImportReport, String> {
    import_from_file_in(&profiles_root(), path)
}

pub fn import_from_file_in(root: &Path, path: &Path) -> Result<ImportReport, String> {
    let meta = fs::metadata(path).map_err(|e| format!("Could not open file: {e}"))?;
    if meta.len() > MAX_ZIP_BYTES {
        return Err("File is too large (limit 20 MB)".into());
    }
    let bytes = fs::read(path).map_err(|e| format!("Could not read file: {e}"))?;
    import_from_bytes_in(root, &bytes)
}

pub fn import_from_bytes_in(root: &Path, bytes: &[u8]) -> Result<ImportReport, String> {
    if bytes.len() as u64 > MAX_ZIP_BYTES {
        return Err("File is too large (limit 20 MB)".into());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "Not a valid .fdprofile file".to_string())?;

    // Validate every entry name up front.
    let mut declared_total = 0u64;
    for i in 0..zip.len() {
        let f = zip.by_index(i).map_err(|_| "The profile file is corrupt".to_string())?;
        let n = f.name().map(|n| n.to_string()).unwrap_or_default();
        if !entry_name_ok(&n) {
            return Err(format!("Unsafe path in profile file: {n}"));
        }
        declared_total = declared_total.saturating_add(f.size());
    }
    if declared_total > MAX_TOTAL_UNCOMPRESSED {
        return Err("Profile contents are too large".into());
    }

    let mut json = Vec::new();
    {
        let f = zip
            .by_name("profile.json")
            .map_err(|_| "profile.json is missing - not a FastDeck profile".to_string())?;
        f.take(MAX_JSON_BYTES + 1)
            .read_to_end(&mut json)
            .map_err(|_| "The profile file is corrupt".to_string())?;
        if json.len() as u64 > MAX_JSON_BYTES {
            return Err("profile.json is too large".into());
        }
    }
    let mut profile = parse_profile_json(&json)?;

    let id = new_id(&profile.name);
    let dir = assets_dir(root, &id);
    let mut extracted: HashMap<String, String> = HashMap::new();
    let mut warnings = Vec::new();
    for i in 0..zip.len() {
        let f = zip.by_index(i).map_err(|_| "The profile file is corrupt".to_string())?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().map(|n| n.to_string()).unwrap_or_default();
        let Some(rest) = name.strip_prefix("assets/") else { continue };
        if rest.is_empty() || rest.contains(['/', '\\']) {
            continue;
        }
        let Some(ext) = image_ext(rest) else { continue };
        let mut data = Vec::new();
        f.take(MAX_ASSET_BYTES + 1)
            .read_to_end(&mut data)
            .map_err(|_| "The profile file is corrupt".to_string())?;
        if data.len() as u64 > MAX_ASSET_BYTES {
            warnings.push(format!("Skipped oversized image {rest}"));
            continue;
        }
        let stem = sanitize_stem(Path::new(rest).file_stem().and_then(|s| s.to_str()).unwrap_or("img"));
        fs::create_dir_all(&dir).map_err(|e| format!("Could not create assets folder: {e}"))?;
        let dest = dir.join(format!("{stem}.{ext}"));
        fs::write(&dest, data).map_err(|e| format!("Could not write image: {e}"))?;
        extracted.insert(name, dest.to_string_lossy().into_owned());
    }

    let mut missing = 0usize;
    profile.for_each_key_mut(|k| {
        if let Some(img) = k.image.take() {
            match extracted.get(&img) {
                Some(p) => k.image = Some(p.clone()),
                None => missing += 1,
            }
        }
    });
    if missing > 0 {
        warnings.push(format!("{missing} key image(s) were missing from the file; those keys use their built-in icon or title"));
    }
    Ok(finish_report(id, profile, warnings, false))
}

pub fn import_from_code(text: &str) -> Result<ImportReport, String> {
    let mut profile = from_share_code(text)?;
    // Codes never carry images; ignore any paths that slipped in.
    profile.for_each_key_mut(|k| k.image = None);
    let id = new_id(&profile.name);
    Ok(finish_report(id, profile, Vec::new(), true))
}

fn finish_report(id: String, profile: Profile, mut warnings: Vec<String>, from_code: bool) -> ImportReport {
    warnings.extend(profile.missing_app_warnings());
    let (pages, keys) = profile.counts();
    ImportReport { id, profile, pages, keys, warnings, from_code }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn key(index: usize, image: Option<String>, action: ActionConfig) -> KeyConfig {
        let mut k: KeyConfig = serde_json::from_str(&format!("{{\"index\":{index}}}")).unwrap();
        k.title = Some(format!("K{index}"));
        k.image = image;
        k.action = action;
        k
    }

    fn sample(image: Option<String>) -> Profile {
        let page = PageConfig {
            id: "p1".into(),
            name: "Main".into(),
            keys: vec![
                key(0, image, ActionConfig::None),
                key(
                    1,
                    None,
                    ActionConfig::Open {
                        path: r"C:\definitely\not\here\app.exe".into(),
                        args: None,
                        focus_if_running: true,
                    },
                ),
            ],
        };
        Profile::from_page("Test preset", &page)
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fdprofile-test-{name}-{}", now_secs()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn code_round_trip() {
        let p = sample(Some("C:/x/y.png".into()));
        let code = to_share_code(&p).unwrap();
        assert!(code.starts_with("FD1-"));
        let spaced = format!("  {}\n{}  ", &code[..20], &code[20..]);
        let back = from_share_code(&spaced).unwrap();
        assert_eq!(back.name, "Test preset");
        assert_eq!(back.counts(), (1, 2));
        match back.kind {
            ProfileKind::Page { page } => assert!(page.keys[0].image.is_none()),
            _ => panic!("wrong kind"),
        }
        let r = import_from_code(&code).unwrap();
        assert!(r.warnings.iter().any(|w| w.contains("not found")));
        assert!(from_share_code("hello").unwrap_err().contains("FD1-"));
        assert!(from_share_code("FD1-@@@").unwrap_err().contains("corrupt"));
        assert!(from_share_code("FD2-abcd").unwrap_err().contains("newer"));
    }

    #[test]
    fn file_round_trip_with_asset() {
        let dir = tmp("rt");
        let img = dir.join("icon.png");
        fs::write(&img, b"\x89PNG fake").unwrap();
        let p = sample(Some(img.to_string_lossy().into_owned()));
        let file = dir.join("out.fdprofile");
        export_to_file(&p, &file).unwrap();
        let root = dir.join("root");
        let r = import_from_file_in(&root, &file).unwrap();
        match &r.profile.kind {
            ProfileKind::Page { page } => {
                let path = PathBuf::from(page.keys[0].image.clone().unwrap());
                assert!(path.starts_with(root.join("assets").join(&r.id)));
                assert_eq!(fs::read(path).unwrap(), b"\x89PNG fake");
            }
            _ => panic!(),
        }
        // Saved library copy survives and lists.
        let mut prof = r.profile.clone();
        save_with_id(&root, &r.id, &mut prof).unwrap();
        assert_eq!(list_local_in(&root).len(), 1);
        delete_local_in(&root, &r.id).unwrap();
        assert!(list_local_in(&root).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            for (n, d) in files {
                w.start_file(*n, opts).unwrap();
                w.write_all(d).unwrap();
            }
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn rejects_path_traversal() {
        let json = serde_json::to_vec(&sample(None)).unwrap();
        let root = tmp("trav");
        for bad in ["assets/../evil.png", "../evil.png", "/abs.png", "C:/abs.png", "assets\\..\\x.png"] {
            let z = zip_of(&[("profile.json", &json), (bad, b"x")]);
            let err = import_from_bytes_in(&root, &z).unwrap_err();
            assert!(err.contains("Unsafe path"), "{bad}: {err}");
        }
        assert!(!root.join("evil.png").exists());
        // Non-image assets are ignored, not extracted.
        let z = zip_of(&[("profile.json", &json), ("assets/run.exe", b"x")]);
        let r = import_from_bytes_in(&root, &z).unwrap();
        assert!(!assets_dir(&root, &r.id).join("run.exe").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_newer_version() {
        let mut p = sample(None);
        p.version = FORMAT_VERSION + 1;
        let json = serde_json::to_vec(&p).unwrap();
        let root = tmp("ver");
        let z = zip_of(&[("profile.json", &json)]);
        assert!(import_from_bytes_in(&root, &z).unwrap_err().contains("newer"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn dates() {
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(1_700_000_000), "2023-11-14");
    }
}
