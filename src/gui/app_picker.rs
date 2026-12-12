//! Searchable installed-app picker (see `crate::app_scan`). Used by the
//! inspector's "Choose app..." popup and the Decks > Quick assign tab.

use super::*;
use crate::app_scan::{self, InstalledApp};

const ROW_H: f32 = 40.0;
/// Max new icons decoded per list draw so hundreds of apps never stall a frame.
const ICON_BUDGET: usize = 4;
const ICON_PX: u32 = 48;

#[derive(Default)]
pub(super) struct AppPickerState {
    icons: HashMap<String, Option<TextureHandle>>,
    search_inline: String,
    search_modal: String,
    pub(super) modal_open: bool,
}

fn icon_for<'a>(
    ctx: &egui::Context,
    icons: &'a mut HashMap<String, Option<TextureHandle>>,
    app: &InstalledApp,
    budget: &mut usize,
) -> Option<&'a TextureHandle> {
    let key = app.path.trim().to_ascii_lowercase();
    if !icons.contains_key(&key) {
        if *budget == 0 {
            ctx.request_repaint();
            return None;
        }
        *budget -= 1;
        let tex = extract_app_icon_rgba(&app.path, ICON_PX).map(|rgba| {
            let (w, h) = rgba.dimensions();
            let ci = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
            ctx.load_texture(format!("picker_icon_{key}"), ci, TextureOptions::LINEAR)
        });
        icons.insert(key.clone(), tex);
        ctx.request_repaint();
    }
    icons.get(&key).and_then(|t| t.as_ref())
}

/// Search box + Rescan + scrollable icon list. Returns the clicked app, if any.
fn app_list(
    ui: &mut egui::Ui,
    search: &mut String,
    icons: &mut HashMap<String, Option<TextureHandle>>,
    height: f32,
) -> Option<InstalledApp> {
    let snapshot = app_scan::installed_apps();
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 108.0).max(80.0);
        ui.add(
            egui::TextEdit::singleline(search)
                .desired_width(w)
                .margin(Margin::symmetric(10, 8))
                .hint_text("Search installed apps"),
        );
        let label = if snapshot.scanning { "Scanning" } else { "Rescan" };
        if secondary_button(ui, Some(Icon::Refresh), label, vec2(96.0, 36.0)).clicked()
            && !snapshot.scanning
        {
            app_scan::rescan();
        }
    });
    ui.add_space(8.0);

    if snapshot.scanning {
        // Poll until the background scan finishes.
        ui.ctx().request_repaint_after(Duration::from_millis(150));
    }
    if !snapshot.loaded && snapshot.apps.is_empty() {
        ui.label(
            RichText::new("Scanning for installed apps...")
                .size(13.0)
                .color(Theme::TEXT_SECONDARY),
        );
        return None;
    }

    let needle = search.trim().to_ascii_lowercase();
    let filtered: Vec<&InstalledApp> = snapshot
        .apps
        .iter()
        .filter(|a| needle.is_empty() || a.name.to_ascii_lowercase().contains(&needle))
        .collect();
    if filtered.is_empty() {
        ui.label(
            RichText::new(if needle.is_empty() {
                "No apps found."
            } else {
                "No apps match your search."
            })
            .size(13.0)
            .color(Theme::TEXT_SECONDARY),
        );
        return None;
    }

    let mut picked = None;
    let mut budget = ICON_BUDGET;
    let ctx = ui.ctx().clone();
    ScrollArea::vertical()
        .id_salt(("app_list", height as i32))
        .max_height(height)
        .auto_shrink([false, false])
        .show_rows(ui, ROW_H, filtered.len(), |ui, range| {
            for app in &filtered[range] {
                let (rect, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW_H - 4.0), Sense::click());
                let resp = resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(&app.path);
                if resp.hovered() {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(7), Theme::BG_HOVER);
                }
                let icon_rect = Rect::from_center_size(
                    pos2(rect.left() + 22.0, rect.center().y),
                    Vec2::splat(28.0),
                );
                match icon_for(&ctx, icons, app, &mut budget) {
                    Some(tex) => {
                        ui.painter().image(
                            tex.id(),
                            icon_rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    None => draw_icon(
                        ui.painter(),
                        icon_rect.shrink(4.0),
                        Icon::Desktop,
                        Theme::TEXT_MUTED,
                        1.45,
                    ),
                }
                let galley = ui.painter().layout(
                    app.name.clone(),
                    egui::FontId::proportional(13.5),
                    Theme::TEXT_PRIMARY,
                    (rect.width() - 56.0).max(40.0),
                );
                ui.painter().galley(
                    pos2(rect.left() + 44.0, rect.center().y - galley.size().y * 0.5),
                    galley,
                    Theme::TEXT_PRIMARY,
                );
                if resp.clicked() {
                    picked = Some((*app).clone());
                }
            }
        });
    picked
}

impl FastDeckApp {
    /// Inline picker (Quick assign tab).
    pub(super) fn ui_app_picker_inline(&mut self, ui: &mut egui::Ui, height: f32) -> Option<InstalledApp> {
        let st = &mut self.app_picker;
        app_list(ui, &mut st.search_inline, &mut st.icons, height)
    }

    /// Modal picker window opened from the inspector. Returns the chosen app.
    pub(super) fn ui_app_picker_window(&mut self, ctx: &egui::Context) -> Option<InstalledApp> {
        if !self.app_picker.modal_open {
            return None;
        }
        let mut open = true;
        let mut picked = None;
        let frame = Frame::new()
            .fill(Theme::BG_SURFACE)
            .corner_radius(CornerRadius::same(12))
            .stroke(Stroke::new(1.0_f32, Theme::BORDER_SUBTLE))
            .inner_margin(Margin::same(18))
            .shadow(egui::epaint::Shadow {
                offset: [0, 10],
                blur: 32,
                spread: 0,
                color: Color32::from_black_alpha(38),
            });
        egui::Window::new("Choose app")
            .title_bar(false)
            .frame(frame)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .fixed_size(vec2(440.0, 480.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text("Choose app", 18.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Icon::Close, vec2(28.0, 28.0), 13.0, false, false)
                            .on_hover_text("Close")
                            .clicked()
                        {
                            open = false;
                        }
                    });
                });
                ui.add_space(10.0);
                let st = &mut self.app_picker;
                picked = app_list(ui, &mut st.search_modal, &mut st.icons, 380.0);
            });
        if picked.is_some() || !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.app_picker.modal_open = false;
        }
        picked
    }

    /// Quick assign: put an app launcher on the selected key. The tile shows the
    /// app icon automatically because no image/icon is set on an Open action.
    pub(super) fn assign_app_to_selected(&mut self, snap: &SharedState, app: &InstalledApp) {
        let idx = self.selected_key;
        let kc = KeyConfig {
            index: idx,
            title: Some(app.name.clone()),
            title_color: Some("#ffffff".into()),
            title_align: Some("bottom".into()),
            font_size: Some(12.0),
            bg: Some("#000000".into()),
            image: None,
            icon: None,
            icon_color: None,
            usage: Default::default(),
            gpu: None,
            net: Default::default(),
            widget: None,
            action: ActionConfig::Open {
                path: app.path.clone(),
                args: None,
                focus_if_running: true,
            },
        };
        self.draft = InspectorDraft::from_key(idx, Some(&kc), snap.config.default_icon_rgb());
        self.mutate_active_keys(snap, |keys| {
            keys.retain(|k| k.index != idx);
            keys.push(kc);
            keys.sort_by_key(|k| k.index);
        });
        self.set_toast(format!("Assigned {} to Key {}", app.name, idx));
    }
}
