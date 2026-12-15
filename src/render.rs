#[path = "liquid.rs"]
pub mod liquid;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{FilterType, rotate90, rotate180};
use image::{DynamicImage, GenericImageView, ImageFormat as ImgFmt, Rgb, RgbImage, RgbaImage};

use crate::protocol::{DeviceSpec, ImageFormat, ImageTransform};
use crate::win_dialogs::extract_app_icon_rgba;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TileSpec {
    pub bg: [u8; 3],
    pub image_path: Option<String>,
    pub app_icon_path: Option<String>,
    pub favicon_path: Option<String>,
    pub icon: Option<String>,
    pub icon_color: [u8; 3],
    pub title: Option<String>,
    pub title_color: [u8; 3],
    pub title_align: TitleAlign,
    pub font_size_x10: u16,
    pub outline: bool,
    pub pressed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TitleAlign {
    Top,
    Middle,
    Bottom,
}

impl TitleAlign {
    pub fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "top" => Self::Top,
            "middle" | "center" => Self::Middle,
            _ => Self::Bottom,
        }
    }
}

impl Default for TileSpec {
    fn default() -> Self {
        Self {
            bg: [0, 0, 0],
            image_path: None,
            app_icon_path: None,
            favicon_path: None,
            icon: None,
            icon_color: [122, 228, 196],
            title: None,
            title_color: [255, 255, 255],
            title_align: TitleAlign::Bottom,
            font_size_x10: 130,
            outline: false,
            pressed: false,
        }
    }
}

pub fn parse_hex_color(s: &str, default: [u8; 3]) -> [u8; 3] {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&hex[0..2], 16),
            u8::from_str_radix(&hex[2..4], 16),
            u8::from_str_radix(&hex[4..6], 16),
        ) {
            return [r, g, b];
        }
    }
    default
}

pub struct Renderer {
    liquids: HashMap<(usize, bool), liquid::LiquidUsageWidget>,
    sys_graphs: HashMap<(liquid::SysMetric, String), liquid::SystemGraphWidget>,
    net_graphs: HashMap<(liquid::NetMetric, String), liquid::NetworkGraphWidget>,
    font: Option<FontVec>,
    source_cache: HashMap<PathBuf, RgbaImage>,
    app_icon_cache: HashMap<String, Option<RgbaImage>>,
    favicon_cache: HashMap<PathBuf, Option<RgbaImage>>,
    encoded_cache: HashMap<(TileSpec, u32, u32), Vec<u8>>,
    blank_cache: HashMap<(u32, u32), Vec<u8>>,
}

impl Renderer {
    pub fn new() -> Self {
        let font = load_system_font();
        Self {
            liquids: HashMap::new(),
            sys_graphs: HashMap::new(),
            net_graphs: HashMap::new(),
            font,
            source_cache: HashMap::new(),
            app_icon_cache: HashMap::new(),
            favicon_cache: HashMap::new(),
            encoded_cache: HashMap::new(),
            blank_cache: HashMap::new(),
        }
    }

    pub fn clear_caches(&mut self) {
        self.source_cache.clear();
        self.app_icon_cache.clear();
        self.favicon_cache.clear();
        self.encoded_cache.clear();
    }

    pub fn blank_encoded(&mut self, spec: DeviceSpec) -> Vec<u8> {
        let key = (spec.key_width, spec.key_height);
        if let Some(cached) = self.blank_cache.get(&key) {
            return cached.clone();
        }
        let img = RgbImage::from_pixel(spec.key_width, spec.key_height, Rgb([0, 0, 0]));
        let bytes = encode_for_device(img, spec);
        self.blank_cache.insert(key, bytes.clone());
        bytes
    }

