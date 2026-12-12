use eframe::egui::{self, Color32, CornerRadius, Painter, Rect, Response, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use std::f32::consts::TAU;

/// Design tokens matching the FastDeck dark charcoal + mint aesthetic.
pub struct Theme;

impl Theme {
    pub const BG_WINDOW: Color32 = Color32::from_rgb(18, 20, 22);       // #121416
    pub const BG_SURFACE: Color32 = Color32::from_rgb(21, 23, 26);      // #15171A (top/side/inspector/bottom)
    pub const BG_BEZEL: Color32 = Color32::from_rgb(20, 22, 25);        // #141619 (deck outer frame)
    pub const BG_INPUT: Color32 = Color32::from_rgb(26, 28, 32);        // #1A1C20
    pub const BG_TILE_EMPTY: Color32 = Color32::from_rgb(27, 28, 32);   // #1B1C20
    pub const BG_HOVER: Color32 = Color32::from_rgb(36, 39, 45);        // #24272D
    pub const BG_CHIP: Color32 = Color32::from_rgb(28, 30, 35);         // #1C1E23
    pub const BG_CHIP_HOVER: Color32 = Color32::from_rgb(38, 41, 48);   // #262930

    pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(35, 38, 44);   // #23262C
    pub const BORDER_CONTROL: Color32 = Color32::from_rgb(45, 49, 56);  // #2D3138
    pub const BORDER_HOVER: Color32 = Color32::from_rgb(68, 74, 85);    // #444A55
    pub const BORDER_TILE: Color32 = Color32::from_rgb(44, 47, 53);     // #2C2F35

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(238, 241, 246); // #EEF1F6
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(176, 184, 196); // #B0B8C4
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(124, 132, 144);   // #7C8490
    pub const TEXT_ON_ACCENT: Color32 = Color32::from_rgb(14, 22, 20);  // #0E1614

    pub const ACCENT: Color32 = Color32::from_rgb(122, 228, 196);       // #7AE4C4 (mint)
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(144, 236, 208); // #90ECD0
    pub const ACCENT_SOFT: Color32 = Color32::from_rgba_premultiplied(24, 48, 42, 255); // soft mint tint on dark
    pub const ACCENT_BORDER: Color32 = Color32::from_rgb(86, 194, 162); // #56C2A2

    pub const WARN_AMBER: Color32 = Color32::from_rgb(240, 178, 78);
    pub const DANGER_RED: Color32 = Color32::from_rgb(224, 92, 92);
    pub const DANGER_BG: Color32 = Color32::from_rgb(56, 26, 30);
    pub const DANGER_BORDER: Color32 = Color32::from_rgb(112, 46, 54);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Sun,
    Moon,
    Refresh,
    Settings,
    Minimize,
    Maximize,
    Close,
    Home,
    Page,
    Folder,
    Plus,
    MoreDots,
    Download,
    Upload,
    Play,
    Check,
    Trash,
    Edit,
    ChevronDown,
    ChevronRight,
    ChevronLeft,
    Waveform,
    AlignTop,
    AlignMiddle,
    AlignBottom,
    Clock,
    Cpu,
    Ram,
    Timer,
    Screenshot,
    Desktop,
    Mute,
    Headphones,
    VolumeDown,
    VolumeUp,
    PlayPause,
    Terminal,
    Web,
    Hotkey,
    OpenApp,
    Text,
    Back,
    Multi,
    MoveArrows,
    MouseClick,
    MouseDouble,
    Bolt,
}

impl Icon {
    pub fn from_builtin_name(name: &str) -> Option<Self> {
        match name {
            "folder" => Some(Self::Folder),
            "back" => Some(Self::Back),
            "next_page" => Some(Self::ChevronRight),
            "prev_page" => Some(Self::ChevronLeft),
            "play_pause" => Some(Self::PlayPause),
            "mute" => Some(Self::Mute),
            "vol_up" => Some(Self::VolumeUp),
            "vol_down" => Some(Self::VolumeDown),
            "brightness" => Some(Self::Sun),
            "sleep" => Some(Self::Moon),
            "web" => Some(Self::Web),
            "terminal" | "cmd" => Some(Self::Terminal),
            "hotkey" => Some(Self::Hotkey),
            "text" => Some(Self::Text),
            "open" => Some(Self::OpenApp),
            "screenshot" => Some(Self::Screenshot),
            "desktop" => Some(Self::Desktop),
            "audio" | "headphones" => Some(Self::Headphones),
            "clock" => Some(Self::Clock),
            "cpu" => Some(Self::Cpu),
            "ram" => Some(Self::Ram),
            "timer" => Some(Self::Timer),
            "multi" => Some(Self::Multi),
            _ => None,
        }
    }
}

/// Draws a crisp anti-aliased vector icon centered inside `rect`.
pub fn draw_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32, stroke_w: f32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let u = s / 24.0; // normalized 24x24 design grid
    let p = |x: f32, y: f32| pos2(c.x + (x - 12.0) * u, c.y + (y - 12.0) * u);
    let st = Stroke::new(stroke_w, color);

    match icon {
        Icon::Sun => {
            painter.circle_stroke(c, 4.2 * u, st);
            for i in 0..8 {
                let a = (i as f32) * TAU / 8.0;
                let dir = vec2(a.cos(), a.sin());
                painter.line_segment([c + dir * (6.8 * u), c + dir * (9.5 * u)], st);
            }
        }
        Icon::Moon => {
            // Solid crescent moon matching assets/sleep.png (opening upper-left, body lower-right)
            // Computed from the exact intersection of outer circle (center c, R) and cutout circle (center ic, r).
            let outer_r = 8.4 * u;
            let dx = -3.9 * u;
            let dy = -3.3 * u;
            let dist = dx.hypot(dy);
            let inner_r = 7.2 * u;
            let ic = c + vec2(dx, dy);

            let phi = dy.atan2(dx); // angle from outer center to inner center (~ -140 deg, upper-left)
            let cos_a = ((outer_r * outer_r + dist * dist - inner_r * inner_r)
                / (2.0 * outer_r * dist))
                .clamp(-1.0, 1.0);
            let alpha = cos_a.acos();
            let cos_b = ((inner_r * inner_r + dist * dist - outer_r * outer_r)
                / (2.0 * inner_r * dist))
                .clamp(-1.0, 1.0);
            let beta = cos_b.acos();

            // Outer long arc wraps around lower-right from (phi + alpha) to (phi - alpha + TAU)
            let out_start = phi + alpha;
            let out_end = phi - alpha + TAU;
            // Inner short arc connects the exact same two tips along the cutout circle
            let phi_rev = (-dy).atan2(-dx);
            let in_start = phi_rev - beta;
            let in_end = phi_rev + beta;

            let steps = 28usize;
            let mut mesh = egui::Mesh::default();
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let oa = out_start + t * (out_end - out_start);
                let ia = in_start + t * (in_end - in_start);
                let po = c + vec2(oa.cos(), oa.sin()) * outer_r;
                let pi = ic + vec2(ia.cos(), ia.sin()) * inner_r;
                mesh.colored_vertex(po, color);
                mesh.colored_vertex(pi, color);
                if i > 0 {
                    let base = (i as u32) * 2;
                    mesh.add_triangle(base - 2, base - 1, base);
                    mesh.add_triangle(base - 1, base + 1, base);
                }
            }
            painter.add(egui::Shape::mesh(mesh));
        }
        Icon::Refresh => {
            let r = 7.4 * u;
            // Top-right arc
            let mut arc1 = Vec::with_capacity(14);
            for i in 0..=12 {
                let a = -2.4 + (i as f32 / 12.0) * 2.15;
                arc1.push(c + vec2(a.cos(), a.sin()) * r);
            }
            painter.add(egui::Shape::line(arc1.clone(), st));
            if let Some(&tip) = arc1.last() {
                painter.line_segment([tip, tip + vec2(-3.2 * u, -1.6 * u)], st);
                painter.line_segment([tip, tip + vec2(1.0 * u, -3.5 * u)], st);
            }
            // Bottom-left arc
            let mut arc2 = Vec::with_capacity(14);
            for i in 0..=12 {
                let a = 0.75 + (i as f32 / 12.0) * 2.15;
                arc2.push(c + vec2(a.cos(), a.sin()) * r);
            }
            painter.add(egui::Shape::line(arc2.clone(), st));
            if let Some(&tip) = arc2.last() {
                painter.line_segment([tip, tip + vec2(3.2 * u, 1.6 * u)], st);
                painter.line_segment([tip, tip + vec2(-1.0 * u, 3.5 * u)], st);
            }
        }
        Icon::Settings => {
            painter.circle_stroke(c, 3.2 * u, st);
            painter.circle_stroke(c, 6.6 * u, st);
            for i in 0..8 {
                let a = (i as f32) * TAU / 8.0;
                let dir = vec2(a.cos(), a.sin());
                painter.line_segment([c + dir * (6.8 * u), c + dir * (9.5 * u)], Stroke::new(stroke_w * 1.4, color));
            }
        }
        Icon::Minimize => {
            painter.line_segment([p(5.5, 12.0), p(18.5, 12.0)], st);
        }
        Icon::Maximize => {
            let r = Rect::from_min_max(p(6.0, 6.0), p(18.0, 18.0));
            painter.rect_stroke(r, CornerRadius::same(1), st, StrokeKind::Middle);
        }
        Icon::Close => {
            painter.line_segment([p(6.5, 6.5), p(17.5, 17.5)], st);
            painter.line_segment([p(17.5, 6.5), p(6.5, 17.5)], st);
        }
        Icon::Home => {
            let roof = vec![p(3.5, 11.2), p(12.0, 4.0), p(20.5, 11.2)];
            painter.add(egui::Shape::line(roof, st));
            let body = vec![p(5.5, 10.0), p(5.5, 19.5), p(18.5, 19.5), p(18.5, 10.0)];
            painter.add(egui::Shape::line(body, st));
            let door = vec![p(9.8, 19.5), p(9.8, 14.0), p(14.2, 14.0), p(14.2, 19.5)];
            painter.add(egui::Shape::line(door, st));
        }
        Icon::Page => {
            let outline = vec![
                p(6.0, 3.5), p(14.0, 3.5), p(18.5, 8.0),
                p(18.5, 20.5), p(6.0, 20.5),
            ];
            painter.add(egui::Shape::closed_line(outline, st));
            painter.add(egui::Shape::line(vec![p(14.0, 3.5), p(14.0, 8.0), p(18.5, 8.0)], st));
            painter.line_segment([p(9.0, 12.5), p(15.5, 12.5)], st);
            painter.line_segment([p(9.0, 16.0), p(14.0, 16.0)], st);
        }
        Icon::Folder => {
            let pts = vec![
                p(3.2, 6.8),
                p(3.2, 18.2),
                p(4.4, 19.4),
                p(19.6, 19.4),
                p(20.8, 18.2),
                p(20.8, 9.2),
                p(19.6, 8.0),
                p(11.6, 8.0),
                p(9.6, 5.6),
                p(4.4, 5.6),
            ];
            painter.add(egui::Shape::closed_line(pts, st));
        }
        Icon::Plus => {
            painter.line_segment([p(12.0, 5.0), p(12.0, 19.0)], st);
            painter.line_segment([p(5.0, 12.0), p(19.0, 12.0)], st);
        }
        Icon::MoreDots => {
            let r = 1.6 * u;
            painter.circle_filled(p(6.0, 12.0), r, color);
            painter.circle_filled(p(12.0, 12.0), r, color);
            painter.circle_filled(p(18.0, 12.0), r, color);
        }
        Icon::Download => {
            painter.line_segment([p(12.0, 4.0), p(12.0, 15.0)], st);
            painter.add(egui::Shape::line(vec![p(7.8, 11.2), p(12.0, 15.4), p(16.2, 11.2)], st));
            painter.add(egui::Shape::line(vec![p(4.5, 15.5), p(4.5, 19.2), p(19.5, 19.2), p(19.5, 15.5)], st));
        }
        Icon::Upload => {
            painter.line_segment([p(12.0, 15.5), p(12.0, 4.5)], st);
            painter.add(egui::Shape::line(vec![p(7.8, 8.5), p(12.0, 4.3), p(16.2, 8.5)], st));
            painter.add(egui::Shape::line(vec![p(4.5, 15.5), p(4.5, 19.2), p(19.5, 19.2), p(19.5, 15.5)], st));
        }
        Icon::Play => {
            painter.add(egui::Shape::closed_line(vec![p(7.0, 5.2), p(18.8, 12.0), p(7.0, 18.8)], st));
        }
        Icon::Check => {
            painter.add(egui::Shape::line(vec![p(4.5, 12.5), p(9.6, 17.5), p(19.5, 6.8)], st));
        }
        Icon::Trash => {
            painter.line_segment([p(4.5, 6.8), p(19.5, 6.8)], st);
            painter.add(egui::Shape::line(vec![p(9.0, 6.8), p(9.5, 4.2), p(14.5, 4.2), p(15.0, 6.8)], st));
            painter.add(egui::Shape::line(vec![p(6.5, 6.8), p(7.5, 19.6), p(16.5, 19.6), p(17.5, 6.8)], st));
            painter.line_segment([p(10.2, 10.5), p(10.2, 16.2)], st);
            painter.line_segment([p(13.8, 10.5), p(13.8, 16.2)], st);
        }
        Icon::Edit => {
            let body = vec![
                p(15.6, 4.6),
                p(19.4, 8.4),
                p(9.2, 18.6),
                p(4.6, 19.4),
                p(5.4, 14.8),
            ];
            painter.add(egui::Shape::closed_line(body, st));
            painter.line_segment([p(13.2, 7.0), p(17.0, 10.8)], st);
        }
        Icon::ChevronDown => {
            painter.add(egui::Shape::line(vec![p(6.5, 9.2), p(12.0, 14.8), p(17.5, 9.2)], st));
        }
        Icon::ChevronRight => {
            painter.add(egui::Shape::line(vec![p(8.5, 5.5), p(15.5, 12.0), p(8.5, 18.5)], st));
        }
        Icon::ChevronLeft => {
            painter.add(egui::Shape::line(vec![p(15.5, 5.5), p(8.5, 12.0), p(15.5, 18.5)], st));
        }
        Icon::Waveform => {
            let pts = vec![
                p(3.0, 12.0), p(6.5, 12.0), p(9.0, 5.5),
                p(12.5, 18.5), p(15.5, 9.0), p(17.5, 12.0), p(21.0, 12.0),
            ];
            painter.add(egui::Shape::line(pts, st));
        }
        Icon::AlignTop => {
            // Left/Top style 3 bars (wide, medium, short)
            painter.line_segment([p(4.5, 7.0), p(19.5, 7.0)], st);
            painter.line_segment([p(6.5, 12.0), p(17.5, 12.0)], st);
            painter.line_segment([p(8.5, 17.0), p(15.5, 17.0)], st);
        }
        Icon::AlignMiddle => {
            // Centered 3 bars
            painter.line_segment([p(5.0, 7.5), p(19.0, 7.5)], st);
            painter.line_segment([p(7.5, 12.0), p(16.5, 12.0)], st);
            painter.line_segment([p(5.0, 16.5), p(19.0, 16.5)], st);
        }
        Icon::AlignBottom => {
            // Bottom-weighted 3 bars
            painter.line_segment([p(8.5, 7.0), p(15.5, 7.0)], st);
            painter.line_segment([p(6.5, 12.0), p(17.5, 12.0)], st);
            painter.line_segment([p(4.5, 17.0), p(19.5, 17.0)], st);
        }
        Icon::Clock => {
            painter.circle_stroke(c, 8.2 * u, st);
            painter.line_segment([c, p(12.0, 7.2)], st);
            painter.line_segment([c, p(15.6, 13.8)], st);
        }
        Icon::Cpu => {
            let r = Rect::from_min_max(p(6.5, 6.5), p(17.5, 17.5));
            painter.rect_stroke(r, CornerRadius::same((2.0 * u).max(1.0) as u8), st, StrokeKind::Middle);
            let inner = Rect::from_min_max(p(9.6, 9.6), p(14.4, 14.4));
            painter.rect_stroke(inner, CornerRadius::same(1), st, StrokeKind::Middle);
            for offset in [9.0, 12.0, 15.0] {
                painter.line_segment([p(offset, 3.5), p(offset, 6.5)], st);
                painter.line_segment([p(offset, 17.5), p(offset, 20.5)], st);
                painter.line_segment([p(3.5, offset), p(6.5, offset)], st);
                painter.line_segment([p(17.5, offset), p(20.5, offset)], st);
            }
        }
        Icon::Ram => {
            let r = Rect::from_min_max(p(3.5, 7.0), p(20.5, 16.2));
            painter.rect_stroke(r, CornerRadius::same((1.8 * u).max(1.0) as u8), st, StrokeKind::Middle);
            for x in [7.2, 10.4, 13.6, 16.8] {
                let chip = Rect::from_min_max(p(x - 1.1, 9.6), p(x + 1.1, 13.4));
                painter.rect_filled(chip, CornerRadius::same(1), color);
                painter.line_segment([p(x, 16.2), p(x, 18.8)], st);
            }
        }
        Icon::Timer => {
            painter.circle_stroke(p(12.0, 13.4), 7.2 * u, st);
            painter.line_segment([p(9.5, 3.6), p(14.5, 3.6)], st);
            painter.line_segment([p(12.0, 3.6), p(12.0, 6.2)], st);
            painter.line_segment([p(12.0, 13.4), p(15.2, 10.4)], st);
            painter.line_segment([p(17.2, 7.8), p(18.8, 6.2)], st);
        }
        Icon::Screenshot => {
            // 4 corner viewfinder brackets
            painter.add(egui::Shape::line(vec![p(4.5, 9.0), p(4.5, 4.8), p(9.0, 4.8)], st));
            painter.add(egui::Shape::line(vec![p(15.0, 4.8), p(19.5, 4.8), p(19.5, 9.0)], st));
            painter.add(egui::Shape::line(vec![p(4.5, 15.0), p(4.5, 19.2), p(9.0, 19.2)], st));
            painter.add(egui::Shape::line(vec![p(15.0, 19.2), p(19.5, 19.2), p(19.5, 15.0)], st));
        }
        Icon::Desktop => {
            let scr = Rect::from_min_max(p(3.5, 4.5), p(20.5, 15.5));
            painter.rect_stroke(scr, CornerRadius::same((2.0 * u).max(1.0) as u8), st, StrokeKind::Middle);
            painter.line_segment([p(12.0, 15.5), p(12.0, 19.2)], st);
            painter.line_segment([p(8.0, 19.2), p(16.0, 19.2)], st);
        }
        Icon::Mute => {
            // Mic with diagonal slash (matching mockup!)
            let mic = Rect::from_min_max(p(9.2, 4.2), p(14.8, 13.2));
            painter.rect_stroke(mic, CornerRadius::same((2.8 * u).max(2.0) as u8), st, StrokeKind::Middle);
            let mut cradle = Vec::with_capacity(11);
            for i in 0..=10 {
                let a = (i as f32 / 10.0) * std::f32::consts::PI;
                cradle.push(p(12.0 + a.cos() * 5.6, 11.4 + a.sin() * 5.0));
            }
            painter.add(egui::Shape::line(cradle, st));
            painter.line_segment([p(12.0, 16.4), p(12.0, 19.8)], st);
            painter.line_segment([p(8.8, 19.8), p(15.2, 19.8)], st);
            painter.line_segment([p(4.5, 4.5), p(19.5, 19.5)], st);
        }
        Icon::Headphones => {
            let mut band = Vec::with_capacity(15);
            for i in 0..=14 {
                let a = std::f32::consts::PI + (i as f32 / 14.0) * std::f32::consts::PI;
                band.push(p(12.0 + a.cos() * 7.6, 12.8 + a.sin() * 7.6));
            }
            painter.add(egui::Shape::line(band, st));
            let left_cup = Rect::from_min_max(p(4.0, 12.5), p(7.6, 18.8));
            let right_cup = Rect::from_min_max(p(16.4, 12.5), p(20.0, 18.8));
            painter.rect_stroke(left_cup, CornerRadius::same((1.6 * u).max(1.0) as u8), st, StrokeKind::Middle);
            painter.rect_stroke(right_cup, CornerRadius::same((1.6 * u).max(1.0) as u8), st, StrokeKind::Middle);
        }
        Icon::VolumeDown => {
            let speaker = vec![
                p(4.0, 9.2), p(8.0, 9.2), p(12.5, 5.2),
                p(12.5, 18.8), p(8.0, 14.8), p(4.0, 14.8),
            ];
            painter.add(egui::Shape::closed_line(speaker, st));
            painter.line_segment([p(15.4, 12.0), p(20.4, 12.0)], st);
        }
        Icon::VolumeUp => {
            let speaker = vec![
                p(4.0, 9.2), p(8.0, 9.2), p(12.5, 5.2),
                p(12.5, 18.8), p(8.0, 14.8), p(4.0, 14.8),
            ];
            painter.add(egui::Shape::closed_line(speaker, st));
            painter.line_segment([p(15.2, 12.0), p(20.6, 12.0)], st);
            painter.line_segment([p(17.9, 9.3), p(17.9, 14.7)], st);
        }
        Icon::PlayPause => {
            painter.add(egui::Shape::closed_line(vec![p(4.2, 6.2), p(12.2, 12.0), p(4.2, 17.8)], st));
            painter.line_segment([p(15.5, 6.2), p(15.5, 17.8)], st);
            painter.line_segment([p(19.5, 6.2), p(19.5, 17.8)], st);
        }
        Icon::Terminal => {
            let box_r = Rect::from_min_max(p(3.5, 4.8), p(20.5, 19.2));
            painter.rect_stroke(box_r, CornerRadius::same((2.0 * u).max(1.0) as u8), st, StrokeKind::Middle);
            painter.add(egui::Shape::line(vec![p(7.2, 9.2), p(10.8, 12.0), p(7.2, 14.8)], st));
            painter.line_segment([p(12.5, 15.0), p(16.8, 15.0)], st);
        }
        Icon::Web => {
            painter.circle_stroke(c, 8.0 * u, st);
            painter.line_segment([p(4.0, 12.0), p(20.0, 12.0)], st);
            painter.line_segment([p(12.0, 4.0), p(12.0, 20.0)], st);
            let mut ell_l = Vec::with_capacity(13);
            let mut ell_r = Vec::with_capacity(13);
            for i in 0..=12 {
                let a = -0.5 * std::f32::consts::PI + (i as f32 / 12.0) * std::f32::consts::PI;
                ell_r.push(p(12.0 + a.cos() * 4.0, 12.0 + a.sin() * 8.0));
                ell_l.push(p(12.0 - a.cos() * 4.0, 12.0 + a.sin() * 8.0));
            }
            painter.add(egui::Shape::line(ell_r, st));
            painter.add(egui::Shape::line(ell_l, st));
        }
        Icon::Hotkey => {
            let kb = Rect::from_min_max(p(3.2, 6.2), p(20.8, 17.8));
            painter.rect_stroke(kb, CornerRadius::same((2.2 * u).max(1.0) as u8), st, StrokeKind::Middle);
            for x in [6.5, 10.0, 13.5, 17.0] {
                painter.circle_filled(p(x, 10.0), 1.0 * u, color);
            }
            painter.line_segment([p(7.5, 14.4), p(16.5, 14.4)], st);
        }
        Icon::OpenApp => {
            painter.add(egui::Shape::line(
                vec![p(10.5, 5.2), p(5.0, 5.2), p(5.0, 19.0), p(18.8, 19.0), p(18.8, 13.5)],
                st,
            ));
            painter.line_segment([p(11.5, 12.5), p(19.2, 4.8)], st);
            painter.add(egui::Shape::line(vec![p(14.0, 4.8), p(19.2, 4.8), p(19.2, 10.0)], st));
        }
        Icon::Text => {
            painter.line_segment([p(5.2, 6.0), p(18.8, 6.0)], st);
            painter.line_segment([p(12.0, 6.0), p(12.0, 19.0)], st);
            painter.line_segment([p(9.0, 19.0), p(15.0, 19.0)], st);
        }
        Icon::Back => {
            painter.line_segment([p(5.2, 12.0), p(19.0, 12.0)], st);
            painter.add(egui::Shape::line(vec![p(10.5, 6.8), p(5.2, 12.0), p(10.5, 17.2)], st));
        }
        Icon::Multi => {
            painter.add(egui::Shape::closed_line(
                vec![p(12.0, 4.5), p(20.0, 8.8), p(12.0, 13.0), p(4.0, 8.8)],
                st,
            ));
            painter.add(egui::Shape::line(vec![p(4.0, 13.0), p(12.0, 17.2), p(20.0, 13.0)], st));
            painter.add(egui::Shape::line(vec![p(4.0, 16.5), p(12.0, 20.5), p(20.0, 16.5)], st));
        }
        Icon::MoveArrows => {
            painter.line_segment([p(12.0, 4.0), p(12.0, 20.0)], st);
            painter.line_segment([p(4.0, 12.0), p(20.0, 12.0)], st);
            painter.add(egui::Shape::line(vec![p(9.5, 6.5), p(12.0, 4.0), p(14.5, 6.5)], st));
            painter.add(egui::Shape::line(vec![p(9.5, 17.5), p(12.0, 20.0), p(14.5, 17.5)], st));
            painter.add(egui::Shape::line(vec![p(6.5, 9.5), p(4.0, 12.0), p(6.5, 14.5)], st));
            painter.add(egui::Shape::line(vec![p(17.5, 9.5), p(20.0, 12.0), p(17.5, 14.5)], st));
        }
        Icon::MouseClick => {
            let body = Rect::from_min_max(p(6.5, 4.0), p(17.5, 20.0));
            painter.rect_stroke(body, CornerRadius::same((5.5 * u).max(3.0) as u8), st, StrokeKind::Middle);
            painter.line_segment([p(12.0, 4.0), p(12.0, 10.5)], st);
            painter.line_segment([p(6.5, 10.5), p(17.5, 10.5)], st);
        }
        Icon::MouseDouble => {
            let body = Rect::from_min_max(p(7.5, 5.2), p(18.0, 20.0));
            painter.rect_stroke(body, CornerRadius::same((5.2 * u).max(3.0) as u8), st, StrokeKind::Middle);
            painter.line_segment([p(12.8, 5.2), p(12.8, 11.2)], st);
            painter.line_segment([p(7.5, 11.2), p(18.0, 11.2)], st);
            painter.line_segment([p(4.2, 6.5), p(6.2, 8.2)], st);
            painter.line_segment([p(5.8, 3.6), p(7.4, 5.6)], st);
        }
        Icon::Bolt => {
            let pts = vec![
                p(13.5, 3.0),
                p(5.8, 13.0),
                p(11.6, 13.0),
                p(10.5, 21.0),
                p(18.2, 11.0),
                p(12.4, 11.0),
            ];
            painter.add(egui::Shape::closed_line(pts, st));
        }
    }
}

