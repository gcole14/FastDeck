//! Profiles view: save presets, export/import setups, share via file or code.

use super::*;
use crate::profiles::{self as store, ApplyMode, ImportReport, Profile, ProfileKind, StoredProfile};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SaveKind {
    Page,
    Layout,
    Full,
}

pub(super) struct PendingApply {
    profile: Profile,
    label: String,
    /// Id of an unsaved import whose staged files can be discarded afterwards.
    staged_id: Option<String>,
}

#[derive(Default)]
pub(super) struct ProfilesState {
    loaded: bool,
    items: Vec<StoredProfile>,
    saving: Option<(SaveKind, String)>,
    rename: Option<(String, String)>,
    confirm_delete: Option<String>,
    confirm_apply: Option<PendingApply>,
    code_buf: String,
    import: Option<ImportReport>,
}

enum Act {
    Apply(StoredProfile),
    Export(StoredProfile),
    CopyCode(StoredProfile),
    StartRename(StoredProfile),
    Delete(String),
}

fn local_stamp() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    unsafe {
        let mut st: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut st);
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute
        )
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn summary_line(p: &Profile) -> String {
    let (pages, keys) = p.counts();
    format!(
        "{} · {} · {}",
        plural(pages, "page", "pages"),
        plural(keys, "key", "keys"),
        store::format_date(p.created)
    )
}

fn file_name_for(name: &str) -> String {
    let stem: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' { c } else { '_' })
        .collect();
    let stem = stem.trim();
    format!("{}.{}", if stem.is_empty() { "profile" } else { stem }, store::FILE_EXT)
}

fn kind_badge(ui: &mut egui::Ui, p: &Profile) {
    let (fill, fg) = match p.kind {
        ProfileKind::Page { .. } => (Theme::BG_CHIP, Theme::TEXT_SECONDARY),
        ProfileKind::Layout { .. } => (Theme::ACCENT_SOFT, Theme::ACCENT_TEXT),
        ProfileKind::Full { .. } => (Theme::ACCENT, Theme::TEXT_ON_ACCENT),
    };
    badge(ui, p.kind_label(), fill, fg);
}

impl FastDeckApp {
    fn profiles_refresh(&mut self) {
        self.profiles.items = store::list_local();
        self.profiles.loaded = true;
    }

    /// Entry point for every "Apply": asks for confirmation first.
    fn profiles_request_apply(&mut self, profile: Profile, staged_id: Option<String>) {
        let label = profile.name.clone();
        self.profiles.confirm_apply = Some(PendingApply { profile, label, staged_id });
    }

    fn profiles_do_apply(&mut self, snap: &SharedState, pending: PendingApply, mode: ApplyMode) {
        let is_page = matches!(pending.profile.kind, ProfileKind::Page { .. });
        if !is_page {
            // Safety net so the user can undo.
            let backup = Profile::from_full(
                &format!("Backup before import {}", local_stamp()),
                &snap.config,
            );
            if let Err(e) = store::save_local(backup) {
                self.set_toast(format!("Could not create backup, nothing applied: {e}"));
                return;
            }
        }
        let prepared = store::prepare_for_apply(&pending.profile);
        match prepared.apply_to(&snap.config, mode) {
            Ok(cfg) => {
                let new_page = (is_page && mode == ApplyMode::AddPage).then(|| cfg.pages.len() - 1);
                self.push_config(cfg);
                if let Some(i) = new_page {
                    let _ = self.tx.send(EngineCmd::SelectPage(i));
                }
                self.reload_draft_from_shared();
                self.set_toast(if is_page {
                    format!("Applied '{}'", pending.label)
                } else {
                    format!("Applied '{}' (a backup was saved to your library)", pending.label)
                });
            }
            Err(e) => self.set_toast(e),
        }
        if let Some(id) = pending.staged_id {
            store::discard_staged(&id);
        }
        self.profiles_refresh();
    }