    pub fn render_tile_rgb(&mut self, tile: &TileSpec, w: u32, h: u32) -> RgbImage {
        let mut canvas = RgbImage::from_pixel(w, h, Rgb(tile.bg));

        // 1. Draw explicit custom image file if present
        let mut drew_visual = false;
        if let Some(ref path_str) = tile.image_path {
            if !path_str.is_empty() {
                if let Some(src) = self.load_image_rgba(Path::new(path_str), w, h) {
                    alpha_blit_centered(&mut canvas, &src);
                    drew_visual = true;
                }
            }
        }

        // 2. Otherwise try Windows system icon for Open App/File targets
        if !drew_visual {
            if let Some(ref app_path) = tile.app_icon_path {
                let has_title = tile
                    .title
                    .as_deref()
                    .map(|t| !t.trim().is_empty())
                    .unwrap_or(false);
                if let Some(src) = self.load_app_icon_rgba(app_path, w, h, has_title) {
                    let ox = w.saturating_sub(src.width()) / 2;
                    let oy = if has_title {
                        match tile.title_align {
                            TitleAlign::Top => h.saturating_sub(src.height()).saturating_sub(6),
                            TitleAlign::Middle => h.saturating_sub(src.height()) / 2,
                            TitleAlign::Bottom => {
                                let target_cy = (h * 38) / 100;
                                target_cy.saturating_sub(src.height() / 2)
                            }
                        }
                    } else {
                        h.saturating_sub(src.height()) / 2
                    };
                    alpha_blit_at(&mut canvas, &src, ox, oy);
                    drew_visual = true;
                }
            }
        }

        // 2b. Website favicon for URL shortcuts (when no custom image or explicit icon is set)
        if !drew_visual {
            if let Some(ref path_str) = tile.favicon_path {
                if !path_str.is_empty() {
                    let has_title = tile
                        .title
                        .as_deref()
                        .map(|t| !t.trim().is_empty())
                        .unwrap_or(false);
                    if let Some(src) = self.load_favicon_rgba(Path::new(path_str), w, h, has_title) {
                        let ox = w.saturating_sub(src.width()) / 2;
                        let oy = if has_title {
                            match tile.title_align {
                                TitleAlign::Top => h.saturating_sub(src.height()).saturating_sub(6),
                                TitleAlign::Middle => h.saturating_sub(src.height()) / 2,
                                TitleAlign::Bottom => {
                                    let target_cy = (h * 38) / 100;
                                    target_cy.saturating_sub(src.height() / 2)
                                }
                            }
                        } else {
                            h.saturating_sub(src.height()) / 2
                        };
                        alpha_blit_at(&mut canvas, &src, ox, oy);
                        drew_visual = true;
                    }
                }
            }
        }

        // 3. Fallback to bundled PNG icon (tinted to tile.icon_color) or built-in procedural vector icon
        if !drew_visual {
            if let Some(ref icon_name) = tile.icon {
                if let Some(bundled) = crate::dynamic_render::bundled_icon(icon_name) {
                    let has_title = tile
                        .title
                        .as_deref()
                        .map(|t| !t.trim().is_empty())
                        .unwrap_or(false);
                    let target_side = if has_title {
                        ((w.min(h) as f32) * 0.68).round().max(24.0) as u32
                    } else {
                        ((w.min(h) as f32) * 0.78).round().max(28.0) as u32
                    };
                    let tinted = crate::dynamic_render::tint_bundled_icon(bundled, tile.icon_color);
                    let resized = DynamicImage::ImageRgba8(tinted)
                        .resize(target_side, target_side, FilterType::Lanczos3)
                        .to_rgba8();
                    let ox = w.saturating_sub(resized.width()) / 2;
                    let oy = if has_title {
                        ((h * 41) / 100).saturating_sub(resized.height() / 2)
                    } else {
                        h.saturating_sub(resized.height()) / 2
                    };
                    alpha_blit_at(&mut canvas, &resized, ox, oy);
                } else {
                    draw_builtin_icon(&mut canvas, icon_name, tile.title.is_some(), tile.icon_color);
                }
            }
        }

        // 3. Draw title overlay
        if let Some(ref title) = tile.title {
            if !title.is_empty() {
                self.draw_text(
                    &mut canvas,
                    title,
                    tile.font_size_x10 as f32 / 10.0,
                    tile.title_color,
                    tile.title_align,
                    tile.outline,
                );
            }
        }

        // 4. Pressed visual feedback (crisp mint border + slight brighten)
        if tile.pressed {
            for y in 0..h {
                for x in 0..w {
                    if x < 3 || y < 3 || x >= w - 3 || y >= h - 3 {
                        canvas.put_pixel(x, y, Rgb([122, 228, 196]));
                    } else {
                        let p = canvas.get_pixel(x, y).0;
                        canvas.put_pixel(
                            x,
                            y,
                            Rgb([
                                p[0].saturating_add(18),
                                p[1].saturating_add(18),
                                p[2].saturating_add(18),
                            ]),
                        );
                    }
                }
            }
        }

        canvas
    }

    pub fn render_tile_encoded(&mut self, tile: &TileSpec, spec: DeviceSpec) -> Vec<u8> {
        let cache_key = (tile.clone(), spec.key_width, spec.key_height);
        if let Some(bytes) = self.encoded_cache.get(&cache_key) {
            return bytes.clone();
        }
        let img = self.render_tile_rgb(tile, spec.key_width, spec.key_height);
        let bytes = encode_for_device(img, spec);
        // Cap cache at 512 entries to keep memory minimal
        if self.encoded_cache.len() > 512 {
            self.encoded_cache.clear();
        }
        self.encoded_cache.insert(cache_key, bytes.clone());
        bytes
    }