/// Sleek horizontal slider with mint active track and crisp white circular handle.
pub fn mint_slider(
    ui: &mut egui::Ui,
    value: &mut f32,
    min: f32,
    max: f32,
    width: f32,
) -> Response {
    let desired = vec2(width, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click_and_drag());

    let thumb_r = 6.5_f32;
    let track_h = 4.5_f32;
    let track_left = rect.left() + thumb_r;
    let track_right = rect.right() - thumb_r;
    let track_w = (track_right - track_left).max(1.0);

    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - track_left) / track_w).clamp(0.0, 1.0);
            let new_val = min + t * (max - min);
            if (new_val - *value).abs() > f32::EPSILON {
                *value = new_val;
                resp.mark_changed();
            }
        }
    }

    if ui.is_rect_visible(rect) {
        let t = ((*value - min) / (max - min).max(f32::EPSILON)).clamp(0.0, 1.0);
        let cy = rect.center().y;
        let thumb_x = track_left + t * track_w;

        let painter = ui.painter();
        let bg_track = Rect::from_min_max(
            pos2(track_left, cy - track_h * 0.5),
            pos2(track_right, cy + track_h * 0.5),
        );
        painter.rect_filled(bg_track, CornerRadius::same(3), Color32::from_rgb(44, 48, 56));

        let fill_track = Rect::from_min_max(
            pos2(track_left, cy - track_h * 0.5),
            pos2(thumb_x.max(track_left + 2.0), cy + track_h * 0.5),
        );
        painter.rect_filled(fill_track, CornerRadius::same(3), Theme::ACCENT);

        if resp.hovered() || resp.dragged() {
            painter.circle_filled(
                pos2(thumb_x, cy),
                thumb_r + 3.0,
                Color32::from_rgba_unmultiplied(122, 228, 196, 42),
            );
        }
        painter.circle_filled(pos2(thumb_x, cy), thumb_r, Color32::from_rgb(248, 250, 252));
    }

    resp
}

