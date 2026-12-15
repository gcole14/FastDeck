//! Fetches and caches website favicons for URL shortcuts.
//!
//! Favicons are resolved on a background thread so rendering never blocks on
//! network I/O. Once downloaded, the image is saved as a PNG under
//! `%APPDATA%\FastDeck\favicons` and picked up automatically on the next render.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::Cursor;
use std::mem::zeroed;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use image::RgbaImage;
use windows_sys::Win32::Networking::WinHttp::{
    URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
    WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen,
    WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
};

const FAILURE_RETRY: Duration = Duration::from_secs(300);
const MAX_HTML_BYTES: usize = 512 * 1024;
const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;

static GENERATION: AtomicU64 = AtomicU64::new(1);

struct FetchState {
    in_flight: HashSet<String>,
    failed: HashMap<String, Instant>,
}

fn state() -> &'static Mutex<FetchState> {
    static STATE: OnceLock<Mutex<FetchState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(FetchState {
            in_flight: HashSet::new(),
            failed: HashMap::new(),
        })
    })
}

/// Increments whenever a new favicon finishes downloading.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

fn cache_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(|a| PathBuf::from(a).join("FastDeck").join("favicons"))
        .unwrap_or_else(|| PathBuf::from(".fastdeck-favicons"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Site {
    scheme: String,
    host: String,
    origin: String,
}

fn parse_site(raw: &str) -> Option<Site> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }

    let (scheme, rest) = if let Some(idx) = t.find("://") {
        let s = t[..idx].to_ascii_lowercase();
        if s != "http" && s != "https" {
            return None;
        }
        (s, &t[idx + 3..])
    } else if let Some(rest) = t.strip_prefix("//") {
        ("https".to_string(), rest)
    } else {
        // Skip non-HTTP URI schemes like mailto:, steam:, file: while still
        // allowing bare hosts/URLs (including host:port).
        let head = t.split(['/', '?', '#']).next().unwrap_or(t);
        if let Some(ci) = head.find(':') {
            let before = &head[..ci];
            let after = &head[ci + 1..];
            let looks_like_port = !after.is_empty() && after.chars().all(|c| c.is_ascii_digit());
            if !looks_like_port && !before.contains('.') {
                return None;
            }
        }
        ("https".to_string(), t)
    };

    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let mut authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    if let Some(at) = authority.rfind('@') {
        authority = &authority[at + 1..];
    }
    if authority.is_empty() {
        return None;
    }

    let host = if authority.starts_with('[') {
        let end = authority.find(']')?;
        &authority[..=end]
    } else if let Some(ci) = authority.rfind(':') {
        let port = &authority[ci + 1..];
        if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) {
            &authority[..ci]
        } else {
            authority
        }
    } else {
        authority
    };
    if host.is_empty()
        || host.len() > 255
        || host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }

    let authority_lower = authority.to_ascii_lowercase();
    let host_lower = host.to_ascii_lowercase();
    let origin = format!("{scheme}://{authority_lower}");
    Some(Site {
        scheme,
        host: host_lower,
        origin,
    })
}

fn cache_key(site: &Site) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in site.origin.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn cached_path(site: &Site) -> PathBuf {
    cache_dir().join(format!("{}.png", cache_key(site)))
}

/// Returns the cached favicon file for a URL if it has already been downloaded.
pub fn cached_path_for_url(raw: &str) -> Option<PathBuf> {
    let site = parse_site(raw)?;
    let path = cached_path(&site);
    if path.is_file() { Some(path) } else { None }
}

/// Returns the cached favicon path, or starts a background download if missing.
pub fn ensure_for_url(raw: &str) -> Option<PathBuf> {
    let site = parse_site(raw)?;
    let key = cache_key(&site);
    let path = cache_dir().join(format!("{key}.png"));
    if path.is_file() {
        return Some(path);
    }
    trigger_fetch(site, key, path);
    None
}

