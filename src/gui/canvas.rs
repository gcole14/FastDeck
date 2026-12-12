//! Decks page: header breadcrumb, Layout / Pages / Quick assign / Appearance
//! tabs, the dark deck preview with its key grid, and the page list.

use super::*;

/// Height of the page header row. The inspector's action row uses the same
/// height so its card lines up with the tab strip.
pub(super) const DECK_HEADER_H: f32 = 56.0;

/// Compact popup menu row (icon + label), 32px tall.
pub(super) fn menu_item(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    selected: bool,
) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width().max(160.0), 32.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, CornerRadius::same(7), Theme::ACCENT_SOFT);
        } else if resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(7), Theme::BG_HOVER);
        }
        let fg = if selected {
            Theme::ACCENT_TEXT
        } else {
            Theme::TEXT_PRIMARY
        };
        let ic = if selected {
            Theme::ACCENT
        } else {
            Theme::TEXT_SECONDARY
        };
        draw_icon(
            p,
            Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(15.0)),
            icon,
            ic,
            1.5,
        );
        p.with_clip_rect(rect.shrink(2.0)).text(
            pos2(rect.left() + 36.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.5),
            fg,
        );
    }
    resp
}

/// Small heading inside popup menus.
fn menu_heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).size(11.5).color(Theme::TEXT_MUTED));
}

/// Display name for a top-level page.
pub(super) fn page_label(idx: usize, p: &PageConfig) -> String {
    if p.name.is_empty() {
        if idx == 0 {
            "Home".into()
        } else {
            format!("Page {}", idx + 1)
        }
    } else {
        p.name.clone()
    }
}

/// Square icon-only secondary button (‹ › + ⋯).
fn square_button(ui: &mut egui::Ui, icon: Icon, size: f32, enabled: bool) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), sense);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hov = enabled && resp.hovered();
        p.rect_filled(
            rect,
            CornerRadius::same(9),
            if hov {
                Theme::BG_HOVER
            } else {
                Theme::BG_SURFACE
            },
        );
        p.rect_stroke(
            rect,
            CornerRadius::same(9),
            Stroke::new(
                1.0_f32,
                if hov {
                    Theme::BORDER_HOVER
                } else {
                    Theme::BORDER_CONTROL
                },
            ),
            StrokeKind::Inside,
        );
        let fg = if enabled {
            Theme::TEXT_PRIMARY
        } else {
            Theme::TEXT_MUTED
        };
        draw_icon(
            p,
            Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
            icon,
            fg,
            1.6,
        );
    }
    resp
}

impl FastDeckApp {
    /// Name of what the deck preview currently shows (page, folder or dynamic profile).
    pub(super) fn location_title(&self, snap: &SharedState) -> String {
        if let Some(dp) = snap
            .active_dynamic_id
            .as_deref()
            .and_then(|id| snap.config.dynamic_page_ref(id))
        {
            dp.display_name()
        } else if let Some(fid) = snap.folder_stack.last() {
            folder_display_name(&snap.config, fid)
        } else {
            snap.config
                .pages
                .get(snap.current_page_index)
                .map(|p| page_label(snap.current_page_index, p))
                .unwrap_or_else(|| "Home".into())
        }
    }

    /// Paint a key's face (background, live texture / app icon / vector icon, title).
    /// Text is drawn with the key's own colours since it sits on the dark deck.
    pub(super) fn paint_key_face(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        idx: usize,
        kc: &KeyConfig,
        snap: &SharedState,
        radius: u8,
    ) {
        let key_side = rect.width();
        let painter = ui.painter();
        let bg_rgb = kc
            .bg
            .as_deref()
            .map(|s| parse_hex_color(s, [0, 0, 0]))
            .unwrap_or([0, 0, 0]);
        painter.rect_filled(
            rect,
            CornerRadius::same(radius),
            Color32::from_rgb(bg_rgb[0], bg_rgb[1], bg_rgb[2]),
        );

        if let Some(tex) = self.textures.get(&idx) {
            let inner = rect.shrink(2.0);
            egui::Image::new((tex.id(), inner.size()))
                .corner_radius(CornerRadius::same(radius.saturating_sub(2)))
                .paint_at(ui, inner);
            return;
        }

        let title_str = kc.title.as_deref().unwrap_or("");
        let has_title = !title_str.trim().is_empty();
        let app_tex = if kc.icon.is_none() {
            if let ActionConfig::Open { ref path, .. } = kc.action {
                let key = path.trim().to_ascii_lowercase();
                self.app_icon_textures.get(&key).and_then(|o| o.as_ref())
            } else {
                None
            }
        } else {
            None
        };

        if let Some(app_icon) = app_tex {
            let icon_size = if has_title {
                key_side * 0.46
            } else {
                key_side * 0.60
            };
            let align = kc.title_align.as_deref().unwrap_or("bottom");
            let icon_cy = if has_title {
                match align {
                    "top" => rect.bottom() - key_side * 0.36,
                    "middle" | "center" => rect.center().y,
                    _ => rect.top() + key_side * 0.39,
                }
            } else {
                rect.center().y
            };
            let icon_rect =
                Rect::from_center_size(pos2(rect.center().x, icon_cy), Vec2::splat(icon_size));
            egui::Image::new((app_icon.id(), icon_rect.size())).paint_at(ui, icon_rect);
        } else if let Some(icon) = resolve_key_icon(kc) {
            let icon_size = key_side * 0.38;
            let icon_cy = if has_title {
                rect.top() + key_side * 0.39
            } else {
                rect.center().y
            };
            let icon_rect =
                Rect::from_center_size(pos2(rect.center().x, icon_cy), Vec2::splat(icon_size));
            let ic_rgb = kc.resolved_icon_rgb(snap.config.default_icon_rgb());
            draw_icon(
                painter,
                icon_rect,
                icon,
                Color32::from_rgb(ic_rgb[0], ic_rgb[1], ic_rgb[2]),
                2.0,
            );
        }

        if has_title {
            let tc_rgb = kc
                .title_color
                .as_deref()
                .map(|s| parse_hex_color(s, [255, 255, 255]))
                .unwrap_or([255, 255, 255]);
            let tc = Color32::from_rgb(tc_rgb[0], tc_rgb[1], tc_rgb[2]);
            let fsize = (kc.font_size.unwrap_or(13.0) * (key_side / 106.0)).clamp(9.5, 18.0);
            let align = kc.title_align.as_deref().unwrap_or("bottom");
            let (anchor, pos) = match align {
                "top" => (
                    egui::Align2::CENTER_TOP,
                    pos2(rect.center().x, rect.top() + 8.0),
                ),
                "middle" | "center" => (egui::Align2::CENTER_CENTER, rect.center()),
                _ => (
                    egui::Align2::CENTER_BOTTOM,
                    pos2(rect.center().x, rect.bottom() - 10.0),
                ),
            };
            painter.with_clip_rect(rect.shrink(4.0)).text(
                pos,
                anchor,
                title_str,
                FontId::proportional(fsize),
                tc,
            );
        }
    }