    pub fn render_tile_png(&mut self, tile: &TileSpec, w: u32, h: u32) -> Vec<u8> {
        let img = self.render_tile_rgb(tile, w, h);
        let mut buf = Vec::new();
        let _ = DynamicImage::ImageRgb8(img).write_to(&mut Cursor::new(&mut buf), ImgFmt::Png);
        buf
    }

    pub fn render_clock_encoded(
        &mut self,
        time_line: &str,
        sub_line: &str,
        bg: [u8; 3],
        accent: [u8; 3],
        spec: DeviceSpec,
    ) -> Vec<u8> {
        let img = self.render_clock_rgb(time_line, sub_line, bg, accent, spec.key_width, spec.key_height);
        encode_for_device(img, spec)
    }

    pub fn render_clock_rgb(
        &self,
        time_line: &str,
        sub_line: &str,
        bg: [u8; 3],
        accent: [u8; 3],
        w: u32,
        h: u32,
    ) -> RgbImage {
        let mut canvas = RgbImage::from_pixel(w, h, Rgb(bg));
        draw_rounded_border(&mut canvas, accent);
        self.draw_text(&mut canvas, time_line, (h as f32) * 0.30, [255, 255, 255], TitleAlign::Middle, false);
        self.draw_text(&mut canvas, sub_line, (h as f32) * 0.17, accent, TitleAlign::Bottom, false);
        canvas
    }

    #[allow(dead_code)]
    pub fn render_meter_encoded(
        &mut self,
        label: &str,
        value_text: &str,
        pct: f32,
        history: &[f32],
        bg: [u8; 3],
        accent: [u8; 3],
        spec: DeviceSpec,
    ) -> Vec<u8> {
        let img = self.render_meter_rgb(label, value_text, pct, history, bg, accent, spec.key_width, spec.key_height);
        encode_for_device(img, spec)
    }

    #[allow(dead_code)]
    pub fn render_meter_rgb(
        &self,
        label: &str,
        value_text: &str,
        pct: f32,
        history: &[f32],
        bg: [u8; 3],
        accent: [u8; 3],
        w: u32,
        h: u32,
    ) -> RgbImage {
        let mut canvas = RgbImage::from_pixel(w, h, Rgb(bg));
        let clamped = pct.clamp(0.0, 100.0);

        // Sparkline history at bottom half
        let chart_top = (h as i32 * 52) / 100;
        let chart_bottom = (h as i32) - 8;
        let chart_h = (chart_bottom - chart_top).max(1);
        let chart_left = 6i32;
        let chart_right = (w as i32) - 6;
        let chart_w = (chart_right - chart_left).max(1);

        if !history.is_empty() {
            for x in chart_left..chart_right {
                let t = (x - chart_left) as f32 / chart_w as f32;
                let idx = ((t * (history.len() - 1) as f32).round() as usize).min(history.len() - 1);
                let v = history[idx].clamp(0.0, 100.0) / 100.0;
                let fill_y = chart_bottom - (v * chart_h as f32) as i32;
                for y in fill_y..=chart_bottom {
                    if y >= chart_top && y < h as i32 {
                        let color = if y == fill_y {
                            accent
                        } else {
                            [accent[0] / 3, accent[1] / 3, accent[2] / 3]
                        };
                        canvas.put_pixel(x as u32, y as u32, Rgb(color));
                    }
                }
            }
        } else {
            // Horizontal progress bar fallback
            let bar_w = ((clamped / 100.0) * chart_w as f32) as i32;
            for y in (chart_bottom - 8)..chart_bottom {
                for x in chart_left..chart_right {
                    let c = if x - chart_left <= bar_w { accent } else { [40, 44, 54] };
                    canvas.put_pixel(x as u32, y as u32, Rgb(c));
                }
            }
        }

        draw_rounded_border(&mut canvas, [46, 52, 66]);
        self.draw_text(&mut canvas, label, (h as f32) * 0.17, [165, 175, 195], TitleAlign::Top, false);
        self.draw_text(&mut canvas, value_text, (h as f32) * 0.27, [255, 255, 255], TitleAlign::Middle, true);
        canvas
    }