/// Clean icon-only toolbar button with subtle rounded hover fill.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    box_size: Vec2,
    icon_size: f32,
    active: bool,
    danger_hover: bool,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(box_size, Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if resp.hovered() {
            if danger_hover {
                Color32::from_rgb(196, 56, 62)
            } else {
                Theme::BG_HOVER
            }
        } else if active {
            Theme::ACCENT_SOFT
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            painter.rect_filled(rect, CornerRadius::same(6), fill);
        }
        let fg = if resp.hovered() && danger_hover {
            Color32::WHITE
        } else if active {
            Theme::ACCENT
        } else if resp.hovered() {
            Theme::TEXT_PRIMARY
        } else {
            Theme::TEXT_SECONDARY
        };
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(icon_size));
        draw_icon(painter, icon_rect, icon, fg, 1.6);
    }
    resp
}

/// Left sidebar navigation row with crisp outline icon and soft mint active state.
pub fn sidebar_nav_item(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    active: bool,
) -> Response {
    let desired = vec2(ui.available_width(), 32.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if active {
            Theme::ACCENT_SOFT
        } else if resp.hovered() {
            Theme::BG_HOVER
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            painter.rect_filled(rect, CornerRadius::same(7), fill);
        }

        let icon_color = if active {
            Theme::ACCENT
        } else if resp.hovered() {
            Theme::TEXT_PRIMARY
        } else {
            Theme::TEXT_SECONDARY
        };
        let text_color = if active {
            Theme::ACCENT
        } else if resp.hovered() {
            Theme::TEXT_PRIMARY
        } else {
            Theme::TEXT_SECONDARY
        };

        let icon_rect = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(15.5));
        draw_icon(painter, icon_rect, icon, icon_color, 1.5);

        let clip = Rect::from_min_max(
            pos2(rect.left() + 34.0, rect.top()),
            pos2(rect.right() - 6.0, rect.bottom()),
        );
        painter.with_clip_rect(clip).text(
            pos2(rect.left() + 34.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(13.0),
            text_color,
        );
    }
    resp
}