fn trigger_fetch(site: Site, key: String, dest: PathBuf) {
    {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        if st.in_flight.contains(&key) {
            return;
        }
        if let Some(failed_at) = st.failed.get(&key) {
            if failed_at.elapsed() < FAILURE_RETRY {
                return;
            }
        }
        st.in_flight.insert(key.clone());
    }

    std::thread::spawn(move || {
        let ok = fetch_favicon(&site)
            .and_then(|img| save_png(&img, &dest))
            .is_ok();
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        st.in_flight.remove(&key);
        if ok {
            st.failed.remove(&key);
            GENERATION.fetch_add(1, Ordering::Relaxed);
        } else {
            st.failed.insert(key, Instant::now());
        }
    });
}

fn fetch_favicon(site: &Site) -> Result<RgbaImage, String> {
    let mut candidates = Vec::new();

    // 1. Inspect the page header for declared icon links.
    let page_url = format!("{}/", site.origin);
    if let Some((status, body)) = http_get(
        &page_url,
        MAX_HTML_BYTES,
        Some("text/html,application/xhtml+xml"),
    ) {
        if (200..300).contains(&status) {
            let html = String::from_utf8_lossy(&body);
            for candidate in extract_icon_links(&html, site) {
                if !candidates.contains(&candidate) {
                    candidates.push(candidate);
                }
            }
        }
    }

    // 2. Fall back to the conventional /favicon.ico path.
    let ico_url = format!("{}/favicon.ico", site.origin);
    if !candidates.contains(&ico_url) {
        candidates.push(ico_url);
    }

    for url in &candidates {
        if let Some((status, bytes)) =
            http_get(url, MAX_IMAGE_BYTES, Some("image/*,*/*;q=0.8"))
        {
            if (200..300).contains(&status) {
                if let Some(img) = decode_favicon(&bytes) {
                    return Ok(normalize_favicon(img));
                }
            }
        }
    }

    // 3. Last resort: use a public favicon resolver for sites that only serve
    // SVG favicons or block direct asset requests.
    let host = site.host.trim_matches(|c| c == '[' || c == ']');
    if !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        let fallback = format!("https://www.google.com/s2/favicons?domain={host}&sz=128");
        if let Some((status, bytes)) = http_get(&fallback, MAX_IMAGE_BYTES, Some("image/*")) {
            if (200..300).contains(&status) {
                if let Some(img) = decode_favicon(&bytes) {
                    return Ok(normalize_favicon(img));
                }
            }
        }
    }

    Err("no favicon found".into())
}

