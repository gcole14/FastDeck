//! Pages, folders and dynamic profiles manager (the Decks "Pages" tab).

use super::*;

/// Card heading row: title + subtitle on the left, controls on the right.
fn card_header(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: &str,
    controls: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            section_heading(ui, title);
            ui.label(
                RichText::new(subtitle)
                    .size(12.5)
                    .color(Theme::TEXT_SECONDARY),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), controls);
    });
    ui.add_space(10.0);
}

/// Small "+" add button used in card headers.
fn add_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let r = secondary_button(ui, Some(Icon::Plus), label, vec2(0.0, 32.0));
    if active {
        ui.painter().rect_stroke(
            r.rect,
            CornerRadius::same(9),
            Stroke::new(1.0_f32, Theme::ACCENT_BORDER),
            StrokeKind::Inside,
        );
    }
    r
}

impl FastDeckApp {
    pub(super) fn ui_pages_manager(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        ui.spacing_mut().item_spacing.y = 4.0;
        let pointer_pos = ui.input(|i| i.pointer.hover_pos());
        let pointer_released = ui.input(|i| i.pointer.any_released());
        let is_dragging = self.drag_state.is_some();
        let mut hovered_sidebar_target: Option<PageTarget> = None;
        let mut drop_sidebar_target: Option<PageTarget> = None;

        // === PAGES ===
        card_frame().inner_margin(Margin::same(20)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            card_header(
                ui,
                "Pages",
                "Top-level pages you flip through on the deck",
                |ui| {
                    if add_button(ui, "Add page", false).clicked() {
                        self.add_page(snap);
                    }
                },
            );

            for (idx, p) in snap.config.pages.iter().enumerate() {
                let active = snap.active_dynamic_id.is_none()
                    && snap.folder_stack.is_empty()
                    && idx == snap.current_page_index;
                let label = if p.name.is_empty() {
                    if idx == 0 {
                        "Home".into()
                    } else {
                        format!("Page {}", idx + 1)
                    }
                } else {
                    p.name.clone()
                };
                let icon = if idx == 0 { Icon::Home } else { Icon::Page };
                let resp = sidebar_nav_item(ui, icon, &label, active);
                let n = p.keys.len();
                ui.painter().text(
                    pos2(resp.rect.right() - 14.0, resp.rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    if n == 1 {
                        "1 button".to_string()
                    } else {
                        format!("{n} buttons")
                    },
                    FontId::proportional(13.0),
                    Theme::TEXT_SECONDARY,
                );
                let target = PageTarget::Page(idx);
                let can_drop = is_dragging && !active;
                if can_drop && pointer_pos.is_some_and(|pt| resp.rect.contains(pt)) {
                    ui.painter()
                        .rect_filled(resp.rect, CornerRadius::same(7), Theme::ACCENT_SOFT);
                    ui.painter().rect_stroke(
                        resp.rect,
                        CornerRadius::same(7),
                        Stroke::new(1.5_f32, Theme::ACCENT),
                        StrokeKind::Inside,
                    );
                    hovered_sidebar_target = Some(target.clone());
                    if pointer_released {
                        drop_sidebar_target = Some(target);
                    }
                } else if resp.clicked() && !is_dragging {
                    self.renaming_page = false;
                    let _ = self.tx.send(EngineCmd::SelectPage(idx));
                }
            }
        });
        ui.add_space(16.0);

        // === FOLDERS ===
        card_frame().inner_margin(Margin::same(20)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let creating = self.creating_folder;
            card_header(ui, "Folders", "Sub-pages opened by a folder key", |ui| {
                if add_button(ui, "New folder", creating).clicked() {
                    self.creating_folder = !self.creating_folder;
                    self.new_folder_name.clear();
                }
            });
            if self.creating_folder {
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.new_folder_name)
                            .hint_text("Folder name...")
                            .desired_width(ui.available_width() - 32.0),
                    );
                    if icon_button(ui, Icon::Check, vec2(26.0, 26.0), 14.0, true, false).clicked()
                        || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        let name = self.new_folder_name.clone();
                        self.new_folder_name.clear();
                        self.creating_folder = false;
                        self.create_new_folder(snap, &name, false);
                    }
                });
                ui.add_space(4.0);
            }

            if snap.config.folders.is_empty() && !self.creating_folder {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("No folders yet")
                            .size(12.0)
                            .color(Theme::TEXT_MUTED),
                    );
                });
            }

            let active_folder_id = if snap.active_dynamic_id.is_none() {
                snap.folder_stack.last().map(|s| s.as_str())
            } else {
                None
            };
            for f in &snap.config.folders {
                let fname = folder_display_name(&snap.config, &f.id);
                let active = active_folder_id
                    .map(|cur| cur.eq_ignore_ascii_case(&f.id))
                    .unwrap_or(false);
                let is_renaming = self
                    .renaming_folder_id
                    .as_deref()
                    .map(|id| id.eq_ignore_ascii_case(&f.id))
                    .unwrap_or(false);

                if is_renaming {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let te = ui.add(
                            egui::TextEdit::singleline(&mut self.rename_folder_buf)
                                .desired_width((ui.available_width() - 52.0).max(70.0))
                                .hint_text("Folder name..."),
                        );
                        if self.rename_folder_needs_focus {
                            te.request_focus();
                            self.rename_folder_needs_focus = false;
                        }
                        let pressed_enter = ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && (te.has_focus() || te.lost_focus());
                        let pressed_esc = ui.input(|i| i.key_pressed(egui::Key::Escape));

                        if icon_button(ui, Icon::Check, vec2(22.0, 24.0), 13.0, true, false)
                            .on_hover_text("Save name")
                            .clicked()
                            || pressed_enter
                        {
                            let new_name = self.rename_folder_buf.clone();
                            self.renaming_folder_id = None;
                            self.rename_folder(snap, &f.id, &new_name);
                        }
                        if icon_button(ui, Icon::Close, vec2(22.0, 24.0), 11.0, false, false)
                            .on_hover_text("Cancel")
                            .clicked()
                            || pressed_esc
                        {
                            self.renaming_folder_id = None;
                        }
                    });
                } else {
                    let row = sidebar_managed_item(
                        ui,
                        &format!("folder_row_{}", f.id),
                        Icon::Folder,
                        &fname,
                        active,
                        true,
                    );
                    let ftarget = PageTarget::Folder(f.id.clone());
                    let can_drop = is_dragging && !active;
                    if can_drop && pointer_pos.is_some_and(|pt| row.row_resp.rect.contains(pt)) {
                        ui.painter().rect_filled(
                            row.row_resp.rect,
                            CornerRadius::same(7),
                            Theme::ACCENT_SOFT,
                        );
                        ui.painter().rect_stroke(
                            row.row_resp.rect,
                            CornerRadius::same(7),
                            Stroke::new(1.5_f32, Theme::ACCENT),
                            StrokeKind::Inside,
                        );
                        hovered_sidebar_target = Some(ftarget.clone());
                        if pointer_released {
                            drop_sidebar_target = Some(ftarget);
                        }
                    } else if row.clicked && !is_dragging {
                        self.renaming_page = false;
                        let _ = self.tx.send(EngineCmd::SwitchFolder(f.id.clone()));
                    }
                    if row.rename_clicked || row.row_resp.double_clicked() {
                        self.renaming_folder_id = Some(f.id.clone());
                        self.rename_folder_buf = fname.clone();
                        self.rename_folder_needs_focus = true;
                        self.confirm_delete_folder = None;
                    }
                    if row.delete_clicked {
                        self.confirm_delete_folder = Some((f.id.clone(), fname.clone()));
                        self.renaming_folder_id = None;
                    }
                    row.row_resp.context_menu(|ui| {
                        if ui.button("Rename folder").clicked() {
                            self.renaming_folder_id = Some(f.id.clone());
                            self.rename_folder_buf = fname.clone();
                            self.rename_folder_needs_focus = true;
                            self.confirm_delete_folder = None;
                            ui.close_menu();
                        }
                        if ui
                            .button(RichText::new("Delete folder").color(Theme::DANGER_RED))
                            .clicked()
                        {
                            self.confirm_delete_folder = Some((f.id.clone(), fname.clone()));
                            self.renaming_folder_id = None;
                            ui.close_menu();
                        }
                    });
                }

                // Inline delete confirmation right under the folder row
                if self
                    .confirm_delete_folder
                    .as_ref()
                    .map(|(id, _)| id.eq_ignore_ascii_case(&f.id))
                    .unwrap_or(false)
                {
                    Frame::new()
                        .fill(Theme::DANGER_BG)
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(8, 6))
                        .stroke(Stroke::new(1.0_f32, Theme::DANGER_BORDER))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("Delete '{fname}'?"))
                                    .size(11.5)
                                    .color(Theme::DANGER_RED),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                let del_btn = egui::Button::new(
                                    RichText::new("Delete")
                                        .size(11.5)
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(Theme::DANGER_RED)
                                .corner_radius(CornerRadius::same(5));
                                if ui.add(del_btn).clicked() {
                                    self.confirm_delete_folder = None;
                                    self.delete_folder(snap, &f.id);
                                }
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new("Cancel").size(11.5))
                                            .corner_radius(CornerRadius::same(5)),
                                    )
                                    .clicked()
                                {
                                    self.confirm_delete_folder = None;
                                }
                            });
                        });
                    ui.add_space(3.0);
                }
            }
        });
        ui.add_space(16.0);

        // === DYNAMIC PROFILES ===
        card_frame().inner_margin(Margin::same(20)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            card_header(
                ui,
                "Dynamic profiles",
                "Switch in automatically when an app is active",
                |ui| {
                    let add_dyn_popup_id = ui.make_persistent_id("add_dynamic_popup");
                    let plus_resp = add_button(ui, "Add profile", self.creating_dynamic)
                        .on_hover_text("Add dynamic page");
                    if plus_resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(add_dyn_popup_id));
                    }
                    egui::popup_below_widget(
                        ui,
                        add_dyn_popup_id,
                        &plus_resp,
                        egui::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.set_min_width(176.0);
                            if ui.button("Discord preset").clicked() {
                                self.add_preset_dynamic_page(snap, "discord");
                                ui.memory_mut(|m| m.close_popup());
                            }
                            if ui.button("League of Legends preset").clicked() {
                                self.add_preset_dynamic_page(snap, "league");
                                ui.memory_mut(|m| m.close_popup());
                            }
                            h_divider(ui);
                            if ui.button("Custom dynamic page...").clicked() {
                                self.creating_dynamic = true;
                                self.new_dynamic_name.clear();
                                self.new_dynamic_proc.clear();
                                ui.memory_mut(|m| m.close_popup());
                            }
                        },
                    );

                    // Global Auto-Switch quick toggle dot
                    let auto_on = snap.config.dynamic_auto_switch;
                    let (ar, aresp) = ui.allocate_exact_size(vec2(38.0, 20.0), Sense::click());
                    if ui.is_rect_visible(ar) {
                        let p = ui.painter();
                        let (bg, border, fg) = if auto_on {
                            (Theme::ACCENT_SOFT, Theme::ACCENT_BORDER, Theme::ACCENT)
                        } else {
                            (Theme::BG_INPUT, Theme::BORDER_CONTROL, Theme::TEXT_MUTED)
                        };
                        p.rect_filled(ar, CornerRadius::same(10), bg);
                        p.rect_stroke(
                            ar,
                            CornerRadius::same(10),
                            Stroke::new(1.0_f32, border),
                            StrokeKind::Inside,
                        );
                        p.text(
                            ar.center(),
                            egui::Align2::CENTER_CENTER,
                            if auto_on { "Auto" } else { "Off" },
                            FontId::proportional(10.5),
                            fg,
                        );
                    }
                    if aresp
                        .on_hover_text(if auto_on {
                            "Auto-switch enabled (click to pause)"
                        } else {
                            "Auto-switch paused (click to enable)"
                        })
                        .clicked()
                    {
                        let mut cfg = snap.config.clone();
                        cfg.dynamic_auto_switch = !cfg.dynamic_auto_switch;
                        let enabled_now = cfg.dynamic_auto_switch;
                        self.push_config(cfg);
                        self.set_toast(if enabled_now {
                            "Dynamic auto-switch enabled"
                        } else {
                            "Dynamic auto-switch paused"
                        });
                    }
                },
            );
            if self.creating_dynamic {
                Frame::new()
                    .fill(Theme::BG_INPUT)
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::same(6))
                    .stroke(Stroke::new(1.0_f32, Theme::BORDER_CONTROL))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_dynamic_name)
                                .hint_text("Page name...")
                                .desired_width(ui.available_width()),
                        );
                        ui.add_space(4.0);
                        let proc_resp = ui.add(
                            egui::TextEdit::singleline(&mut self.new_dynamic_proc)
                                .hint_text("Process (e.g. Spotify.exe)")
                                .desired_width(ui.available_width()),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if primary_button(ui, Some(Icon::Check), "Add", vec2(72.0, 30.0))
                                .clicked()
                                || (proc_resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            {
                                let n = self.new_dynamic_name.clone();
                                let pr = self.new_dynamic_proc.clone();
                                self.creating_dynamic = false;
                                self.new_dynamic_name.clear();
                                self.new_dynamic_proc.clear();
                                self.create_custom_dynamic_page(snap, &n, &pr);
                            }
                            if ui.small_button("Cancel").clicked() {
                                self.creating_dynamic = false;
                            }
                        });
                    });
                ui.add_space(4.0);
            }

            if snap.config.dynamic_pages.is_empty() && !self.creating_dynamic {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("No dynamic pages")
                            .size(12.0)
                            .color(Theme::TEXT_MUTED),
                    );
                });
            }

            for d in &snap.config.dynamic_pages {
                let dname = d.display_name();
                let active = snap
                    .active_dynamic_id
                    .as_deref()
                    .is_some_and(|cur| cur.eq_ignore_ascii_case(&d.id));
                let detected = snap
                    .detected_dynamic_id
                    .as_deref()
                    .is_some_and(|det| det.eq_ignore_ascii_case(&d.id));
                let is_renaming = self
                    .renaming_dynamic_id
                    .as_deref()
                    .is_some_and(|id| id.eq_ignore_ascii_case(&d.id));

                if is_renaming {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let te = ui.add(
                            egui::TextEdit::singleline(&mut self.rename_dynamic_buf)
                                .desired_width((ui.available_width() - 52.0).max(70.0))
                                .hint_text("Dynamic page name..."),
                        );
                        if self.rename_dynamic_needs_focus {
                            te.request_focus();
                            self.rename_dynamic_needs_focus = false;
                        }
                        let pressed_enter = ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && (te.has_focus() || te.lost_focus());
                        let pressed_esc = ui.input(|i| i.key_pressed(egui::Key::Escape));

                        if icon_button(ui, Icon::Check, vec2(22.0, 24.0), 13.0, true, false)
                            .on_hover_text("Save name")
                            .clicked()
                            || pressed_enter
                        {
                            let new_name = self.rename_dynamic_buf.clone();
                            self.renaming_dynamic_id = None;
                            self.rename_dynamic_page(snap, &d.id, &new_name);
                        }
                        if icon_button(ui, Icon::Close, vec2(22.0, 24.0), 11.0, false, false)
                            .on_hover_text("Cancel")
                            .clicked()
                            || pressed_esc
                        {
                            self.renaming_dynamic_id = None;
                        }
                    });
                } else {
                    let row = sidebar_managed_item(
                        ui,
                        &format!("dyn_row_{}", d.id),
                        Icon::Bolt,
                        &dname,
                        active,
                        true,
                    );
                    // Live detection status dot on the left edge of the bolt icon
                    if detected || !d.enabled {
                        let dot_col = if detected {
                            Theme::SUCCESS
                        } else {
                            Theme::TEXT_MUTED
                        };
                        ui.painter().circle_filled(
                            pos2(row.row_resp.rect.left() + 6.0, row.row_resp.rect.center().y),
                            2.8,
                            dot_col,
                        );
                    }
                    let dtarget = PageTarget::Dynamic(d.id.clone());
                    let can_drop = is_dragging && !active;
                    if can_drop && pointer_pos.is_some_and(|pt| row.row_resp.rect.contains(pt)) {
                        ui.painter().rect_filled(
                            row.row_resp.rect,
                            CornerRadius::same(7),
                            Theme::ACCENT_SOFT,
                        );
                        ui.painter().rect_stroke(
                            row.row_resp.rect,
                            CornerRadius::same(7),
                            Stroke::new(1.5_f32, Theme::ACCENT),
                            StrokeKind::Inside,
                        );
                        hovered_sidebar_target = Some(dtarget.clone());
                        if pointer_released {
                            drop_sidebar_target = Some(dtarget);
                        }
                    } else if row.clicked && !is_dragging {
                        self.renaming_page = false;
                        let _ = self.tx.send(EngineCmd::SelectDynamic(d.id.clone()));
                    }
                    if row.rename_clicked || row.row_resp.double_clicked() {
                        self.renaming_dynamic_id = Some(d.id.clone());
                        self.rename_dynamic_buf = dname.clone();
                        self.rename_dynamic_needs_focus = true;
                        self.confirm_delete_dynamic = None;
                    }
                    if row.delete_clicked {
                        self.confirm_delete_dynamic = Some((d.id.clone(), dname.clone()));
                        self.renaming_dynamic_id = None;
                    }
                    row.row_resp.context_menu(|ui| {
                        if ui
                            .button(if d.enabled {
                                "Disable auto-switch"
                            } else {
                                "Enable auto-switch"
                            })
                            .clicked()
                        {
                            let mut cfg = snap.config.clone();
                            if let Some(dp) = cfg.dynamic_page_mut(&d.id) {
                                dp.enabled = !dp.enabled;
                            }
                            self.push_config(cfg);
                            ui.close_menu();
                        }
                        if ui.button("Rename dynamic page").clicked() {
                            self.renaming_dynamic_id = Some(d.id.clone());
                            self.rename_dynamic_buf = dname.clone();
                            self.rename_dynamic_needs_focus = true;
                            self.confirm_delete_dynamic = None;
                            ui.close_menu();
                        }
                        if ui
                            .button(RichText::new("Delete dynamic page").color(Theme::DANGER_RED))
                            .clicked()
                        {
                            self.confirm_delete_dynamic = Some((d.id.clone(), dname.clone()));
                            self.renaming_dynamic_id = None;
                            ui.close_menu();
                        }
                    });
                }

                // Inline delete confirmation right under the dynamic page row
                if self
                    .confirm_delete_dynamic
                    .as_ref()
                    .is_some_and(|(id, _)| id.eq_ignore_ascii_case(&d.id))
                {
                    Frame::new()
                        .fill(Theme::DANGER_BG)
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(8, 6))
                        .stroke(Stroke::new(1.0_f32, Theme::DANGER_BORDER))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("Delete '{dname}'?"))
                                    .size(11.5)
                                    .color(Theme::DANGER_RED),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                let del_btn = egui::Button::new(
                                    RichText::new("Delete")
                                        .size(11.5)
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(Theme::DANGER_RED)
                                .corner_radius(CornerRadius::same(5));
                                if ui.add(del_btn).clicked() {
                                    self.confirm_delete_dynamic = None;
                                    self.delete_dynamic_page(snap, &d.id);
                                }
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new("Cancel").size(11.5))
                                            .corner_radius(CornerRadius::same(5)),
                                    )
                                    .clicked()
                                {
                                    self.confirm_delete_dynamic = None;
                                }
                            });
                        });
                    ui.add_space(3.0);
                }
            }
        });
        ui.add_space(16.0);

        self.apply_drag_targets(snap, hovered_sidebar_target, drop_sidebar_target);
    }
}
