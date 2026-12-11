use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{FilterType, rotate90, rotate180};
use image::{DynamicImage, GenericImageView, ImageFormat as ImgFmt, Rgb, RgbImage, RgbaImage};

use crate::protocol::{DeviceSpec, ImageFormat, ImageTransform};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TileSpec {
    pub bg: [u8; 3],
    pub image_path: Option<String>,
    pub icon: Option<String>,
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
            bg: [18, 20, 26],
            image_path: None,
            icon: None,
            title: None,
            title_color: [255, 255, 255],
            title_align: TitleAlign::Bottom,
            font_size_x10: 135,
            outline: true,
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
    font: Option<FontVec>,
    source_cache: HashMap<PathBuf, RgbaImage>,
    encoded_cache: HashMap<(TileSpec, u32, u32), Vec<u8>>,
    blank_cache: HashMap<(u32, u32), Vec<u8>>,
}

impl Renderer {
    pub fn new() -> Self {
        let font = load_system_font();
        Self {
            font,
            source_cache: HashMap::new(),
            encoded_cache: HashMap::new(),
            blank_cache: HashMap::new(),
        }
    }

    pub fn clear_caches(&mut self) {
        self.source_cache.clear();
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

        // 1. Draw image file if present
        if let Some(ref path_str) = tile.image_path {
            if !path_str.is_empty() {
                if let Some(src) = self.load_image_rgba(Path::new(path_str), w, h) {
                    alpha_blit_centered(&mut canvas, &src);
                }
            }
        } else if let Some(ref icon_name) = tile.icon {
            // 2. Draw built-in procedural vector icon
            draw_builtin_icon(&mut canvas, icon_name, tile.title.is_some());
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

        // 4. Pressed visual feedback (crisp accent border + slight brighten)
        if tile.pressed {
            for y in 0..h {
                for x in 0..w {
                    if x < 3 || y < 3 || x >= w - 3 || y >= h - 3 {
                        canvas.put_pixel(x, y, Rgb([90, 200, 255]));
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

fn load_system_font() -> Option<FontVec> {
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

fn measure_line_width<F: Font>(scaled: &ab_glyph::PxScaleFont<&F>, line: &str) -> f32 {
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

fn rasterize_line(
    canvas: &mut RgbImage,
    font: &FontVec,
    scale: PxScale,
    line: &str,
    start_x: f32,
    baseline_y: f32,
    color: [u8; 3],
) {
    let scaled = font.as_scaled(scale);
    let mut pen_x = start_x;
    let mut prev = None;
    let w = canvas.width() as i32;
    let h = canvas.height() as i32;

    for ch in line.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            pen_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(scale, point(pen_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                if cov <= 0.01 {
                    return;
                }
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px >= 0 && px < w && py >= 0 && py < h {
                    let dst = canvas.get_pixel_mut(px as u32, py as u32);
                    let a = cov.clamp(0.0, 1.0);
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

fn draw_rounded_border(canvas: &mut RgbImage, color: [u8; 3]) {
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

fn fill_rect(canvas: &mut RgbImage, x0: i32, y0: i32, x1: i32, y1: i32, c: [u8; 3]) {
    let w = canvas.width() as i32;
    let h = canvas.height() as i32;
    for y in y0.max(0)..y1.min(h) {
        for x in x0.max(0)..x1.min(w) {
            canvas.put_pixel(x as u32, y as u32, Rgb(c));
        }
    }
}

fn draw_line(canvas: &mut RgbImage, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32, c: [u8; 3]) {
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

fn draw_builtin_icon(canvas: &mut RgbImage, name: &str, has_title: bool) {
    let w = canvas.width() as i32;
    let h = canvas.height() as i32;
    let cx = w / 2;
    let cy = if has_title { (h * 40) / 100 } else { h / 2 };

    match name {
        "back" => {
            draw_rounded_border(canvas, [70, 95, 130]);
            let c = [225, 235, 255];
            // Curved/angled back arrow
            draw_line(canvas, cx - 12, cy, cx + 12, cy, 4, c);
            draw_line(canvas, cx - 12, cy, cx - 2, cy - 10, 4, c);
            draw_line(canvas, cx - 12, cy, cx - 2, cy + 10, 4, c);
        }
        "folder" => {
            let c = [245, 185, 65];
            fill_rect(canvas, cx - 18, cy - 13, cx - 2, cy - 8, c);
            fill_rect(canvas, cx - 18, cy - 9, cx + 18, cy + 13, c);
            fill_rect(canvas, cx - 15, cy - 5, cx + 15, cy + 10, [215, 155, 45]);
        }
        "next_page" => {
            let c = [110, 210, 255];
            draw_line(canvas, cx - 8, cy - 12, cx + 8, cy, 4, c);
            draw_line(canvas, cx + 8, cy, cx - 8, cy + 12, 4, c);
        }
        "prev_page" => {
            let c = [110, 210, 255];
            draw_line(canvas, cx + 8, cy - 12, cx - 8, cy, 4, c);
            draw_line(canvas, cx - 8, cy, cx + 8, cy + 12, 4, c);
        }
        "play_pause" => {
            let c = [90, 230, 140];
            for dx in 0..14 {
                let half = ((14 - dx) * 10) / 14;
                fill_rect(canvas, cx - 14 + dx, cy - half, cx - 13 + dx, cy + half + 1, c);
            }
            fill_rect(canvas, cx + 4, cy - 10, cx + 8, cy + 11, c);
            fill_rect(canvas, cx + 11, cy - 10, cx + 15, cy + 11, c);
        }
        "mute" => {
            let c = [245, 95, 95];
            fill_rect(canvas, cx - 16, cy - 6, cx - 8, cy + 7, c);
            for dx in 0..9 {
                fill_rect(canvas, cx - 8 + dx, cy - 6 - dx, cx - 7 + dx, cy + 7 + dx, c);
            }
            draw_line(canvas, cx + 5, cy - 7, cx + 17, cy + 7, 3, c);
            draw_line(canvas, cx + 17, cy - 7, cx + 5, cy + 7, 3, c);
        }
        "vol_up" => {
            let c = [100, 215, 255];
            fill_rect(canvas, cx - 17, cy - 6, cx - 9, cy + 7, c);
            for dx in 0..9 {
                fill_rect(canvas, cx - 9 + dx, cy - 6 - dx, cx - 8 + dx, cy + 7 + dx, c);
            }
            fill_rect(canvas, cx + 6, cy - 2, cx + 18, cy + 2, c);
            fill_rect(canvas, cx + 10, cy - 6, cx + 14, cy + 6, c);
        }
        "vol_down" => {
            let c = [100, 185, 240];
            fill_rect(canvas, cx - 17, cy - 6, cx - 9, cy + 7, c);
            for dx in 0..9 {
                fill_rect(canvas, cx - 9 + dx, cy - 6 - dx, cx - 8 + dx, cy + 7 + dx, c);
            }
            fill_rect(canvas, cx + 6, cy - 2, cx + 18, cy + 2, c);
        }
        "brightness" => {
            let c = [255, 215, 80];
            draw_circle(canvas, cx, cy, 8, c, true);
            for &(dx, dy) in &[
                (0, -14), (0, 14), (-14, 0), (14, 0),
                (-10, -10), (10, -10), (-10, 10), (10, 10),
            ] {
                fill_rect(canvas, cx + dx - 1, cy + dy - 1, cx + dx + 2, cy + dy + 2, c);
            }
        }
        "sleep" => {
            let c = [165, 140, 255];
            draw_circle(canvas, cx, cy, 13, c, true);
            draw_circle(canvas, cx + 6, cy - 4, 11, [18, 20, 26], true);
        }
        "web" => {
            let c = [95, 195, 255];
            draw_circle(canvas, cx, cy, 13, c, false);
            draw_line(canvas, cx - 12, cy, cx + 12, cy, 2, c);
            draw_line(canvas, cx, cy - 12, cx, cy + 12, 2, c);
        }
        "terminal" | "cmd" => {
            let c = [90, 235, 150];
            draw_rounded_border(canvas, [50, 95, 70]);
            draw_line(canvas, cx - 12, cy - 8, cx - 3, cy, 3, c);
            draw_line(canvas, cx - 3, cy, cx - 12, cy + 8, 3, c);
            fill_rect(canvas, cx + 1, cy + 5, cx + 13, cy + 8, c);
        }
        "hotkey" => {
            let c = [200, 145, 255];
            draw_rounded_border(canvas, [85, 65, 120]);
            fill_rect(canvas, cx - 14, cy - 8, cx + 14, cy + 8, [45, 38, 65]);
            draw_line(canvas, cx - 14, cy - 8, cx + 14, cy - 8, 2, c);
            draw_line(canvas, cx - 14, cy + 8, cx + 14, cy + 8, 2, c);
        }
        "text" => {
            let c = [255, 195, 110];
            fill_rect(canvas, cx - 12, cy - 11, cx + 12, cy - 7, c);
            fill_rect(canvas, cx - 2, cy - 11, cx + 2, cy + 12, c);
        }
        "open" => {
            let c = [110, 220, 210];
            draw_rounded_border(canvas, [55, 100, 95]);
            draw_line(canvas, cx - 8, cy + 8, cx + 8, cy - 8, 3, c);
            draw_line(canvas, cx - 1, cy - 8, cx + 8, cy - 8, 3, c);
            draw_line(canvas, cx + 8, cy - 8, cx + 8, cy + 1, 3, c);
        }
        _ => {
            draw_rounded_border(canvas, [65, 72, 90]);
        }
    }
}