    fn profiles_save_prompt(&mut self, snap: &SharedState, kind: SaveKind, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            self.set_toast("Give the profile a name first");
            return;
        }
        let profile = match kind {
            SaveKind::Page => {
                let Some(page) = snap.config.pages.get(snap.current_page_index) else {
                    self.set_toast("No page to save");
                    return;
                };
                Profile::from_page(name, page)
            }
            SaveKind::Layout => Profile::from_layout(name, &snap.config),
            SaveKind::Full => Profile::from_full(name, &snap.config),
        };
        match store::save_local(profile) {
            Ok(_) => {
                self.set_toast(format!("Saved '{name}' to your library"));
                self.profiles.saving = None;
                self.profiles_refresh();
            }
            Err(e) => self.set_toast(e),
        }
    }

    fn profiles_act(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::Apply(s) => self.profiles_request_apply(s.profile, None),
            Act::Export(s) => {
                if let Some(path) = crate::win_dialogs::pick_profile_save_path(&file_name_for(&s.profile.name)) {
                    match store::export_to_file(&s.profile, Path::new(&path)) {
                        Ok(()) => self.set_toast("Exported profile (images included)"),
                        Err(e) => self.set_toast(e),
                    }
                }
            }
            Act::CopyCode(s) => match store::to_share_code(&s.profile) {
                Ok(code) => {
                    ctx.copy_text(code);
                    self.set_toast("Share code copied. Images only travel with the file export");
                }
                Err(e) => self.set_toast(e),
            },
            Act::StartRename(s) => self.profiles.rename = Some((s.id, s.profile.name)),
            Act::Delete(id) => {
                match store::delete_local(&id) {
                    Ok(()) => self.set_toast("Deleted profile"),
                    Err(e) => self.set_toast(e),
                }
                self.profiles.confirm_delete = None;
                self.profiles_refresh();
            }
        }
    }

    pub(super) fn ui_profiles_view(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        let ctx = ui.ctx().clone();
        if !self.profiles.loaded {
            self.profiles_refresh();
        }

        ui.add_space(18.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            page_title(ui, "Profiles");
            ui.label(
                RichText::new("Save presets, back up your whole setup, and share it as a file or a code.")
                    .size(15.0)
                    .color(Theme::TEXT_SECONDARY),
            );
        });
        ui.add_space(14.0);

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;

            self.ui_profiles_confirm_apply(ui, snap);

            // ---- Save current ----
            section_heading(ui, "Save current");
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let page_name = snap
                        .config
                        .pages
                        .get(snap.current_page_index)
                        .map(|p| p.name.clone())
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or_else(|| format!("Page {}", snap.current_page_index + 1));
                    if secondary_button(ui, Some(Icon::Page), "Save current page as preset", Vec2::ZERO).clicked() {
                        self.profiles.saving = Some((SaveKind::Page, page_name));
                    }
                    if secondary_button(ui, Some(Icon::Layers), "Save layout", Vec2::ZERO).clicked() {
                        self.profiles.saving = Some((SaveKind::Layout, "My layout".into()));
                    }
                    if secondary_button(ui, Some(Icon::Download), "Save full setup", Vec2::ZERO).clicked() {
                        self.profiles.saving = Some((SaveKind::Full, "My full setup".into()));
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Page: the keys of the current page. Layout: all pages, folders and dynamic profiles. \
                         Full setup: layout plus brightness, sleep, colors and other settings.",
                    )
                    .size(12.5)
                    .color(Theme::TEXT_MUTED),
                );
                if let Some((kind, buf)) = self.profiles.saving.as_mut() {
                    ui.add_space(8.0);
                    let kind = *kind;
                    let mut go = false;
                    let mut cancel = false;
                    ui.horizontal(|ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(buf)
                                .hint_text("Profile name")
                                .desired_width(280.0),
                        );
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            go = true;
                        }
                        if primary_button(ui, Some(Icon::Check), "Save", Vec2::ZERO).clicked() {
                            go = true;
                        }
                        if secondary_button(ui, None, "Cancel", Vec2::ZERO).clicked() {
                            cancel = true;
                        }
                    });
                    if cancel {
                        self.profiles.saving = None;
                    } else if go {
                        let name = buf.clone();
                        self.profiles_save_prompt(snap, kind, &name);
                    }
                }
            });

            // ---- Library ----
            ui.add_space(8.0);
            section_heading(ui, "Your profiles");
            let items = self.profiles.items.clone();
            if items.is_empty() {
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("No saved profiles yet. Save one above or import a file or code below.")
                            .size(13.5)
                            .color(Theme::TEXT_SECONDARY),
                    );
                });
            }
            let mut act: Option<Act> = None;
            for s in &items {
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let renaming = self
                        .profiles
                        .rename
                        .as_ref()
                        .is_some_and(|(id, _)| *id == s.id);
                    let deleting = self.profiles.confirm_delete.as_deref() == Some(s.id.as_str());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        // Buttons first (right aligned), text takes the rest.
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if renaming {
                                let mut save = false;
                                let mut cancel = false;
                                if primary_button(ui, Some(Icon::Check), "Save", Vec2::ZERO).clicked() {
                                    save = true;
                                }
                                if secondary_button(ui, None, "Cancel", Vec2::ZERO).clicked() {
                                    cancel = true;
                                }
                                if let Some((_, buf)) = self.profiles.rename.as_mut() {
                                    let r = ui.add(egui::TextEdit::singleline(buf).desired_width(220.0));
                                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                        save = true;
                                    }
                                }
                                if save {
                                    if let Some((id, name)) = self.profiles.rename.take() {
                                        if name.trim().is_empty() {
                                            self.set_toast("Name cannot be empty");
                                        } else if let Err(e) = store::rename_local(&id, &name) {
                                            self.set_toast(e);
                                        }
                                        self.profiles_refresh();
                                    }
                                } else if cancel {
                                    self.profiles.rename = None;
                                }
                            } else if deleting {
                                if secondary_button(ui, None, "Keep", Vec2::ZERO).clicked() {
                                    self.profiles.confirm_delete = None;
                                }
                                if primary_button(ui, Some(Icon::Trash), "Delete", Vec2::ZERO).clicked() {
                                    act = Some(Act::Delete(s.id.clone()));
                                }
                                ui.label(
                                    RichText::new("Delete this profile?")
                                        .size(13.0)
                                        .color(Theme::DANGER_RED),
                                );
                            } else {
                                if secondary_button(ui, Some(Icon::Trash), "", Vec2::ZERO)
                                    .on_hover_text("Delete")
                                    .clicked()
                                {
                                    self.profiles.confirm_delete = Some(s.id.clone());
                                }
                                if secondary_button(ui, Some(Icon::Edit), "", Vec2::ZERO)
                                    .on_hover_text("Rename")
                                    .clicked()
                                {
                                    act = Some(Act::StartRename(s.clone()));
                                }
                                if secondary_button(ui, Some(Icon::Code), "Copy code", Vec2::ZERO)
                                    .on_hover_text("Copy a text share code (no images)")
                                    .clicked()
                                {
                                    act = Some(Act::CopyCode(s.clone()));
                                }
                                if secondary_button(ui, Some(Icon::Upload), "Export file…", Vec2::ZERO).clicked() {
                                    act = Some(Act::Export(s.clone()));
                                }
                                if primary_button(ui, Some(Icon::Check), "Apply", Vec2::ZERO).clicked() {
                                    act = Some(Act::Apply(s.clone()));
                                }
                            }
                            if !renaming && !deleting {
                                // Remaining space on the left: badge + name + summary.
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    kind_badge(ui, &s.profile);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.add(egui::Label::new(bold_text(&s.profile.name, 14.5)).truncate());
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(summary_line(&s.profile))
                                                    .size(12.5)
                                                    .color(Theme::TEXT_SECONDARY),
                                            )
                                            .truncate(),
                                        );
                                    });
                                });
                            }
                        });
                    });
                });
            }
            if let Some(a) = act {
                self.profiles_act(&ctx, a);
            }

            // ---- Import ----
            ui.add_space(8.0);
            section_heading(ui, "Import");
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    if secondary_button(ui, Some(Icon::Download), "Import file…", Vec2::ZERO).clicked() {
                        if let Some(path) = crate::win_dialogs::pick_profile_file() {
                            self.profiles_set_import(store::import_from_file(Path::new(&path)));
                        }
                    }
                    ui.label(
                        RichText::new("Open a .fdprofile file (includes custom images).")
                            .size(12.5)
                            .color(Theme::TEXT_MUTED),
                    );
                });
                ui.add_space(8.0);
                field_label(ui, "Paste a share code");
                ui.add_space(2.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.profiles.code_buf)
                        .hint_text("FD1-…")
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Monospace),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, Some(Icon::Download), "Import code", Vec2::ZERO).clicked() {
                        let res = store::import_from_code(&self.profiles.code_buf);
                        if res.is_ok() {
                            self.profiles.code_buf.clear();
                        }
                        self.profiles_set_import(res);
                    }
                    ui.label(
                        RichText::new("Codes do not include custom images; those keys fall back to their built-in icon or title. Use file export to keep images.")
                            .size(12.5)
                            .color(Theme::TEXT_MUTED),
                    );
                });

                if self.profiles.import.is_some() {
                    ui.add_space(10.0);
                    h_divider(ui);
                    ui.add_space(10.0);
                    self.ui_profiles_import_summary(ui);
                }
            });
            ui.add_space(12.0);
        });
    }

    fn profiles_set_import(&mut self, res: Result<ImportReport, String>) {
        match res {
            Ok(r) => {
                if let Some(old) = self.profiles.import.take() {
                    store::discard_staged(&old.id);
                }
                self.profiles.import = Some(r);
            }
            Err(e) => self.set_toast(e),
        }
    }

    fn ui_profiles_import_summary(&mut self, ui: &mut egui::Ui) {
        let Some(rep) = self.profiles.import.clone() else { return };
        ui.horizontal(|ui| {
            kind_badge(ui, &rep.profile);
            ui.label(bold_text(&rep.profile.name, 15.0));
        });
        ui.label(
            RichText::new(format!(
                "{} · {}{}",
                plural(rep.pages, "page", "pages"),
                plural(rep.keys, "key", "keys"),
                if rep.from_code { " · from share code, no images" } else { "" }
            ))
            .size(13.0)
            .color(Theme::TEXT_SECONDARY),
        );
        if rep.warnings.is_empty() {
            ui.label(RichText::new("No problems found.").size(12.5).color(Theme::SUCCESS));
        } else {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("{}:", plural(rep.warnings.len(), "warning", "warnings")))
                    .size(12.5)
                    .color(Theme::WARN_AMBER),
            );
            for w in rep.warnings.iter().take(10) {
                ui.label(RichText::new(format!("• {w}")).size(12.0).color(Theme::TEXT_SECONDARY));
            }
            if rep.warnings.len() > 10 {
                ui.label(
                    RichText::new(format!("…and {} more", rep.warnings.len() - 10))
                        .size(12.0)
                        .color(Theme::TEXT_MUTED),
                );
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if primary_button(ui, Some(Icon::Check), "Apply…", Vec2::ZERO).clicked() {
                self.profiles_request_apply(rep.profile.clone(), Some(rep.id.clone()));
            }
            if secondary_button(ui, Some(Icon::Plus), "Save to library", Vec2::ZERO).clicked() {
                match store::save_imported(&rep) {
                    Ok(_) => {
                        self.set_toast(format!("Saved '{}' to your library", rep.profile.name));
                        self.profiles.import = None;
                        self.profiles_refresh();
                    }
                    Err(e) => self.set_toast(e),
                }
            }
            if secondary_button(ui, None, "Dismiss", Vec2::ZERO).clicked() {
                store::discard_staged(&rep.id);
                self.profiles.import = None;
            }
        });
    }

    fn ui_profiles_confirm_apply(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        let Some(p) = self.profiles.confirm_apply.as_ref() else { return };
        let (is_page, kind, label) = (
            matches!(p.profile.kind, ProfileKind::Page { .. }),
            p.profile.kind_label(),
            p.label.clone(),
        );
        let mut choice: Option<ApplyMode> = None;
        let mut cancel = false;
        card_frame()
            .fill(Theme::ACCENT_SOFT)
            .stroke(Stroke::new(1.0_f32, Theme::ACCENT_BORDER))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(bold_text(format!("Apply {kind} '{label}'?"), 15.0));
                if is_page {
                    ui.label(
                        RichText::new("Replace the keys on the current page, or add it as a new page.")
                            .size(13.0)
                            .color(Theme::TEXT_SECONDARY),
                    );
                } else {
                    ui.label(
                        RichText::new(
                            "This replaces your current pages and folders (and settings for a full setup). \
                             A backup of your current setup is saved to the library first so you can undo.",
                        )
                        .size(13.0)
                        .color(Theme::TEXT_SECONDARY),
                    );
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if is_page {
                        if primary_button(ui, None, "Replace current page", Vec2::ZERO).clicked() {
                            choice = Some(ApplyMode::ReplacePage(snap.current_page_index));
                        }
                        if secondary_button(ui, Some(Icon::Plus), "Add as new page", Vec2::ZERO).clicked() {
                            choice = Some(ApplyMode::AddPage);
                        }
                    } else if primary_button(ui, Some(Icon::Check), "Apply", Vec2::ZERO).clicked() {
                        choice = Some(ApplyMode::AddPage);
                    }
                    if secondary_button(ui, None, "Cancel", Vec2::ZERO).clicked() {
                        cancel = true;
                    }
                });
            });
        if let Some(mode) = choice {
            if let Some(p) = self.profiles.confirm_apply.take() {
                self.profiles_do_apply(snap, p, mode);
            }
        } else if cancel {
            self.profiles.confirm_apply = None;
        }
    }
}