    fn load_app_icon_rgba(
        &mut self,
        app_path: &str,
        w: u32,
        h: u32,
        has_title: bool,
    ) -> Option<RgbaImage> {
        let key = app_path.trim().to_ascii_lowercase();
        let raw_opt = if let Some(cached) = self.app_icon_cache.get(&key) {
            cached.clone()
        } else {
            let extracted = extract_app_icon_rgba(app_path, 96);
            if self.app_icon_cache.len() > 256 {
                self.app_icon_cache.clear();
            }
            self.app_icon_cache.insert(key, extracted.clone());
            extracted
        };
        let raw = raw_opt?;
        let target_side = if has_title {
            ((w.min(h) as f32) * 0.56).round().max(24.0) as u32
        } else {
            ((w.min(h) as f32) * 0.72).round().max(28.0) as u32
        };
        if raw.width() == target_side && raw.height() == target_side {
            Some(raw)
        } else {
            Some(
                DynamicImage::ImageRgba8(raw)
                    .resize(target_side, target_side, FilterType::Lanczos3)
                    .to_rgba8(),
            )
        }
    }

    fn load_favicon_rgba(
        &mut self,
        path: &Path,
        w: u32,
        h: u32,
        has_title: bool,
    ) -> Option<RgbaImage> {
        let key = path.to_path_buf();
        let raw_opt = if let Some(cached) = self.favicon_cache.get(&key) {
            cached.clone()
        } else {
            let decoded = image::open(path).ok().map(|img| img.to_rgba8());
            if self.favicon_cache.len() > 256 {
                self.favicon_cache.clear();
            }
            self.favicon_cache.insert(key, decoded.clone());
            decoded
        };
        let raw = raw_opt?;
        let target_side = if has_title {
            ((w.min(h) as f32) * 0.56).round().max(24.0) as u32
        } else {
            ((w.min(h) as f32) * 0.72).round().max(28.0) as u32
        };
        if raw.width() == target_side && raw.height() == target_side {
            Some(raw)
        } else {
            let (iw, ih) = (raw.width(), raw.height());
            let scale = target_side as f32 / iw.max(ih).max(1) as f32;
            let nw = ((iw as f32 * scale).round() as u32).max(1);
            let nh = ((ih as f32 * scale).round() as u32).max(1);
            Some(
                DynamicImage::ImageRgba8(raw)
                    .resize(nw, nh, FilterType::Lanczos3)
                    .to_rgba8(),
            )
        }
    }

    fn load_image_rgba(&mut self, path: &Path, w: u32, h: u32) -> Option<RgbaImage> {
        let key = path.to_path_buf();
        if let Some(cached) = self.source_cache.get(&key) {
            if cached.width() == w && cached.height() == h {
                return Some(cached.clone());
            }
        }
        let img = image::open(path).ok()?;
        let (iw, ih) = img.dimensions();
        let resized = if iw == w && ih == h {
            img.to_rgba8()
        } else {
            // Preserve aspect ratio if non-square, otherwise exact fit
            if iw == ih {
                img.resize_exact(w, h, FilterType::Lanczos3).to_rgba8()
            } else {
                img.resize(w, h, FilterType::Lanczos3).to_rgba8()
            }
        };
        if self.source_cache.len() > 256 {
            self.source_cache.clear();
        }
        self.source_cache.insert(key, resized.clone());
        Some(resized)
    }

    fn draw_text(
        &self,
        canvas: &mut RgbImage,
        text: &str,
        font_size: f32,
        color: [u8; 3],
        align: TitleAlign,
        outline: bool,
    ) {
        let Some(ref font) = self.font else { return };
        let w = canvas.width() as f32;
        let h = canvas.height() as f32;

        // Clean up Elgato's multi-newline spacer tricks gently while keeping real line breaks
        let lines: Vec<&str> = text.split('\n').collect();
        let non_empty_count = lines.len().max(1);

        // Auto-shrink slightly if a line is wider than canvas
        let mut px = font_size.clamp(9.0, 28.0);
        let max_w = w - 6.0;
        for _ in 0..8 {
            let scaled = font.as_scaled(PxScale::from(px));
            let widest = lines
                .iter()
                .map(|l| measure_line_width(&scaled, l))
                .fold(0.0f32, f32::max);
            if widest <= max_w || px <= 9.0 {
                break;
            }
            px = (px - 1.2).max(9.0);
        }

        let scale = PxScale::from(px);
        let scaled = font.as_scaled(scale);
        let ascent = scaled.ascent();
        let descent = scaled.descent();
        let line_h = (ascent - descent + 1.5).max(px * 0.9);
        let total_h = line_h * non_empty_count as f32;

        let start_y = match align {
            TitleAlign::Top => 4.0 + ascent,
            TitleAlign::Middle => ((h - total_h) * 0.5) + ascent,
            TitleAlign::Bottom => (h - 5.0 - total_h) + ascent,
        };

        for (i, line) in lines.iter().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let lw = measure_line_width(&scaled, line);
            let start_x = ((w - lw) * 0.5).max(2.0);
            let baseline_y = start_y + (i as f32) * line_h;

            if outline {
                for &(ox, oy) in &[
                    (-1.0, -1.0),
                    (0.0, -1.0),
                    (1.0, -1.0),
                    (-1.0, 0.0),
                    (1.0, 0.0),
                    (-1.0, 1.0),
                    (0.0, 1.0),
                    (1.0, 1.0),
                ] {
                    rasterize_line(canvas, font, scale, line, start_x + ox, baseline_y + oy, [0, 0, 0]);
                }
            }
            rasterize_line(canvas, font, scale, line, start_x, baseline_y, color);
        }
    }
}