    /// "…" menu + violet Save, shown at the top of the right column.
    pub(super) fn ui_deck_actions(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), DECK_HEADER_H),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.set_min_height(DECK_HEADER_H);
                ui.spacing_mut().item_spacing.x = 12.0;
                if primary_button(ui, None, "Save", vec2(104.0, 40.0))
                    .on_hover_text("Save the selected key's changes to the deck")
                    .clicked()
                {
                    self.save_draft_to_deck(snap);
                }
                let more_id = ui.make_persistent_id("deck_more_menu");
                let more = secondary_button(ui, Some(Icon::MoreDots), "", vec2(52.0, 40.0))
                    .on_hover_text("More deck actions");
                if more.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(more_id));
                }
                egui::popup_below_widget(
                    ui,
                    more_id,
                    &more,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(230.0);
                        if menu_item(ui, Icon::Download, "Import Elgato profiles", false)
                            .on_hover_text(
                                "Import pages and folders from Elgato Stream Deck ProfilesV3",
                            )
                            .clicked()
                        {
                            let _ = self.tx.send(EngineCmd::ImportElgato);
                            self.set_toast("Imported Elgato ProfilesV3");
                            ui.memory_mut(|m| m.close_popup());
                        }
                        if menu_item(ui, Icon::Refresh, "Re-push all keys", false)
                            .on_hover_text("Re-send every key image to the Stream Deck")
                            .clicked()
                        {
                            let _ = self.tx.send(EngineCmd::ForceRefresh);
                            self.set_toast("Refreshed all keys on Stream Deck");
                            ui.memory_mut(|m| m.close_popup());
                        }
                        let sleep_lbl = if snap.sleeping {
                            "Wake display"
                        } else {
                            "Sleep display"
                        };
                        if menu_item(ui, Icon::Moon, sleep_lbl, false).clicked() {
                            let _ = self.tx.send(EngineCmd::ToggleSleep);
                            ui.memory_mut(|m| m.close_popup());
                        }
                    },
                );
            },
        );
    }

    /// Breadcrumb header: "Decks › <deck name> ⌄" with the device info popup.
    fn ui_deck_header(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        let deck_name = if snap.device.connected && !snap.device.name.trim().is_empty() {
            snap.device.name.clone()
        } else {
            "Main Deck".to_string()
        };
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), DECK_HEADER_H),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_height(DECK_HEADER_H);
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label(
                    RichText::new("Decks")
                        .size(30.0)
                        .color(Theme::TEXT_SECONDARY),
                );
                let (cr, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                draw_icon(ui.painter(), cr, Icon::ChevronRight, Theme::TEXT_MUTED, 1.6);

                // Deck name + chevron as a single clickable widget
                let galley = ui.painter().layout_no_wrap(
                    deck_name.clone(),
                    semibold(30.0),
                    Theme::TEXT_PRIMARY,
                );
                let w = galley.size().x + 44.0;
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
                let resp = resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Device info");
                if ui.is_rect_visible(rect) {
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(
                            rect.expand2(vec2(6.0, 0.0)),
                            CornerRadius::same(9),
                            Theme::BG_HOVER,
                        );
                    }
                    p.galley(
                        pos2(rect.left(), rect.center().y - galley.size().y * 0.5),
                        galley,
                        Theme::TEXT_PRIMARY,
                    );
                    draw_icon(
                        p,
                        Rect::from_center_size(
                            pos2(rect.right() - 16.0, rect.center().y + 2.0),
                            Vec2::splat(18.0),
                        ),
                        Icon::ChevronDown,
                        Theme::TEXT_PRIMARY,
                        1.8,
                    );
                }
                let pop_id = ui.make_persistent_id("deck_device_popup");
                if resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(pop_id));
                }
                egui::popup_below_widget(
                    ui,
                    pop_id,
                    &resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(260.0);
                        if snap.device.connected {
                            ui.horizontal(|ui| {
                                let (dr, _) =
                                    ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                                ui.painter().circle_filled(dr.center(), 4.0, Theme::SUCCESS);
                                ui.label(bold_text(&snap.device.name, 14.5));
                            });
                            ui.add_space(4.0);
                            for line in [
                                format!("Serial: {}", snap.device.serial),
                                format!("Firmware: {}", snap.device.firmware),
                                format!(
                                    "Layout: {}x{} keys ({}x{} px)",
                                    snap.device.cols,
                                    snap.device.rows,
                                    snap.device.key_width,
                                    snap.device.key_height
                                ),
                            ] {
                                ui.label(
                                    RichText::new(line).size(12.5).color(Theme::TEXT_SECONDARY),
                                );
                            }
                        } else {
                            ui.horizontal(|ui| {
                                let (dr, _) =
                                    ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                                ui.painter()
                                    .circle_filled(dr.center(), 4.0, Theme::WARN_AMBER);
                                ui.label(bold_text("No Stream Deck detected", 14.5));
                            });
                            ui.label(
                                RichText::new(
                                    "Connect an Elgato Stream Deck via USB. Auto-reconnecting...",
                                )
                                .size(12.5)
                                .color(Theme::TEXT_SECONDARY),
                            );
                        }
                        ui.add_space(6.0);
                        h_divider(ui);
                        ui.add_space(4.0);
                        if menu_item(ui, Icon::Refresh, "Re-push all keys", false).clicked() {
                            let _ = self.tx.send(EngineCmd::ForceRefresh);
                            self.set_toast("Refreshed all keys on Stream Deck");
                            ui.memory_mut(|m| m.close_popup());
                        }
                    },
                );
            },
        );
    }

    pub(super) fn ui_center_canvas(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        self.ui_deck_header(ui, snap);
        ui.add_space(8.0);
        let tabs = [
            (Icon::Device, "Layout"),
            (Icon::Grid, "Pages"),
            (Icon::Bolt, "Quick assign"),
            (Icon::Palette, "Appearance"),
        ];
        if self.deck_tab >= tabs.len() {
            self.deck_tab = 0;
        }
        // Child ui so the strip's hairline sits under the tabs (the panel's
        // own min_rect spans the whole panel).
        let mut tab = self.deck_tab;
        ui.vertical(|ui| tab_strip(ui, &tabs, &mut tab));
        self.deck_tab = tab;
        ui.add_space(10.0);

        match self.deck_tab {
            1 => {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.ui_pages_manager(ui, snap));
            }
            2 => {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        card_frame().inner_margin(Margin::same(20)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            section_heading(ui, "Quick assign");
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "One click applies a ready-made action or live widget to the selected key (Button {}). Review it in the inspector, then save.",
                                    self.selected_key + 1
                                ))
                                .size(13.0)
                                .color(Theme::TEXT_SECONDARY),
                            );
                            ui.add_space(14.0);
                            self.ui_presets_bar(ui, snap);
                            ui.add_space(18.0);
                            section_heading(ui, "Apps");
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Click an installed app to launch it from the selected key. Its icon is shown on the key.")
                                    .size(13.0)
                                    .color(Theme::TEXT_SECONDARY),
                            );
                            ui.add_space(10.0);
                            if let Some(app) = self.ui_app_picker_inline(ui, 360.0) {
                                self.assign_app_to_selected(snap, &app);
                            }
                        });
                    });
            }
            3 => {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.ui_deck_appearance(ui, snap));
            }
            _ => self.ui_layout_tab(ui, snap),
        }
    }

    fn ui_deck_appearance(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        card_frame()
            .inner_margin(Margin::symmetric(20, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_heading(ui, "Display");
                ui.add_space(4.0);
                settings_row(
                    ui,
                    Icon::Sun,
                    "Brightness",
                    "Backlight level of the Stream Deck keys",
                    true,
                    |ui| {
                        ui.add_sized(
                            vec2(44.0, 20.0),
                            egui::Label::new(
                                RichText::new(format!("{}%", snap.brightness))
                                    .size(13.5)
                                    .color(Theme::TEXT_PRIMARY),
                            ),
                        );
                        let mut bright = snap.brightness as f32;
                        let w = (ui.available_width() - 20.0).clamp(80.0, 220.0);
                        if mint_slider(ui, &mut bright, 0.0, 100.0, w).changed() {
                            let _ = self.tx.send(EngineCmd::SetBrightness(bright.round() as u8));
                        }
                    },
                );
                settings_row(
                    ui,
                    Icon::Moon,
                    "Sleep display",
                    if snap.sleeping {
                        "The keys are dark; switch off to wake them"
                    } else {
                        "Turn the key displays off until woken"
                    },
                    false,
                    |ui| {
                        let mut on = snap.sleeping;
                        if toggle_switch(ui, &mut on).changed() {
                            let _ = self.tx.send(EngineCmd::ToggleSleep);
                        }
                    },
                );
            });
    }

    fn ui_layout_tab(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        // Key size: fit width and leave room below for the navigator and a page row.
        let cols = snap.device.cols.max(1);
        let rows = snap.device.rows.max(1);
        let spacing = 12.0_f32;
        let pad = 26.0_f32;
        let in_context = snap.active_dynamic_id.is_some() || !snap.folder_stack.is_empty();
        // navigator + Add Page + hint + spacing, plus up to three page rows
        let visible_rows = snap.config.pages.len().clamp(1, 3) as f32;
        let reserve = 190.0 + 50.0 * visible_rows + if in_context { 90.0 } else { 0.0 };
        let avail_w = (ui.available_width() - 2.0 * pad - spacing * (cols - 1) as f32).max(120.0);
        let avail_h =
            (ui.available_height() - reserve - 2.0 * pad - spacing * (rows - 1) as f32).max(120.0);
        let key_side = (avail_w / cols as f32)
            .min(avail_h / rows as f32)
            .clamp(50.0, 108.0);

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.ui_context_bar(ui, snap);
                ui.add_space(2.0);
                self.ui_deck_grid(ui, snap, key_side, spacing, pad);
                ui.add_space(16.0);
                self.ui_page_navigator(ui, snap);
                ui.add_space(12.0);
                self.ui_page_rows(ui, snap);
                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Drag keys to swap or onto a page · Click to edit · Double-click to test")
                            .size(12.0)
                            .color(Theme::TEXT_MUTED),
                    );
                });
                ui.add_space(8.0);
            });
    }

    /// When inside a folder or dynamic profile: where you are, a way back, and
    /// the folder / profile options (rename, delete, push, demo, app rule).
    fn ui_context_bar(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        let active_dyn = snap
            .active_dynamic_id
            .as_deref()
            .and_then(|id| snap.config.dynamic_page_ref(id))
            .cloned();
        let in_dynamic = active_dyn.is_some();
        let in_folder = !in_dynamic && !snap.folder_stack.is_empty();
        if !in_dynamic && !in_folder {
            if self.renaming_page {
                self.renaming_page = false;
            }
            return;
        }
        let current_title = self.location_title(snap);

        card_frame().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let back_tip = if in_dynamic { "Return to regular page" } else { "Back to parent" };
                if secondary_button(ui, Some(Icon::Back), "Back", vec2(0.0, 32.0))
                    .on_hover_text(back_tip)
                    .clicked()
                {
                    self.renaming_page = false;
                    let _ = self.tx.send(if in_dynamic {
                        EngineCmd::ReturnFromDynamic
                    } else {
                        EngineCmd::BackFolder
                    });
                }
                // Breadcrumb: page › folder › folder
                let base_page = snap
                    .config
                    .pages
                    .get(snap.current_page_index)
                    .map(|p| page_label(snap.current_page_index, p))
                    .unwrap_or_else(|| "Home".into());
                if in_folder {
                    let mut crumbs = vec![base_page];
                    for fid in &snap.folder_stack[..snap.folder_stack.len() - 1] {
                        crumbs.push(folder_display_name(&snap.config, fid));
                    }
                    ui.label(
                        RichText::new(format!("{} ›", crumbs.join(" › ")))
                            .size(13.5)
                            .color(Theme::TEXT_SECONDARY),
                    );
                }
                let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                draw_icon(
                    ui.painter(),
                    ir,
                    if in_dynamic { Icon::Bolt } else { Icon::Folder },
                    Theme::ACCENT,
                    1.6,
                );

                if self.renaming_page {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.rename_page_buf)
                            .font(FontId::proportional(14.0))
                            .desired_width(170.0),
                    );
                    if icon_button(ui, Icon::Check, vec2(28.0, 28.0), 15.0, true, false).clicked()
                        || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        let new_name = self.rename_page_buf.trim().to_string();
                        if !new_name.is_empty() {
                            if let Some(ref dp) = active_dyn {
                                self.rename_dynamic_page(snap, &dp.id, &new_name);
                            } else if let Some(fid) = snap.folder_stack.last() {
                                self.rename_folder(snap, fid, &new_name);
                            }
                        }
                        self.renaming_page = false;
                    }
                    if icon_button(ui, Icon::Close, vec2(26.0, 26.0), 13.0, false, false).clicked() {
                        self.renaming_page = false;
                    }
                } else {
                    ui.label(bold_text(&current_title, 15.0));
                    let menu_id = ui.make_persistent_id("context_more_menu");
                    let dots = icon_button(ui, Icon::MoreDots, vec2(28.0, 28.0), 16.0, false, false)
                        .on_hover_text(if in_dynamic { "Dynamic profile options" } else { "Folder options" });
                    if dots.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(menu_id));
                    }
                    egui::popup_below_widget(
                        ui,
                        menu_id,
                        &dots,
                        egui::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.set_min_width(200.0);
                            let kind = if in_dynamic { "dynamic profile" } else { "folder" };
                            if menu_item(ui, Icon::Edit, &format!("Rename {kind}"), false).clicked() {
                                self.rename_page_buf = current_title.clone();
                                self.renaming_page = true;
                                ui.memory_mut(|m| m.close_popup());
                            }
                            if let Some(ref dp) = active_dyn {
                                if let Some(ref preset) = dp.preset {
                                    if menu_item(ui, Icon::Refresh, "Reset keys to preset", false).clicked() {
                                        let fresh = match preset.as_str() {
                                            "discord" => Some(preset_discord_dynamic_page()),
                                            "league" => Some(preset_league_dynamic_page()),
                                            _ => None,
                                        };
                                        if let Some(fresh_dp) = fresh {
                                            let mut cfg = snap.config.clone();
                                            if let Some(cur) = cfg.dynamic_page_mut(&dp.id) {
                                                cur.keys = fresh_dp.keys;
                                                cur.match_processes = fresh_dp.match_processes;
                                            }
                                            self.push_config(cfg);
                                            self.set_toast("Reset dynamic page keys to default preset");
                                        }
                                        ui.memory_mut(|m| m.close_popup());
                                    }
                                }
                            }
                            if menu_item(ui, Icon::Trash, &format!("Delete {kind}"), false).clicked() {
                                if let Some(ref dp) = active_dyn {
                                    self.confirm_delete_dynamic = Some((dp.id.clone(), current_title.clone()));
                                    self.deck_tab = 1;
                                } else if let Some(fid) = snap.folder_stack.last() {
                                    self.confirm_delete_folder = Some((fid.clone(), current_title.clone()));
                                    self.deck_tab = 1;
                                }
                                ui.memory_mut(|m| m.close_popup());
                            }
                        },
                    );
                }

                if let Some(ref dp) = active_dyn {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, Some(Icon::Refresh), "Push to Deck", vec2(0.0, 32.0))
                            .on_hover_text("Push this dynamic page to your Stream Deck immediately")
                            .clicked()
                        {
                            let _ = self.tx.send(EngineCmd::SelectDynamic(dp.id.clone()));
                            let _ = self.tx.send(EngineCmd::ForceRefresh);
                            self.set_toast(format!("Pushed '{}' to Stream Deck", dp.display_name()));
                        }
                        let has_lol = dp.preset.as_deref() == Some("league")
                            || dp.keys.iter().any(|k| k.widget.is_some_and(WidgetKind::is_lol));
                        if has_lol {
                            let demo_lbl = if snap.lol_demo_mode { "Stop Demo" } else { "Demo Match" };
                            if secondary_button(ui, Some(Icon::Play), demo_lbl, vec2(0.0, 32.0))
                                .on_hover_text("Preview live ticking League widgets out of game (tap champion keys to test ult timers!)")
                                .clicked()
                            {
                                let _ = self.tx.send(EngineCmd::ToggleLolDemo);
                            }
                        }
                    });
                }
            });

            // Dynamic profile rule bar
            if let Some(ref dp) = active_dyn {
                ui.add_space(6.0);
                h_divider(ui);
                ui.add_space(6.0);
                if self.dynamic_proc_edit_id.as_deref() != Some(dp.id.as_str()) {
                    self.dynamic_proc_edit_id = Some(dp.id.clone());
                    self.dynamic_proc_edit_buf = dp.match_processes.join(", ");
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                    let mut en = dp.enabled;
                    if ui.checkbox(&mut en, "Auto-switch").changed() {
                        let mut cfg = snap.config.clone();
                        if let Some(cur) = cfg.dynamic_page_mut(&dp.id) {
                            cur.enabled = en;
                        }
                        self.push_config(cfg);
                    }
                    v_divider(ui, 16.0);
                    let mode_lbl = match dp.match_mode {
                        DynamicMatchMode::Foreground => "When focused",
                        DynamicMatchMode::Running => "While running",
                    };
                    if ui
                        .small_button(mode_lbl)
                        .on_hover_text("Click to toggle between Foreground window match and Background Running process match")
                        .clicked()
                    {
                        let mut cfg = snap.config.clone();
                        if let Some(cur) = cfg.dynamic_page_mut(&dp.id) {
                            cur.match_mode = match cur.match_mode {
                                DynamicMatchMode::Foreground => DynamicMatchMode::Running,
                                DynamicMatchMode::Running => DynamicMatchMode::Foreground,
                            };
                        }
                        self.push_config(cfg);
                    }
                    v_divider(ui, 16.0);
                    ui.label(RichText::new("Apps:").size(12.0).color(Theme::TEXT_SECONDARY));
                    let te = ui.add(
                        egui::TextEdit::singleline(&mut self.dynamic_proc_edit_buf)
                            .desired_width(170.0)
                            .hint_text("Discord.exe, ..."),
                    );
                    if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        || ui.small_button("Set").clicked()
                    {
                        let parsed: Vec<String> = self
                            .dynamic_proc_edit_buf
                            .split([',', ';'])
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        let mut cfg = snap.config.clone();
                        if let Some(cur) = cfg.dynamic_page_mut(&dp.id) {
                            cur.match_processes = parsed;
                        }
                        self.push_config(cfg);
                        self.set_toast("Updated dynamic page app trigger");
                    }
                    let is_detected = snap
                        .detected_dynamic_id
                        .as_deref()
                        .is_some_and(|id| id.eq_ignore_ascii_case(&dp.id));
                    let is_league = dp.preset.as_deref() == Some("league")
                        || dp.keys.iter().any(|k| k.widget.is_some_and(WidgetKind::is_lol));
                    let (status_txt, status_col) = if is_league && snap.lol_demo_mode {
                        ("DEMO MATCH", Theme::WARN_AMBER)
                    } else if is_league && snap.lol_connected {
                        ("LIVE MATCH", Theme::ACCENT)
                    } else if is_detected {
                        ("MATCHED", Theme::ACCENT)
                    } else if !dp.enabled || !snap.config.dynamic_auto_switch {
                        ("PAUSED", Theme::TEXT_MUTED)
                    } else {
                        ("STANDBY", Theme::TEXT_SECONDARY)
                    };
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(status_txt).font(semibold(11.5)).color(status_col));
                    });
                });
            }
        });
        ui.add_space(10.0);
    }

    pub(super) fn ui_deck_grid(
        &mut self,
        ui: &mut egui::Ui,
        snap: &SharedState,
        key_side: f32,
        spacing: f32,
        pad: f32,
    ) {
        let cols = snap.device.cols.max(1);
        let rows = snap.device.rows.max(1);
        let grid_size = vec2(
            cols as f32 * key_side + (cols - 1) as f32 * spacing,
            rows as f32 * key_side + (rows - 1) as f32 * spacing,
        );

        let keys = active_keys_ref(snap);
        let current_target = active_page_target(snap);
        let pointer_pos = ui.input(|i| i.pointer.hover_pos());
        let pointer_released = ui.input(|i| i.pointer.any_released());
        let mut drop_slot: Option<usize> = None;

        let frame_w = grid_size.x + 2.0 * pad + 6.0;
        ui.horizontal(|ui| {
            ui.add_space(((ui.available_width() - frame_w) * 0.5).max(0.0));
            Frame::new()
                .fill(Theme::BG_BEZEL)
                .corner_radius(CornerRadius::same(28))
                .inner_margin(Margin::same(pad as i8))
                .stroke(Stroke::new(3.0_f32, Theme::BORDER_TILE))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 14],
                    blur: 36,
                    spread: 0,
                    color: Color32::from_black_alpha(46),
                })
                .show(ui, |ui| {
                    let (grid_rect, _) = ui.allocate_exact_size(grid_size, Sense::hover());
                    for r in 0..rows {
                        for c in 0..cols {
                            let idx = r * cols + c;
                            let rect = Rect::from_min_size(
                                grid_rect.min
                                    + vec2(
                                        c as f32 * (key_side + spacing),
                                        r as f32 * (key_side + spacing),
                                    ),
                                Vec2::splat(key_side),
                            );
                            let resp = ui.interact(
                                rect,
                                ui.id().with(("deck_key", idx)),
                                Sense::click_and_drag(),
                            );
                            let kc_opt = keys.and_then(|ks| ks.iter().find(|k| k.index == idx));
                            let is_selected = idx == self.selected_key;
                            let is_hovered = resp.hovered();
                            let is_drag_origin_here = self.drag_state.as_ref().is_some_and(|d| {
                                d.origin == current_target && d.origin_index == idx
                            });
                            let is_drag_target = self.drag_state.is_some()
                                && !is_drag_origin_here
                                && pointer_pos.is_some_and(|pt| rect.contains(pt));
                            let radius = 14_u8;

                            if let Some(kc) = kc_opt {
                                self.paint_key_face(ui, rect, idx, kc, snap, radius);
                            } else {
                                let painter = ui.painter();
                                let fill = if is_hovered {
                                    Theme::BG_BEZEL
                                } else {
                                    Theme::BG_TILE_EMPTY
                                };
                                painter.rect_filled(rect, CornerRadius::same(radius), fill);
                                let plus_col = if is_selected || is_hovered {
                                    Theme::DECK_TEXT
                                } else {
                                    Theme::DECK_TEXT_MUTED
                                };
                                draw_icon(
                                    painter,
                                    Rect::from_center_size(
                                        rect.center(),
                                        Vec2::splat(key_side * 0.26),
                                    ),
                                    Icon::Plus,
                                    plus_col,
                                    1.8,
                                );
                            }

                            let painter = ui.painter();
                            if is_drag_target || is_selected {
                                painter.rect_stroke(
                                    rect.expand(2.0),
                                    CornerRadius::same(radius + 2),
                                    Stroke::new(3.0_f32, Theme::ACCENT),
                                    StrokeKind::Inside,
                                );
                            } else {
                                painter.rect_stroke(
                                    rect,
                                    CornerRadius::same(radius),
                                    Stroke::new(
                                        if is_hovered { 1.5_f32 } else { 1.0_f32 },
                                        if is_hovered {
                                            Theme::DECK_TEXT_MUTED
                                        } else {
                                            Theme::BORDER_TILE
                                        },
                                    ),
                                    StrokeKind::Inside,
                                );
                            }

                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.clicked() {
                                self.selected_key = idx;
                                self.view = View::Decks;
                                self.draft = InspectorDraft::from_key(
                                    idx,
                                    kc_opt,
                                    snap.config.default_icon_rgb(),
                                );
                            }
                            if resp.double_clicked() {
                                let _ = self.tx.send(EngineCmd::SimulateKey(idx));
                            }
                            if resp.drag_started() {
                                if let Some(kc) = kc_opt {
                                    self.drag_state = Some(DragState {
                                        origin: current_target.clone(),
                                        origin_index: idx,
                                        label: key_drag_label(idx, Some(kc)),
                                        hover_target: None,
                                        hover_since: None,
                                    });
                                }
                            }
                            if is_drag_target && pointer_released {
                                drop_slot = Some(idx);
                            }
                        }
                    }
                });
        });

        if let Some(dst_idx) = drop_slot {
            if let Some(drag) = self.drag_state.take() {
                self.drop_key_on_slot(snap, drag.origin, drag.origin_index, dst_idx, &drag.label);
            }
        }
    }

    /// ‹  [● Page name ⌄]  ›  +
    fn ui_page_navigator(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        let n_pages = snap.config.pages.len();
        let cur = snap.current_page_index;
        let at_page = snap.active_dynamic_id.is_none() && snap.folder_stack.is_empty();
        let btn = 40.0_f32;
        let pill_w = 240.0_f32;
        let gap = 10.0_f32;
        let total = btn * 3.0 + pill_w + gap * 3.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.add_space(((ui.available_width() - total) * 0.5 - gap).max(0.0));

            if square_button(ui, Icon::ChevronLeft, btn, cur > 0 || !at_page)
                .on_hover_text("Previous page")
                .clicked()
            {
                self.renaming_page = false;
                let _ = self
                    .tx
                    .send(EngineCmd::SelectPage(if at_page { cur - 1 } else { cur }));
            }

            // Page dropdown pill
            let (rect, resp) = ui.allocate_exact_size(vec2(pill_w, btn), Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if ui.is_rect_visible(rect) {
                let p = ui.painter();
                let hov = resp.hovered();
                p.rect_filled(
                    rect,
                    CornerRadius::same(9),
                    if hov {
                        Theme::BG_HOVER
                    } else {
                        Theme::BG_SURFACE
                    },
                );
                p.rect_stroke(
                    rect,
                    CornerRadius::same(9),
                    Stroke::new(
                        1.0_f32,
                        if hov {
                            Theme::BORDER_HOVER
                        } else {
                            Theme::BORDER_CONTROL
                        },
                    ),
                    StrokeKind::Inside,
                );
                p.circle_filled(
                    pos2(rect.left() + 22.0, rect.center().y),
                    8.0,
                    Theme::ACCENT,
                );
                let text_r = Rect::from_min_max(
                    pos2(rect.left() + 40.0, rect.top()),
                    pos2(rect.right() - 34.0, rect.bottom()),
                );
                p.with_clip_rect(text_r).text(
                    pos2(text_r.left(), rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    self.location_title(snap),
                    FontId::proportional(14.5),
                    Theme::TEXT_PRIMARY,
                );
                draw_icon(
                    p,
                    Rect::from_center_size(
                        pos2(rect.right() - 20.0, rect.center().y),
                        Vec2::splat(15.0),
                    ),
                    Icon::ChevronDown,
                    Theme::TEXT_PRIMARY,
                    1.6,
                );
            }
            let pop_id = ui.make_persistent_id("page_nav_popup");
            if resp.clicked() {
                ui.memory_mut(|m| m.toggle_popup(pop_id));
            }
            egui::popup_below_widget(
                ui,
                pop_id,
                &resp,
                egui::PopupCloseBehavior::CloseOnClickOutside,
                |ui| {
                    ui.set_min_width(pill_w);
                    ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        menu_heading(ui, "Pages");
                        for (i, p) in snap.config.pages.iter().enumerate() {
                            let sel = at_page && i == cur;
                            if menu_item(
                                ui,
                                if i == 0 { Icon::Home } else { Icon::Page },
                                &page_label(i, p),
                                sel,
                            )
                            .clicked()
                            {
                                self.renaming_page = false;
                                let _ = self.tx.send(EngineCmd::SelectPage(i));
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                        if !snap.config.folders.is_empty() {
                            menu_heading(ui, "Folders");
                            let active_f = if snap.active_dynamic_id.is_none() {
                                snap.folder_stack.last()
                            } else {
                                None
                            };
                            for f in &snap.config.folders {
                                let sel = active_f.is_some_and(|a| a.eq_ignore_ascii_case(&f.id));
                                if menu_item(
                                    ui,
                                    Icon::Folder,
                                    &folder_display_name(&snap.config, &f.id),
                                    sel,
                                )
                                .clicked()
                                {
                                    self.renaming_page = false;
                                    let _ = self.tx.send(EngineCmd::SwitchFolder(f.id.clone()));
                                    ui.memory_mut(|m| m.close_popup());
                                }
                            }
                        }
                        if !snap.config.dynamic_pages.is_empty() {
                            menu_heading(ui, "Dynamic profiles");
                            for d in &snap.config.dynamic_pages {
                                let sel = snap
                                    .active_dynamic_id
                                    .as_deref()
                                    .is_some_and(|a| a.eq_ignore_ascii_case(&d.id));
                                if menu_item(ui, Icon::Bolt, &d.display_name(), sel).clicked() {
                                    self.renaming_page = false;
                                    let _ = self.tx.send(EngineCmd::SelectDynamic(d.id.clone()));
                                    ui.memory_mut(|m| m.close_popup());
                                }
                            }
                        }
                    });
                },
            );

            if square_button(ui, Icon::ChevronRight, btn, !at_page || cur + 1 < n_pages)
                .on_hover_text("Next page")
                .clicked()
            {
                self.renaming_page = false;
                let next = if at_page { cur + 1 } else { cur };
                let _ = self
                    .tx
                    .send(EngineCmd::SelectPage(next.min(n_pages.saturating_sub(1))));
            }
            if square_button(ui, Icon::Plus, btn, true)
                .on_hover_text("Add page")
                .clicked()
            {
                self.add_page(snap);
            }
        });
    }

    pub(super) fn add_page(&mut self, snap: &SharedState) {
        let mut cfg = snap.config.clone();
        let n = cfg.pages.len() + 1;
        cfg.pages.push(PageConfig {
            id: format!("page-{n}"),
            name: format!("Page {n}"),
            keys: Vec::new(),
        });
        let new_idx = cfg.pages.len() - 1;
        self.push_config(cfg);
        let _ = self.tx.send(EngineCmd::SelectPage(new_idx));
        self.set_toast(format!("Added Page {n}"));
    }

    fn delete_page(&mut self, snap: &SharedState, idx: usize) {
        if snap.config.pages.len() <= 1 || idx >= snap.config.pages.len() {
            return;
        }
        let name = page_label(idx, &snap.config.pages[idx]);
        let mut cfg = snap.config.clone();
        cfg.pages.remove(idx);
        let cur = snap.current_page_index;
        let new_len = cfg.pages.len();
        self.push_config(cfg);
        if idx < cur || cur >= new_len {
            let _ = self.tx.send(EngineCmd::SelectPage(
                cur.saturating_sub(1).min(new_len - 1),
            ));
        }
        self.set_toast(format!("Deleted {name}"));
    }

    /// White page rows (Grip, name, Default badge, N buttons, ⋯) + "Add Page".
    /// While a key is being dragged, folders and dynamic profiles appear too so
    /// the key can be dropped there; hovering a row for a moment opens it.
    fn ui_page_rows(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        let pointer_pos = ui.input(|i| i.pointer.hover_pos());
        let pointer_released = ui.input(|i| i.pointer.any_released());
        let is_dragging = self.drag_state.is_some();
        let mut hovered_target: Option<PageTarget> = None;
        let mut drop_target: Option<PageTarget> = None;
        let at_page = snap.active_dynamic_id.is_none() && snap.folder_stack.is_empty();

        let rename_id = egui::Id::new("deck_page_row_rename");
        let rename_buf_id = egui::Id::new("deck_page_row_rename_buf");
        let renaming: Option<usize> = ui.data(|d| d.get_temp(rename_id)).flatten();

        ui.spacing_mut().item_spacing.y = 8.0;
        let row_h = 42.0_f32;

        for (idx, p) in snap.config.pages.iter().enumerate() {
            let name = page_label(idx, p);
            let active = at_page && idx == snap.current_page_index;

            if renaming == Some(idx) {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(10), Theme::BG_SURFACE);
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(10),
                    Stroke::new(1.0_f32, Theme::ACCENT_BORDER),
                    StrokeKind::Inside,
                );
                let mut buf: String = ui
                    .data_mut(|d| d.get_temp(rename_buf_id))
                    .unwrap_or_default();
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect.shrink2(vec2(12.0, 7.0)))
                        .layout(Layout::left_to_right(Align::Center)),
                );
                let te = child.add(
                    egui::TextEdit::singleline(&mut buf)
                        .desired_width((rect.width() - 100.0).max(80.0))
                        .hint_text("Page name"),
                );
                te.request_focus();
                let enter = child.input(|i| i.key_pressed(egui::Key::Enter));
                let esc = child.input(|i| i.key_pressed(egui::Key::Escape));
                let ok = icon_button(&mut child, Icon::Check, vec2(28.0, 28.0), 15.0, true, false)
                    .clicked();
                let cancel = icon_button(
                    &mut child,
                    Icon::Close,
                    vec2(26.0, 26.0),
                    13.0,
                    false,
                    false,
                )
                .clicked();
                if ok || enter {
                    let new_name = buf.trim().to_string();
                    if !new_name.is_empty() {
                        let mut cfg = snap.config.clone();
                        if let Some(pg) = cfg.pages.get_mut(idx) {
                            pg.name = new_name.clone();
                        }
                        self.push_config(cfg);
                        self.set_toast(format!("Renamed page to '{new_name}'"));
                    }
                    ui.data_mut(|d| d.remove::<Option<usize>>(rename_id));
                } else if cancel || esc {
                    ui.data_mut(|d| d.remove::<Option<usize>>(rename_id));
                } else {
                    ui.data_mut(|d| d.insert_temp(rename_buf_id, buf));
                }
                continue;
            }

            let (rect, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
            let dots_rect = Rect::from_center_size(
                pos2(rect.right() - 26.0, rect.center().y),
                vec2(30.0, 28.0),
            );
            let dots = ui.interact(
                dots_rect,
                ui.id().with(("page_row_dots", idx)),
                Sense::click(),
            );
            let target = PageTarget::Page(idx);
            let drop_hover =
                is_dragging && !active && pointer_pos.is_some_and(|pt| rect.contains(pt));
            if drop_hover {
                hovered_target = Some(target.clone());
                if pointer_released {
                    drop_target = Some(target);
                }
            }

            if ui.is_rect_visible(rect) {
                let painter = ui.painter();
                let (fill, border) = if active || drop_hover {
                    (
                        Theme::ACCENT_SOFT,
                        if drop_hover {
                            Theme::ACCENT
                        } else {
                            Theme::ACCENT_BORDER
                        },
                    )
                } else if resp.hovered() {
                    (Theme::BG_HOVER, Theme::BORDER_CONTROL)
                } else {
                    (Theme::BG_SURFACE, Theme::BORDER_SUBTLE)
                };
                painter.rect_filled(rect, CornerRadius::same(10), fill);
                painter.rect_stroke(
                    rect,
                    CornerRadius::same(10),
                    Stroke::new(if drop_hover { 1.5_f32 } else { 1.0_f32 }, border),
                    StrokeKind::Inside,
                );
                draw_icon(
                    painter,
                    Rect::from_center_size(
                        pos2(rect.left() + 26.0, rect.center().y),
                        Vec2::splat(16.0),
                    ),
                    Icon::Grip,
                    Theme::TEXT_SECONDARY,
                    1.6,
                );
                let g = painter.layout_no_wrap(
                    name.clone(),
                    if active {
                        semibold(15.0)
                    } else {
                        FontId::proportional(15.0)
                    },
                    Theme::TEXT_PRIMARY,
                );
                let name_x = rect.left() + 52.0;
                let name_w = g.size().x;
                painter.galley(
                    pos2(name_x, rect.center().y - g.size().y * 0.5),
                    g,
                    Theme::TEXT_PRIMARY,
                );
                if idx == 0 {
                    let bg = painter.layout_no_wrap(
                        "Default".into(),
                        FontId::proportional(12.0),
                        Theme::ACCENT_TEXT,
                    );
                    let br = Rect::from_min_size(
                        pos2(name_x + name_w + 10.0, rect.center().y - 11.0),
                        vec2(bg.size().x + 16.0, 22.0),
                    );
                    painter.rect_filled(
                        br,
                        CornerRadius::same(6),
                        if active {
                            Theme::BG_SURFACE
                        } else {
                            Theme::ACCENT_SOFT
                        },
                    );
                    painter.galley(br.center() - bg.size() * 0.5, bg, Theme::ACCENT_TEXT);
                }
                let n = p.keys.len();
                painter.text(
                    pos2(dots_rect.left() - 14.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    if n == 1 {
                        "1 button".to_string()
                    } else {
                        format!("{n} buttons")
                    },
                    FontId::proportional(13.0),
                    Theme::TEXT_SECONDARY,
                );
                if dots.hovered() {
                    painter.rect_filled(dots_rect, CornerRadius::same(6), Theme::BG_CHIP_HOVER);
                }
                draw_icon(
                    painter,
                    Rect::from_center_size(dots_rect.center(), Vec2::splat(16.0)),
                    Icon::MoreDots,
                    Theme::TEXT_PRIMARY,
                    1.8,
                );
            }

            let menu_id = ui.id().with(("page_row_menu", idx));
            let dots = dots.on_hover_text("Page options");
            if dots.clicked() {
                ui.memory_mut(|m| m.toggle_popup(menu_id));
            } else if resp.clicked() && !is_dragging {
                self.renaming_page = false;
                let _ = self.tx.send(EngineCmd::SelectPage(idx));
            }
            egui::popup_below_widget(
                ui,
                menu_id,
                &dots,
                egui::PopupCloseBehavior::CloseOnClickOutside,
                |ui| {
                    ui.set_min_width(170.0);
                    if menu_item(ui, Icon::Edit, "Rename", false).clicked() {
                        ui.data_mut(|d| {
                            d.insert_temp(rename_id, Some(idx));
                            d.insert_temp(rename_buf_id, name.clone());
                        });
                        ui.memory_mut(|m| m.close_popup());
                    }
                    if snap.config.pages.len() > 1 {
                        if menu_item(ui, Icon::Trash, "Delete", false).clicked() {
                            self.delete_page(snap, idx);
                            ui.memory_mut(|m| m.close_popup());
                        }
                    } else {
                        ui.add_enabled_ui(false, |ui| {
                            menu_item(ui, Icon::Trash, "Delete", false)
                                .on_disabled_hover_text("A deck needs at least one page");
                        });
                    }
                },
            );
        }

        // Extra drop targets while dragging a key
        if is_dragging && (!snap.config.folders.is_empty() || !snap.config.dynamic_pages.is_empty())
        {
            ui.label(
                RichText::new("Or drop into a folder / dynamic profile")
                    .size(12.0)
                    .color(Theme::TEXT_MUTED),
            );
            let active_f = if snap.active_dynamic_id.is_none() {
                snap.folder_stack.last()
            } else {
                None
            };
            let mut extra: Vec<(Icon, String, PageTarget, bool)> = Vec::new();
            for f in &snap.config.folders {
                let act = active_f.is_some_and(|a| a.eq_ignore_ascii_case(&f.id));
                extra.push((
                    Icon::Folder,
                    folder_display_name(&snap.config, &f.id),
                    PageTarget::Folder(f.id.clone()),
                    act,
                ));
            }
            for d in &snap.config.dynamic_pages {
                let act = snap
                    .active_dynamic_id
                    .as_deref()
                    .is_some_and(|a| a.eq_ignore_ascii_case(&d.id));
                extra.push((
                    Icon::Bolt,
                    d.display_name(),
                    PageTarget::Dynamic(d.id.clone()),
                    act,
                ));
            }
            for (icon, name, target, act) in extra {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
                let over = !act && pointer_pos.is_some_and(|pt| rect.contains(pt));
                if over {
                    hovered_target = Some(target.clone());
                    if pointer_released {
                        drop_target = Some(target);
                    }
                }
                let painter = ui.painter();
                painter.rect_filled(
                    rect,
                    CornerRadius::same(10),
                    if over {
                        Theme::ACCENT_SOFT
                    } else {
                        Theme::BG_SURFACE
                    },
                );
                painter.rect_stroke(
                    rect,
                    CornerRadius::same(10),
                    Stroke::new(
                        if over { 1.5_f32 } else { 1.0_f32 },
                        if over {
                            Theme::ACCENT
                        } else {
                            Theme::BORDER_SUBTLE
                        },
                    ),
                    StrokeKind::Inside,
                );
                draw_icon(
                    painter,
                    Rect::from_center_size(
                        pos2(rect.left() + 26.0, rect.center().y),
                        Vec2::splat(16.0),
                    ),
                    icon,
                    Theme::ACCENT,
                    1.6,
                );
                painter.text(
                    pos2(rect.left() + 52.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    name,
                    FontId::proportional(14.0),
                    Theme::TEXT_PRIMARY,
                );
            }
        }

        // + Add Page
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            painter.rect_filled(
                rect,
                CornerRadius::same(10),
                if resp.hovered() {
                    Theme::BG_CHIP_HOVER
                } else {
                    Theme::BG_CHIP
                },
            );
            painter.rect_stroke(
                rect,
                CornerRadius::same(10),
                Stroke::new(1.0_f32, Theme::BORDER_SUBTLE),
                StrokeKind::Inside,
            );
            let g = painter.layout_no_wrap(
                "Add Page".into(),
                FontId::proportional(14.5),
                Theme::TEXT_PRIMARY,
            );
            let content_w = 22.0 + g.size().x;
            let x0 = rect.center().x - content_w * 0.5;
            draw_icon(
                painter,
                Rect::from_center_size(pos2(x0 + 7.0, rect.center().y), Vec2::splat(14.0)),
                Icon::Plus,
                Theme::TEXT_PRIMARY,
                1.7,
            );
            painter.galley(
                pos2(x0 + 22.0, rect.center().y - g.size().y * 0.5),
                g,
                Theme::TEXT_PRIMARY,
            );
        }
        if resp.clicked() {
            self.add_page(snap);
        }

        self.apply_drag_targets(snap, hovered_target, drop_target);
    }

    /// Drop a dragged key onto a page / folder / dynamic target, or open the
    /// hovered target after holding over it for 600 ms.
    pub(super) fn apply_drag_targets(
        &mut self,
        snap: &SharedState,
        hovered: Option<PageTarget>,
        dropped: Option<PageTarget>,
    ) {
        if let Some(dst) = dropped {
            if let Some(drag) = self.drag_state.take() {
                self.move_key_to_target(snap, drag.origin, drag.origin_index, dst, &drag.label);
            }
        } else if let Some(drag) = self.drag_state.as_mut() {
            if hovered == drag.hover_target {
                if let Some(ref target) = drag.hover_target {
                    if drag
                        .hover_since
                        .is_some_and(|t| t.elapsed() >= Duration::from_millis(600))
                    {
                        let cmd = match target {
                            PageTarget::Page(idx) => EngineCmd::SelectPage(*idx),
                            PageTarget::Folder(fid) => EngineCmd::SwitchFolder(fid.clone()),
                            PageTarget::Dynamic(did) => EngineCmd::SelectDynamic(did.clone()),
                        };
                        let _ = self.tx.send(cmd);
                        drag.hover_target = None;
                        drag.hover_since = None;
                    }
                }
            } else {
                drag.hover_target = hovered;
                drag.hover_since = drag.hover_target.as_ref().map(|_| Instant::now());
            }
        }
    }

    /// Quick-assign preset chips; they apply to the selected key.
    pub(super) fn ui_presets_bar(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        let active_preset = snap
            .active_dynamic_id
            .as_deref()
            .and_then(|id| snap.config.dynamic_page_ref(id))
            .and_then(|d| d.preset.as_deref());

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            let mut chips: Vec<(Icon, &str, &str)> = Vec::new();
            if active_preset == Some("discord") {
                chips.extend_from_slice(&[
                    (Icon::Mute, "Mute", "discord_mute"),
                    (Icon::Headphones, "Deafen", "discord_deafen"),
                    (Icon::Desktop, "Share", "discord_share"),
                    (Icon::Close, "Leave", "discord_leave"),
                    (Icon::Waveform, "Soundboard", "discord_soundboard"),
                    (Icon::Bolt, "Voice", "discord_status"),
                ]);
            } else if active_preset == Some("league") {
                chips.extend_from_slice(&[
                    (Icon::Timer, "Objectives", "lol_objectives"),
                    (Icon::Bolt, "Dragon", "lol_dragon"),
                    (Icon::Bolt, "Baron", "lol_baron"),
                    (Icon::Home, "Nexus", "lol_nexus"),
                    (Icon::Settings, "Inhibs", "lol_inhibitors"),
                    (Icon::Waveform, "CS", "lol_cs"),
                    (Icon::Sun, "Gold", "lol_gold"),
                    (Icon::Cpu, "KDA", "lol_kda"),
                    (Icon::Bolt, "Ally Team", "lol_ally_team"),
                    (Icon::Bolt, "Enemy Team", "lol_enemy_team"),
                ]);
            }
            chips.extend_from_slice(&[
                (Icon::Clock, "Clock", "clock"),
                (Icon::Cpu, "CPU", "cpu"),
                (Icon::Cpu, "GPU", "gpu"),
                (Icon::Ram, "RAM", "ram"),
                (Icon::Web, "Ping", "ping"),
                (Icon::Web, "Download", "download"),
                (Icon::Web, "Upload", "upload"),
                (Icon::Timer, "Timer", "timer"),
                (Icon::Waveform, "Codex", "codex"),
                (Icon::Waveform, "Claude", "claude"),
                (Icon::Waveform, "Antigravity", "antigravity"),
                (Icon::Screenshot, "Screenshot", "screenshot"),
                (Icon::Mute, "Mute", "mute"),
                (Icon::VolumeDown, "Vol -", "vol_down"),
                (Icon::VolumeUp, "Vol +", "vol_up"),
                (Icon::PlayPause, "Play/Pause", "play_pause"),
                (Icon::Moon, "Sleep", "sleep"),
                (Icon::Bolt, "Dynamic", "toggle_dynamic"),
            ]);
            for (icon, lbl, id) in chips {
                if quick_chip(ui, icon, lbl).clicked() {
                    self.apply_preset(snap, id);
                }
            }
        });
    }
}
