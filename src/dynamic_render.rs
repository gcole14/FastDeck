use std::sync::LazyLock;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use image::imageops::FilterType;
use image::{DynamicImage, Rgb, RgbImage, RgbaImage};

use crate::config::WidgetKind;
use crate::discord::{self, DiscordSnapshot};
use crate::lolmon::{self, InhibState, LolPlayerState, LolSnapshot, ObjectiveTimer};
use crate::render::{
    TitleAlign, alpha_blit_at, draw_line, draw_rounded_border, fill_rect, load_system_font,
    measure_line_width, rasterize_line,
};

const ICON_MIC: &[u8] = include_bytes!("../assets/discord/mic.png");
const ICON_MIC_MUTED: &[u8] = include_bytes!("../assets/discord/mic_muted.png");
const ICON_HEADPHONES: &[u8] = include_bytes!("../assets/discord/headphones.png");
const ICON_SCREEN_SHARE: &[u8] = include_bytes!("../assets/discord/screen_share.png");
const ICON_LEAVE_CALL: &[u8] = include_bytes!("../assets/discord/leave_call.png");
const ICON_SOUNDBOARD: &[u8] = include_bytes!("../assets/discord/soundboard.png");
const ICON_SETTINGS: &[u8] = include_bytes!("../assets/icons/settings.png");
const ICON_HOME: &[u8] = include_bytes!("../assets/icons/home.png");
const ICON_SLEEP: &[u8] = include_bytes!("../assets/sleep.png");

const ICON_TERMINAL: &[u8] = include_bytes!("../assets/icons/terminal.png");
const ICON_FOLDER: &[u8] = include_bytes!("../assets/icons/folder.png");
const ICON_LINK: &[u8] = include_bytes!("../assets/icons/link.png");
const ICON_APPS: &[u8] = include_bytes!("../assets/icons/apps.png");
const ICON_LOCK: &[u8] = include_bytes!("../assets/icons/lock.png");
const ICON_CLOSE: &[u8] = include_bytes!("../assets/icons/close.png");
const ICON_WEB: &[u8] = include_bytes!("../assets/icons/web.png");
const ICON_WINDOWS: &[u8] = include_bytes!("../assets/icons/windows.png");
const ICON_APPLE: &[u8] = include_bytes!("../assets/icons/apple.png");
const ICON_LINUX: &[u8] = include_bytes!("../assets/icons/linux.png");
const ICON_ARROW_UP: &[u8] = include_bytes!("../assets/icons/arrow_up.png");
const ICON_ARROW_DOWN: &[u8] = include_bytes!("../assets/icons/arrow_down.png");
const ICON_ARROW_LEFT: &[u8] = include_bytes!("../assets/icons/arrow_left.png");
const ICON_ARROW_RIGHT: &[u8] = include_bytes!("../assets/icons/arrow_right.png");
const ICON_REFRESH: &[u8] = include_bytes!("../assets/icons/refresh.png");
const ICON_BOOKMARK: &[u8] = include_bytes!("../assets/icons/bookmark.png");
const ICON_BOLT: &[u8] = include_bytes!("../assets/bolt.png");

static BOLD_FONT: LazyLock<Option<FontVec>> = LazyLock::new(load_system_font);