fn http_get(url: &str, max_bytes: usize, accept: Option<&str>) -> Option<(u32, Vec<u8>)> {
    let url_wide = wide_null(url);

    let mut host_buf = [0u16; 256];
    let mut path_buf = vec![0u16; 4096];
    let mut extra_buf = vec![0u16; 8192];
    let mut comps: URL_COMPONENTS = unsafe { zeroed() };
    comps.dwStructSize = std::mem::size_of::<URL_COMPONENTS>() as u32;
    comps.lpszHostName = host_buf.as_mut_ptr();
    comps.dwHostNameLength = host_buf.len() as u32;
    comps.lpszUrlPath = path_buf.as_mut_ptr();
    comps.dwUrlPathLength = path_buf.len() as u32;
    comps.lpszExtraInfo = extra_buf.as_mut_ptr();
    comps.dwExtraInfoLength = extra_buf.len() as u32;

    unsafe {
        if WinHttpCrackUrl(
            url_wide.as_ptr(),
            (url_wide.len() - 1) as u32,
            0,
            &mut comps,
        ) == 0
        {
            return None;
        }
        let mut request_path: Vec<u16> = path_buf[..comps.dwUrlPathLength as usize].to_vec();
        request_path.extend_from_slice(&extra_buf[..comps.dwExtraInfoLength as usize]);
        request_path.push(0);

        let ua = wide_null(&format!("FastDeck/{}", crate::updater::CURRENT_VERSION));
        let session = WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        );
        if session.is_null() {
            return None;
        }

        let conn = WinHttpConnect(session, host_buf.as_ptr(), comps.nPort, 0);
        if conn.is_null() {
            WinHttpCloseHandle(session);
            return None;
        }

        let method = wide_null("GET");
        let flags = if comps.nPort == 443 || url.starts_with("https://") {
            WINHTTP_FLAG_SECURE
        } else {
            0
        };
        let req = WinHttpOpenRequest(
            conn,
            method.as_ptr(),
            request_path.as_ptr(),
            null(),
            null(),
            null(),
            flags,
        );
        if req.is_null() {
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return None;
        }

        let _ = WinHttpSetTimeouts(req, 2500, 2500, 3500, 5000);

        if let Some(accept) = accept {
            let hdr = wide_null(&format!("Accept: {accept}\r\n"));
            WinHttpAddRequestHeaders(
                req,
                hdr.as_ptr(),
                (hdr.len() - 1) as u32,
                WINHTTP_ADDREQ_FLAG_ADD,
            );
        }

        if WinHttpSendRequest(req, null(), 0, null_mut(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(req, null_mut()) == 0
        {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return None;
        }

        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status_code as *mut u32 as *mut _,
            &mut status_len,
            null_mut(),
        );

        let mut body = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req, &mut avail) == 0 {
                WinHttpCloseHandle(req);
                WinHttpCloseHandle(conn);
                WinHttpCloseHandle(session);
                return None;
            }
            if avail == 0 {
                break;
            }
            let remaining = max_bytes.saturating_sub(body.len());
            if remaining == 0 {
                break;
            }
            let chunk_size = (avail as usize).min(65536).min(remaining);
            let old_len = body.len();
            body.resize(old_len + chunk_size, 0);
            let mut read_bytes: u32 = 0;
            if WinHttpReadData(
                req,
                body[old_len..].as_mut_ptr() as *mut _,
                chunk_size as u32,
                &mut read_bytes,
            ) == 0
            {
                WinHttpCloseHandle(req);
                WinHttpCloseHandle(conn);
                WinHttpCloseHandle(session);
                return None;
            }
            body.truncate(old_len + read_bytes as usize);
            if read_bytes == 0 {
                break;
            }
        }

        WinHttpCloseHandle(req);
        WinHttpCloseHandle(conn);
        WinHttpCloseHandle(session);
        Some((status_code, body))
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn decode_favicon(bytes: &[u8]) -> Option<RgbaImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    if rgba.width() == 0 || rgba.height() == 0 {
        return None;
    }
    Some(rgba)
}

fn normalize_favicon(img: RgbaImage) -> RgbaImage {
    let (w, h) = (img.width(), img.height());
    let max_side = 256;
    if w > max_side || h > max_side {
        let scale = max_side as f32 / w.max(h) as f32;
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        return image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Lanczos3);
    }
    img
}

fn save_png(img: &RgbaImage, dest: &Path) -> Result<(), String> {
    let dir = dest.parent().ok_or_else(|| "invalid cache path".to_string())?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    image::DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    let tmp = dest.with_extension("png.tmp");
    fs::write(&tmp, &buf).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

fn extract_icon_links(html: &str, site: &Site) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut idx = 0usize;
    while let Some(pos) = lower[idx..].find("<link") {
        let start = idx + pos;
        let after = start + 5;
        if after < lower.len() {
            let b = lower.as_bytes()[after];
            if !(b.is_ascii_whitespace() || b == b'/' || b == b'>') {
                idx = after;
                continue;
            }
        }
        let Some(end_rel) = html[after..].find('>') else {
            break;
        };
        let end = after + end_rel;
        let tag = &html[after..end];
        let attrs = parse_attrs(tag);
        let mut rel_lower = String::new();
        let mut href: Option<String> = None;
        let mut type_lower = String::new();
        for (name, val) in attrs {
            match name.to_ascii_lowercase().as_str() {
                "rel" => rel_lower = val.to_ascii_lowercase(),
                "href" => href = Some(val),
                "type" => type_lower = val.to_ascii_lowercase(),
                _ => {}
            }
        }
        let is_icon = rel_lower.split_whitespace().any(|r| {
            r == "icon" || r.starts_with("apple-touch-icon") || r == "mask-icon"
        });
        if is_icon {
            if let Some(h) = href {
                let trimmed = h.trim();
                let lower_h = trimmed.to_ascii_lowercase();
                let is_svg = type_lower.contains("svg") || lower_h.ends_with(".svg");
                if !is_svg {
                    if let Some(url) = resolve_href(trimmed, site) {
                        if !out.contains(&url) {
                            out.push(url);
                        }
                    }
                }
            }
        }
        idx = end + 1;
    }
    out
}

