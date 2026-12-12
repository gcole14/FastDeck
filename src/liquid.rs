use super::{measure_line_width, rasterize_line, rasterize_line_alpha};
use crate::netmon::{self, NetworkOptions};
use crate::sysmon;
use crate::usage::{self, Provider, UsageOptions};
use ab_glyph::{Font, FontVec, PxScale};
use image::{Rgb, RgbImage};
use std::{f32::consts::TAU, sync::LazyLock, time::Instant};

type Color = [u8; 3];
const BG: Color = [14, 16, 22];
static FONT: LazyLock<Option<FontVec>> = LazyLock::new(|| {
    std::fs::read(r"C:\Windows\Fonts\seguisb.ttf")
        .ok()
        .and_then(|b| FontVec::try_from_vec(b).ok())
        .or_else(super::load_system_font)
});
static START: LazyLock<Instant> = LazyLock::new(Instant::now);
fn mix(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t + 0.5) as u8)
}
#[derive(Clone, Copy)]
pub struct Wave {
    pub amplitude: f32,
    pub cycles: f32,
    pub period: f32,
    pub phase: f32,
}
impl Wave {
    fn height(self, x: f32, t: f32) -> f32 {
        self.amplitude * ((x * self.cycles + t / self.period + self.phase) * TAU).sin()
    }
}
pub struct LiquidUsageWidget {
    icon: Option<(u32, u16, image::RgbaImage)>,
    pub provider: Provider,
    pub weekly: bool,
    pub stops: [(f32, Color); 4],
    pub back: Color,
    pub waves: [Wave; 2],
    from: Option<f32>,
    target: Option<f32>,
    changed: Instant,
}
impl LiquidUsageWidget {
    pub fn new(provider: Provider, weekly: bool) -> Self {
        let (colors, back, phase) = match provider {
            Provider::Codex => (
                [
                    [241, 148, 255],
                    [188, 66, 238],
                    [131, 26, 208],
                    [60, 0, 130],
                ],
                [147, 40, 204],
                0.55,
            ),
            Provider::Claude => (
                [[255, 188, 86], [255, 128, 30], [254, 77, 8], [192, 5, 2]],
                [241, 83, 6],
                0.55,
            ),
            Provider::Antigravity => (
                [[65, 244, 250], [31, 174, 255], [10, 111, 249], [0, 17, 176]],
                [18, 116, 200],
                -0.06,
            ),
        };
        Self {
            icon: None,
            provider,
            weekly,
            stops: std::array::from_fn(|i| ([0., 0.115, 0.46, 1.][i], colors[i])),
            back,
            waves: [
                Wave {
                    amplitude: 0.048,
                    cycles: 0.98,
                    period: 8.6,
                    phase,
                },
                Wave {
                    amplitude: 0.031,
                    cycles: 1.34,
                    period: -7.2,
                    phase: phase + 0.48,
                },
            ],
            from: None,
            target: None,
            changed: Instant::now(),
        }
    }
    fn value(&self, now: Instant) -> Option<f32> {
        let end = self.target?;
        let u = (now.duration_since(self.changed).as_secs_f32() / 1.5).min(1.);
        let start = self.from.unwrap_or(end);
        Some(start + (end - start) * u * u * (3. - 2. * u))
    }
    pub fn render(
        &mut self,
        w: u32,
        h: u32,
        remaining: Option<f32>,
        icon_scale: f32,
    ) -> RgbImage {
        let now = Instant::now();
        if self.target != remaining {
            // Keep the last level through a brief reset gap, but show a dash
            // until the provider has actually confirmed the new balance.
            self.from = self.value(now).or_else(|| {
                self.from
                    .filter(|_| now.duration_since(self.changed).as_secs() < 150)
            });
            self.target = remaining;
            self.changed = now;
        }
        self.frame(
            w,
            h,
            self.value(now),
            START.elapsed().as_secs_f64(),
            icon_scale,
        )
    }
    fn draw_icon(&mut self, img: &mut RgbImage, icon_scale: f32) {
        let (w, h) = img.dimensions();
        let side = w.min(h);
        let mult = icon_scale.clamp(0.5, 1.6);
        let scale_key = (mult * 100.0).round() as u16;
        if self
            .icon
            .as_ref()
            .is_none_or(|(size, sk, _)| *size != side || *sk != scale_key)
        {
            let bytes: &[u8] = match self.provider {
                Provider::Codex => include_bytes!("../assets/codex.png"),
                Provider::Claude => include_bytes!("../assets/claude.png"),
                Provider::Antigravity => include_bytes!("../assets/antigravity.png"),
            };
            let source = image::load_from_memory(bytes)
                .expect("embedded widget icon")
                .into_rgba8();
            // Trim transparent padding before sizing the visible mark.
            let (mut left, mut top) = source.dimensions();
            let (mut right, mut bottom) = (0, 0);
            for (x, y, p) in source.enumerate_pixels() {
                if p[3] > 8 {
                    left = left.min(x);
                    top = top.min(y);
                    right = right.max(x + 1);
                    bottom = bottom.max(y + 1);
                }
            }
            let (iw, ih) = (right - left, bottom - top);
            let max_w = (0.43 * mult).min(0.86);
            let max_h = (0.37 * mult).min(0.56);
            let scale = side as f32 * (max_w / iw as f32).min(max_h / ih as f32);
            let crop = image::imageops::crop_imm(&source, left, top, iw, ih);
            let mut icon = image::imageops::resize(
                &crop.to_image(),
                ((iw as f32 * scale).round() as u32).max(1),
                ((ih as f32 * scale).round() as u32).max(1),
                image::imageops::FilterType::Lanczos3,
            );
            for pixel in icon.pixels_mut() {
                pixel.0[..3].fill(255);
            }
            self.icon = Some((side, scale_key, icon));
        }
        let (_, _, icon) = self.icon.as_ref().unwrap();
        super::alpha_blit_at(
            img,
            icon,
            w.saturating_sub(icon.width()) / 2,
            (h * 74 / 100).saturating_sub(icon.height()) / 2,
        );
    }
    fn frame(
        &mut self,
        w: u32,
        h: u32,
        value: Option<f32>,
        seconds: f64,
        icon_scale: f32,
    ) -> RgbImage {
        let mut img = RgbImage::from_pixel(w, h, Rgb(BG));
        let level = value.unwrap_or_default() / 100.;
        let fade = (level.min(1. - level) / 0.10).clamp(0., 1.);
        let times = self
            .waves
            .map(|wave| (seconds % wave.period.abs() as f64) as f32);
        let rear = mix(BG, self.back, 0.62);
        if level > 0. {
            for x in 0..w {
                let u = (x as f32 + 0.5) / w as f32;
                let [front, back] = std::array::from_fn(|i| {
                    h as f32 * (1. - level + fade * self.waves[i].height(u, times[i]))
                });
                let depth = (h as f32 - front).max(1.);
                let light = (1. - (u - 0.43).abs() * 1.9).clamp(0., 1.);
                for y in front.min(back) as u32..h {
                    let edge = y as f32 + 1.;
                    let base = mix(BG, rear, (edge - back).clamp(0., 1.));
                    let d = ((edge - 0.5 - front) / depth).clamp(0., 1.);
                    let i = if d < self.stops[1].0 {
                        0
                    } else if d < self.stops[2].0 {
                        1
                    } else {
                        2
                    };
                    let (a, c) = self.stops[i];
                    let (b, e) = self.stops[i + 1];
                    let color = mix(c, e, (d - a) / (b - a));
                    let color = mix(color, [22, 0, 55], (1. - light) * 0.17 * (0.35 + d));
                    img.put_pixel(x, y, Rgb(mix(base, color, (edge - front).clamp(0., 1.))));
                }
            }
        }
        self.draw_icon(&mut img, icon_scale);
        if let Some(font) = FONT.as_ref() {
            let number = value
                .map(|v| format!("{:.0}", v.round()))
                .unwrap_or_else(|| "–".into());
            let sign = if value.is_some() { "%" } else { "" };
            let size = w.min(h) as f32 * 0.33;
            let scale = PxScale::from(size);
            let small = PxScale::from(size * 0.64);
            let digit = measure_line_width(&font.as_scaled(scale), "0");
            let width = digit * number.chars().count() as f32
                + measure_line_width(&font.as_scaled(small), sign);
            let mut x = (w as f32 - width) * 0.5;
            let baseline = h as f32 * 0.745 + size * 0.255;
            for ch in number.chars() {
                let s = ch.to_string();
                let offset = (digit - measure_line_width(&font.as_scaled(scale), &s)) * 0.5;
                rasterize_line(&mut img, font, scale, &s, x + offset, baseline, [255; 3]);
                x += digit;
            }
            rasterize_line(&mut img, font, small, sign, x, baseline, [255; 3]);
        }
        img
    }
}
impl super::Renderer {
    // Empty, full and unavailable reservoirs are still images after easing.
    pub fn liquid_period(&self, p: Provider, options: UsageOptions) -> std::time::Duration {
        if let Some(widget) = self.liquids.get(&(p as usize, options.weekly)) {
            let fixed = widget.target.is_none_or(|v| v == 0. || v == 100.);
            if fixed
                && widget.changed.elapsed().as_secs_f32() >= 1.5
                && widget.target == usage::remaining(p, options.weekly)
            {
                return std::time::Duration::from_secs(1);
            }
        }
        std::time::Duration::from_secs_f64(1.0 / options.fps.clamp(1, 20) as f64)
    }