#[derive(Clone, Copy)]
pub enum BundledIcon {
    /// Monochrome icon tinted directly to the user's chosen icon color.
    Monochrome(&'static RgbaImage),
    /// Monochrome icon with a semantic red accent (e.g. muted mic slash) preserved during tinting.
    PreserveRedAccent(&'static RgbaImage),
    /// Fixed-color semantic icon (e.g. red leave-call phone).
    FixedColor(&'static RgbaImage),
}

struct BundledIcons {
    mic: RgbaImage,
    mic_muted: RgbaImage,
    headphones: RgbaImage,
    screen_share: RgbaImage,
    leave_call: RgbaImage,
    soundboard: RgbaImage,
    settings: RgbaImage,
    home: RgbaImage,
    sleep: RgbaImage,
    terminal: RgbaImage,
    folder: RgbaImage,
    link: RgbaImage,
    apps: RgbaImage,
    lock: RgbaImage,
    close: RgbaImage,
    web: RgbaImage,
    windows: RgbaImage,
    apple: RgbaImage,
    linux: RgbaImage,
    arrow_up: RgbaImage,
    arrow_down: RgbaImage,
    arrow_left: RgbaImage,
    arrow_right: RgbaImage,
    refresh: RgbaImage,
    bookmark: RgbaImage,
    bolt: RgbaImage,
}

fn decode_png(bytes: &[u8]) -> RgbaImage {
    image::load_from_memory(bytes)
        .map(|i| i.to_rgba8())
        .unwrap_or_else(|_| RgbaImage::new(1, 1))
}

static BUNDLED_ICONS: LazyLock<BundledIcons> = LazyLock::new(|| BundledIcons {
    mic: decode_png(ICON_MIC),
    mic_muted: decode_png(ICON_MIC_MUTED),
    headphones: decode_png(ICON_HEADPHONES),
    screen_share: decode_png(ICON_SCREEN_SHARE),
    leave_call: decode_png(ICON_LEAVE_CALL),
    soundboard: decode_png(ICON_SOUNDBOARD),
    settings: decode_png(ICON_SETTINGS),
    home: decode_png(ICON_HOME),
    sleep: decode_png(ICON_SLEEP),
    terminal: decode_png(ICON_TERMINAL),
    folder: decode_png(ICON_FOLDER),
    link: decode_png(ICON_LINK),
    apps: decode_png(ICON_APPS),
    lock: decode_png(ICON_LOCK),
    close: decode_png(ICON_CLOSE),
    web: decode_png(ICON_WEB),
    windows: decode_png(ICON_WINDOWS),
    apple: decode_png(ICON_APPLE),
    linux: decode_png(ICON_LINUX),
    arrow_up: decode_png(ICON_ARROW_UP),
    arrow_down: decode_png(ICON_ARROW_DOWN),
    arrow_left: decode_png(ICON_ARROW_LEFT),
    arrow_right: decode_png(ICON_ARROW_RIGHT),
    refresh: decode_png(ICON_REFRESH),
    bookmark: decode_png(ICON_BOOKMARK),
    bolt: decode_png(ICON_BOLT),
});

/// Returns a bundled icon entry for built-in PNG icon names.
pub fn bundled_icon(name: &str) -> Option<BundledIcon> {
    let icons = &*BUNDLED_ICONS;
    match name {
        "terminal" | "cmd" => Some(BundledIcon::Monochrome(&icons.terminal)),
        "folder" => Some(BundledIcon::Monochrome(&icons.folder)),
        "link" => Some(BundledIcon::Monochrome(&icons.link)),
        "apps" | "grid" => Some(BundledIcon::Monochrome(&icons.apps)),
        "home" | "discord_home" => Some(BundledIcon::Monochrome(&icons.home)),
        "lock" => Some(BundledIcon::Monochrome(&icons.lock)),
        "close" | "x" => Some(BundledIcon::Monochrome(&icons.close)),
        "web" => Some(BundledIcon::Monochrome(&icons.web)),
        "windows" => Some(BundledIcon::Monochrome(&icons.windows)),
        "apple" => Some(BundledIcon::Monochrome(&icons.apple)),
        "linux" => Some(BundledIcon::Monochrome(&icons.linux)),
        "arrow_up" => Some(BundledIcon::Monochrome(&icons.arrow_up)),
        "arrow_down" => Some(BundledIcon::Monochrome(&icons.arrow_down)),
        "arrow_left" | "back" | "prev_page" => Some(BundledIcon::Monochrome(&icons.arrow_left)),
        "arrow_right" | "next_page" => Some(BundledIcon::Monochrome(&icons.arrow_right)),
        "refresh" => Some(BundledIcon::Monochrome(&icons.refresh)),
        "bookmark" => Some(BundledIcon::Monochrome(&icons.bookmark)),
        "settings" | "discord_settings" => Some(BundledIcon::Monochrome(&icons.settings)),
        "sleep" => Some(BundledIcon::Monochrome(&icons.sleep)),
        "mic" | "discord_mic" => Some(BundledIcon::Monochrome(&icons.mic)),
        "mute" | "discord_muted" => Some(BundledIcon::PreserveRedAccent(&icons.mic_muted)),
        "audio" | "headphones" | "discord_deafen" => {
            Some(BundledIcon::Monochrome(&icons.headphones))
        }
        "desktop" | "discord_share" => Some(BundledIcon::Monochrome(&icons.screen_share)),
        "discord_soundboard" => Some(BundledIcon::Monochrome(&icons.soundboard)),
        "discord_leave" => Some(BundledIcon::FixedColor(&icons.leave_call)),
        "bolt" | "dynamic_bolt" => Some(BundledIcon::Monochrome(&icons.bolt)),
        _ => None,
    }
}

/// Tints a bundled RGBA icon to `color`, preserving alpha and any semantic red accent.
pub fn tint_bundled_icon(icon: BundledIcon, color: [u8; 3]) -> RgbaImage {
    match icon {
        BundledIcon::FixedColor(src) => src.clone(),
        BundledIcon::Monochrome(src) => {
            let mut out = src.clone();
            for p in out.pixels_mut() {
                if p.0[3] > 0 {
                    p.0[0] = color[0];
                    p.0[1] = color[1];
                    p.0[2] = color[2];
                }
            }
            out
        }
        BundledIcon::PreserveRedAccent(src) => {
            let mut out = src.clone();
            for p in out.pixels_mut() {
                let [r, g, b, a] = p.0;
                if a == 0 {
                    continue;
                }
                let is_red_accent = r > 150 && r > g.saturating_add(45) && r > b.saturating_add(45);
                if !is_red_accent {
                    p.0[0] = color[0];
                    p.0[1] = color[1];
                    p.0[2] = color[2];
                }
            }
            out
        }
    }
}

/// Renders a Discord or League of Legends dynamic live widget to an RGB image of size `(w, h)`.
pub fn render_dynamic_widget(
    kind: WidgetKind,
    custom_title: Option<&str>,
    bg: [u8; 3],
    icon_color: [u8; 3],
    w: u32,
    h: u32,
) -> RgbImage {
    if kind.is_discord() {
        let ds = discord::snapshot();
        return render_discord_widget(kind, custom_title, &ds, bg, icon_color, w, h);
    }
    let lol = lolmon::snapshot();
    render_lol_widget(kind, &lol, bg, w, h)
}

fn render_discord_widget(
    kind: WidgetKind,
    custom_title: Option<&str>,
    ds: &DiscordSnapshot,
    base_bg: [u8; 3],
    icon_color: [u8; 3],
    w: u32,
    h: u32,
) -> RgbImage {
    let icons = &*BUNDLED_ICONS;
    let accent_col = icon_color;
    let soft_border = [
        ((icon_color[0] as u16) * 35 / 100) as u8,
        ((icon_color[1] as u16) * 35 / 100) as u8,
        ((icon_color[2] as u16) * 35 / 100) as u8,
    ];
    let red = [236, 76, 86];
    let blurple = [108, 122, 255];
    let dark_red_bg = [36, 14, 19];
    let dark_purple_bg = [22, 20, 44];

    match kind {
        WidgetKind::DiscordMute => {
            let (bg, border, icon, label, lbl_col) = if ds.muted {
                (
                    dark_red_bg,
                    red,
                    tint_bundled_icon(BundledIcon::PreserveRedAccent(&icons.mic_muted), accent_col),
                    custom_title.unwrap_or("MUTED"),
                    red,
                )
            } else {
                (
                    base_bg,
                    soft_border,
                    tint_bundled_icon(BundledIcon::Monochrome(&icons.mic), accent_col),
                    custom_title.unwrap_or("MIC ON"),
                    accent_col,
                )
            };
            let mut canvas = RgbImage::from_pixel(w, h, Rgb(bg));
            draw_rounded_border(&mut canvas, border);
            blit_scaled_centered_top(&mut canvas, &icon, 0.72, 0.41);
            draw_centered_text(&mut canvas, label, (h as f32) * 0.165, lbl_col, TitleAlign::Bottom);
            canvas
        }
        WidgetKind::DiscordDeafen => {
            let (bg, border, label, lbl_col) = if ds.deafened {
                (dark_red_bg, red, custom_title.unwrap_or("DEAF"), red)
            } else {
                (base_bg, soft_border, custom_title.unwrap_or("DEAFEN"), accent_col)
            };
            let mut canvas = RgbImage::from_pixel(w, h, Rgb(bg));
            draw_rounded_border(&mut canvas, border);
            let icon = tint_bundled_icon(BundledIcon::Monochrome(&icons.headphones), accent_col);
            blit_scaled_centered_top(&mut canvas, &icon, 0.72, 0.41);
            if ds.deafened {
                let pad = (w as i32 * 22) / 100;
                let cy = (h as i32 * 41) / 100;
                let span = (h as i32 * 22) / 100;
                draw_line(
                    &mut canvas,
                    pad,
                    cy - span,
                    w as i32 - pad,
                    cy + span,
                    ((w / 24).max(2)) as i32,
                    red,
                );
            }
            draw_centered_text(&mut canvas, label, (h as f32) * 0.165, lbl_col, TitleAlign::Bottom);
            canvas
        }
        WidgetKind::DiscordScreenShare => {
            let (bg, border, label, lbl_col) = if ds.screen_sharing {
                (dark_purple_bg, blurple, custom_title.unwrap_or("LIVE"), [160, 175, 255])
            } else {
                (base_bg, soft_border, custom_title.unwrap_or("SHARE"), accent_col)
            };
            let mut canvas = RgbImage::from_pixel(w, h, Rgb(bg));
            draw_rounded_border(&mut canvas, border);
            let icon = tint_bundled_icon(BundledIcon::Monochrome(&icons.screen_share), accent_col);
            blit_scaled_centered_top(&mut canvas, &icon, 0.72, 0.42);
            if ds.screen_sharing {
                let pill_w = (w as i32 * 36) / 100;
                let pill_h = (h as i32 * 18) / 100;
                fill_rect(
                    &mut canvas,
                    w as i32 - pill_w - 4,
                    4,
                    w as i32 - 4,
                    4 + pill_h,
                    red,
                );
                draw_text_at(
                    &mut canvas,
                    "LIVE",
                    (h as f32) * 0.125,
                    [255, 255, 255],
                    (w as i32 - pill_w / 2 - 4) as f32,
                    (4 + pill_h / 2) as f32,
                );
            }
            draw_centered_text(&mut canvas, label, (h as f32) * 0.165, lbl_col, TitleAlign::Bottom);
            canvas
        }
        WidgetKind::DiscordLeaveCall => {
            let bg = if ds.leave_flash { [72, 18, 22] } else { [0, 0, 0] };
            let border = if ds.leave_flash { [255, 110, 115] } else { [120, 42, 48] };
            let label = if ds.leave_flash {
                "LEFT"
            } else {
                custom_title.unwrap_or("LEAVE")
            };
            let mut canvas = RgbImage::from_pixel(w, h, Rgb(bg));
            draw_rounded_border(&mut canvas, border);
            blit_scaled_centered_top(&mut canvas, &icons.leave_call, 0.74, 0.42);
            draw_centered_text(&mut canvas, label, (h as f32) * 0.165, red, TitleAlign::Bottom);
            canvas
        }
        WidgetKind::DiscordSoundboard => {
            let (bg, border, lbl_col) = if ds.soundboard_active {
                (dark_purple_bg, blurple, [160, 175, 255])
            } else {
                (base_bg, soft_border, accent_col)
            };
            let mut canvas = RgbImage::from_pixel(w, h, Rgb(bg));
            draw_rounded_border(&mut canvas, border);
            let icon = tint_bundled_icon(BundledIcon::Monochrome(&icons.soundboard), accent_col);
            blit_scaled_centered_top(&mut canvas, &icon, 0.68, 0.40);
            draw_centered_text(
                &mut canvas,
                custom_title.unwrap_or("SOUNDS"),
                (h as f32) * 0.155,
                lbl_col,
                TitleAlign::Bottom,
            );
            canvas
        }
        WidgetKind::DiscordStatus => {
            let mut canvas = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
            let accent = if ds.in_call {
                [80, 226, 152]
            } else if ds.running {
                blurple
            } else {
                [95, 102, 118]
            };
            draw_rounded_border(&mut canvas, accent);
            // Top bar
            fill_rect(&mut canvas, 3, 3, w as i32 - 3, (h as i32 * 22) / 100, [26, 30, 52]);
            let top_lbl = if ds.in_call {
                "IN VOICE"
            } else if ds.running {
                "DISCORD"
            } else {
                "OFFLINE"
            };
            draw_text_at(
                &mut canvas,
                top_lbl,
                (h as f32) * 0.14,
                accent,
                w as f32 * 0.5,
                h as f32 * 0.13,
            );

            if ds.in_call {
                let mm = ds.call_elapsed_secs / 60;
                let ss = ds.call_elapsed_secs % 60;
                let timer_str = format!("{mm:02}:{ss:02}");
                draw_text_at(
                    &mut canvas,
                    &timer_str,
                    (h as f32) * 0.27,
                    [255, 255, 255],
                    w as f32 * 0.5,
                    h as f32 * 0.50,
                );
            } else {
                let mid = if !ds.channel_name.is_empty() {
                    ds.channel_name.as_str()
                } else if ds.running {
                    "READY"
                } else {
                    "IDLE"
                };
                draw_text_at(
                    &mut canvas,
                    mid,
                    (h as f32) * 0.18,
                    [232, 236, 244],
                    w as f32 * 0.5,
                    h as f32 * 0.48,
                );
            }

            // Bottom mic / deafen mini badges
            let half = w as i32 / 2;
            let bar_y0 = (h as i32 * 73) / 100;
            let bar_y1 = h as i32 - 4;
            let mic_bg = if ds.muted { [120, 32, 38] } else { [24, 58, 48] };
            let mic_fg = if ds.muted { [255, 195, 198] } else { accent_col };
            let deaf_bg = if ds.deafened { [120, 32, 38] } else { [24, 58, 48] };
            let deaf_fg = if ds.deafened { [255, 195, 198] } else { accent_col };
            fill_rect(&mut canvas, 4, bar_y0, half - 1, bar_y1, mic_bg);
            fill_rect(&mut canvas, half + 1, bar_y0, w as i32 - 4, bar_y1, deaf_bg);
            let by = (bar_y0 + bar_y1) as f32 * 0.5;
            draw_text_at(
                &mut canvas,
                if ds.muted { "MUTE" } else { "MIC" },
                (h as f32) * 0.125,
                mic_fg,
                (4 + half - 1) as f32 * 0.5,
                by,
            );
            draw_text_at(
                &mut canvas,
                if ds.deafened { "DEAF" } else { "SND" },
                (h as f32) * 0.125,
                deaf_fg,
                (half + 1 + w as i32 - 4) as f32 * 0.5,
                by,
            );
            canvas
        }
        _ => RgbImage::from_pixel(w, h, Rgb(base_bg)),
    }
}

fn render_lol_widget(
    kind: WidgetKind,
    lol: &LolSnapshot,
    _base_bg: [u8; 3],
    w: u32,
    h: u32,
) -> RgbImage {
    if let Some((is_enemy, slot)) = kind.lol_player_slot() {
        let player = if is_enemy {
            lol.enemies.get(slot)
        } else {
            lol.allies.get(slot)
        };
        return render_lol_player_tile(player, is_enemy, slot, lol.connected, w, h);
    }

    match kind {
        WidgetKind::LolObjectives => render_lol_objectives(lol, w, h),
        WidgetKind::LolDragon => render_lol_single_obj(&lol.dragon, true, lol.connected, w, h),
        WidgetKind::LolBaron => render_lol_single_obj(&lol.baron, false, lol.connected, w, h),
        WidgetKind::LolNexus => render_lol_nexus(lol, w, h),
        WidgetKind::LolInhibitors => render_lol_inhibitors(lol, w, h),
        WidgetKind::LolCs => render_lol_cs(lol, w, h),
        WidgetKind::LolGold => render_lol_gold(lol, w, h),
        WidgetKind::LolKda => render_lol_kda(lol, w, h),
        WidgetKind::LolAllyTeam => render_lol_team_overview(&lol.allies, false, lol.connected, w, h),
        WidgetKind::LolEnemyTeam => render_lol_team_overview(&lol.enemies, true, lol.connected, w, h),
        _ => RgbImage::from_pixel(w, h, Rgb([0, 0, 0])),
    }
}

fn render_lol_player_tile(
    player: Option<&LolPlayerState>,
    is_enemy: bool,
    slot: usize,
    connected: bool,
    w: u32,
    h: u32,
) -> RgbImage {
    let default_roles = ["TOP", "JNG", "MID", "BOT", "SUP"];
    let role = player
        .map(|p| p.role.as_str())
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| default_roles.get(slot).copied().unwrap_or("P"));

    let team_accent = if is_enemy {
        [235, 82, 92]
    } else {
        [82, 178, 255]
    };
    let team_header_bg = if is_enemy {
        [52, 18, 24]
    } else {
        [16, 36, 56]
    };

    let Some(p) = player.filter(|_| connected) else {
        let mut canvas = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
        draw_rounded_border(&mut canvas, [42, 46, 58]);
        fill_rect(&mut canvas, 3, 3, w as i32 - 3, (h as i32 * 24) / 100, team_header_bg);
        let hdr = format!("{} {}", if is_enemy { "E" } else { "A" }, role);
        draw_text_at(&mut canvas, &hdr, (h as f32) * 0.15, team_accent, w as f32 * 0.5, h as f32 * 0.14);
        draw_text_at(&mut canvas, "WAIT", (h as f32) * 0.18, [120, 128, 144], w as f32 * 0.5, h as f32 * 0.52);
        draw_text_at(&mut canvas, "R --", (h as f32) * 0.13, [90, 96, 112], w as f32 * 0.5, h as f32 * 0.84);
        return canvas;
    };

    let bg = if p.is_dead {
        if is_enemy { [42, 14, 18] } else { [24, 18, 34] }
    } else {
        [0, 0, 0]
    };
    let border = if p.is_me {
        [122, 228, 196]
    } else if p.is_dead {
        [248, 162, 68]
    } else {
        team_accent
    };

    let mut canvas = RgbImage::from_pixel(w, h, Rgb(bg));

    // Composite Riot Data Dragon champion portrait cleanly in the center zone (darkened/tinted for legibility)
    let hdr_h = (h as i32 * 25) / 100;
    let bar_y0 = (h as i32 * 71) / 100;
    if let Some(portrait) = lolmon::champion_portrait(&p.ddragon_id) {
        let resized = DynamicImage::ImageRgba8(portrait)
            .resize_exact(w, h, FilterType::Triangle)
            .to_rgba8();
        for y in 2..(h.saturating_sub(2)) {
            for x in 2..(w.saturating_sub(2)) {
                let sp = resized.get_pixel(x, y).0;
                if p.is_dead {
                    // Desaturated dark crimson tint when champion is dead so death timer pops
                    let lum = sp[0] as f32 * 0.299 + sp[1] as f32 * 0.587 + sp[2] as f32 * 0.114;
                    let r = (lum * 0.42 + 28.0).min(255.0) as u8;
                    let g = (lum * 0.16 + 6.0).min(255.0) as u8;
                    let b = (lum * 0.18 + 8.0).min(255.0) as u8;
                    canvas.put_pixel(x, y, Rgb([r, g, b]));
                } else {
                    // Crisp dark scrim over portrait so text & borders stay razor-sharp
                    let r = ((sp[0] as f32) * 0.52) as u8;
                    let g = ((sp[1] as f32) * 0.52) as u8;
                    let b = ((sp[2] as f32) * 0.52) as u8;
                    canvas.put_pixel(x, y, Rgb([r, g, b]));
                }
            }
        }
    }

    draw_rounded_border(&mut canvas, border);

    // Top header strip: Champion name + level
    fill_rect(&mut canvas, 3, 3, w as i32 - 3, hdr_h, team_header_bg);
    let top_text = format!("{} {}", p.short_name, p.level);
    draw_text_at(
        &mut canvas,
        &top_text,
        (h as f32) * 0.145,
        [242, 246, 252],
        w as f32 * 0.5,
        hdr_h as f32 * 0.54,
    );

    // Center: Death timer (huge with dark outline when dead) OR Role badge
    if p.is_dead && p.respawn_secs > 0.5 {
        let dead_str = format_short_secs(p.respawn_secs);
        draw_text_at_outlined(
            &mut canvas,
            &dead_str,
            (h as f32) * 0.31,
            [255, 112, 96],
            w as f32 * 0.5,
            h as f32 * 0.49,
        );
    } else {
        draw_text_at_outlined(
            &mut canvas,
            role,
            (h as f32) * 0.20,
            team_accent,
            w as f32 * 0.5,
            h as f32 * 0.48,
        );
    }

    // Bottom strip: Small Ultimate Timer bar + countdown
    let bar_y1 = h as i32 - 4;
    let bar_x0 = 4i32;
    let bar_x1 = w as i32 - 4;
    let bar_w = (bar_x1 - bar_x0).max(1);

    match p.ult_remaining_secs {
        None => {
            fill_rect(&mut canvas, bar_x0, bar_y0, bar_x1, bar_y1, [26, 28, 36]);
            draw_text_at(
                &mut canvas,
                "R <6",
                (h as f32) * 0.135,
                [118, 126, 142],
                w as f32 * 0.5,
                (bar_y0 + bar_y1) as f32 * 0.5,
            );
        }
        Some(rem) if rem <= 0.5 => {
            fill_rect(&mut canvas, bar_x0, bar_y0, bar_x1, bar_y1, [24, 68, 56]);
            draw_text_at(
                &mut canvas,
                "R UP",
                (h as f32) * 0.145,
                [122, 240, 198],
                w as f32 * 0.5,
                (bar_y0 + bar_y1) as f32 * 0.5,
            );
        }
        Some(rem) => {
            let max_cd = p.ult_max_secs.max(1.0);
            let frac = (1.0 - (rem / max_cd)).clamp(0.0, 1.0);
            let fill_x = bar_x0 + (frac * bar_w as f32).round() as i32;
            fill_rect(&mut canvas, bar_x0, bar_y0, bar_x1, bar_y1, [34, 22, 52]);
            fill_rect(&mut canvas, bar_x0, bar_y0, fill_x, bar_y1, [118, 62, 188]);
            let ult_str = format!("R {}", format_short_secs(rem));
            draw_text_at(
                &mut canvas,
                &ult_str,
                (h as f32) * 0.14,
                [245, 225, 255],
                w as f32 * 0.5,
                (bar_y0 + bar_y1) as f32 * 0.5,
            );
        }
    }

    canvas
}

fn render_lol_objectives(lol: &LolSnapshot, w: u32, h: u32) -> RgbImage {
    let mut canvas = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
    draw_rounded_border(&mut canvas, [235, 165, 68]);

    let mid_y = h as i32 / 2;
    fill_rect(&mut canvas, 4, mid_y, w as i32 - 4, mid_y + 1, [44, 48, 62]);

    // Top half: Dragon / Elder
    let d_col = dragon_color(&lol.dragon.element);
    let d_lbl = if lol.dragon.name == "ELDER" {
        "ELDER"
    } else if !lol.dragon.element.is_empty() {
        lol.dragon.element.as_str()
    } else {
        "DRG"
    };
    let d_val = if !lol.connected {
        "--:--".to_string()
    } else if lol.dragon.alive {
        "LIVE".to_string()
    } else {
        format_mmss(lol.dragon.countdown_secs)
    };
    draw_text_at(&mut canvas, d_lbl, (h as f32) * 0.135, d_col, w as f32 * 0.5, h as f32 * 0.14);
    draw_text_at(
        &mut canvas,
        &d_val,
        (h as f32) * 0.21,
        if lol.connected && lol.dragon.alive { [122, 240, 178] } else { [255, 255, 255] },
        w as f32 * 0.5,
        h as f32 * 0.34,
    );
    // Elemental dragon pips (ally left, enemy right — matching 2ndScreen's DRAGON_COLORS)
    if lol.connected {
        let pip = ((w as i32) / 18).max(3);
        let py = mid_y - pip - 3;
        for (i, elem) in lol.dragon.ally_elements.iter().take(4).enumerate() {
            let px = 6 + (i as i32) * (pip + 2);
            fill_rect(&mut canvas, px, py, px + pip, py + pip, dragon_color(elem));
        }
        for (i, elem) in lol.dragon.enemy_elements.iter().take(4).enumerate() {
            let px = w as i32 - 6 - pip - (i as i32) * (pip + 2);
            fill_rect(&mut canvas, px, py, px + pip, py + pip, dragon_color(elem));
        }
    }

    // Bottom half: Grubs / Herald / Baron
    let b_col = [196, 126, 255];
    let b_lbl = lol.baron.name.as_str();
    let b_val = if !lol.connected {
        "--:--".to_string()
    } else if lol.baron.alive {
        "LIVE".to_string()
    } else {
        format_mmss(lol.baron.countdown_secs)
    };
    draw_text_at(&mut canvas, b_lbl, (h as f32) * 0.135, b_col, w as f32 * 0.5, h as f32 * 0.64);
    draw_text_at(
        &mut canvas,
        &b_val,
        (h as f32) * 0.21,
        if lol.connected && lol.baron.alive { [218, 155, 255] } else { [255, 255, 255] },
        w as f32 * 0.5,
        h as f32 * 0.85,
    );

    canvas
}

fn render_lol_single_obj(
    obj: &ObjectiveTimer,
    is_dragon: bool,
    connected: bool,
    w: u32,
    h: u32,
) -> RgbImage {
    let accent = if is_dragon {
        dragon_color(&obj.element)
    } else {
        [192, 118, 255]
    };
    let mut canvas = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
    draw_rounded_border(&mut canvas, accent);

    let title = if is_dragon && !obj.element.is_empty() {
        format!("{} {}", obj.name, obj.element)
    } else {
        obj.name.clone()
    };
    draw_text_at(&mut canvas, &title, (h as f32) * 0.15, accent, w as f32 * 0.5, h as f32 * 0.18);

    let val = if !connected {
        "--:--".to_string()
    } else if obj.alive {
        "LIVE".to_string()
    } else {
        format_mmss(obj.countdown_secs)
    };
    draw_text_at(
        &mut canvas,
        &val,
        (h as f32) * 0.29,
        if connected && obj.alive { [122, 240, 180] } else { [255, 255, 255] },
        w as f32 * 0.5,
        h as f32 * 0.52,
    );

    let sub = format!("B:{}  R:{}", obj.ally_count, obj.enemy_count);
    draw_text_at(&mut canvas, &sub, (h as f32) * 0.14, [182, 190, 206], w as f32 * 0.5, h as f32 * 0.83);
    canvas
}

fn render_lol_nexus(lol: &LolSnapshot, w: u32, h: u32) -> RgbImage {
    let mut canvas = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
    let any_exposed = lol.connected
        && (lol.ally_structures.nexus_exposed || lol.enemy_structures.nexus_exposed);
    let border = if any_exposed {
        [248, 175, 68]
    } else {
        [96, 178, 248]
    };
    draw_rounded_border(&mut canvas, border);

    draw_text_at(&mut canvas, "NEXUS", (h as f32) * 0.15, [224, 232, 244], w as f32 * 0.5, h as f32 * 0.14);

    // Draw Ally row (top half) and Enemy row (bottom half)
    let draw_row = |canvas: &mut RgbImage,
                    y_center: i32,
                    tag: &str,
                    col: [u8; 3],
                    turrets: u8,
                    exposed: bool,
                    total_tw: u8| {
        let box_s = (w as i32 * 14) / 100;
        let x0 = (w as i32 * 40) / 100;
        draw_text_at(canvas, tag, (h as f32) * 0.135, col, w as f32 * 0.21, y_center as f32);
        for i in 0..2 {
            let bx = x0 + i * (box_s + 4);
            let alive = (i as u8) < turrets;
            let fill = if !lol.connected {
                [40, 44, 54]
            } else if alive {
                col
            } else {
                [56, 24, 28]
            };
            fill_rect(
                canvas,
                bx,
                y_center - box_s / 2,
                bx + box_s,
                y_center + box_s / 2,
                fill,
            );
        }
        let right_txt = if !lol.connected {
            "--".to_string()
        } else if exposed {
            "OPEN".to_string()
        } else {
            format!("{total_tw}T")
        };
        let right_col = if exposed { [255, 195, 76] } else { [186, 194, 210] };
        draw_text_at(canvas, &right_txt, (h as f32) * 0.135, right_col, w as f32 * 0.83, y_center as f32);
    };

    draw_row(
        &mut canvas,
        (h as i32 * 43) / 100,
        "ALLY",
        [82, 182, 255],
        lol.ally_structures.nexus_turrets_alive,
        lol.ally_structures.nexus_exposed,
        lol.ally_structures.total_turrets_alive,
    );
    draw_row(
        &mut canvas,
        (h as i32 * 74) / 100,
        "ENMY",
        [238, 86, 96],
        lol.enemy_structures.nexus_turrets_alive,
        lol.enemy_structures.nexus_exposed,
        lol.enemy_structures.total_turrets_alive,
    );

    canvas
}

fn render_lol_inhibitors(lol: &LolSnapshot, w: u32, h: u32) -> RgbImage {
    let mut canvas = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
    draw_rounded_border(&mut canvas, [122, 210, 196]);

    draw_text_at(&mut canvas, "INHIBS", (h as f32) * 0.145, [190, 224, 220], w as f32 * 0.5, h as f32 * 0.13);

    let draw_team_inhibs = |canvas: &mut RgbImage,
                            y0: i32,
                            y1: i32,
                            tag: &str,
                            team_col: [u8; 3],
                            inhibs: [&InhibState; 3]| {
        let lanes = ["T", "M", "B"];
        let left_margin = (w as i32 * 20) / 100;
        draw_text_at(canvas, tag, (h as f32) * 0.135, team_col, left_margin as f32 * 0.55, (y0 + y1) as f32 * 0.5);
        let cell_w = ((w as i32 - left_margin - 5) / 3).max(10);
        for (i, inh) in inhibs.iter().enumerate() {
            let x0 = left_margin + (i as i32) * cell_w + 1;
            let x1 = x0 + cell_w - 2;
            let (bg, fg, txt) = if !lol.connected {
                ([28, 31, 40], [120, 126, 140], lanes[i].to_string())
            } else if inh.down {
                let mins = (inh.respawn_secs / 60.0).floor() as u32;
                let secs = (inh.respawn_secs % 60.0).floor() as u32;
                let short = if mins > 0 {
                    format!("{mins}:{secs:02}")
                } else {
                    format!("{secs}s")
                };
                ([110, 26, 32], [255, 200, 196], short)
            } else if inh.lane_turrets_left == 0 {
                ([76, 54, 18], [255, 212, 112], format!("{}!", lanes[i]))
            } else {
                ([22, 54, 48], [134, 236, 202], lanes[i].to_string())
            };
            fill_rect(canvas, x0, y0, x1, y1, bg);
            draw_text_at(
                canvas,
                &txt,
                (h as f32) * 0.125,
                fg,
                (x0 + x1) as f32 * 0.5,
                (y0 + y1) as f32 * 0.5,
            );
        }
    };

    draw_team_inhibs(
        &mut canvas,
        (h as i32 * 27) / 100,
        (h as i32 * 56) / 100,
        "A",
        [82, 182, 255],
        [
            &lol.ally_structures.inhib_top,
            &lol.ally_structures.inhib_mid,
            &lol.ally_structures.inhib_bot,
        ],
    );
    draw_team_inhibs(
        &mut canvas,
        (h as i32 * 62) / 100,
        (h as i32 * 91) / 100,
        "E",
        [238, 86, 96],
        [
            &lol.enemy_structures.inhib_top,
            &lol.enemy_structures.inhib_mid,
            &lol.enemy_structures.inhib_bot,
        ],
    );

    canvas
}

fn render_lol_cs(lol: &LolSnapshot, w: u32, h: u32) -> RgbImage {
    let accent = [108, 224, 202];
    let mut canvas = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
    draw_rounded_border(&mut canvas, accent);
    draw_text_at(&mut canvas, "CS", (h as f32) * 0.16, accent, w as f32 * 0.5, h as f32 * 0.18);
    let val = if lol.connected {
        format!("{}", lol.my_cs)
    } else {
        "--".into()
    };
    draw_text_at(&mut canvas, &val, (h as f32) * 0.34, [255, 255, 255], w as f32 * 0.5, h as f32 * 0.52);
    let sub = if lol.connected {
        format!("{:.1} /m", lol.cs_per_min)
    } else {
        "IN GAME".into()
    };
    draw_text_at(&mut canvas, &sub, (h as f32) * 0.155, [156, 224, 210], w as f32 * 0.5, h as f32 * 0.83);
    canvas
}

fn render_lol_gold(lol: &LolSnapshot, w: u32, h: u32) -> RgbImage {
    let gold_col = [248, 202, 74];
    let mut canvas = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
    draw_rounded_border(&mut canvas, gold_col);
    draw_text_at(&mut canvas, "GOLD", (h as f32) * 0.155, gold_col, w as f32 * 0.5, h as f32 * 0.18);
    let val = if lol.connected {
        format_gold(lol.current_gold)
    } else {
        "--".into()
    };
    draw_text_at(&mut canvas, &val, (h as f32) * 0.29, [255, 240, 178], w as f32 * 0.5, h as f32 * 0.52);
    let sub = if lol.connected {
        format!("{}/{}/{}", lol.my_kills, lol.my_deaths, lol.my_assists)
    } else {
        "K/D/A".into()
    };
    draw_text_at(&mut canvas, &sub, (h as f32) * 0.155, [210, 198, 160], w as f32 * 0.5, h as f32 * 0.83);
    canvas
}

fn render_lol_kda(lol: &LolSnapshot, w: u32, h: u32) -> RgbImage {
    let accent = [122, 228, 196];
    let mut canvas = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
    draw_rounded_border(&mut canvas, accent);
    draw_text_at(&mut canvas, "K / D / A", (h as f32) * 0.145, accent, w as f32 * 0.5, h as f32 * 0.18);
    let val = if lol.connected {
        format!("{}/{}/{}", lol.my_kills, lol.my_deaths, lol.my_assists)
    } else {
        "-/-/-".into()
    };
    draw_text_at(&mut canvas, &val, (h as f32) * 0.28, [255, 255, 255], w as f32 * 0.5, h as f32 * 0.52);
    let sub = if lol.connected {
        let kp = if lol.ally_kills > 0 {
            (((lol.my_kills + lol.my_assists) as f32 / lol.ally_kills as f32) * 100.0).round() as u32
        } else {
            0
        };
        format!("{kp}% KP · {}V", lol.my_ward_score.round() as u32)
    } else {
        "STANDBY".into()
    };
    draw_text_at(&mut canvas, &sub, (h as f32) * 0.14, [168, 184, 206], w as f32 * 0.5, h as f32 * 0.83);
    canvas
}

fn render_lol_team_overview(
    players: &[LolPlayerState],
    is_enemy: bool,
    connected: bool,
    w: u32,
    h: u32,
) -> RgbImage {
    let accent = if is_enemy { [235, 82, 92] } else { [82, 182, 255] };
    let mut canvas = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
    draw_rounded_border(&mut canvas, accent);

    let title = if is_enemy { "ENEMY" } else { "ALLY" };
    draw_text_at(&mut canvas, title, (h as f32) * 0.14, accent, w as f32 * 0.5, h as f32 * 0.11);

    let roles = ["T", "J", "M", "B", "S"];
    let start_y = (h as f32) * 0.24;
    let step_y = (h as f32) * 0.148;
    for i in 0..5 {
        let cy = start_y + i as f32 * step_y;
        let p = players.get(i).filter(|_| connected);
        let r_tag = p
            .and_then(|x| x.role.chars().next())
            .map(|c| c.to_string())
            .unwrap_or_else(|| roles[i].into());
        draw_text_at(&mut canvas, &r_tag, (h as f32) * 0.125, accent, w as f32 * 0.14, cy);

        let (mid_txt, mid_col) = match p {
            Some(pl) if pl.is_dead && pl.respawn_secs > 0.5 => (
                format_short_secs(pl.respawn_secs),
                [255, 110, 96],
            ),
            Some(_) => ("UP".into(), [120, 226, 172]),
            None => ("--".into(), [96, 102, 116]),
        };
        draw_text_at(&mut canvas, &mid_txt, (h as f32) * 0.125, mid_col, w as f32 * 0.48, cy);

        let (ult_txt, ult_col) = match p.and_then(|pl| pl.ult_remaining_secs) {
            Some(rem) if rem <= 0.5 => ("R".into(), [130, 240, 200]),
            Some(rem) => (format_short_secs(rem), [200, 138, 255]),
            None => ("-".into(), [90, 96, 110]),
        };
        draw_text_at(&mut canvas, &ult_txt, (h as f32) * 0.115, ult_col, w as f32 * 0.82, cy);
    }

    canvas
}

fn dragon_color(elem: &str) -> [u8; 3] {
    match elem {
        "FIRE" => [255, 118, 72],
        "OCEAN" => [72, 198, 248],
        "MTN" => [212, 166, 106],
        "CLOUD" => [206, 224, 244],
        "HEX" => [94, 212, 255],
        "CHEM" => [156, 232, 92],
        "ELDER" => [140, 238, 255],
        _ => [248, 178, 78],
    }
}

fn format_mmss(secs: f32) -> String {
    let total = secs.max(0.0).ceil() as u32;
    format!("{}:{:02}", total / 60, total % 60)
}

fn format_short_secs(secs: f32) -> String {
    let total = secs.max(0.0).ceil() as u32;
    if total >= 60 {
        format!("{}:{:02}", total / 60, total % 60)
    } else {
        format!("{total}s")
    }
}

fn format_gold(g: f32) -> String {
    let n = g.max(0.0).floor() as u32;
    if n >= 1000 {
        format!("{},{:03}", n / 1000, n % 1000)
    } else {
        format!("{n}")
    }
}

fn blit_scaled_centered_top(canvas: &mut RgbImage, src: &RgbaImage, scale: f32, cy_frac: f32) {
    let w = canvas.width();
    let h = canvas.height();
    let target = ((w.min(h) as f32) * scale).round().max(16.0) as u32;
    let resized = DynamicImage::ImageRgba8(src.clone())
        .resize(target, target, FilterType::Lanczos3)
        .to_rgba8();
    let ox = w.saturating_sub(resized.width()) / 2;
    let target_cy = ((h as f32) * cy_frac).round() as i32;
    let oy = (target_cy - (resized.height() as i32 / 2)).max(0) as u32;
    alpha_blit_at(canvas, &resized, ox, oy);
}

fn draw_centered_text(
    canvas: &mut RgbImage,
    text: &str,
    font_size: f32,
    color: [u8; 3],
    align: TitleAlign,
) {
    let h = canvas.height() as f32;
    let cy = match align {
        TitleAlign::Top => h * 0.16,
        TitleAlign::Middle => h * 0.50,
        TitleAlign::Bottom => h * 0.85,
    };
    draw_text_at(canvas, text, font_size, color, canvas.width() as f32 * 0.5, cy);
}

fn draw_text_at_outlined(
    canvas: &mut RgbImage,
    text: &str,
    font_size: f32,
    color: [u8; 3],
    cx: f32,
    cy: f32,
) {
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
        draw_text_at(canvas, text, font_size, [8, 10, 14], cx + ox, cy + oy);
    }
    draw_text_at(canvas, text, font_size, color, cx, cy);
}

fn draw_text_at(
    canvas: &mut RgbImage,
    text: &str,
    font_size: f32,
    color: [u8; 3],
    cx: f32,
    cy: f32,
) {
    let Some(ref font) = *BOLD_FONT else { return };
    if text.is_empty() {
        return;
    }
    let max_w = (canvas.width() as f32) - 6.0;
    let mut px = font_size.clamp(7.5, 36.0);
    for _ in 0..8 {
        let scaled = font.as_scaled(PxScale::from(px));
        if measure_line_width(&scaled, text) <= max_w || px <= 7.5 {
            break;
        }
        px = (px - 1.0).max(7.5);
    }
    let scale = PxScale::from(px);
    let scaled = font.as_scaled(scale);
    let lw = measure_line_width(&scaled, text);
    let start_x = (cx - lw * 0.5).max(2.0);
    let baseline_y = cy + (scaled.ascent() + scaled.descent()) * 0.5;
    rasterize_line(canvas, font, scale, text, start_x, baseline_y, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{preset_discord_dynamic_page, preset_league_dynamic_page};
    use crate::render::{Renderer, parse_hex_color};

    fn render_grid_sheet(keys: &[crate::config::KeyConfig], tile_px: u32) -> RgbImage {
        let cols = 5u32;
        let rows = 3u32;
        let gap = 8u32;
        let pad = 12u32;
        let out_w = pad * 2 + cols * tile_px + (cols - 1) * gap;
        let out_h = pad * 2 + rows * tile_px + (rows - 1) * gap;
        let mut sheet = RgbImage::from_pixel(out_w, out_h, Rgb([18, 20, 24]));
        let mut renderer = Renderer::new();

        for idx in 0..15usize {
            let r = (idx / 5) as u32;
            let c = (idx % 5) as u32;
            let ox = pad + c * (tile_px + gap);
            let oy = pad + r * (tile_px + gap);
            let tile = if let Some(kc) = keys.iter().find(|k| k.index == idx) {
                let bg = kc
                    .bg
                    .as_deref()
                    .map(|s| parse_hex_color(s, [0, 0, 0]))
                    .unwrap_or([0, 0, 0]);
                match kc.widget {
                    Some(w) if w.is_discord() || w.is_lol() => render_dynamic_widget(
                        w,
                        kc.title.as_deref(),
                        bg,
                        kc.resolved_icon_rgb(crate::config::DEFAULT_ICON_COLOR),
                        tile_px,
                        tile_px,
                    ),
                    Some(WidgetKind::Clock) => {
                        renderer.render_clock_rgb("06:15", "PM · FRI", bg, [122, 228, 196], tile_px, tile_px)
                    }
                    _ => renderer.render_tile_rgb(
                        &kc.to_tile_spec(false, crate::config::DEFAULT_ICON_COLOR),
                        tile_px,
                        tile_px,
                    ),
                }
            } else {
                RgbImage::from_pixel(tile_px, tile_px, Rgb([26, 28, 34]))
            };
            for y in 0..tile_px {
                for x in 0..tile_px {
                    sheet.put_pixel(ox + x, oy + y, *tile.get_pixel(x, y));
                }
            }
        }
        sheet
    }

    #[test]
    fn renders_all_discord_and_lol_tiles_without_panic() {
        crate::lolmon::set_demo_mode(true);
        let discord_page = preset_discord_dynamic_page();
        let league_page = preset_league_dynamic_page();
        let d_img = render_grid_sheet(&discord_page.keys, 72);
        let l_img = render_grid_sheet(&league_page.keys, 72);
        assert!(d_img.width() > 300);
        assert!(l_img.width() > 300);
        if let Ok(dir) = std::env::var("FASTDECK_PROOF_DIR") {
            // Give Data Dragon portrait background fetches a brief moment to populate the disk/RAM cache
            std::thread::sleep(std::time::Duration::from_millis(1800));
            let l_img_with_portraits = render_grid_sheet(&league_page.keys, 72);
            let p = std::path::Path::new(&dir);
            let _ = std::fs::create_dir_all(p);
            let _ = d_img.save(p.join("discord_dynamic_preview.png"));
            let _ = l_img_with_portraits.save(p.join("league_dynamic_preview_v2.png"));
        }
        crate::lolmon::set_demo_mode(false);
    }

    #[test]
    fn bundled_generic_icons_decode_and_tint_cleanly() {
        let names = [
            "terminal",
            "folder",
            "link",
            "apps",
            "home",
            "lock",
            "close",
            "web",
            "windows",
            "apple",
            "linux",
            "arrow_up",
            "arrow_down",
            "arrow_left",
            "arrow_right",
            "refresh",
            "bookmark",
            "settings",
            "sleep",
            "mic",
            "mute",
            "audio",
            "desktop",
        ];
        let target = [167u8, 139, 250]; // violet
        for name in names {
            let icon = bundled_icon(name).unwrap_or_else(|| panic!("missing bundled icon: {name}"));
            let tinted = tint_bundled_icon(icon, target);
            assert!(tinted.width() >= 128 && tinted.height() >= 128, "{name} bad size");
            let has_target = tinted
                .pixels()
                .any(|p| p.0[3] > 200 && p.0[0] == target[0] && p.0[1] == target[1] && p.0[2] == target[2]);
            assert!(has_target, "{name} did not tint to target color");
        }

        // Verify muted mic preserves its red slash while tinting the mic body
        let muted = tint_bundled_icon(bundled_icon("mute").unwrap(), [90, 200, 250]);
        let has_red_slash = muted
            .pixels()
            .any(|p| p.0[3] > 200 && p.0[0] > 200 && p.0[1] < 100 && p.0[2] < 100);
        let has_sky_body = muted
            .pixels()
            .any(|p| p.0[3] > 200 && p.0[0] == 90 && p.0[1] == 200 && p.0[2] == 250);
        assert!(has_red_slash, "muted mic should keep red slash");
        assert!(has_sky_body, "muted mic body should tint to sky blue");

        // Verify TileSpec inherits global color and respects per-key override
        let mut renderer = Renderer::new();
        let tile = crate::render::TileSpec {
            bg: [0, 0, 0],
            icon: Some("folder".into()),
            icon_color: [255, 107, 107],
            ..Default::default()
        };
        let rendered = renderer.render_tile_rgb(&tile, 72, 72);
        let has_coral = rendered
            .pixels()
            .any(|p| p.0[0] > 220 && p.0[1] < 140 && p.0[2] < 140);
        assert!(has_coral, "rendered tile should contain coral icon pixels");
    }
}