fn parse_attrs(tag: &str) -> Vec<(String, String)> {
    let bytes = tag.as_bytes();
    let mut attrs = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
        {
            i += 1;
        }
        let name = &tag[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let value_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                value = decode_entities(&tag[value_start..i]);
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                let value_start = i;
                while i < bytes.len()
                    && !bytes[i].is_ascii_whitespace()
                    && bytes[i] != b'>'
                {
                    i += 1;
                }
                value = decode_entities(&tag[value_start..i]);
            }
        }
        if !name.is_empty() {
            attrs.push((name.to_string(), value));
        }
    }
    attrs
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        if let Some(semi) = after.find(';') {
            let ent = &after[1..semi];
            let decoded = match ent {
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" | "#39" | "#x27" | "#X27" => Some('\''),
                "lt" => Some('<'),
                "gt" => Some('>'),
                _ => None,
            };
            if let Some(c) = decoded {
                out.push(c);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &after[1..];
    }
    out.push_str(rest);
    out
}

fn resolve_href(href: &str, site: &Site) -> Option<String> {
    let h = href.trim();
    if h.is_empty() {
        return None;
    }
    let lower = h.to_ascii_lowercase();
    if lower.starts_with("data:") || lower.starts_with("javascript:") {
        return None;
    }
    let url = if lower.starts_with("http://") || lower.starts_with("https://") {
        h.to_string()
    } else if h.starts_with("//") {
        format!("{}:{h}", site.scheme)
    } else if h.starts_with('/') {
        format!("{}{}", site.origin, h)
    } else {
        format!("{}/{}", site.origin, h.trim_start_matches("./"))
    };
    if url.len() > 2048 {
        return None;
    }
    Some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_urls_and_skips_other_schemes() {
        let site = parse_site("https://GitHub.com:443/foo?x=1").unwrap();
        assert_eq!(site.scheme, "https");
        assert_eq!(site.host, "github.com");
        assert_eq!(site.origin, "https://github.com:443");

        let bare = parse_site("example.com/docs").unwrap();
        assert_eq!(bare.origin, "https://example.com");

        assert!(parse_site("mailto:someone@example.com").is_none());
        assert!(parse_site("steam://run/123").is_none());
        assert!(parse_site("https://").is_none());
    }

    #[test]
    fn extracts_icon_links() {
        let site = parse_site("https://example.com").unwrap();
        let html = r#"<html><head>
            <link rel="stylesheet" href="/style.css">
            <link rel="icon" type="image/png" href="/static/icon.png?a=1&amp;b=2">
            <link rel="apple-touch-icon" href="https://cdn.example.com/touch.png">
            <link rel="icon" type="image/svg+xml" href="/icon.svg">
        </head></html>"#;
        let links = extract_icon_links(html, &site);
        assert_eq!(
            links,
            vec![
                "https://example.com/static/icon.png?a=1&b=2".to_string(),
                "https://cdn.example.com/touch.png".to_string(),
            ]
        );
    }
}
