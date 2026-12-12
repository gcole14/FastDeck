//! Devices view: connected Stream Deck, brightness, sleep and hardware actions.

use super::*;

/// Small dark illustration of the deck: bezel with a cols x rows key grid.
fn deck_illustration(ui: &mut egui::Ui, cols: usize, rows: usize, connected: bool) {
    let cols = if cols == 0 { 5 } else { cols };
    let rows = if rows == 0 { 3 } else { rows };
    let max = vec2(200.0, 132.0);
    let pad = 14.0;
    let gap = 6.0;
    let key = ((max.x - pad * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32)
        .min((max.y - pad * 2.0 - gap * (rows as f32 - 1.0)) / rows as f32)
        .clamp(6.0, 30.0);
    let body = vec2(
        key * cols as f32 + gap * (cols as f32 - 1.0) + pad * 2.0,
        key * rows as f32 + gap * (rows as f32 - 1.0) + pad * 2.0,
    );
    let (slot, _) = ui.allocate_exact_size(vec2(max.x, max.y + 14.0), Sense::hover());
    if !ui.is_rect_visible(slot) {
        return;
    }
    let p = ui.painter();
    let body_rect = Rect::from_center_size(pos2(slot.center().x, slot.top() + max.y * 0.5), body);
    // Soft shadow + bezel
    p.rect_filled(body_rect.translate(vec2(0.0, 3.0)), CornerRadius::same(14), Color32::from_black_alpha(30));
    p.rect_filled(body_rect, CornerRadius::same(14), Theme::BG_BEZEL);
    for r in 0..rows {
        for c in 0..cols {
            let min = body_rect.min + vec2(pad + c as f32 * (key + gap), pad + r as f32 * (key + gap));
            let kr = Rect::from_min_size(min, Vec2::splat(key));
            p.rect_filled(kr, CornerRadius::same(4), Theme::BG_TILE_EMPTY);
            p.rect_stroke(kr, CornerRadius::same(4), Stroke::new(1.0_f32, Theme::BORDER_TILE), StrokeKind::Inside);
        }
    }
    // Stand
    let stand = Rect::from_center_size(pos2(body_rect.center().x, body_rect.bottom() + 6.0), vec2(body.x * 0.36, 8.0));
    p.rect_filled(stand, CornerRadius::same(3), Color32::from_rgb(58, 58, 64));
    // Status LED dot
    let led = if connected { Theme::SUCCESS } else { Theme::WARN_AMBER };
    p.circle_filled(pos2(body_rect.right() - 9.0, body_rect.top() + 8.0), 2.5, led);
}

fn info_line(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.add_sized(
            vec2(80.0, 18.0),
            egui::Label::new(RichText::new(label).size(13.0).color(Theme::TEXT_MUTED)),
        );
        ui.label(RichText::new(value).size(13.0).color(Theme::TEXT_PRIMARY));
    });
}

fn devices_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    card_frame()
        .inner_margin(Margin {
            left: 20,
            right: 20,
            top: 6,
            bottom: 6,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
        });
}