pub struct SidebarRowResult {
    pub row_resp: Response,
    pub clicked: bool,
    pub rename_clicked: bool,
    pub delete_clicked: bool,
}

/// Sidebar row with hover-revealed inline Rename (pencil) and Delete (trash) icon buttons.
pub fn sidebar_managed_item(
    ui: &mut egui::Ui,
    id_salt: &str,
    icon: Icon,
    label: &str,
    active: bool,
    allow_delete: bool,
) -> SidebarRowResult {
    let desired = vec2(ui.available_width(), 32.0);
    let (rect, row_resp) = ui.allocate_exact_size(desired, Sense::click());

    let btn_size = 22.0_f32;
    let right_pad = 4.0_f32;
    let del_rect = Rect::from_center_size(
        pos2(rect.right() - right_pad - btn_size * 0.5, rect.center().y),
        Vec2::splat(btn_size),
    );
    let ren_x = if allow_delete {
        del_rect.left() - 2.0 - btn_size * 0.5
    } else {
        rect.right() - right_pad - btn_size * 0.5
    };
    let ren_rect = Rect::from_center_size(pos2(ren_x, rect.center().y), Vec2::splat(btn_size));

    let pointer_in_row = ui
        .input(|i| i.pointer.hover_pos())
        .map(|p| rect.contains(p))
        .unwrap_or(false);
    let show_actions = pointer_in_row || active;

    let mut rename_clicked = false;
    let mut delete_clicked = false;
    let mut ren_hovered = false;
    let mut del_hovered = false;

    if show_actions {
        let ren_resp = ui
            .interact(ren_rect, ui.make_persistent_id((id_salt, "ren")), Sense::click())
            .on_hover_text("Rename");
        ren_hovered = ren_resp.hovered();
        rename_clicked = ren_resp.clicked();

        if allow_delete {
            let del_resp = ui
                .interact(del_rect, ui.make_persistent_id((id_salt, "del")), Sense::click())
                .on_hover_text("Delete");
            del_hovered = del_resp.hovered();
            delete_clicked = del_resp.clicked();
        }
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if active {
            Theme::ACCENT_SOFT
        } else if pointer_in_row {
            Theme::BG_HOVER
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            painter.rect_filled(rect, CornerRadius::same(7), fill);
        }

        let fg = if active {
            Theme::ACCENT
        } else if pointer_in_row {
            Theme::TEXT_PRIMARY
        } else {
            Theme::TEXT_SECONDARY
        };

        let icon_rect = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(15.5));
        draw_icon(painter, icon_rect, icon, fg, 1.5);

        let text_right = if show_actions {
            ren_rect.left() - 4.0
        } else {
            rect.right() - 6.0
        };
        let clip = Rect::from_min_max(
            pos2(rect.left() + 34.0, rect.top()),
            pos2(text_right.max(rect.left() + 34.0), rect.bottom()),
        );
        painter.with_clip_rect(clip).text(
            pos2(rect.left() + 34.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(13.0),
            fg,
        );

        if show_actions {
            // Rename pencil button
            if ren_hovered {
                painter.rect_filled(ren_rect, CornerRadius::same(5), Color32::from_rgba_unmultiplied(255, 255, 255, 18));
            }
            let ren_col = if ren_hovered {
                Theme::TEXT_PRIMARY
            } else {
                Theme::TEXT_MUTED
            };
            draw_icon(
                painter,
                Rect::from_center_size(ren_rect.center(), Vec2::splat(12.5)),
                Icon::Edit,
                ren_col,
                1.4,
            );

            // Delete trash button
            if allow_delete {
                if del_hovered {
                    painter.rect_filled(del_rect, CornerRadius::same(5), Theme::DANGER_BG);
                }
                let del_col = if del_hovered {
                    Theme::DANGER_RED
                } else {
                    Theme::TEXT_MUTED
                };
                draw_icon(
                    painter,
                    Rect::from_center_size(del_rect.center(), Vec2::splat(12.5)),
                    Icon::Trash,
                    del_col,
                    1.4,
                );
            }
        }
    }

    let clicked = row_resp.clicked() && !rename_clicked && !delete_clicked;
    SidebarRowResult {
        row_resp,
        clicked,
        rename_clicked,
        delete_clicked,
    }
}

