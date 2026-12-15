//! Selected-key inspector and action fields.

use super::canvas::menu_item;
use super::*;

/// 38px tall dropdown trigger used throughout the inspector.
fn select_field(ui: &mut egui::Ui, icon: Option<Icon>, label: &str, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click());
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
                Theme::BG_INPUT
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
        let text_left = if let Some(ic) = icon {
            draw_icon(
                p,
                Rect::from_center_size(
                    pos2(rect.left() + 20.0, rect.center().y),
                    Vec2::splat(17.0),
                ),
                ic,
                Theme::TEXT_PRIMARY,
                1.5,
            );
            rect.left() + 38.0
        } else {
            rect.left() + 12.0
        };
        let clip = Rect::from_min_max(
            pos2(text_left, rect.top()),
            pos2(rect.right() - 30.0, rect.bottom()),
        );
        p.with_clip_rect(clip).text(
            pos2(text_left, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.0),
            Theme::TEXT_PRIMARY,
        );
        draw_icon(
            p,
            Rect::from_center_size(
                pos2(rect.right() - 18.0, rect.center().y),
                Vec2::splat(14.0),
            ),
            Icon::ChevronDown,
            Theme::TEXT_PRIMARY,
            1.6,
        );
    }
    resp
}

/// Bold label above a control, with consistent spacing.
fn label_above(ui: &mut egui::Ui, text: &str) {
    ui.add_space(12.0);
    field_label(ui, text);
    ui.add_space(4.0);
}

/// Full-width single-line text field with comfortable padding.
fn text_field(ui: &mut egui::Ui, buf: &mut String, hint: &str) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(buf)
            .hint_text(hint)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(10, 8)),
    )
}

/// Violet slider with a value readout badge on the right. Returns true when changed.
fn value_slider(
    ui: &mut egui::Ui,
    value: &mut f32,
    min: f32,
    max: f32,
    step: f32,
    text: &str,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let badge_w = 84.0_f32;
        let w = (ui.available_width() - badge_w - 10.0).max(70.0);
        let mut v = *value;
        if mint_slider(ui, &mut v, min, max, w).changed() {
            let snapped = if step > 0.0 {
                (v / step).round() * step
            } else {
                v
            };
            *value = snapped.clamp(min, max);
            changed = true;
        }
        let (br, _) = ui.allocate_exact_size(vec2(badge_w, 30.0), Sense::hover());
        if ui.is_rect_visible(br) {
            let p = ui.painter();
            p.rect_filled(br, CornerRadius::same(8), Theme::BG_INPUT);
            p.rect_stroke(
                br,
                CornerRadius::same(8),
                Stroke::new(1.0_f32, Theme::BORDER_CONTROL),
                StrokeKind::Inside,
            );
            p.text(
                br.center(),
                egui::Align2::CENTER_CENTER,
                text,
                FontId::proportional(13.0),
                Theme::TEXT_PRIMARY,
            );
        }
    });
    changed
}

/// Thin full-width separator between inspector sections.
fn section_gap(ui: &mut egui::Ui) {
    ui.add_space(18.0);
    h_divider(ui);
    ui.add_space(16.0);
}

impl FastDeckApp {
    pub(super) fn ui_inspector_panel(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        // Deck actions (… and Save) sit above the card, level with the page header.
        self.ui_deck_actions(ui, snap);
        ui.add_space(8.0);

        let cols = snap.device.cols.max(1);
        let sel = self.selected_key;
        let kc_saved = active_keys_ref(snap)
            .and_then(|ks| ks.iter().find(|k| k.index == sel))
            .cloned();
        let location = self.location_title(snap);

        card_frame().inner_margin(Margin::same(20)).show(ui, |ui| {
            ui.set_min_size(ui.available_size());

            // === HEADER: key tile, "Button N", location, Test press ===
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let (tile, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
                if let Some(ref kc) = kc_saved {
                    self.paint_key_face(ui, tile, sel, kc, snap, 14);
                } else {
                    ui.painter().rect_filled(tile, CornerRadius::same(14), Theme::BG_TILE_EMPTY);
                    draw_icon(
                        ui.painter(),
                        Rect::from_center_size(tile.center(), Vec2::splat(20.0)),
                        Icon::Plus,
                        Theme::DECK_TEXT_MUTED,
                        1.8,
                    );
                }
                ui.painter().rect_stroke(
                    tile,
                    CornerRadius::same(14),
                    Stroke::new(1.0_f32, Theme::BORDER_TILE),
                    StrokeKind::Inside,
                );
                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(bold_text(format!("Button {}", sel + 1), 18.0));
                    ui.label(
                        RichText::new(format!(
                            "{location}  ·  Row {}, Col {}",
                            sel / cols + 1,
                            sel % cols + 1
                        ))
                        .size(13.0)
                        .color(Theme::TEXT_SECONDARY),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if secondary_button(ui, Some(Icon::Play), "Test", vec2(0.0, 30.0))
                        .on_hover_text("Test press this key")
                        .clicked()
                    {
                        let _ = self.tx.send(EngineCmd::SimulateKey(sel));
                    }
                });
            });
            ui.add_space(16.0);
            h_divider(ui);

            // Bottom-pinned Save / Clear
            egui::TopBottomPanel::bottom("inspector_footer")
                .frame(Frame::NONE)
                .show_separator_line(false)
                .show_inside(ui, |ui| {
                    ui.add_space(10.0);
                    h_divider(ui);
                    ui.add_space(14.0);
                    let clear_w = 112.0_f32;
                    let save_w = (ui.available_width() - clear_w - 10.0).max(120.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        if primary_button(ui, Some(Icon::Check), "Save to deck", vec2(save_w, 40.0)).clicked() {
                            self.save_draft_to_deck(snap);
                        }
                        if secondary_button(ui, Some(Icon::Trash), "Clear key", vec2(clear_w, 40.0)).clicked() {
                            self.clear_selected_key(snap);
                        }
                    });
                });

            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(16.0);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let full_w = ui.available_width();

