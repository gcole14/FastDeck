//! Settings view: full-width page with General / Appearance / Devices / Advanced tabs.

use super::*;

const ICON_COLOR_PRESETS: &[([u8; 3], &str)] = &[
    ([122, 228, 196], "Mint (#7AE4C4)"),
    ([238, 241, 246], "White (#EEF1F6)"),
    ([90, 200, 250], "Sky (#5AC8FA)"),
    ([96, 165, 250], "Blue (#60A5FA)"),
    ([167, 139, 250], "Violet (#A78BFA)"),
    ([244, 114, 182], "Pink (#F472B6)"),
    ([255, 107, 107], "Coral (#FF6B6B)"),
    ([251, 191, 36], "Amber (#FBBF24)"),
];

/// White settings card with tighter vertical padding so rows sit like the mockup.
fn settings_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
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

/// Settings card row (icon, title, subtitle, right-aligned control) with the
/// text block vertically centred against the control, like the mockup.
pub(super) fn deck_row(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    subtitle: &str,
    divider: bool,
    control: impl FnOnce(&mut egui::Ui),
) {
    deck_row_ex(ui, icon, title, subtitle, false, divider, control);
}

/// `deck_row` with an optional monospace, selectable subtitle (file paths).
pub(super) fn deck_row_ex(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    subtitle: &str,
    mono_subtitle: bool,
    divider: bool,
    control: impl FnOnce(&mut egui::Ui),
) {
    const ROW_H: f32 = 60.0;
    const TEXT_X: f32 = 46.0;
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::hover());

    draw_icon(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(22.0)),
        icon,
        Theme::TEXT_SECONDARY,
        1.5,
    );

    // Control first (right-aligned) so the text knows how much room it has.
    let ctrl_rect = Rect::from_min_max(pos2(rect.left() + TEXT_X, rect.top()), rect.max);
    let mut ctrl_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(ctrl_rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    control(&mut ctrl_ui);
    let used = ctrl_ui.min_rect();
    let text_right = if used.width() > 0.5 { used.left() - 20.0 } else { rect.right() };

    let sub_font = if mono_subtitle {
        FontId::monospace(12.0)
    } else {
        FontId::proportional(12.5)
    };
    let (th, sh) = ui.fonts(|f| (f.row_height(&semibold(14.5)), f.row_height(&sub_font)));
    let total = if subtitle.is_empty() { th } else { th + 2.0 + sh };
    let text_rect = Rect::from_min_max(
        pos2(rect.left() + TEXT_X, rect.top() + ((ROW_H - total) * 0.5).max(0.0)),
        pos2(text_right.max(rect.left() + TEXT_X + 40.0), rect.bottom()),
    );
    let mut text_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    text_ui.spacing_mut().item_spacing.y = 2.0;
    text_ui.add(egui::Label::new(bold_text(title, 14.5)).truncate());
    if !subtitle.is_empty() {
        let rt = RichText::new(subtitle).font(sub_font).color(if mono_subtitle {
            Theme::TEXT_MUTED
        } else {
            Theme::TEXT_SECONDARY
        });
        let mut label = egui::Label::new(rt).truncate();
        if mono_subtitle {
            label = label.selectable(true);
        }
        text_ui.add(label);
    }

    if divider {
        let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
        ui.painter().line_segment(
            [pos2(r.left() + TEXT_X, r.center().y), pos2(r.right(), r.center().y)],
            Stroke::new(1.0_f32, Theme::BORDER_SUBTLE),
        );
    }
}

/// Heading above a card with the spacing used throughout the page.
fn card_heading(ui: &mut egui::Ui, text: &str, first: bool) {
    ui.add_space(if first { 18.0 } else { 30.0 });
    section_heading(ui, text);
    ui.add_space(10.0);
}

/// Lay out `add` left-to-right inside a box sized to its content (measured
/// on the previous frame; `width` is the first-frame guess). Used inside the
/// right-to-left control slot of `deck_row` so composite controls keep their
/// natural order while staying flush right.
fn ltr_box(ui: &mut egui::Ui, salt: &str, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    let id = egui::Id::new(("settings_ltr_box", salt));
    let w = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(width);
    let inner = ui.allocate_ui_with_layout(vec2(w, 34.0), Layout::left_to_right(Align::Center), |ui| {
        add(ui);
        ui.min_rect().width()
    });
    let measured = inner.inner.ceil();
    if (measured - w).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, measured));
        ui.ctx().request_repaint();
    }
}