/// Quick assign chip button with leading outline icon + compact label.
pub fn quick_chip(ui: &mut egui::Ui, icon: Icon, label: &str) -> Response {
    let font = egui::FontId::proportional(12.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, Theme::TEXT_PRIMARY);
    let w = 10.0 + 14.0 + 6.0 + galley.size().x + 11.0;
    let h = 28.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if resp.is_pointer_button_down_on() {
            Theme::ACCENT_SOFT
        } else if resp.hovered() {
            Theme::BG_CHIP_HOVER
        } else {
            Theme::BG_CHIP
        };
        let border = if resp.hovered() {
            Theme::BORDER_HOVER
        } else {
            Theme::BORDER_CONTROL
        };
        painter.rect_filled(rect, CornerRadius::same(7), fill);
        painter.rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0_f32, border), StrokeKind::Inside);

        let fg = if resp.hovered() { Theme::TEXT_PRIMARY } else { Theme::TEXT_SECONDARY };
        let icon_rect = Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), Vec2::splat(13.5));
        draw_icon(painter, icon_rect, icon, fg, 1.45);
        painter.galley(
            pos2(rect.left() + 29.0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
    }
    resp
}

/// Outlined button with leading icon (used for Import Elgato, Test press, Clear key).
pub fn outlined_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    min_size: Vec2,
    danger_hover: bool,
) -> Response {
    let font = egui::FontId::proportional(12.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, Theme::TEXT_PRIMARY);
    let content_w = 14.0 + 7.0 + galley.size().x;
    let w = (content_w + 22.0).max(min_size.x);
    let h = min_size.y.max(30.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let (fill, border, fg) = if resp.hovered() && danger_hover {
            (Theme::DANGER_BG, Theme::DANGER_BORDER, Color32::from_rgb(255, 175, 175))
        } else if resp.hovered() {
            (Theme::BG_HOVER, Theme::BORDER_HOVER, Theme::TEXT_PRIMARY)
        } else {
            (Theme::BG_INPUT, Theme::BORDER_CONTROL, Theme::TEXT_PRIMARY)
        };
        painter.rect_filled(rect, CornerRadius::same(7), fill);
        painter.rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0_f32, border), StrokeKind::Inside);

        let start_x = rect.center().x - content_w * 0.5;
        let icon_rect = Rect::from_center_size(pos2(start_x + 7.0, rect.center().y), Vec2::splat(14.5));
        draw_icon(painter, icon_rect, icon, fg, 1.5);
        painter.galley(
            pos2(start_x + 21.0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
    }
    resp
}