                    // === ACTION ===
                    section_heading(ui, "Action");
                    ui.add_space(8.0);
                    let act_icon = action_type_icon(&self.draft.action_type);
                    let act_label = action_type_label(&self.draft.action_type);
                    let act_id = ui.make_persistent_id("action_dropdown_popup");
                    let act_resp = select_field(ui, Some(act_icon), act_label, full_w);
                    if act_resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(act_id));
                    }
                    egui::popup_below_widget(
                        ui,
                        act_id,
                        &act_resp,
                        egui::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.set_min_width(act_resp.rect.width().max(220.0));
                            ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                                for (id, lbl) in [
                                    ("none", "None"),
                                    ("folder", "Open folder"),
                                    ("hotkey", "Keyboard hotkey"),
                                    ("media", "Multimedia control"),
                                    ("open", "Open app / file"),
                                    ("url", "Open URL / webhook"),
                                    ("shell", "PowerShell command"),
                                    ("text", "Type / paste text"),
                                    ("back", "Back to parent"),
                                    ("next_page", "Next page"),
                                    ("prev_page", "Previous page"),
                                    ("goto_page", "Go to page"),
                                    ("brightness", "LCD brightness"),
                                    ("sleep", "Sleep display"),
                                    ("toggle_dynamic", "Toggle dynamic screen"),
                                    ("multi", "Multi-action sequence"),
                                ] {
                                    let selected = self.draft.action_type == id;
                                    if menu_item(ui, action_type_icon(id), lbl, selected).clicked() {
                                        self.draft.action_type = id.into();
                                        ui.memory_mut(|m| m.close_popup());
                                    }
                                }
                            });
                        },
                    );

                    // Contextual action fields (Destination, Hotkey, URL, etc.)
                    self.ui_action_fields(ui, snap);

                    section_gap(ui);

                    // === APPEARANCE ===
                    section_heading(ui, "Appearance");
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        // Icon preview square
                        let (sq, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(sq, CornerRadius::same(12), Theme::BG_CHIP);
                        p.rect_stroke(sq, CornerRadius::same(12), Stroke::new(1.0_f32, Theme::BORDER_SUBTLE), StrokeKind::Inside);
                        let has_image = !self.draft.image_path.trim().is_empty();
                        let is_auto_url =
                            self.draft.action_type == "url" && self.draft.icon.is_empty();
                        let favicon_tex = if !has_image && is_auto_url {
                            crate::favicon::cached_path_for_url(&self.draft.url)
                                .and_then(|p| self.favicon_preview_texture(ui.ctx(), p))
                        } else {
                            None
                        };
                        if has_image {
                            if let Some(tex) = self.textures.get(&sel) {
                                let inner = sq.shrink(6.0);
                                egui::Image::new((tex.id(), inner.size()))
                                    .corner_radius(CornerRadius::same(8))
                                    .paint_at(ui, inner);
                            } else {
                                draw_icon(ui.painter(), Rect::from_center_size(sq.center(), Vec2::splat(26.0)), Icon::Upload, Theme::TEXT_PRIMARY, 1.6);
                            }
                        } else if let Some(ref tex) = favicon_tex {
                            let inner = sq.shrink(10.0);
                            egui::Image::new((tex.id(), inner.size()))
                                .corner_radius(CornerRadius::same(6))
                                .paint_at(ui, inner);
                        } else {
                            let ic = if self.draft.icon.is_empty() {
                                action_type_icon(&self.draft.action_type)
                            } else {
                                Icon::from_builtin_name(&self.draft.icon).unwrap_or(Icon::Folder)
                            };
                            draw_icon(ui.painter(), Rect::from_center_size(sq.center(), Vec2::splat(28.0)), ic, Theme::TEXT_PRIMARY, 1.7);
                        }

                        ui.vertical(|ui| {
                            ui.add_space(4.0);
                            let pick_id = ui.make_persistent_id("change_icon_popup");
                            let btn = secondary_button(ui, None, "Change Icon…", vec2(0.0, 32.0));
                            if btn.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(pick_id));
                            }
                            egui::popup_below_widget(
                                ui,
                                pick_id,
                                &btn,
                                egui::PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    ui.set_min_width(230.0);
                                    if menu_item(ui, Icon::Upload, "Upload image…", false)
                                        .on_hover_text("Upload custom icon image (PNG/JPG/WebP)")
                                        .clicked()
                                    {
                                        if let Some(p) = pick_image_file() {
                                            self.draft.image_path = p;
                                        }
                                        ui.memory_mut(|m| m.close_popup());
                                    }
                                    if menu_item(ui, Icon::Layers, "Browse icon packs…", self.market.picker_open)
                                        .on_hover_text("Pick from installed Marketplace icon packs")
                                        .clicked()
                                    {
                                        self.market.picker_open = !self.market.picker_open;
                                        ui.memory_mut(|m| m.close_popup());
                                    }
                                    ui.add_space(4.0);
                                    h_divider(ui);
                                    ui.label(RichText::new("Built-in icons").size(11.5).color(Theme::TEXT_MUTED));
                                    ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                        for (id, lbl) in BUILTIN_ICONS {
                                            let ic = if id.is_empty() {
                                                Icon::Settings
                                            } else {
                                                Icon::from_builtin_name(id).unwrap_or(Icon::Folder)
                                            };
                                            let is_sel = self.draft.icon == *id;
                                            if menu_item(ui, ic, lbl, is_sel).clicked() {
                                                self.draft.icon = (*id).into();
                                                ui.memory_mut(|m| m.close_popup());
                                            }
                                        }
                                    });
                                },
                            );
                            ui.add_space(2.0);
                            let sub = if has_image {
                                Path::new(&self.draft.image_path)
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or(&self.draft.image_path)
                                    .to_string()
                            } else if favicon_tex.is_some() {
                                "Icon: Website favicon".to_string()
                            } else if is_auto_url {
                                "Icon: Auto (site favicon)".to_string()
                            } else {
                                format!("Icon: {}", builtin_icon_label(&self.draft.icon))
                            };
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(RichText::new(sub).size(12.0).color(Theme::TEXT_SECONDARY));
                                if has_image
                                    && icon_button(ui, Icon::Close, vec2(18.0, 18.0), 10.0, false, true)
                                        .on_hover_text("Remove custom image")
                                        .clicked()
                                {
                                    self.draft.image_path.clear();
                                }
                            });
                        });
                    });

                    label_above(ui, "Label");
                    text_field(ui, &mut self.draft.title, "Key label (use \\n for 2 lines)");

                    // Colours: Background + Text side by side, Icon colour below
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        ui.vertical(|ui| {
                            field_label(ui, "Background");
                            ui.add_space(4.0);
                            let _ = color_swatch_hex(ui, "bg_color_pick", &mut self.draft.bg_color, &mut self.draft.bg_hex);
                        });
                        ui.vertical(|ui| {
                            field_label(ui, "Text");
                            ui.add_space(4.0);
                            let _ = color_swatch_hex(ui, "txt_color_pick", &mut self.draft.title_color, &mut self.draft.title_hex);
                        });
                    });

                    label_above(ui, "Icon color");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let global_rgb = snap.config.default_icon_rgb();
                        let mut effective_rgb = self.draft.icon_color.unwrap_or(global_rgb);
                        if self.draft.icon_color.is_none()
                            && parse_hex_color(&self.draft.icon_hex, effective_rgb) != global_rgb
                        {
                            self.draft.icon_hex = rgb_to_hex_upper(global_rgb);
                        }
                        if color_swatch_hex(ui, "icon_color_pick", &mut effective_rgb, &mut self.draft.icon_hex) {
                            self.draft.icon_color = Some(effective_rgb);
                        }
                        if self.draft.icon_color.is_some() {
                            if ui
                                .small_button("Reset")
                                .on_hover_text("Use global default icon color from Settings")
                                .clicked()
                            {
                                self.draft.icon_color = None;
                                self.draft.icon_hex = rgb_to_hex_upper(global_rgb);
                            }
                        } else {
                            ui.label(RichText::new("Default").size(12.0).color(Theme::TEXT_MUTED))
                                .on_hover_text("Inheriting global default icon color (change in Settings)");
                        }
                    });

                    label_above(ui, "Alignment");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let seg_w = ((full_w - 16.0) / 3.0).max(42.0);
                        for (val, icon, tip) in [
                            ("top", Icon::AlignTop, "Align top"),
                            ("middle", Icon::AlignMiddle, "Align center"),
                            ("bottom", Icon::AlignBottom, "Align bottom"),
                        ] {
                            let active = self.draft.title_align == val
                                || (val == "middle" && self.draft.title_align == "center");
                            let (r, resp) = ui.allocate_exact_size(vec2(seg_w, 34.0), Sense::click());
                            if ui.is_rect_visible(r) {
                                let p = ui.painter();
                                let (fill, border, fg) = if active {
                                    (Theme::ACCENT_SOFT, Theme::ACCENT_BORDER, Theme::ACCENT)
                                } else if resp.hovered() {
                                    (Theme::BG_HOVER, Theme::BORDER_HOVER, Theme::TEXT_PRIMARY)
                                } else {
                                    (Theme::BG_INPUT, Theme::BORDER_CONTROL, Theme::TEXT_SECONDARY)
                                };
                                p.rect_filled(r, CornerRadius::same(9), fill);
                                p.rect_stroke(r, CornerRadius::same(9), Stroke::new(1.0_f32, border), StrokeKind::Inside);
                                draw_icon(p, Rect::from_center_size(r.center(), Vec2::splat(16.0)), icon, fg, 1.5);
                            }
                            if resp.on_hover_text(tip).clicked() {
                                self.draft.title_align = val.into();
                            }
                        }
                    });

                    label_above(ui, "Font size");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let badge_w = 56.0_f32;
                        let slider_w = (full_w - badge_w - 10.0).max(70.0);
                        let mut fs = self.draft.font_size;
                        if mint_slider(ui, &mut fs, 9.0, 24.0, slider_w).changed() {
                            self.draft.font_size = (fs * 2.0).round() / 2.0;
                        }
                        let (br, _) = ui.allocate_exact_size(vec2(badge_w, 30.0), Sense::hover());
                        if ui.is_rect_visible(br) {
                            let p = ui.painter();
                            p.rect_filled(br, CornerRadius::same(8), Theme::BG_INPUT);
                            p.rect_stroke(br, CornerRadius::same(8), Stroke::new(1.0_f32, Theme::BORDER_CONTROL), StrokeKind::Inside);
                            let txt = if (self.draft.font_size.fract()).abs() < 0.01 {
                                format!("{:.0} px", self.draft.font_size)
                            } else {
                                format!("{:.1} px", self.draft.font_size)
                            };
                            p.text(br.center(), egui::Align2::CENTER_CENTER, txt, FontId::proportional(13.0), Theme::TEXT_PRIMARY);
                        }
                    });

                    section_gap(ui);

                    // === LIVE WIDGET ===
                    section_heading(ui, "Live widget");
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("Replace the key face with live data such as CPU, ping or a clock.")
                            .size(12.5)
                            .color(Theme::TEXT_SECONDARY),
                    );
                    ui.add_space(8.0);
                    let ctrl_w = full_w;
                    {
                        let w_lbl = self.draft.widget.map(WidgetKind::display_label).unwrap_or("None");
                        let wid = ui.make_persistent_id("widget_dropdown_popup");
                        let w_resp = select_field(ui, Some(Icon::Waveform), w_lbl, ctrl_w);
                        if w_resp.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(wid));
                        }
                        egui::popup_below_widget(
                            ui,
                            wid,
                            &w_resp,
                            egui::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.set_min_width(ctrl_w.max(210.0));
                            ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                                if menu_item(ui, Icon::Waveform, "None", self.draft.widget.is_none())
                                    .clicked()
                                {
                                    self.draft.widget = None;
                                    ui.memory_mut(|m| m.close_popup());
                                }
                                let categories: &[(&str, &[(WidgetKind, Icon)])] = &[
                                    (
                                        "Discord",
                                        &[
                                            (WidgetKind::DiscordMute, Icon::Mute),
                                            (WidgetKind::DiscordDeafen, Icon::Headphones),
                                            (WidgetKind::DiscordScreenShare, Icon::Desktop),
                                            (WidgetKind::DiscordLeaveCall, Icon::Close),
                                            (WidgetKind::DiscordSoundboard, Icon::Waveform),
                                            (WidgetKind::DiscordStatus, Icon::Bolt),
                                        ],
                                    ),
                                    (
                                        "League of Legends",
                                        &[
                                            (WidgetKind::LolObjectives, Icon::Timer),
                                            (WidgetKind::LolDragon, Icon::Bolt),
                                            (WidgetKind::LolBaron, Icon::Bolt),
                                            (WidgetKind::LolNexus, Icon::Home),
                                            (WidgetKind::LolInhibitors, Icon::Settings),
                                            (WidgetKind::LolCs, Icon::Waveform),
                                            (WidgetKind::LolGold, Icon::Sun),
                                            (WidgetKind::LolKda, Icon::Cpu),
                                            (WidgetKind::LolAllyTeam, Icon::Bolt),
                                            (WidgetKind::LolEnemyTeam, Icon::Bolt),
                                            (WidgetKind::LolEnemy0, Icon::Bolt),
                                            (WidgetKind::LolEnemy1, Icon::Bolt),
                                            (WidgetKind::LolEnemy2, Icon::Bolt),
                                            (WidgetKind::LolEnemy3, Icon::Bolt),
                                            (WidgetKind::LolEnemy4, Icon::Bolt),
                                            (WidgetKind::LolAlly0, Icon::Bolt),
                                            (WidgetKind::LolAlly1, Icon::Bolt),
                                            (WidgetKind::LolAlly2, Icon::Bolt),
                                            (WidgetKind::LolAlly3, Icon::Bolt),
                                            (WidgetKind::LolAlly4, Icon::Bolt),
                                        ],
                                    ),
                                    (
                                        "System Monitoring",
                                        &[
                                            (WidgetKind::Cpu, Icon::Cpu),
                                            (WidgetKind::Gpu, Icon::Cpu),
                                            (WidgetKind::Ram, Icon::Ram),
                                        ],
                                    ),
                                    (
                                        "Network Monitoring",
                                        &[
                                            (WidgetKind::Ping, Icon::Web),
                                            (WidgetKind::Download, Icon::Web),
                                            (WidgetKind::Upload, Icon::Web),
                                        ],
                                    ),
                                    (
                                        "AI Usage",
                                        &[
                                            (WidgetKind::Codex, Icon::Waveform),
                                            (WidgetKind::Claude, Icon::Waveform),
                                            (WidgetKind::Antigravity, Icon::Waveform),
                                        ],
                                    ),
                                    (
                                        "Utilities",
                                        &[
                                            (WidgetKind::Clock, Icon::Clock),
                                            (WidgetKind::Timer, Icon::Timer),
                                        ],
                                    ),
                                ];
                                for (cat_name, items) in categories {
                                    ui.add_space(5.0);
                                    ui.label(
                                        RichText::new(*cat_name)
                                            .size(11.5)
                                            .color(Theme::TEXT_MUTED),
                                    );
                                    for &(val, icon) in *items {
                                        if menu_item(
                                            ui,
                                            icon,
                                            val.display_label(),
                                            self.draft.widget == Some(val),
                                        )
                                        .clicked()
                                        {
                                            self.draft.widget = Some(val);
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    }
                                }
                            });
                        },
                        );
                    }

                if let Some(metric) = self.draft.widget.and_then(WidgetKind::sys_metric) {
                    if metric == crate::render::liquid::SysMetric::Gpu {
                        crate::sysmon::mark_gpu_needed();
                        ui.add_space(6.0);
                        label_above(ui, "GPU");
                            ui.horizontal(|ui| {
                            let selected_label = if self.draft.gpu.is_empty() {
                                snap.gpus
                                    .first()
                                    .map(|g| format!("Auto ({})", g.name))
                                    .unwrap_or_else(|| "Auto (No GPU detected)".into())
                            } else {
                                snap.gpus
                                    .iter()
                                    .find(|g| g.id.eq_ignore_ascii_case(&self.draft.gpu))
                                    .map(|g| g.name.clone())
                                    .unwrap_or_else(|| format!("Unavailable ({})", self.draft.gpu))
                            };
                            let gid = ui.make_persistent_id("gpu_select_popup");
                            let g_resp =
                                select_field(ui, Some(Icon::Cpu), &selected_label, ctrl_w);
                            if g_resp.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(gid));
                            }
                            egui::popup_below_widget(
                                ui,
                                gid,
                                &g_resp,
                                egui::PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    ui.set_min_width(ctrl_w.max(220.0));
                                    let auto_lbl = snap
                                        .gpus
                                        .first()
                                        .map(|g| format!("Auto ({})", g.name))
                                        .unwrap_or_else(|| "Auto".into());
                                    if menu_item(
                                        ui,
                                        Icon::Cpu,
                                        &auto_lbl,
                                        self.draft.gpu.is_empty(),
                                    )
                                    .clicked()
                                    {
                                        self.draft.gpu.clear();
                                        ui.memory_mut(|m| m.close_popup());
                                    }
                                    for gpu in &snap.gpus {
                                        let active = self.draft.gpu.eq_ignore_ascii_case(&gpu.id);
                                        if menu_item(ui, Icon::Cpu, &gpu.name, active)
                                            .clicked()
                                        {
                                            self.draft.gpu = gpu.id.clone();
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    }
                                },
                            );
                        });
                    }
                    ui.add_space(4.0);
                    label_above(ui, "Icon size");
                        {
                        let mut pct = (self.draft.usage.icon_scale * 100.0).round();
                        let txt = format!("{pct:.0}%");
                        if value_slider(ui, &mut pct, 50.0, 160.0, 5.0, &txt) {
                            self.draft.usage.icon_scale = (pct / 100.0).clamp(0.5, 1.6);
                        }
                    }
                    ui.add_space(4.0);
                    label_above(ui, "Frame rate");
                        {
                        let mut f = self.draft.usage.fps as f32;
                        let txt = format!("{} FPS", self.draft.usage.fps);
                        if value_slider(ui, &mut f, 1.0, 20.0, 1.0, &txt) {
                            self.draft.usage.fps = f.round() as _;
                        }
                    }
                    ui.collapsing("Development preview", |ui| {
                        let (widget, pct, texture) = self.sys_preview.get_or_insert_with(|| {
                            (
                                crate::render::liquid::SystemGraphWidget::new(metric),
                                58.0,
                                ui.ctx().load_texture(
                                    "sys-preview",
                                    ColorImage::from_rgb([1, 1], &[0, 0, 0]),
                                    TextureOptions::LINEAR,
                                ),
                            )
                        });
                        if widget.metric != metric {
                            *widget = crate::render::liquid::SystemGraphWidget::new(metric);
                        }
                        let txt = format!("{:.0}%", *pct);
                        value_slider(ui, pct, 0.0, 100.0, 0.0, &txt);
                        let rgb = widget.render_preview(
                            180,
                            180,
                            Some(*pct),
                            self.draft.usage.icon_scale,
                        );
                        texture.set(
                            ColorImage::from_rgb([180, 180], rgb.as_raw()),
                            TextureOptions::LINEAR,
                        );
                        ui.image((texture.id(), egui::vec2(180.0, 180.0)));
                        ui.ctx().request_repaint_after(Duration::from_millis(
                            1000 / self.draft.usage.fps.clamp(1, 20) as u64,
                        ));
                    });
                }

                if let Some(net_metric) = self.draft.widget.and_then(WidgetKind::net_metric) {
                    use crate::render::liquid::NetMetric;
                    match net_metric {
                        NetMetric::Ping => {
                            crate::netmon::mark_ping_needed(&self.draft.net.normalized_host());
                            ui.add_space(6.0);
                            label_above(ui, "Host");
                                ui.horizontal(|ui| {
                                ui.add_sized(
                                    vec2(ctrl_w, 30.0),
                                    egui::TextEdit::singleline(&mut self.draft.net.host)
                                        .hint_text("1.1.1.1")
                                        .margin(Margin::symmetric(8, 6)),
                                );
                            });
                            ui.add_space(4.0);
                            label_above(ui, "Max scale");
                                {
                                let mut v = self.draft.net.ping_max_ms as f32;
                                let txt = format!("{} ms", self.draft.net.ping_max_ms);
                                if value_slider(ui, &mut v, 20.0, 500.0, 1.0, &txt) {
                                    self.draft.net.ping_max_ms = v.round() as _;
                                }
                            }
                        }
                        NetMetric::Download | NetMetric::Upload => {
                            crate::netmon::mark_throughput_needed();
                            ui.add_space(6.0);
                            label_above(ui, "Adapter");
                                ui.horizontal(|ui| {
                                let cur_id = self.draft.net.adapter.as_deref().unwrap_or("");
                                let selected_label = if cur_id.is_empty() {
                                    snap.net_adapters
                                        .iter()
                                        .find(|a| a.up)
                                        .map(|a| format!("Auto ({})", a.name))
                                        .unwrap_or_else(|| "Auto (Offline)".into())
                                } else {
                                    snap.net_adapters
                                        .iter()
                                        .find(|a| a.id.eq_ignore_ascii_case(cur_id))
                                        .map(|a| {
                                            if a.up {
                                                a.name.clone()
                                            } else {
                                                format!("{} (Offline)", a.name)
                                            }
                                        })
                                        .unwrap_or_else(|| format!("Unavailable ({cur_id})"))
                                };
                                let nid = ui.make_persistent_id("net_adapter_select_popup");
                                let n_resp =
                                    select_field(ui, Some(Icon::Web), &selected_label, ctrl_w);
                                if n_resp.clicked() {
                                    ui.memory_mut(|m| m.toggle_popup(nid));
                                }
                                egui::popup_below_widget(
                                    ui,
                                    nid,
                                    &n_resp,
                                    egui::PopupCloseBehavior::CloseOnClickOutside,
                                    |ui| {
                                        ui.set_min_width(ctrl_w.max(220.0));
                                        let auto_lbl = snap
                                            .net_adapters
                                            .iter()
                                            .find(|a| a.up)
                                            .map(|a| format!("Auto ({})", a.name))
                                            .unwrap_or_else(|| "Auto".into());
                                        if menu_item(
                                            ui,
                                            Icon::Web,
                                            &auto_lbl,
                                            self.draft.net.adapter.is_none(),
                                        )
                                        .clicked()
                                        {
                                            self.draft.net.adapter = None;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                        for adapter in &snap.net_adapters {
                                            let active = self
                                                .draft
                                                .net
                                                .adapter
                                                .as_deref()
                                                .is_some_and(|id| id.eq_ignore_ascii_case(&adapter.id));
                                            let lbl = if adapter.up {
                                                adapter.name.clone()
                                            } else {
                                                format!("{} (Down)", adapter.name)
                                            };
                                            if menu_item(ui, Icon::Web, &lbl, active)
                                                .clicked()
                                            {
                                                self.draft.net.adapter = Some(adapter.id.clone());
                                                ui.memory_mut(|m| m.close_popup());
                                            }
                                        }
                                    },
                                );
                            });
                            ui.add_space(4.0);
                            label_above(ui, "Max Mbps");
                                {
                                let mut max_v = self.draft.net.max_mbps;
                                let txt = if max_v < 0.5 { "Adaptive".to_string() } else { format!("{max_v:.0} Mbps") };
                                if value_slider(ui, &mut max_v, 0.0, 2500.0, 10.0, &txt) {
                                    self.draft.net.max_mbps = if max_v < 0.5 { 0.0 } else { max_v };
                                }
                            }
                            if net_metric == NetMetric::Download {
                                let cal = self.speed_cal.lock().unwrap().clone();
                                label_above(ui, "Calibrate");
                                    ui.horizontal(|ui| {
                                    match cal {
                                        crate::netmon::CalibrationState::Running => {
                                            ui.small("Measuring peak speed...");
                                        }
                                        crate::netmon::CalibrationState::Done(mbps) => {
                                            if ui.small_button(format!("Use {mbps:.0} Mbps")).clicked()
                                            {
                                                self.draft.net.max_mbps = mbps;
                                                *self.speed_cal.lock().unwrap() =
                                                    crate::netmon::CalibrationState::Idle;
                                            }
                                            if ui.small_button("Retest").clicked() {
                                                crate::netmon::spawn_speed_calibration(Arc::clone(
                                                    &self.speed_cal,
                                                ));
                                            }
                                        }
                                        crate::netmon::CalibrationState::Error(ref err) => {
                                            if ui.small_button("Run Speed Test").clicked() {
                                                crate::netmon::spawn_speed_calibration(Arc::clone(
                                                    &self.speed_cal,
                                                ));
                                            }
                                            ui.small(err);
                                        }
                                        crate::netmon::CalibrationState::Idle => {
                                            if ui.small_button("Run Speed Test").clicked() {
                                                crate::netmon::spawn_speed_calibration(Arc::clone(
                                                    &self.speed_cal,
                                                ));
                                            }
                                        }
                                    }
                                });
                            }
                        }
                    }
                    ui.add_space(4.0);
                    label_above(ui, "Icon size");
                        {
                        let mut pct = (self.draft.usage.icon_scale * 100.0).round();
                        let txt = format!("{pct:.0}%");
                        if value_slider(ui, &mut pct, 50.0, 160.0, 5.0, &txt) {
                            self.draft.usage.icon_scale = (pct / 100.0).clamp(0.5, 1.6);
                        }
                    }
                    ui.add_space(4.0);
                    label_above(ui, "Frame rate");
                        {
                        let mut f = self.draft.usage.fps as f32;
                        let txt = format!("{} FPS", self.draft.usage.fps);
                        if value_slider(ui, &mut f, 1.0, 20.0, 1.0, &txt) {
                            self.draft.usage.fps = f.round() as _;
                        }
                    }
                    ui.collapsing("Development preview", |ui| {
                        let (default_val, max_val, suffix, ceil) = match net_metric {
                            NetMetric::Ping => (
                                28.0_f32,
                                (self.draft.net.ping_max_ms.max(150) as f32 * 1.2),
                                " ms",
                                self.draft.net.ping_max_ms.max(20) as f32,
                            ),
                            NetMetric::Download => (
                                245.0_f32,
                                1500.0_f32,
                                " Mbps",
                                self.draft.net.max_mbps,
                            ),
                            NetMetric::Upload => (
                                42.0_f32,
                                500.0_f32,
                                " Mbps",
                                self.draft.net.max_mbps,
                            ),
                        };
                        let (widget, val, texture) = self.net_preview.get_or_insert_with(|| {
                            (
                                crate::render::liquid::NetworkGraphWidget::new(net_metric),
                                default_val,
                                ui.ctx().load_texture(
                                    "net-preview",
                                    ColorImage::from_rgb([1, 1], &[0, 0, 0]),
                                    TextureOptions::LINEAR,
                                ),
                            )
                        });
                        if widget.metric != net_metric {
                            *widget = crate::render::liquid::NetworkGraphWidget::new(net_metric);
                            *val = default_val;
                        }
                        let txt = format!("{:.0}{suffix}", *val);
                        value_slider(ui, val, 0.0, max_val, 0.0, &txt);
                        let rgb = widget.render_preview(
                            180,
                            180,
                            Some(*val),
                            ceil,
                            self.draft.usage.icon_scale,
                        );
                        texture.set(
                            ColorImage::from_rgb([180, 180], rgb.as_raw()),
                            TextureOptions::LINEAR,
                        );
                        ui.image((texture.id(), egui::vec2(180.0, 180.0)));
                        ui.ctx().request_repaint_after(Duration::from_millis(
                            1000 / self.draft.usage.fps.clamp(1, 20) as u64,
                        ));
                    });
                }

                if let Some(provider) = self.draft.widget.and_then(WidgetKind::provider) {
                    label_above(ui, "Window");
                        ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.draft.usage.weekly, false, "5 hours");
                        ui.selectable_value(&mut self.draft.usage.weekly, true, "Weekly");
                    });
                    label_above(ui, "Icon size");
                        {
                        let mut pct = (self.draft.usage.icon_scale * 100.0).round();
                        let txt = format!("{pct:.0}%");
                        if value_slider(ui, &mut pct, 50.0, 160.0, 5.0, &txt) {
                            self.draft.usage.icon_scale = (pct / 100.0).clamp(0.5, 1.6);
                        }
                    }
                    label_above(ui, "Frame rate");
                        {
                        let mut f = self.draft.usage.fps as f32;
                        let txt = format!("{} FPS", self.draft.usage.fps);
                        if value_slider(ui, &mut f, 1.0, 20.0, 1.0, &txt) {
                            self.draft.usage.fps = f.round() as _;
                        }
                    }
                    if provider == crate::usage::Provider::Claude {
                        ui.small("Uses your signed-in Claude Code account automatically (optional statusLine for instant TUI updates).");
                        if ui.button("Copy Claude settings snippet").clicked() {
                            if let Ok(exe) = std::env::current_exe() {
                                let path = exe.to_string_lossy().replace('\\', "/");
                                let command = format!("\"{path}\" claude-statusline");
                                let settings = serde_json::json!({"statusLine":{"type":"command","command":command}});
                                ui.ctx().copy_text(settings.to_string());
                            }
                        }
                    }
                    ui.collapsing("Development preview", |ui| {
                        let (widget, pct, texture) = self.preview.get_or_insert_with(|| (
                            crate::render::liquid::LiquidUsageWidget::new(provider, false), 58.0,
                            ui.ctx().load_texture("liquid-preview", ColorImage::from_rgb([1, 1], &[0, 0, 0]), TextureOptions::LINEAR)
                        ));
                        if widget.provider != provider {
                            *widget = crate::render::liquid::LiquidUsageWidget::new(provider, false);
                        }
                        let txt = format!("{:.0}%", *pct);
                        value_slider(ui, pct, 0.0, 100.0, 0.0, &txt);
                        let rgb = widget.render(180, 180, Some(*pct), self.draft.usage.icon_scale);
                        texture.set(ColorImage::from_rgb([180,180], rgb.as_raw()), TextureOptions::LINEAR);
                        ui.image((texture.id(), egui::vec2(180.0,180.0)));
                        ui.ctx().request_repaint_after(Duration::from_millis(1000 / self.draft.usage.fps.clamp(1,20) as u64));
                    });
                }
                    ui.add_space(12.0);
                });
        });
    }

    pub(super) fn ui_action_fields(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        match self.draft.action_type.as_str() {
            "folder" => {
                label_above(ui, "Destination");
                let current_name = if self.draft.folder_id.is_empty() {
                    "Select a folder...".into()
                } else {
                    folder_display_name(&snap.config, &self.draft.folder_id)
                };
                let fid = ui.make_persistent_id("dest_folder_popup");
                let resp =
                    select_field(ui, Some(Icon::Folder), &current_name, ui.available_width());
                if resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(fid));
                }
                egui::popup_below_widget(
                    ui,
                    fid,
                    &resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(resp.rect.width().max(200.0));
                        for f in &snap.config.folders {
                            let lbl = folder_display_name(&snap.config, &f.id);
                            let sel = self.draft.folder_id.eq_ignore_ascii_case(&f.id);
                            if menu_item(ui, Icon::Folder, &lbl, sel).clicked() {
                                self.draft.folder_id = f.id.clone();
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                        ui.add_space(4.0);
                        h_divider(ui);
                        ui.add_space(4.0);
                        if menu_item(ui, Icon::Plus, "Create new folder & link", false).clicked() {
                            let title = self.draft.title.clone();
                            self.create_new_folder(snap, &title, true);
                            ui.memory_mut(|m| m.close_popup());
                        }
                    },
                );
            }
            "hotkey" => {
                label_above(ui, "Shortcut");
                let rec_lbl = if self.draft.recording_hotkey {
                    "Press key combo... (cancel)"
                } else {
                    "Record shortcut"
                };
                if secondary_button(ui, Some(Icon::Hotkey), rec_lbl, vec2(ui.available_width(), 36.0))
                    .clicked()
                {
                    self.draft.recording_hotkey = !self.draft.recording_hotkey;
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.draft.hk_ctrl, "Ctrl");
                    ui.checkbox(&mut self.draft.hk_shift, "Shift");
                    ui.checkbox(&mut self.draft.hk_alt, "Alt");
                    ui.checkbox(&mut self.draft.hk_win, "Win");
                });
                label_above(ui, "Key");
                text_field(ui, &mut self.draft.hk_key, "S, F5, Space, Period...");
            }
            "media" => {
                label_above(ui, "Command");
                let mid = ui.make_persistent_id("media_cmd_popup");
                let resp = select_field(
                    ui,
                    Some(Icon::PlayPause),
                    media_label(self.draft.media_cmd),
                    ui.available_width(),
                );
                if resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(mid));
                }
                egui::popup_below_widget(
                    ui,
                    mid,
                    &resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(resp.rect.width().max(200.0));
                        for cmd in [
                            MediaCommand::PlayPause,
                            MediaCommand::Mute,
                            MediaCommand::VolumeUp,
                            MediaCommand::VolumeDown,
                            MediaCommand::NextTrack,
                            MediaCommand::PrevTrack,
                            MediaCommand::Stop,
                        ] {
                            if menu_item(
                                ui,
                                Icon::PlayPause,
                                media_label(cmd),
                                self.draft.media_cmd == cmd,
                            )
                            .clicked()
                            {
                                self.draft.media_cmd = cmd;
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    },
                );
            }
            "open" => {
                if primary_button(ui, Some(Icon::Grid), "Choose app...", vec2(150.0, 36.0)).clicked() {
                    self.app_picker.modal_open = true;
                }
                if let Some(app) = self.ui_app_picker_window(ui.ctx()) {
                    if self.draft.title.trim().is_empty() {
                        self.draft.title = app.name.clone();
                    }
                    self.draft.open_path = app.path;
                    self.draft.open_focus_if_running = true;
                }
                label_above(ui, "Target path");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.open_path)
                            .desired_width(ui.available_width() - 96.0)
                            .margin(Margin::symmetric(10, 8))
                            .hint_text("notepad or C:\\Program Files\\..."),
                    );
                    if secondary_button(ui, None, "Browse", vec2(84.0, 36.0)).clicked() {
                        if let Some(p) = pick_app_file() {
                            if self.draft.title.trim().is_empty() {
                                if let Some(stem) =
                                    Path::new(&p).file_stem().and_then(|s| s.to_str())
                                {
                                    let mut chars = stem.chars();
                                    if let Some(first) = chars.next() {
                                        self.draft.title =
                                            format!("{}{}", first.to_uppercase(), chars.as_str());
                                    }
                                }
                            }
                            self.draft.open_path = p;
                        }
                    }
                });
                label_above(ui, "Arguments (optional)");
                text_field(ui, &mut self.draft.open_args, "");
                ui.add_space(4.0);
                ui.checkbox(
                    &mut self.draft.open_focus_if_running,
                    "Switch to app if already running",
                );
            }
            "url" => {
                label_above(ui, "URL or URI");
                text_field(ui, &mut self.draft.url, "https://github.com");
                ui.add_space(4.0);
                ui.checkbox(
                    &mut self.draft.url_open_in_browser,
                    "Open in browser (unchecked = silent webhook)",
                );
            }
            "shell" => {
                label_above(ui, "PowerShell command");
                ui.add(
                    egui::TextEdit::multiline(&mut self.draft.shell_cmd)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("Start-Process wt"),
                );
            }
            "text" => {
                label_above(ui, "Text or emoji");
                ui.add(
                    egui::TextEdit::multiline(&mut self.draft.text_body)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                ui.checkbox(&mut self.draft.text_paste_mode, "Paste via clipboard");
                ui.checkbox(&mut self.draft.text_send_enter, "Press Enter after text");
            }
            "goto_page" => {
                label_above(ui, "Target page");
                let lbl = snap
                    .config
                    .pages
                    .get(self.draft.goto_page_index)
                    .map(|p| {
                        if p.name.is_empty() {
                            format!("Page {}", self.draft.goto_page_index + 1)
                        } else {
                            p.name.clone()
                        }
                    })
                    .unwrap_or_else(|| format!("Page {}", self.draft.goto_page_index + 1));
                let pid = ui.make_persistent_id("goto_page_popup");
                let resp = select_field(ui, Some(Icon::Page), &lbl, ui.available_width());
                if resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(pid));
                }
                egui::popup_below_widget(
                    ui,
                    pid,
                    &resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(resp.rect.width().max(180.0));
                        for (i, p) in snap.config.pages.iter().enumerate() {
                            let name = if p.name.is_empty() {
                                format!("Page {}", i + 1)
                            } else {
                                p.name.clone()
                            };
                            if menu_item(
                                ui,
                                if i == 0 { Icon::Home } else { Icon::Page },
                                &name,
                                self.draft.goto_page_index == i,
                            )
                            .clicked()
                            {
                                self.draft.goto_page_index = i;
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    },
                );
            }
            "brightness" => {
                label_above(ui, "Mode");
                let mode_lbl = match self.draft.brightness_mode.as_str() {
                    "increase" => "Increase (+15%)",
                    "decrease" => "Decrease (-15%)",
                    "set" => "Set fixed level",
                    _ => "Cycle (20 / 50 / 80 / 100%)",
                };
                let bid = ui.make_persistent_id("bright_mode_popup");
                let resp = select_field(ui, Some(Icon::Sun), mode_lbl, ui.available_width());
                if resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(bid));
                }
                egui::popup_below_widget(
                    ui,
                    bid,
                    &resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(resp.rect.width().max(200.0));
                        for (id, lbl) in [
                            ("cycle", "Cycle (20 / 50 / 80 / 100%)"),
                            ("increase", "Increase (+15%)"),
                            ("decrease", "Decrease (-15%)"),
                            ("set", "Set fixed level"),
                        ] {
                            if menu_item(ui, Icon::Sun, lbl, self.draft.brightness_mode == id)
                                .clicked()
                            {
                                self.draft.brightness_mode = id.into();
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    },
                );
                if self.draft.brightness_mode == "set" {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let mut v = self.draft.brightness_set_val as f32;
                        if mint_slider(ui, &mut v, 0.0, 100.0, ui.available_width() - 44.0)
                            .changed()
                        {
                            self.draft.brightness_set_val = v.round() as u8;
                        }
                        ui.label(
                            RichText::new(format!("{}%", self.draft.brightness_set_val)).size(12.0),
                        );
                    });
                }
            }
            "multi" => {
                label_above(ui, "Sequence steps");
                let mut remove_idx = None;
                for (i, step) in self.draft.multi_steps.iter_mut().enumerate() {
                    Frame::new()
                        .fill(Theme::BG_INPUT)
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::same(8))
                        .stroke(Stroke::new(1.0_f32, Theme::BORDER_CONTROL))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    bold_text(format!("#{}", i + 1), 13.5)
                                        .color(Theme::ACCENT_TEXT),
                                );
                                ui.label(
                                    RichText::new("Delay ms")
                                        .size(11.5)
                                        .color(Theme::TEXT_MUTED),
                                );
                                let mut d = step.delay_ms as i64;
                                ui.add(egui::DragValue::new(&mut d).range(0..=60000).speed(50));
                                step.delay_ms = d.max(0) as u64;
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if icon_button(
                                        ui,
                                        Icon::Close,
                                        vec2(20.0, 20.0),
                                        11.0,
                                        false,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        remove_idx = Some(i);
                                    }
                                });
                            });
                            match &mut step.action {
                                ActionConfig::Shell { command } => {
                                    ui.add(
                                        egui::TextEdit::singleline(command)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("PowerShell command"),
                                    );
                                }
                                ActionConfig::Open { path, .. } => {
                                    ui.add(
                                        egui::TextEdit::singleline(path)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("App path"),
                                    );
                                }
                                ActionConfig::Url { url, .. } => {
                                    ui.add(
                                        egui::TextEdit::singleline(url)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("https://..."),
                                    );
                                }
                                _ => {
                                    ui.label(format!("{:?}", step.action));
                                }
                            }
                        });
                    ui.add_space(4.0);
                }
                if let Some(rm) = remove_idx {
                    self.draft.multi_steps.remove(rm);
                }
                ui.horizontal_wrapped(|ui| {
                    if quick_chip(ui, Icon::Terminal, "+ Shell").clicked() {
                        self.draft.multi_steps.push(MultiStep {
                            delay_ms: 0,
                            action: ActionConfig::Shell {
                                command: String::new(),
                            },
                        });
                    }
                    if quick_chip(ui, Icon::OpenApp, "+ App").clicked() {
                        self.draft.multi_steps.push(MultiStep {
                            delay_ms: 0,
                            action: ActionConfig::Open {
                                path: String::new(),
                                args: None,
                                focus_if_running: true,
                            },
                        });
                    }
                    if quick_chip(ui, Icon::Web, "+ URL").clicked() {
                        self.draft.multi_steps.push(MultiStep {
                            delay_ms: 0,
                            action: ActionConfig::Url {
                                url: "https://".into(),
                                open_in_browser: true,
                            },
                        });
                    }
                });
            }
            _ => {}
        }
    }
}