    pub fn liquid(&mut self, p: Provider, options: UsageOptions, w: u32, h: u32) -> RgbImage {
        let widget = self
            .liquids
            .entry((p as usize, options.weekly))
            .or_insert_with(|| LiquidUsageWidget::new(p, options.weekly));
        widget.render(
            w,
            h,
            usage::remaining(widget.provider, widget.weekly),
            options.icon_scale,
        )
    }

    pub fn sys_graph_period(
        &self,
        metric: SysMetric,
        gpu_id: Option<&str>,
        fps: u8,
    ) -> std::time::Duration {
        let key = (metric, gpu_id.unwrap_or_default().to_ascii_lowercase());
        if let Some(widget) = self.sys_graphs.get(&key) {
            let fixed = widget.target.is_none_or(|v| v <= 0.01 || v >= 99.99);
            if fixed && widget.changed.elapsed().as_secs_f32() >= 0.85 {
                return std::time::Duration::from_millis(250);
            }
        }
        std::time::Duration::from_secs_f64(1.0 / fps.clamp(1, 20) as f64)
    }

    pub fn sys_graph(
        &mut self,
        metric: SysMetric,
        gpu_id: Option<&str>,
        icon_scale: f32,
        w: u32,
        h: u32,
    ) -> RgbImage {
        if metric == SysMetric::Gpu {
            sysmon::mark_gpu_needed();
        }
        let snap = sysmon::shared_snapshot();
        let (reading, history): (Option<f32>, &[f32]) = match metric {
            SysMetric::Cpu => (snap.cpu_pct, &snap.cpu_history),
            SysMetric::Gpu => (snap.gpu_reading(gpu_id), snap.gpu_series(gpu_id)),
            SysMetric::Ram => (snap.ram_pct, &snap.ram_history),
        };
        let key = (metric, gpu_id.unwrap_or_default().to_ascii_lowercase());
        let widget = self
            .sys_graphs
            .entry(key)
            .or_insert_with(|| SystemGraphWidget::new(metric));
        widget.render(w, h, snap.seq, reading, history, icon_scale)
    }

    pub fn net_graph_period(
        &self,
        _metric: NetMetric,
        _opts: &NetworkOptions,
        _fps: u8,
    ) -> std::time::Duration {
        std::time::Duration::from_millis(500)
    }

    pub fn net_graph(
        &mut self,
        metric: NetMetric,
        opts: &NetworkOptions,
        icon_scale: f32,
        w: u32,
        h: u32,
    ) -> RgbImage {
        match metric {
            NetMetric::Ping => netmon::mark_ping_needed(&opts.normalized_host()),
            NetMetric::Download | NetMetric::Upload => netmon::mark_throughput_needed(),
        }
        let snap = netmon::shared_snapshot();
        let reading: Option<f32> = match metric {
            NetMetric::Ping => snap.ping_reading(&opts.normalized_host()),
            NetMetric::Download => snap.download_reading(opts.adapter.as_deref()),
            NetMetric::Upload => snap.upload_reading(opts.adapter.as_deref()),
        };
        let key = net_widget_key(metric, opts);
        let widget = self
            .net_graphs
            .entry(key)
            .or_insert_with(|| NetworkGraphWidget::new(metric));
        widget.render(w, h, reading, opts, icon_scale)
    }
}