pub(crate) const ALLO_REGULAR: &[u8] = include_bytes!("../assets/fonts/AlloClean-Regular.ttf");
pub(crate) const ALLO_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/AlloClean-SemiBold.ttf");
pub(crate) const ALLO_BOLD: &[u8] = include_bytes!("../assets/fonts/AlloClean-Bold.ttf");

/// Bold face for key titles and widgets: bundled Allo Clean Bold, falling back to system fonts.
pub(crate) fn load_system_font() -> Option<FontVec> {
    if let Ok(font) = FontVec::try_from_vec(ALLO_BOLD.to_vec()) {
        return Some(font);
    }
    let candidates = [
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ];
    for p in candidates {
        if let Ok(bytes) = std::fs::read(p) {
            if let Ok(font) = FontVec::try_from_vec(bytes) {
                return Some(font);
            }
        }
    }
    None
}

pub(crate) fn measure_line_width<F: Font>(scaled: &ab_glyph::PxScaleFont<&F>, line: &str) -> f32 {
    let mut width = 0.0f32;
    let mut prev = None;
    for ch in line.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            width += scaled.kern(p, gid);
        }
        width += scaled.h_advance(gid);
        prev = Some(gid);
    }
    width
}

pub(crate) fn rasterize_line(
    canvas: &mut RgbImage,
    font: &FontVec,
    scale: PxScale,
    line: &str,
    start_x: f32,
    baseline_y: f32,
    color: [u8; 3],
) {
    rasterize_line_alpha(canvas, font, scale, line, start_x, baseline_y, color, 1.0);
}

fn rasterize_line_alpha(
    canvas: &mut RgbImage,
    font: &FontVec,
    scale: PxScale,
    line: &str,
    start_x: f32,
    baseline_y: f32,
    color: [u8; 3],
    opacity: f32,
) {
    let scaled = font.as_scaled(scale);
    let mut pen_x = start_x;
    let mut prev = None;
    let w = canvas.width() as i32;
    let h = canvas.height() as i32;
    let opacity = opacity.clamp(0.0, 1.0);

    for ch in line.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            pen_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(scale, point(pen_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let a = (cov * opacity).clamp(0.0, 1.0);
                if a <= 0.01 {
                    return;
                }
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px >= 0 && px < w && py >= 0 && py < h {
                    let dst = canvas.get_pixel_mut(px as u32, py as u32);
                    let inv = 1.0 - a;
                    dst.0[0] = (color[0] as f32 * a + dst.0[0] as f32 * inv) as u8;
                    dst.0[1] = (color[1] as f32 * a + dst.0[1] as f32 * inv) as u8;
                    dst.0[2] = (color[2] as f32 * a + dst.0[2] as f32 * inv) as u8;
                }
            });
        }
        pen_x += scaled.h_advance(gid);
        prev = Some(gid);
    }
}

fn alpha_blit_centered(dst: &mut RgbImage, src: &RgbaImage) {
    let ox = dst.width().saturating_sub(src.width()) / 2;
    let oy = dst.height().saturating_sub(src.height()) / 2;
    alpha_blit_at(dst, src, ox, oy);
}

pub(crate) fn alpha_blit_at(dst: &mut RgbImage, src: &RgbaImage, ox: u32, oy: u32) {
    for sy in 0..src.height() {
        let dy = oy + sy;
        if dy >= dst.height() {
            continue;
        }
        for sx in 0..src.width() {
            let dx = ox + sx;
            if dx >= dst.width() {
                continue;
            }
            let sp = src.get_pixel(sx, sy).0;
            let a = sp[3] as f32 / 255.0;
            if a <= 0.0 {
                continue;
            }
            let dp = dst.get_pixel_mut(dx, dy);
            if a >= 0.999 {
                dp.0 = [sp[0], sp[1], sp[2]];
            } else {
                let inv = 1.0 - a;
                dp.0[0] = (sp[0] as f32 * a + dp.0[0] as f32 * inv) as u8;
                dp.0[1] = (sp[1] as f32 * a + dp.0[1] as f32 * inv) as u8;
                dp.0[2] = (sp[2] as f32 * a + dp.0[2] as f32 * inv) as u8;
            }
        }
    }
}