impl FastDeckApp {
    pub(super) fn ui_devices_view(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        ui.add_space(14.0);
        page_title(ui, "Devices");
        ui.add_space(4.0);
        ui.label(
            RichText::new("Your connected Stream Deck and its display settings.")
                .size(14.0)
                .color(Theme::TEXT_SECONDARY),
        );
        ui.add_space(22.0);

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let dev = &snap.device;

                // === Elgato conflict warning ===
                if snap.elgato_conflict {
                    Frame::new()
                        .fill(Theme::DANGER_BG)
                        .stroke(Stroke::new(1.0_f32, Theme::DANGER_BORDER))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(20, 14))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.label(
                                        RichText::new("Elgato Stream Deck app is running")
                                            .font(semibold(14.5))
                                            .color(Theme::DANGER_RED),
                                    );
                                    ui.label(
                                        RichText::new("The official StreamDeck.exe may overwrite FastDeck's keys.")
                                            .size(12.5)
                                            .color(Theme::TEXT_SECONDARY),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if primary_button(ui, None, "Stop Elgato & Refresh", vec2(0.0, 36.0)).clicked() {
                                        let n = stop_elgato_app();
                                        let _ = self.tx.send(EngineCmd::ForceRefresh);
                                        self.set_toast(format!("Stopped Elgato ({n} proc) & refreshed deck"));
                                    }
                                });
                            });
                        });
                    ui.add_space(20.0);
                }

                // === Device card ===
                card_frame().inner_margin(Margin::same(20)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        Frame::new()
                            .fill(Theme::BG_CHIP)
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                deck_illustration(ui, dev.cols, dev.rows, dev.connected);
                            });
                        ui.add_space(20.0);
                        ui.vertical(|ui| {
                            ui.add_space(6.0);
                            ui.spacing_mut().item_spacing.y = 6.0;
                            let name = if dev.connected { dev.name.as_str() } else { "No Stream Deck detected" };
                            ui.label(bold_text(name, 20.0));
                            if dev.connected {
                                badge(ui, "\u{25CF} Connected", Color32::from_rgb(222, 245, 234), Theme::SUCCESS);
                            } else {
                                badge(
                                    ui,
                                    "\u{25CF} Not connected \u{2014} auto-reconnecting",
                                    Color32::from_rgb(253, 242, 222),
                                    Theme::WARN_AMBER,
                                );
                            }
                            ui.add_space(6.0);
                            let or_dash = |s: &str| if s.is_empty() { "\u{2014}".to_string() } else { s.to_string() };
                            if dev.connected {
                                info_line(ui, "Serial", &or_dash(&dev.serial));
                                info_line(ui, "Firmware", &or_dash(&dev.firmware));
                                info_line(
                                    ui,
                                    "Layout",
                                    &format!(
                                        "{}\u{00D7}{} keys ({}\u{00D7}{} px)",
                                        dev.cols, dev.rows, dev.key_width, dev.key_height
                                    ),
                                );
                            } else {
                                ui.label(
                                    RichText::new("Connect an Elgato Stream Deck via USB. FastDeck will pick it up automatically.")
                                        .size(13.0)
                                        .color(Theme::TEXT_SECONDARY),
                                );
                            }
                        });
                    });
                });

                // === Display settings ===
                ui.add_space(30.0);
                section_heading(ui, "Display");
                ui.add_space(10.0);
                devices_card(ui, |ui| {
                    let mut bright = snap.brightness as f32;
                    let mut bright_changed = false;
                    super::settings::deck_row(ui, Icon::Sun, "Brightness", "Key backlight level", true, |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.add_sized(
                            vec2(42.0, 20.0),
                            egui::Label::new(
                                RichText::new(format!("{}%", snap.brightness))
                                    .size(13.5)
                                    .color(Theme::TEXT_PRIMARY),
                            ),
                        );
                        bright_changed = mint_slider(ui, &mut bright, 0.0, 100.0, 220.0).changed();
                    });
                    if bright_changed {
                        let _ = self.tx.send(EngineCmd::SetBrightness(bright.round() as u8));
                    }

                    let mut sleeping = snap.sleeping;
                    let mut sleep_changed = false;
                    super::settings::deck_row(
                        ui,
                        Icon::Moon,
                        "Sleep display",
                        if snap.sleeping { "Display is asleep \u{2014} turn off to wake" } else { "Turn the key displays off" },
                        true,
                        |ui| {
                            sleep_changed = toggle_switch(ui, &mut sleeping).changed();
                        },
                    );
                    if sleep_changed {
                        let _ = self.tx.send(EngineCmd::ToggleSleep);
                    }

                    let mut refresh = false;
                    super::settings::deck_row(
                        ui,
                        Icon::Refresh,
                        "Re-push all keys",
                        "Redraw every key image on the hardware",
                        false,
                        |ui| {
                            refresh = secondary_button(ui, None, "Refresh", vec2(108.0, 36.0)).clicked();
                        },
                    );
                    if refresh {
                        let _ = self.tx.send(EngineCmd::ForceRefresh);
                        self.set_toast("Refreshed all keys on Stream Deck");
                    }
                });
                ui.add_space(24.0);
            });
    }
}