/// Compact bordered numeric stepper ("0 ms" in the mockup). Returns true on change.
fn number_stepper(ui: &mut egui::Ui, value: &mut i32, range: std::ops::RangeInclusive<i32>, step: i32, suffix: &str) -> bool {
    let mut changed = false;
    let (lo, hi) = (*range.start(), *range.end());
    Frame::new()
        .fill(Theme::BG_INPUT)
        .corner_radius(CornerRadius::same(9))
        .stroke(Stroke::new(1.0_f32, Theme::BORDER_CONTROL))
        .inner_margin(Margin {
            left: 10,
            right: 6,
            top: 3,
            bottom: 3,
        })
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(vec2(92.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                // Borderless drag value inside the outer frame.
                let v = ui.visuals_mut();
                for w in [
                    &mut v.widgets.inactive,
                    &mut v.widgets.hovered,
                    &mut v.widgets.active,
                ] {
                    w.bg_fill = Color32::TRANSPARENT;
                    w.weak_bg_fill = Color32::TRANSPARENT;
                    w.bg_stroke = Stroke::NONE;
                }
                let resp = ui.add_sized(
                    vec2(66.0, 24.0),
                    egui::DragValue::new(value)
                        .range(range.clone())
                        .speed(step as f64 * 0.5)
                        .suffix(suffix),
                );
                if resp.changed() {
                    changed = true;
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let (up, up_r) = ui.allocate_exact_size(vec2(16.0, 12.0), Sense::click());
                    let (dn, dn_r) = ui.allocate_exact_size(vec2(16.0, 12.0), Sense::click());
                    let col = |h: bool| if h { Theme::TEXT_PRIMARY } else { Theme::TEXT_SECONDARY };
                    draw_chevron(ui.painter(), up, true, col(up_r.hovered()));
                    draw_chevron(ui.painter(), dn, false, col(dn_r.hovered()));
                    if up_r.clicked() {
                        *value = (*value + step).min(hi);
                        changed = true;
                    }
                    if dn_r.clicked() {
                        *value = (*value - step).max(lo);
                        changed = true;
                    }
                });
            });
        });
    changed
}

fn draw_chevron(p: &egui::Painter, r: Rect, up: bool, col: Color32) {
    let c = r.center();
    let (dx, dy) = (3.5, if up { -2.0 } else { 2.0 });
    let st = Stroke::new(1.5_f32, col);
    p.line_segment([pos2(c.x - dx, c.y - dy), pos2(c.x, c.y + dy)], st);
    p.line_segment([pos2(c.x, c.y + dy), pos2(c.x + dx, c.y - dy)], st);
}