fn net_widget_key(metric: NetMetric, opts: &NetworkOptions) -> (NetMetric, String) {
    let scope = match metric {
        NetMetric::Ping => format!(
            "{}:{}",
            opts.normalized_host().to_ascii_lowercase(),
            opts.ping_max_ms
        ),
        NetMetric::Download | NetMetric::Upload => format!(
            "{}:{:.1}",
            opts.adapter
                .as_deref()
                .unwrap_or_default()
                .to_ascii_lowercase(),
            opts.max_mbps
        ),
    };
    (metric, scope)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NetMetric {
    Ping,
    Download,
    Upload,
}

pub struct NetworkGraphWidget {
    icon: Option<(u32, u16, image::RgbaImage)>,
    pub metric: NetMetric,
}

impl NetworkGraphWidget {
    pub fn new(metric: NetMetric) -> Self {
        Self { icon: None, metric }
    }

    pub fn status_color(metric: NetMetric, raw: f32, ceiling: f32) -> Color {
        const IDLE: Color = [148, 158, 174];
        const GOOD: Color = [72, 238, 148];
        const WARN: Color = [255, 198, 66];
        const BAD: Color = [255, 84, 96];
        const DOWN_ACTIVE: Color = [82, 206, 255];
        const UP_ACTIVE: Color = [196, 148, 255];

        match metric {
            NetMetric::Ping => {
                let scale = ceiling.max(20.0);
                let ratio = raw.max(0.0) / scale;
                if ratio < 0.35 {
                    GOOD
                } else if ratio < 0.70 {
                    WARN
                } else {
                    BAD
                }
            }
            NetMetric::Download => {
                if raw < 0.5 {
                    IDLE
                } else if ceiling > 0.0 {
                    let ratio = raw / ceiling;
                    if ratio >= 0.75 {
                        WARN
                    } else if ratio >= 0.15 {
                        GOOD
                    } else {
                        DOWN_ACTIVE
                    }
                } else if raw >= 50.0 {
                    GOOD
                } else {
                    DOWN_ACTIVE
                }
            }
            NetMetric::Upload => {
                if raw < 0.5 {
                    IDLE
                } else if ceiling > 0.0 {
                    let ratio = raw / ceiling;
                    if ratio >= 0.75 {
                        WARN
                    } else if ratio >= 0.15 {
                        GOOD
                    } else {
                        UP_ACTIVE
                    }
                } else if raw >= 20.0 {
                    GOOD
                } else {
                    UP_ACTIVE
                }
            }
        }
    }

    pub fn render(
        &mut self,
        w: u32,
        h: u32,
        reading: Option<f32>,
        opts: &NetworkOptions,
        icon_scale: f32,
    ) -> RgbImage {
        let ceiling = match self.metric {
            NetMetric::Ping => opts.ping_max_ms.clamp(20, 2000) as f32,
            NetMetric::Download | NetMetric::Upload => opts.max_mbps.max(0.0),
        };
        self.frame(w, h, reading, ceiling, icon_scale)
    }

    pub fn render_preview(
        &mut self,
        w: u32,
        h: u32,
        raw_val: Option<f32>,
        ceiling: f32,
        icon_scale: f32,
    ) -> RgbImage {
        self.frame(w, h, raw_val, ceiling, icon_scale)
    }

    fn draw_icon(&mut self, img: &mut RgbImage, icon_scale: f32, online: bool) {
        let (w, h) = img.dimensions();
        let side = w.min(h);
        if side == 0 {
            return;
        }
        let mult = icon_scale.clamp(0.5, 1.6);
        let scale_key = (mult * 100.0).round() as u16;
        if self
            .icon
            .as_ref()
            .is_none_or(|(size, sk, _)| *size != side || *sk != scale_key)
        {
            let bytes: &[u8] = match self.metric {
                NetMetric::Ping => include_bytes!("../assets/ping.png"),
                NetMetric::Download => include_bytes!("../assets/download.png"),
                NetMetric::Upload => include_bytes!("../assets/upload.png"),
            };
            let source = image::load_from_memory(bytes)
                .expect("embedded network icon")
                .into_rgba8();
            let (mut left, mut top) = source.dimensions();
            let (mut right, mut bottom) = (0, 0);
            for (x, y, p) in source.enumerate_pixels() {
                if p[3] > 8 {
                    left = left.min(x);
                    top = top.min(y);
                    right = right.max(x + 1);
                    bottom = bottom.max(y + 1);
                }
            }
            let (iw, ih) = ((right - left).max(1), (bottom - top).max(1));
            let max_w = (0.43 * mult).min(0.86);
            let max_h = (0.36 * mult).min(0.56);
            let scale = side as f32 * (max_w / iw as f32).min(max_h / ih as f32);
            let crop = image::imageops::crop_imm(&source, left, top, iw, ih);
            let mut icon = image::imageops::resize(
                &crop.to_image(),
                ((iw as f32 * scale).round() as u32).max(1),
                ((ih as f32 * scale).round() as u32).max(1),
                image::imageops::FilterType::Lanczos3,
            );
            for pixel in icon.pixels_mut() {
                pixel.0[..3].fill(255);
            }
            self.icon = Some((side, scale_key, icon));
        }
        let (_, _, icon) = self.icon.as_ref().unwrap();
        let ox = w.saturating_sub(icon.width()) / 2;
        let oy = (h * 72 / 100).saturating_sub(icon.height()) / 2;
        let tint: Color = if online { [255, 255, 255] } else { [150, 158, 172] };

        for sy in 0..icon.height() {
            let dy = oy + sy;
            if dy >= h {
                continue;
            }
            for sx in 0..icon.width() {
                let dx = ox + sx;
                if dx >= w {
                    continue;
                }
                let a = icon.get_pixel(sx, sy).0[3] as f32 / 255.0;
                if a <= 0.01 {
                    continue;
                }
                let dp = img.get_pixel_mut(dx, dy);
                let inv = 1.0 - a;
                dp.0[0] = (tint[0] as f32 * a + dp.0[0] as f32 * inv) as u8;
                dp.0[1] = (tint[1] as f32 * a + dp.0[1] as f32 * inv) as u8;
                dp.0[2] = (tint[2] as f32 * a + dp.0[2] as f32 * inv) as u8;
            }
        }
    }

    fn frame(
        &mut self,
        w: u32,
        h: u32,
        display_raw: Option<f32>,
        ceiling: f32,
        icon_scale: f32,
    ) -> RgbImage {
        let mut img = RgbImage::from_pixel(w, h, Rgb(BG));
        self.draw_icon(&mut img, icon_scale, display_raw.is_some());

        if let Some(font) = FONT.as_ref() {
            let side = w.min(h) as f32;

            if let Some(raw) = display_raw {
                let (number, unit) = match self.metric {
                    NetMetric::Ping => netmon::format_ping(raw),
                    NetMetric::Download | NetMetric::Upload => netmon::format_speed(raw),
                };
                let val_color = Self::status_color(self.metric, raw, ceiling);

                let unit_ratio = if unit.len() <= 2 { 0.58 } else { 0.48 };
                let mut size = side * 0.325;
                let calc_layout = |sz: f32| -> (PxScale, PxScale, f32, f32, f32) {
                    let sc = PxScale::from(sz);
                    let usc = PxScale::from(sz * unit_ratio);
                    let d_w = measure_line_width(&font.as_scaled(sc), "0");
                    let num_w: f32 = number
                        .chars()
                        .map(|ch| {
                            if ch.is_ascii_digit() {
                                d_w
                            } else {
                                measure_line_width(&font.as_scaled(sc), &ch.to_string())
                            }
                        })
                        .sum();
                    let gap = sz * 0.06;
                    let unit_w = measure_line_width(&font.as_scaled(usc), unit);
                    (sc, usc, d_w, gap, num_w + gap + unit_w)
                };
                let (mut scale, mut unit_scale, mut digit, mut gap, mut total_w) =
                    calc_layout(size);
                let max_w = w as f32 * 0.88;
                if total_w > max_w {
                    size *= max_w / total_w;
                    (scale, unit_scale, digit, gap, total_w) = calc_layout(size);
                }

                let start_x = (w as f32 - total_w) * 0.5;
                let baseline = h as f32 * 0.745 + size * 0.255;

                let mut x = start_x;
                for ch in number.chars() {
                    let s = ch.to_string();
                    let cw = measure_line_width(&font.as_scaled(scale), &s);
                    let advance = if ch.is_ascii_digit() { digit } else { cw };
                    let offset = (advance - cw) * 0.5;
                    rasterize_line(&mut img, font, scale, &s, x + offset, baseline, val_color);
                    x += advance;
                }
                rasterize_line_alpha(
                    &mut img,
                    font,
                    unit_scale,
                    unit,
                    x + gap,
                    baseline,
                    val_color,
                    0.85,
                );
            } else {
                let offline = "Offline";
                let off_size = side * 0.20;
                let off_scale = PxScale::from(off_size);
                let off_w = measure_line_width(&font.as_scaled(off_scale), offline);
                let off_x = (w as f32 - off_w) * 0.5;
                let off_base = h as f32 * 0.745 + off_size * 0.255;
                rasterize_line_alpha(
                    &mut img,
                    font,
                    off_scale,
                    offline,
                    off_x,
                    off_base,
                    [200, 122, 128],
                    0.92,
                );
            }
        }

        img
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SysMetric {
    Cpu,
    Gpu,
    Ram,
}

pub struct SystemGraphWidget {
    icon: Option<(u32, u16, image::RgbaImage)>,
    pub metric: SysMetric,
    pub crest: Color,
    pub stops: [(f32, Color); 4],
    pub back: Color,
    pub waves: [Wave; 2],
    from: Option<f32>,
    target: Option<f32>,
    changed: Instant,
    last_seq: u64,
    history: Vec<f32>,
}

impl SystemGraphWidget {
    pub const TRANSITION_SECS: f32 = 0.75;

    pub fn new(metric: SysMetric) -> Self {
        let (crest, colors, back, phase) = match metric {
            SysMetric::Cpu => (
                [255, 58, 96],
                [[236, 28, 76], [168, 12, 50], [82, 5, 26], [18, 3, 10]],
                [150, 20, 56],
                0.22,
            ),
            SysMetric::Gpu => (
                [46, 250, 124],
                [[18, 198, 86], [10, 134, 58], [5, 66, 30], [3, 18, 10]],
                [18, 136, 68],
                0.61,
            ),
            SysMetric::Ram => (
                [255, 196, 38],
                [[230, 142, 16], [166, 92, 10], [84, 42, 5], [20, 10, 3]],
                [168, 92, 14],
                -0.14,
            ),
        };
        Self {
            icon: None,
            metric,
            crest,
            stops: std::array::from_fn(|i| ([0.0, 0.22, 0.62, 1.0][i], colors[i])),
            back,
            waves: [
                Wave {
                    amplitude: 0.018,
                    cycles: 1.45,
                    period: 7.4,
                    phase,
                },
                Wave {
                    amplitude: 0.026,
                    cycles: 1.08,
                    period: -6.2,
                    phase: phase + 0.43,
                },
            ],
            from: None,
            target: None,
            changed: Instant::now(),
            last_seq: 0,
            history: Vec::new(),
        }
    }

    fn eased(&self, now: Instant) -> Option<f32> {
        let end = self.target?;
        let u = (now.duration_since(self.changed).as_secs_f32() / Self::TRANSITION_SECS)
            .clamp(0.0, 1.0);
        let smooth = u * u * (3.0 - 2.0 * u);
        let start = self.from.unwrap_or(end);
        Some(start + (end - start) * smooth)
    }

    pub fn render(
        &mut self,
        w: u32,
        h: u32,
        seq: u64,
        reading: Option<f32>,
        history: &[f32],
        icon_scale: f32,
    ) -> RgbImage {
        let now = Instant::now();
        let clamped = reading.map(|v| v.clamp(0.0, 100.0));
        if seq != self.last_seq || self.target != clamped {
            let current = self.eased(now);
            self.from = current.or(clamped);
            self.target = clamped;
            self.changed = now;
            self.last_seq = seq;
            if !history.is_empty() {
                self.history.clear();
                self.history.extend_from_slice(history);
            }
        }
        let u = (now.duration_since(self.changed).as_secs_f32() / Self::TRANSITION_SECS)
            .clamp(0.0, 1.0);
        let scroll = u * u * (3.0 - 2.0 * u);
        self.frame(
            w,
            h,
            self.eased(now),
            self.target,
            scroll,
            START.elapsed().as_secs_f64(),
            icon_scale,
        )
    }

    /// Preview/test renderer without live hardware history.
    pub fn render_preview(
        &mut self,
        w: u32,
        h: u32,
        pct: Option<f32>,
        icon_scale: f32,
    ) -> RgbImage {
        let now = Instant::now();
        let clamped = pct.map(|v| v.clamp(0.0, 100.0));
        if self.target != clamped {
            self.from = self.eased(now).or(clamped);
            self.target = clamped;
            self.changed = now;
        }
        self.history.clear();
        self.frame(
            w,
            h,
            self.eased(now),
            self.target,
            1.0,
            START.elapsed().as_secs_f64(),
            icon_scale,
        )
    }

    fn sample_curve(&self, u: f32, level: f32, scroll: f32) -> f32 {
        if self.history.len() >= 3 {
            let span = (self.history.len() - 2) as f32;
            let pos = scroll + u * span;
            let i0 = (pos.floor() as usize).min(self.history.len() - 1);
            let i1 = (i0 + 1).min(self.history.len() - 1);
            let frac = (pos - i0 as f32).clamp(0.0, 1.0);
            let a = self.history[i0].clamp(0.0, 100.0) / 100.0;
            let b = self.history[i1].clamp(0.0, 100.0) / 100.0;
            let mut val = a + (b - a) * frac;
            // Anchor the trailing right edge smoothly to the live eased level
            if u > 0.85 {
                let blend = ((u - 0.85) / 0.15).clamp(0.0, 1.0);
                val = val + (level - val) * blend * 0.5;
            }
            val
        } else {
            // Structured telemetry waveform around the target level when no history exists yet
            let fade = (level.min(1.0 - level) / 0.12).clamp(0.0, 1.0);
            let ridge = (u * 2.8 * TAU).sin() * 0.032 + (u * 5.7 * TAU + 0.9).sin() * 0.018;
            (level + fade * ridge).clamp(0.0, 1.0)
        }
    }

    fn draw_icon(&mut self, img: &mut RgbImage, icon_scale: f32) {
        let (w, h) = img.dimensions();
        let side = w.min(h);
        if side == 0 {
            return;
        }
        let mult = icon_scale.clamp(0.5, 1.6);
        let scale_key = (mult * 100.0).round() as u16;
        if self
            .icon
            .as_ref()
            .is_none_or(|(size, sk, _)| *size != side || *sk != scale_key)
        {
            let (bytes, base_w, base_h): (&[u8], f32, f32) = match self.metric {
                SysMetric::Cpu => (include_bytes!("../assets/cpu.png"), 0.38, 0.38),
                SysMetric::Gpu => (include_bytes!("../assets/gpu.png"), 0.56, 0.34),
                SysMetric::Ram => (include_bytes!("../assets/ram.png"), 0.62, 0.34),
            };
            let source = image::load_from_memory(bytes)
                .expect("embedded system icon")
                .into_rgba8();
            let (mut left, mut top) = source.dimensions();
            let (mut right, mut bottom) = (0, 0);
            for (x, y, p) in source.enumerate_pixels() {
                if p[3] > 8 {
                    left = left.min(x);
                    top = top.min(y);
                    right = right.max(x + 1);
                    bottom = bottom.max(y + 1);
                }
            }
            let (iw, ih) = ((right - left).max(1), (bottom - top).max(1));
            let max_w = (base_w * mult).min(0.88);
            let max_h = (base_h * mult).min(0.56);
            let scale = side as f32 * (max_w / iw as f32).min(max_h / ih as f32);
            let crop = image::imageops::crop_imm(&source, left, top, iw, ih);
            let mut icon = image::imageops::resize(
                &crop.to_image(),
                ((iw as f32 * scale).round() as u32).max(1),
                ((ih as f32 * scale).round() as u32).max(1),
                image::imageops::FilterType::Lanczos3,
            );
            for pixel in icon.pixels_mut() {
                pixel.0[..3].fill(255);
            }
            self.icon = Some((side, scale_key, icon));
        }
        let (_, _, icon) = self.icon.as_ref().unwrap();
        let ox = w.saturating_sub(icon.width()) / 2;
        let oy = (h * 72 / 100).saturating_sub(icon.height()) / 2;

        // Soft subtle dark drop shadow behind icon for contrast against bright graph peaks
        let sh = ((side as f32 * 0.015).round() as i32).max(1);
        for sy in 0..icon.height() {
            for sx in 0..icon.width() {
                let a = (icon.get_pixel(sx, sy).0[3] as f32 / 255.0) * 0.42;
                if a <= 0.01 {
                    continue;
                }
                let dx = ox as i32 + sx as i32;
                let dy = oy as i32 + sy as i32 + sh;
                if dx >= 0 && dx < w as i32 && dy >= 0 && dy < h as i32 {
                    let dp = img.get_pixel_mut(dx as u32, dy as u32);
                    let inv = 1.0 - a;
                    dp.0[0] = (6.0 * a + dp.0[0] as f32 * inv) as u8;
                    dp.0[1] = (8.0 * a + dp.0[1] as f32 * inv) as u8;
                    dp.0[2] = (12.0 * a + dp.0[2] as f32 * inv) as u8;
                }
            }
        }
        super::alpha_blit_at(img, icon, ox, oy);
    }

    fn frame(
        &mut self,
        w: u32,
        h: u32,
        eased: Option<f32>,
        display_target: Option<f32>,
        scroll: f32,
        seconds: f64,
        icon_scale: f32,
    ) -> RgbImage {
        let mut img = RgbImage::from_pixel(w, h, Rgb(BG));
        let level = eased.unwrap_or(0.0) / 100.0;
        let has_fill = eased.is_some() && level > 0.001;

        if has_fill && w > 0 && h > 0 {
            let times = self
                .waves
                .map(|wave| (seconds % wave.period.abs() as f64) as f32);
            let rear_base = mix(BG, self.back, 0.42);
            let wf = w as f32;
            let hf = h as f32;
            let stroke_half = (hf * 0.019).clamp(1.1, 2.6);
            let glow_px = (hf * 0.055).clamp(2.5, 7.5);

            let mut front = vec![hf; w as usize];
            let mut back = vec![hf; w as usize];

            let mut min_fy = hf;
            for x in 0..w as usize {
                let u = (x as f32 + 0.5) / wf;
                let base_lvl = self.sample_curve(u, level, scroll);
                let fade = (base_lvl.min(1.0 - base_lvl) / 0.10).clamp(0.0, 1.0);
                let f_lvl = (base_lvl + fade * self.waves[0].height(u, times[0])).clamp(0.0, 1.0);
                let b_base = self.sample_curve((u - 0.06).clamp(0.0, 1.0), level, scroll);
                let b_fade = (b_base.min(1.0 - b_base) / 0.10).clamp(0.0, 1.0);
                let b_lvl =
                    (b_base + b_fade * (0.015 + self.waves[1].height(u, times[1]))).clamp(0.0, 1.0);
                let fy = hf * (1.0 - f_lvl);
                min_fy = min_fy.min(fy);
                front[x] = fy;
                back[x] = hf * (1.0 - b_lvl);
            }
            let global_depth = (hf - min_fy).max(1.0);

            for x in 0..w as usize {
                let fy = front[x];
                let by = back[x];
                let dy = if w == 1 {
                    0.0
                } else if x == 0 {
                    front[1] - front[0]
                } else if x + 1 == w as usize {
                    front[x] - front[x - 1]
                } else {
                    0.5 * (front[x + 1] - front[x - 1])
                };
                let inv_norm = 1.0 / (1.0 + dy * dy).sqrt();
                let top_reach = ((stroke_half + 1.5) / inv_norm).ceil();
                let start_y = (fy.min(by) - top_reach).max(0.0) as u32;

                for y in start_y..h {
                    let py = y as f32 + 0.5;
                    let signed_dist = (py - fy) * inv_norm;

                    // Rear translucent wave layer behind the foreground graph
                    let rear_cov = (py + 0.5 - by).clamp(0.0, 1.0);
                    let mut col = if rear_cov > 0.0 {
                        let rd = ((py - min_fy) / global_depth).clamp(0.0, 1.0);
                        let rear_shade = mix(rear_base, BG, rd * 0.72);
                        mix(BG, rear_shade, rear_cov)
                    } else {
                        BG
                    };

                    // Foreground gradient area fill beneath the curve (smooth horizontally like reference)
                    let fill_cov = (signed_dist + 0.5).clamp(0.0, 1.0);
                    if fill_cov > 0.0 {
                        let d = ((py - min_fy) / global_depth).clamp(0.0, 1.0);
                        let i = if d < self.stops[1].0 {
                            0
                        } else if d < self.stops[2].0 {
                            1
                        } else {
                            2
                        };
                        let (a, c0) = self.stops[i];
                        let (b, c1) = self.stops[i + 1];
                        let mut fill_col = mix(c0, c1, ((d - a) / (b - a)).clamp(0.0, 1.0));
                        // Soft luminous inner glow right below the ridge line
                        if signed_dist > 0.0 && signed_dist < glow_px {
                            let glow = (1.0 - signed_dist / glow_px).powi(2) * 0.28;
                            fill_col = mix(fill_col, self.crest, glow);
                        }
                        col = mix(col, fill_col, fill_cov);
                    }

                    // Crisp anti-aliased glowing ridge line along the top contour
                    let edge_dist = signed_dist.abs();
                    if edge_dist < stroke_half + 1.0 {
                        let stroke_cov = (stroke_half + 0.5 - edge_dist).clamp(0.0, 1.0);
                        col = mix(col, self.crest, stroke_cov);
                    }

                    img.put_pixel(x as u32, y, Rgb(col));
                }
            }
        }

        self.draw_icon(&mut img, icon_scale);

        // Stationary centered percentage below the icon, matching AI usage & network widgets
        if let Some(font) = FONT.as_ref() {
            let side = w.min(h) as f32;
            let shadow = [6, 8, 12];
            let sh = (side * 0.015).max(1.0);

            // Optically centered tabular percentage
            let number = display_target
                .map(|v| format!("{:.0}", v.round()))
                .unwrap_or_else(|| "–".into());
            let sign = if display_target.is_some() { "%" } else { "" };
            let size = side * 0.33;
            let scale = PxScale::from(size);
            let small = PxScale::from(size * 0.64);
            let digit = measure_line_width(&font.as_scaled(scale), "0");
            let width = digit * number.chars().count() as f32
                + measure_line_width(&font.as_scaled(small), sign);
            let start_x = (w as f32 - width) * 0.5;
            let baseline = h as f32 * 0.745 + size * 0.255;

            // Soft dark halo behind digits for effortless readability at every fill level
            for (ox, oy, op) in [
                (-sh, 0.0, 0.45),
                (sh, 0.0, 0.45),
                (0.0, -sh, 0.45),
                (0.0, sh, 0.55),
                (0.0, sh * 1.8, 0.35),
            ] {
                let mut x = start_x;
                for ch in number.chars() {
                    let s = ch.to_string();
                    let offset = (digit - measure_line_width(&font.as_scaled(scale), &s)) * 0.5;
                    rasterize_line_alpha(
                        &mut img,
                        font,
                        scale,
                        &s,
                        x + offset + ox,
                        baseline + oy,
                        shadow,
                        op,
                    );
                    x += digit;
                }
                if !sign.is_empty() {
                    rasterize_line_alpha(
                        &mut img,
                        font,
                        small,
                        sign,
                        x + ox,
                        baseline + oy,
                        shadow,
                        op,
                    );
                }
            }

            let mut x = start_x;
            for ch in number.chars() {
                let s = ch.to_string();
                let offset = (digit - measure_line_width(&font.as_scaled(scale), &s)) * 0.5;
                rasterize_line(&mut img, font, scale, &s, x + offset, baseline, [255; 3]);
                x += digit;
            }
            if !sign.is_empty() {
                rasterize_line(&mut img, font, small, sign, x, baseline, [255; 3]);
            }
        }

        img
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "writes a local design proof"]
    fn proof() {
        let mut sheet = RgbImage::new(540, 540);
        for (x, p) in [Provider::Codex, Provider::Claude, Provider::Antigravity]
            .into_iter()
            .enumerate()
        {
            let mut widget = LiquidUsageWidget::new(p, false);
            for (y, pct) in [58., 100., 5.].into_iter().enumerate() {
                image::imageops::replace(
                    &mut sheet,
                    &widget.frame(180, 180, Some(pct), 0., 1.0),
                    x as i64 * 180,
                    y as i64 * 180,
                );
            }
        }
        sheet.save("target/liquid-proof.png").unwrap();
    }
    #[test]
    fn native_encoding() {
        use crate::protocol::DeviceSpec;
        let mut widget = LiquidUsageWidget::new(Provider::Codex, false);
        let mut count = 0;
        for spec in (0..=u16::MAX).filter_map(DeviceSpec::from_pid) {
            let img = widget.frame(spec.key_width, spec.key_height, Some(50.), 2., 1.0);
            let encoded = crate::render::encode_for_device(img, spec);
            let decoded = image::load_from_memory(&encoded).unwrap();
            assert_eq!(
                (decoded.width(), decoded.height()),
                (spec.key_width, spec.key_height)
            );
            count += 1;
        }
        assert!(count > 0);
    }
    #[test]
    fn reset() {
        let mut widget = LiquidUsageWidget::new(Provider::Claude, false);
        widget.render(72, 72, Some(5.), 1.0);
        widget.render(72, 72, None, 1.0);
        assert_eq!(widget.value(Instant::now()), None);
        widget.render(72, 72, Some(100.), 1.0);
        assert_eq!(widget.value(widget.changed), Some(5.));
        assert_eq!(
            widget.value(widget.changed + std::time::Duration::from_millis(1500)),
            Some(100.)
        );
    }
    #[test]
    #[ignore = "writes a local network monitor design proof"]
    fn netmon_proof() {
        let mut sheet = RgbImage::new(540, 540);
        // Row 0: Good / Fast (16ms green, 248 Mbps green, 42 Mbps green)
        // Row 1: Moderate / Active (82ms amber, 12.5 Mbps cyan, 6.4 Mbps lavender)
        // Row 2: Bad / Idle / Offline (142ms red, 0.0 Mbps idle gray, Offline)
        let rows: [[Option<f32>; 3]; 3] = [
            [Some(16.0), Some(248.0), Some(42.0)],
            [Some(82.0), Some(12.5), Some(6.4)],
            [Some(142.0), Some(0.0), None],
        ];
        let ceilings = [150.0_f32, 0.0, 0.0];

        for (x, m) in [NetMetric::Ping, NetMetric::Download, NetMetric::Upload]
            .into_iter()
            .enumerate()
        {
            let mut widget = NetworkGraphWidget::new(m);
            for (y, row) in rows.iter().enumerate() {
                image::imageops::replace(
                    &mut sheet,
                    &widget.frame(180, 180, row[x], ceilings[x], 1.0),
                    x as i64 * 180,
                    y as i64 * 180,
                );
            }
        }
        sheet.save("target/netmon-proof.png").unwrap();
    }

    #[test]
    fn netmon_levels_and_encoding() {
        // Verify semantic status colors (good -> green, warn -> amber, bad -> red, idle -> muted)
        let ping_good = NetworkGraphWidget::status_color(NetMetric::Ping, 18.0, 150.0);
        let ping_warn = NetworkGraphWidget::status_color(NetMetric::Ping, 80.0, 150.0);
        let ping_bad = NetworkGraphWidget::status_color(NetMetric::Ping, 130.0, 150.0);
        assert!(ping_good[1] > ping_good[0], "good ping should be green");
        assert!(ping_warn[0] > 200 && ping_warn[1] > 150, "warn ping should be amber");
        assert!(ping_bad[0] > 200 && ping_bad[1] < 120, "bad ping should be red");

        let down_idle = NetworkGraphWidget::status_color(NetMetric::Download, 0.0, 0.0);
        let down_active = NetworkGraphWidget::status_color(NetMetric::Download, 12.0, 0.0);
        let down_fast = NetworkGraphWidget::status_color(NetMetric::Download, 120.0, 0.0);
        assert_ne!(down_idle, down_active);
        assert!(down_fast[1] > down_fast[0]);

        for m in [NetMetric::Ping, NetMetric::Download, NetMetric::Upload] {
            let mut widget = NetworkGraphWidget::new(m);
            // Background edge column remains pure #0E1016 (no graph fill)
            let img = widget.frame(96, 96, Some(42.0), 150.0, 1.0);
            assert!((0..96).all(|y| img.get_pixel(0, y).0 == BG));
            let offline = widget.frame(72, 72, None, 150.0, 1.0);
            assert_eq!(offline.dimensions(), (72, 72));
        }

        use crate::protocol::DeviceSpec;
        let mut net = NetworkGraphWidget::new(NetMetric::Download);
        for spec in (0..=u16::MAX).filter_map(DeviceSpec::from_pid) {
            let img = net.frame(spec.key_width, spec.key_height, Some(240.0), 0.0, 1.0);
            let encoded = crate::render::encode_for_device(img, spec);
            let decoded = image::load_from_memory(&encoded).unwrap();
            assert_eq!(
                (decoded.width(), decoded.height()),
                (spec.key_width, spec.key_height)
            );
        }
    }

    #[test]
    #[ignore = "writes a local system monitor design proof"]
    fn sysmon_proof() {
        let mut sheet = RgbImage::new(540, 540);
        let histories: [[f32; 16]; 3] = [
            // CPU: spiky load around 64%
            [
                42., 48., 56., 72., 65., 45., 68., 64., 74., 62., 40., 58., 66., 54., 70., 66.,
            ],
            // GPU: calm baseline with two peaks around 38%
            [
                24., 28., 32., 58., 29., 31., 26., 24., 27., 52., 28., 31., 26., 30., 34., 38.,
            ],
            // RAM: steady memory curve around 52%
            [
                48., 49., 52., 54., 53., 51., 49., 50., 53., 52., 50., 51., 54., 53., 52., 52.,
            ],
        ];
        for (x, m) in [SysMetric::Cpu, SysMetric::Gpu, SysMetric::Ram]
            .into_iter()
            .enumerate()
        {
            let mut widget = SystemGraphWidget::new(m);
            // Row 0: realistic live history curve
            widget.history = histories[x].to_vec();
            let last = *histories[x].last().unwrap();
            image::imageops::replace(
                &mut sheet,
                &widget.frame(180, 180, Some(last), Some(last), 1.0, 0.0, 1.0),
                x as i64 * 180,
                0,
            );
            // Row 1: 100% full
            widget.history = vec![100.0; 16];
            image::imageops::replace(
                &mut sheet,
                &widget.frame(180, 180, Some(100.0), Some(100.0), 1.0, 0.0, 1.0),
                x as i64 * 180,
                180,
            );
            // Row 2: 0% empty / 25% low preview (use 0% for Cpu, 25% for Gpu, None for Ram)
            let row2 = match m {
                SysMetric::Cpu => Some(0.0),
                SysMetric::Gpu => Some(25.0),
                SysMetric::Ram => None,
            };
            widget.history = row2.map(|v| vec![v; 16]).unwrap_or_default();
            image::imageops::replace(
                &mut sheet,
                &widget.frame(180, 180, row2, row2, 1.0, 0.0, 1.0),
                x as i64 * 180,
                360,
            );
        }
        sheet.save("target/sysmon-proof.png").unwrap();
    }

    #[test]
    fn sysmon_levels_and_easing() {
        for m in [SysMetric::Cpu, SysMetric::Gpu, SysMetric::Ram] {
            let mut widget = SystemGraphWidget::new(m);
            for pct in [0., 25., 50., 75., 100.] {
                widget.history = vec![pct; 16];
                let img = widget.frame(96, 96, Some(pct), Some(pct), 1.0, 0.0, 1.0);
                // Sample edge column x=0 (clear of centered text) to verify fill height
                let filled = (0..96).filter(|y| img.get_pixel(0, *y).0 != BG).count();
                assert!(
                    (filled as f32 - 0.96 * pct).abs()
                        <= if pct == 0. || pct == 100. { 2. } else { 7. },
                    "{m:?} at {pct}%: filled={filled}"
                );
            }
            // Verify 750ms ease-in-out midpoint
            widget.from = Some(0.0);
            widget.target = Some(100.0);
            let mid = widget
                .eased(widget.changed + std::time::Duration::from_millis(375))
                .unwrap();
            assert!((mid - 50.0).abs() < 0.1, "{m:?} mid={mid}");
            let end = widget
                .eased(widget.changed + std::time::Duration::from_millis(750))
                .unwrap();
            assert!((end - 100.0).abs() < 0.01, "{m:?} end={end}");
        }
        // Verify native Stream Deck encoding across all supported device profiles
        use crate::protocol::DeviceSpec;
        let mut sys = SystemGraphWidget::new(SysMetric::Gpu);
        sys.history = vec![42.0; 16];
        for spec in (0..=u16::MAX).filter_map(DeviceSpec::from_pid) {
            let img = sys.frame(
                spec.key_width,
                spec.key_height,
                Some(42.0),
                Some(42.0),
                1.0,
                1.0,
                1.0,
            );
            let encoded = crate::render::encode_for_device(img, spec);
            let decoded = image::load_from_memory(&encoded).unwrap();
            assert_eq!(
                (decoded.width(), decoded.height()),
                (spec.key_width, spec.key_height)
            );
        }
    }

    #[test]
    fn levels() {
        for p in [Provider::Codex, Provider::Claude, Provider::Antigravity] {
            let mut widget = LiquidUsageWidget::new(p, false);
            for pct in [0., 25., 50., 75., 100.] {
                let img = widget.frame(96, 96, Some(pct), 0., 1.0);
                let filled = (0..96).filter(|y| img.get_pixel(0, *y).0 != BG).count();
                assert!(
                    (filled as f32 - 0.96 * pct).abs()
                        <= if pct == 0. || pct == 100. { 0. } else { 6. }
                );
            }
            widget.from = Some(0.);
            widget.target = Some(100.);
            assert_eq!(
                widget.value(widget.changed + std::time::Duration::from_millis(750)),
                Some(50.)
            );
        }
    }

    #[test]
    fn icon_scale_resizes_all_live_widgets() {
        let mut ai = LiquidUsageWidget::new(Provider::Claude, false);
        ai.frame(120, 120, Some(50.0), 0.0, 0.6);
        let small = ai.icon.as_ref().unwrap().2.dimensions();
        ai.frame(120, 120, Some(50.0), 0.0, 1.4);
        let large = ai.icon.as_ref().unwrap().2.dimensions();
        assert!(large.0 > small.0 && large.1 > small.1);

        let mut sys = SystemGraphWidget::new(SysMetric::Cpu);
        sys.frame(120, 120, Some(50.0), Some(50.0), 1.0, 0.0, 0.6);
        let small = sys.icon.as_ref().unwrap().2.dimensions();
        sys.frame(120, 120, Some(50.0), Some(50.0), 1.0, 0.0, 1.4);
        let large = sys.icon.as_ref().unwrap().2.dimensions();
        assert!(large.0 > small.0 && large.1 > small.1);

        let mut net = NetworkGraphWidget::new(NetMetric::Ping);
        net.frame(120, 120, Some(25.0), 150.0, 0.6);
        let small = net.icon.as_ref().unwrap().2.dimensions();
        net.frame(120, 120, Some(25.0), 150.0, 1.4);
        let large = net.icon.as_ref().unwrap().2.dimensions();
        assert!(large.0 > small.0 && large.1 > small.1);
    }
}