pub fn encode_for_device(img: RgbImage, spec: DeviceSpec) -> Vec<u8> {
    let transformed = match spec.transform {
        ImageTransform::None => img,
        ImageTransform::Rotate180 => rotate180(&img),
        ImageTransform::Rotate90Cw => rotate90(&img),
    };
    let mut out = Vec::with_capacity(4096);
    match spec.image_format {
        ImageFormat::Jpeg => {
            let mut enc = JpegEncoder::new_with_quality(&mut out, 90);
            let _ = enc.encode_image(&transformed);
        }
        ImageFormat::Bmp => {
            let _ = DynamicImage::ImageRgb8(transformed)
                .write_to(&mut Cursor::new(&mut out), ImgFmt::Bmp);
        }
    }
    out
}

pub(crate) fn draw_rounded_border(canvas: &mut RgbImage, color: [u8; 3]) {
    let w = canvas.width();
    let h = canvas.height();
    for x in 3..(w - 3) {
        canvas.put_pixel(x, 1, Rgb(color));
        canvas.put_pixel(x, h - 2, Rgb(color));
    }
    for y in 3..(h - 3) {
        canvas.put_pixel(1, y, Rgb(color));
        canvas.put_pixel(w - 2, y, Rgb(color));
    }
}

pub(crate) fn fill_rect(canvas: &mut RgbImage, x0: i32, y0: i32, x1: i32, y1: i32, c: [u8; 3]) {
    let w = canvas.width() as i32;
    let h = canvas.height() as i32;
    for y in y0.max(0)..y1.min(h) {
        for x in x0.max(0)..x1.min(w) {
            canvas.put_pixel(x as u32, y as u32, Rgb(c));
        }
    }
}

pub(crate) fn draw_line(canvas: &mut RgbImage, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32, c: [u8; 3]) {
    let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
    let r = thickness / 2;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let cx = x0 + ((x1 - x0) as f32 * t).round() as i32;
        let cy = y0 + ((y1 - y0) as f32 * t).round() as i32;
        fill_rect(canvas, cx - r, cy - r, cx + r + 1, cy + r + 1, c);
    }
}

fn draw_circle(canvas: &mut RgbImage, cx: i32, cy: i32, radius: i32, c: [u8; 3], filled: bool) {
    let w = canvas.width() as i32;
    let h = canvas.height() as i32;
    let r2 = radius * radius;
    let inner2 = (radius - 3).max(0) * (radius - 3).max(0);
    for y in (cy - radius).max(0)..=(cy + radius).min(h - 1) {
        for x in (cx - radius).max(0)..=(cx + radius).min(w - 1) {
            let d2 = (x - cx) * (x - cx) + (y - cy) * (y - cy);
            if d2 <= r2 && (filled || d2 >= inner2) {
                canvas.put_pixel(x as u32, y as u32, Rgb(c));
            }
        }
    }
}