impl FastDeckApp {
    pub(super) fn ui_settings_panel(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        // Optional initial tab for screenshot tooling (FASTDECK_SETTINGS_TAB=0..3).
        let env_id = egui::Id::new("settings_tab_env_applied");
        if !ui.data(|d| d.get_temp::<bool>(env_id).unwrap_or(false)) {
            if let Some(t) = std::env::var("FASTDECK_SETTINGS_TAB")
                .ok()
                .and_then(|s| s.parse::<usize>().ok())
            {
                self.settings_tab = t.min(3);
            }
            ui.data_mut(|d| d.insert_temp(env_id, true));
        }

        ui.add_space(14.0);
        page_title(ui, "Settings");
        ui.add_space(18.0);
        tab_strip(
            ui,
            &[
                (Icon::Settings, "General"),
                (Icon::Palette, "Appearance"),
                (Icon::Device, "Devices"),
                (Icon::Layers, "Advanced"),
            ],
            &mut self.settings_tab,
        );

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match self.settings_tab {
                    0 => self.settings_general(ui),
                    1 => self.settings_appearance(ui),
                    2 => self.settings_devices(ui, snap),
                    _ => self.settings_advanced(ui, snap),
                }
                ui.add_space(24.0);
            });
    }

    fn settings_general(&mut self, ui: &mut egui::Ui) {
        card_heading(ui, "App", true);
        settings_card(ui, |ui| {
            // Launch at login
            let mut auto = self.autostart;
            let mut auto_changed = false;
            deck_row(ui, Icon::Play, "Launch at login", "Start FastDeck automatically with Windows", true, |ui| {
                auto_changed = toggle_switch(ui, &mut auto).changed();
            });
            if auto_changed {
                match set_autostart_enabled(auto) {
                    Ok(()) => {
                        self.autostart = auto;
                        self.set_toast(if auto {
                            "Enabled Start with Windows"
                        } else {
                            "Disabled Start with Windows"
                        });
                    }
                    Err(e) => self.set_toast(format!("Autostart error: {e}")),
                }
            }

            // Minimize to tray
            let close_to_tray = &mut self.close_to_tray;
            deck_row(
                ui,
                Icon::Desktop,
                "Minimize to tray when closing",
                "Keep FastDeck running in the system tray",
                true,
                |ui| {
                    toggle_switch(ui, close_to_tray);
                },
            );

            // Check for updates
            let upd = self.update_state.lock().unwrap().clone();
            let subtitle = match &upd {
                UpdateStatus::Idle => format!("FastDeck v{CURRENT_VERSION} \u{00B7} check GitHub Releases for newer builds"),
                UpdateStatus::Checking => "Checking GitHub Releases...".to_string(),
                UpdateStatus::UpToDate { latest } => format!("You're up to date (latest v{latest})"),
                UpdateStatus::Available(info) => format!("Update available: v{}", info.version),
                UpdateStatus::Downloading { version, progress } => {
                    format!("Downloading v{version}... {:.0}%", progress * 100.0)
                }
                UpdateStatus::Installing { version } => format!("Installing v{version} and restarting..."),
                UpdateStatus::Error(err) => format!("Update check failed: {err}"),
            };
            let mut check_clicked = false;
            let mut install: Option<updater::ReleaseInfo> = None;
            let busy = matches!(
                upd,
                UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. }
            );
            deck_row(ui, Icon::Refresh, "Check for updates", &subtitle, false, |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add_enabled_ui(!busy, |ui| {
                    if secondary_button(ui, None, "Check Now", vec2(108.0, 36.0)).clicked() {
                        check_clicked = true;
                    }
                });
                if let UpdateStatus::Available(info) = &upd {
                    if primary_button(ui, Some(Icon::Download), "Update & Restart", vec2(0.0, 36.0)).clicked() {
                        install = Some(info.clone());
                    }
                }
            });
            if let UpdateStatus::Downloading { progress, .. } = &upd {
                ui.add_space(4.0);
                ui.add(egui::ProgressBar::new(*progress).desired_height(6.0));
                ui.add_space(8.0);
            }
            if let UpdateStatus::Available(info) = &upd {
                if !info.notes.trim().is_empty() {
                    Frame::new()
                        .fill(Theme::BG_CHIP)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .outer_margin(Margin {
                            left: 46,
                            right: 0,
                            top: 0,
                            bottom: 10,
                        })
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(info.notes.trim())
                                    .size(12.0)
                                    .color(Theme::TEXT_SECONDARY),
                            );
                        });
                }
            }
            if check_clicked {
                self.update_dismissed = false;
                updater::spawn_check_for_updates(Arc::clone(&self.update_state));
            }
            if let Some(info) = install {
                self.start_install_update(info);
            }
        });

        card_heading(ui, "About", false);
        settings_card(ui, |ui| {
            deck_row(ui, Icon::Rocket, "FastDeck", "Fast, lightweight Stream Deck software", true, |ui| {
                badge(
                    ui,
                    &format!("v{CURRENT_VERSION}"),
                    Theme::ACCENT_SOFT,
                    Theme::ACCENT_TEXT,
                );
            });
            deck_row(ui, Icon::Code, "Source code", "Releases, issues and changelog on GitHub", false, |ui| {
                if secondary_button(ui, Some(Icon::Web), "Open GitHub", vec2(0.0, 36.0)).clicked() {
                    open_shell(REPO_URL);
                }
            });
        });
    }

    fn settings_appearance(&mut self, ui: &mut egui::Ui) {
        card_heading(ui, "Icons", true);
        settings_card(ui, |ui| {
            let mut send: Option<Option<String>> = None;
            let mut reset = false;
            {
                let color = &mut self.default_icon_color;
                let hex = &mut self.default_icon_hex;
                deck_row(
                    ui,
                    Icon::Palette,
                    "Default icon colour",
                    "Applies to all bundled & built-in icons unless overridden per key",
                    true,
                    |ui| {
                        let is_default = *color == DEFAULT_ICON_COLOR;
                        let w = if is_default { 120.0 } else { 196.0 };
                        ltr_box(ui, "icon_color", w, |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if color_swatch_hex(ui, "global_icon_color_pick", color, hex) {
                                send = Some(Some(rgb_to_hex(*color)));
                            }
                            if !is_default
                                && secondary_button(ui, None, "Reset", vec2(0.0, 30.0))
                                    .on_hover_text("Restore FastDeck Mint (#7AE4C4)")
                                    .clicked()
                            {
                                reset = true;
                            }
                        });
                    },
                );
            }

            let current = self.default_icon_color;
            let mut picked: Option<[u8; 3]> = None;
            deck_row(ui, Icon::Star, "Presets", "Quick colour choices", false, |ui| {
                let w = ICON_COLOR_PRESETS.len() as f32 * 30.0;
                ltr_box(ui, "presets", w, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for &(rgb, tip) in ICON_COLOR_PRESETS {
                        let active = current == rgb;
                        let (r, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                        if ui.is_rect_visible(r) {
                            let p = ui.painter();
                            let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                            if active {
                                p.circle_stroke(r.center(), 11.0, Stroke::new(2.0_f32, Theme::ACCENT));
                                p.circle_filled(r.center(), 7.5, col);
                            } else {
                                let rad = if resp.hovered() { 10.0 } else { 9.0 };
                                p.circle_filled(r.center(), rad, col);
                            }
                            p.circle_stroke(
                                r.center(),
                                if active { 7.5 } else { 9.0 },
                                Stroke::new(1.0_f32, Color32::from_black_alpha(22)),
                            );
                        }
                        if resp.on_hover_text(tip).clicked() {
                            picked = Some(rgb);
                        }
                    }
                });
            });

            if let Some(rgb) = picked {
                self.default_icon_color = rgb;
                self.default_icon_hex = rgb_to_hex_upper(rgb);
                send = Some(if rgb == DEFAULT_ICON_COLOR {
                    None
                } else {
                    Some(rgb_to_hex(rgb))
                });
            }
            if reset {
                self.default_icon_color = DEFAULT_ICON_COLOR;
                self.default_icon_hex = DEFAULT_ICON_COLOR_HEX.into();
                send = Some(None);
                self.set_toast("Reset default icon color to Mint");
            }
            if let Some(v) = send {
                let _ = self.tx.send(EngineCmd::SetDefaultIconColor(v));
            }
        });
    }

    fn settings_devices(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        card_heading(ui, "Hardware", true);
        settings_card(ui, |ui| {
            let mut timeout = snap.config.sleep_timeout_secs as i32;
            let mut changed = false;
            deck_row(
                ui,
                Icon::Moon,
                "Auto-sleep timeout",
                "Turn the deck display off after this many idle seconds (0 = never)",
                true,
                |ui| {
                    changed = number_stepper(ui, &mut timeout, 0..=7200, 10, " s");
                },
            );
            if changed {
                let _ = self.tx.send(EngineCmd::SetSleepTimeout(timeout.max(0) as u32));
            }

            let mut refresh = false;
            deck_row(
                ui,
                Icon::Refresh,
                "Re-push all keys",
                "Redraw every key image on the connected Stream Deck",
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
    }

    fn settings_advanced(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        card_heading(ui, "Configuration", true);
        settings_card(ui, |ui| {
            let mut edit = false;
            deck_row_ex(ui, Icon::Code, "Config file", &snap.config_path, true, true, |ui| {
                edit = secondary_button(ui, Some(Icon::Edit), "Edit fastdeck.toml", vec2(0.0, 36.0)).clicked();
            });
            if edit {
                open_shell(&snap.config_path);
            }

            let mut reload = false;
            deck_row(ui, Icon::Refresh, "Reload config", "Re-read fastdeck.toml from disk", true, |ui| {
                reload = secondary_button(ui, None, "Reload", vec2(108.0, 36.0)).clicked();
            });
            if reload {
                let _ = self.tx.send(EngineCmd::ReloadConfig);
                self.set_toast("Reloaded config from disk");
            }

            let port = snap.config.web_port;
            let mut web = false;
            deck_row(
                ui,
                Icon::Web,
                "Web UI",
                &format!("Browser editor at http://127.0.0.1:{port}"),
                true,
                |ui| {
                    web = secondary_button(ui, None, &format!("Open (:{port})"), vec2(108.0, 36.0)).clicked();
                },
            );
            if web {
                open_shell(&format!("http://127.0.0.1:{port}"));
            }

            let mut import = false;
            deck_row(
                ui,
                Icon::Download,
                "Import Elgato profiles",
                "Copy pages and keys from the official Elgato app (ProfilesV3)",
                false,
                |ui| {
                    import = secondary_button(ui, None, "Import", vec2(108.0, 36.0)).clicked();
                },
            );
            if import {
                let _ = self.tx.send(EngineCmd::ImportElgato);
                self.set_toast("Imported Elgato ProfilesV3");
            }
        });

        card_heading(ui, "Application", false);
        settings_card(ui, |ui| {
            let mut quit = false;
            deck_row(ui, Icon::Close, "Quit FastDeck", "Stop the engine and exit (skips the tray)", false, |ui| {
                quit = outlined_icon_button(ui, Icon::Close, "Quit", vec2(108.0, 36.0), true).clicked();
            });
            if quit {
                self.force_quit = true;
                let _ = self.tx.send(EngineCmd::Quit);
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }
}