/// Primary solid mint button with dark icon & bold label ("Save to deck").
pub fn primary_mint_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    min_size: Vec2,
) -> Response {
    let font = egui::FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, Theme::TEXT_ON_ACCENT);
    let content_w = 14.0 + 7.0 + galley.size().x;
    let w = (content_w + 24.0).max(min_size.x);
    let h = min_size.y.max(36.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if resp.is_pointer_button_down_on() {
            Color32::from_rgb(102, 208, 176)
        } else if resp.hovered() {
            Theme::ACCENT_HOVER
        } else {
            Theme::ACCENT
        };
        painter.rect_filled(rect, CornerRadius::same(8), fill);

        let start_x = rect.center().x - content_w * 0.5;
        let icon_rect = Rect::from_center_size(pos2(start_x + 7.0, rect.center().y), Vec2::splat(14.5));
        draw_icon(painter, icon_rect, icon, Theme::TEXT_ON_ACCENT, 2.0);
        painter.galley(
            pos2(start_x + 21.0, rect.center().y - galley.size().y * 0.5),
            galley,
            Theme::TEXT_ON_ACCENT,
        );
    }
    resp
}

/// Subtle vertical separator for toolbars.
pub fn v_divider(ui: &mut egui::Ui, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, height), Sense::hover());
    if ui.is_rect_visible(rect) {
        let x = rect.center().x;
        ui.painter().line_segment(
            [pos2(x, rect.top() + 2.0), pos2(x, rect.bottom() - 2.0)],
            Stroke::new(1.0_f32, Theme::BORDER_SUBTLE),
        );
    }
}

/// Subtle horizontal hairline divider.
pub fn h_divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().line_segment(
            [pos2(rect.left(), rect.center().y), pos2(rect.right(), rect.center().y)],
            Stroke::new(1.0_f32, Theme::BORDER_SUBTLE),
        );
    }
}