fn draw_builtin_icon(canvas: &mut RgbImage, name: &str, has_title: bool, color: [u8; 3]) {
    let w = canvas.width() as i32;
    let h = canvas.height() as i32;
    let cx = w / 2;
    let cy = if has_title { (h * 39) / 100 } else { h / 2 };
    let white = color;
    let mint = color;

    match name {
        "back" => {
            draw_line(canvas, cx - 12, cy, cx + 12, cy, 3, white);
            draw_line(canvas, cx - 12, cy, cx - 3, cy - 9, 3, white);
            draw_line(canvas, cx - 12, cy, cx - 3, cy + 9, 3, white);
        }
        "folder" => {
            // Crisp outline folder
            draw_line(canvas, cx - 15, cy - 11, cx - 3, cy - 11, 3, mint);
            draw_line(canvas, cx - 3, cy - 11, cx + 1, cy - 7, 3, mint);
            draw_line(canvas, cx + 1, cy - 7, cx + 15, cy - 7, 3, mint);
            draw_line(canvas, cx + 15, cy - 7, cx + 15, cy + 11, 3, mint);
            draw_line(canvas, cx + 15, cy + 11, cx - 15, cy + 11, 3, mint);
            draw_line(canvas, cx - 15, cy + 11, cx - 15, cy - 11, 3, mint);
        }
        "screenshot" => {
            // Four corner viewfinder brackets
            draw_line(canvas, cx - 13, cy - 11, cx - 6, cy - 11, 3, white);
            draw_line(canvas, cx - 13, cy - 11, cx - 13, cy - 4, 3, white);
            draw_line(canvas, cx + 6, cy - 11, cx + 13, cy - 11, 3, white);
            draw_line(canvas, cx + 13, cy - 11, cx + 13, cy - 4, 3, white);
            draw_line(canvas, cx - 13, cy + 11, cx - 6, cy + 11, 3, white);
            draw_line(canvas, cx - 13, cy + 11, cx - 13, cy + 4, 3, white);
            draw_line(canvas, cx + 6, cy + 11, cx + 13, cy + 11, 3, white);
            draw_line(canvas, cx + 13, cy + 11, cx + 13, cy + 4, 3, white);
        }
        "desktop" => {
            draw_line(canvas, cx - 14, cy - 11, cx + 14, cy - 11, 3, white);
            draw_line(canvas, cx + 14, cy - 11, cx + 14, cy + 5, 3, white);
            draw_line(canvas, cx + 14, cy + 5, cx - 14, cy + 5, 3, white);
            draw_line(canvas, cx - 14, cy + 5, cx - 14, cy - 11, 3, white);
            draw_line(canvas, cx, cy + 5, cx, cy + 12, 3, white);
            draw_line(canvas, cx - 7, cy + 12, cx + 7, cy + 12, 3, white);
        }
        "audio" | "headphones" => {
            draw_circle(canvas, cx, cy - 1, 12, white, false);
            fill_rect(canvas, cx - 14, cy + 2, cx + 15, cy + 15, *canvas.get_pixel(0, 0).0.as_slice().first().map(|_| &canvas.get_pixel(0, 0).0).unwrap_or(&[0, 0, 0]));
            fill_rect(canvas, cx - 14, cy + 1, cx - 9, cy + 11, white);
            fill_rect(canvas, cx + 10, cy + 1, cx + 15, cy + 11, white);
        }
        "clock" => {
            draw_circle(canvas, cx, cy, 12, white, false);
            draw_line(canvas, cx, cy, cx, cy - 7, 2, white);
            draw_line(canvas, cx, cy, cx + 6, cy + 3, 2, white);
        }
        "cpu" => {
            draw_line(canvas, cx - 9, cy - 9, cx + 9, cy - 9, 2, white);
            draw_line(canvas, cx + 9, cy - 9, cx + 9, cy + 9, 2, white);
            draw_line(canvas, cx + 9, cy + 9, cx - 9, cy + 9, 2, white);
            draw_line(canvas, cx - 9, cy + 9, cx - 9, cy - 9, 2, white);
            for d in [-5, 0, 5] {
                draw_line(canvas, cx + d, cy - 14, cx + d, cy - 9, 2, white);
                draw_line(canvas, cx + d, cy + 9, cx + d, cy + 14, 2, white);
                draw_line(canvas, cx - 14, cy + d, cx - 9, cy + d, 2, white);
                draw_line(canvas, cx + 9, cy + d, cx + 14, cy + d, 2, white);
            }
        }
        "ram" => {
            draw_line(canvas, cx - 14, cy - 6, cx + 14, cy - 6, 2, white);
            draw_line(canvas, cx + 14, cy - 6, cx + 14, cy + 6, 2, white);
            draw_line(canvas, cx + 14, cy + 6, cx - 14, cy + 6, 2, white);
            draw_line(canvas, cx - 14, cy + 6, cx - 14, cy - 6, 2, white);
            for d in [-8, -2, 4, 10] {
                fill_rect(canvas, cx + d - 2, cy - 2, cx + d + 1, cy + 3, white);
            }
        }
        "timer" => {
            draw_circle(canvas, cx, cy + 2, 11, white, false);
            draw_line(canvas, cx - 5, cy - 12, cx + 5, cy - 12, 2, white);
            draw_line(canvas, cx, cy + 2, cx + 5, cy - 3, 2, white);
        }
        "next_page" => {
            draw_line(canvas, cx - 6, cy - 11, cx + 7, cy, 3, white);
            draw_line(canvas, cx + 7, cy, cx - 6, cy + 11, 3, white);
        }
        "prev_page" => {
            draw_line(canvas, cx + 6, cy - 11, cx - 7, cy, 3, white);
            draw_line(canvas, cx - 7, cy, cx + 6, cy + 11, 3, white);
        }
        "play_pause" => {
            draw_line(canvas, cx - 12, cy - 9, cx + 1, cy, 3, white);
            draw_line(canvas, cx + 1, cy, cx - 12, cy + 9, 3, white);
            draw_line(canvas, cx - 12, cy - 9, cx - 12, cy + 9, 3, white);
            fill_rect(canvas, cx + 5, cy - 9, cx + 8, cy + 10, white);
            fill_rect(canvas, cx + 11, cy - 9, cx + 14, cy + 10, white);
        }
        "mute" => {
            draw_line(canvas, cx - 4, cy - 11, cx + 4, cy - 11, 3, white);
            draw_line(canvas, cx - 4, cy - 11, cx - 4, cy + 2, 3, white);
            draw_line(canvas, cx + 4, cy - 11, cx + 4, cy + 2, 3, white);
            draw_line(canvas, cx - 4, cy + 2, cx + 4, cy + 2, 3, white);
            draw_line(canvas, cx, cy + 6, cx, cy + 12, 3, white);
            draw_line(canvas, cx - 13, cy - 12, cx + 13, cy + 12, 3, white);
        }
        "vol_up" => {
            draw_line(canvas, cx - 14, cy - 4, cx - 8, cy - 4, 3, white);
            draw_line(canvas, cx - 8, cy - 4, cx - 1, cy - 10, 3, white);
            draw_line(canvas, cx - 1, cy - 10, cx - 1, cy + 10, 3, white);
            draw_line(canvas, cx - 1, cy + 10, cx - 8, cy + 4, 3, white);
            draw_line(canvas, cx - 8, cy + 4, cx - 14, cy + 4, 3, white);
            draw_line(canvas, cx - 14, cy - 4, cx - 14, cy + 4, 3, white);
            draw_line(canvas, cx + 5, cy, cx + 15, cy, 3, white);
            draw_line(canvas, cx + 10, cy - 5, cx + 10, cy + 5, 3, white);
        }
        "vol_down" => {
            draw_line(canvas, cx - 14, cy - 4, cx - 8, cy - 4, 3, white);
            draw_line(canvas, cx - 8, cy - 4, cx - 1, cy - 10, 3, white);
            draw_line(canvas, cx - 1, cy - 10, cx - 1, cy + 10, 3, white);
            draw_line(canvas, cx - 1, cy + 10, cx - 8, cy + 4, 3, white);
            draw_line(canvas, cx - 8, cy + 4, cx - 14, cy + 4, 3, white);
            draw_line(canvas, cx - 14, cy - 4, cx - 14, cy + 4, 3, white);
            draw_line(canvas, cx + 5, cy, cx + 15, cy, 3, white);
        }
        "brightness" => {
            draw_circle(canvas, cx, cy, 7, white, false);
            for &(dx, dy) in &[
                (0, -13), (0, 13), (-13, 0), (13, 0),
                (-9, -9), (9, -9), (-9, 9), (9, 9),
            ] {
                fill_rect(canvas, cx + dx - 1, cy + dy - 1, cx + dx + 2, cy + dy + 2, white);
            }
        }
        "sleep" => {
            let bg = canvas.get_pixel(0, 0).0;
            draw_circle(canvas, cx, cy, 12, white, true);
            draw_circle(canvas, cx - 5, cy - 4, 10, bg, true);
        }
        "web" => {
            draw_circle(canvas, cx, cy, 12, white, false);
            draw_line(canvas, cx - 11, cy, cx + 11, cy, 2, white);
            draw_line(canvas, cx, cy - 11, cx, cy + 11, 2, white);
        }
        "terminal" | "cmd" => {
            draw_line(canvas, cx - 11, cy - 7, cx - 3, cy, 3, white);
            draw_line(canvas, cx - 3, cy, cx - 11, cy + 7, 3, white);
            fill_rect(canvas, cx + 1, cy + 5, cx + 12, cy + 8, white);
        }
        "hotkey" => {
            draw_line(canvas, cx - 13, cy - 7, cx + 13, cy - 7, 2, white);
            draw_line(canvas, cx + 13, cy - 7, cx + 13, cy + 7, 2, white);
            draw_line(canvas, cx + 13, cy + 7, cx - 13, cy + 7, 2, white);
            draw_line(canvas, cx - 13, cy + 7, cx - 13, cy - 7, 2, white);
            draw_line(canvas, cx - 7, cy + 2, cx + 7, cy + 2, 2, white);
        }
        "text" => {
            fill_rect(canvas, cx - 11, cy - 10, cx + 11, cy - 7, white);
            fill_rect(canvas, cx - 2, cy - 10, cx + 2, cy + 11, white);
        }
        "open" => {
            draw_line(canvas, cx - 8, cy + 8, cx + 8, cy - 8, 3, white);
            draw_line(canvas, cx - 1, cy - 8, cx + 8, cy - 8, 3, white);
            draw_line(canvas, cx + 8, cy - 8, cx + 8, cy + 1, 3, white);
        }
        _ => {
            draw_rounded_border(canvas, [65, 72, 90]);
        }
    }
}
