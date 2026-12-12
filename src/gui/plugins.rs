//! Plugins view: Elgato Marketplace launcher, local library and icon picker.

use super::*;

impl FastDeckApp {
    pub(super) fn poll_market(&mut self) {
        self.market.thumb_budget = 24;
        if self
            .market
            .checked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        self.market.checked = Some(Instant::now());
        let stamp = marketplace::library_stamp();
        if self.market.loaded && stamp == self.market.stamp {
            return;
        }
        let first = !self.market.loaded;
        self.market.loaded = true;
        self.market.stamp = stamp;
        let items = marketplace::load_library();
        if !first {
            let fresh: Vec<String> = items
                .iter()
                .filter(|i| {
                    !self.market.items.iter().any(|o| {
                        o.id == i.id && o.kind == i.kind && o.installed_at == i.installed_at
                    })
                })
                .map(|i| i.name.clone())
                .collect();
            if !fresh.is_empty() {
                self.set_toast(format!("Installed from Marketplace: {}", fresh.join(", ")));
            }
        }
        self.market.items = items;
        self.market.pack_icons.clear();
        self.market.thumbs.clear();
    }

    pub(super) fn market_thumb(&mut self, ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
        if let Some(tex) = self.market.thumbs.get(path) {
            return tex.clone();
        }
        if self.market.thumb_budget == 0 {
            ctx.request_repaint();
            return None;
        }
        self.market.thumb_budget -= 1;
        let tex = image::open(path).ok().map(|img| {
            let img = img.thumbnail(96, 96).to_rgba8();
            let (w, h) = img.dimensions();
            ctx.load_texture(
                format!("market:{}", path.display()),
                ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw()),
                TextureOptions::LINEAR,
            )
        });
        self.market.thumbs.insert(path.to_path_buf(), tex.clone());
        tex
    }

    pub(super) fn pack_icons(&mut self, item: &LibraryItem) -> (Vec<marketplace::PackIcon>, usize) {
        self.market
            .pack_icons
            .entry(item.id.clone())
            .or_insert_with(|| marketplace::icon_pack_icons(item))
            .clone()
    }

    pub(super) fn add_profile_pages(&mut self, item: &LibraryItem, snap: &SharedState) {
        let cols = if snap.device.cols > 0 { snap.device.cols } else { 5 };
        match marketplace::profile_pages(item, cols) {
            Ok((pages, folders)) => {
                let mut cfg = snap.config.clone();
                let first_new = cfg.pages.len();
                let count = pages.len();
                for (i, mut page) in pages.into_iter().enumerate() {
                    page.name = if count == 1 {
                        item.name.clone()
                    } else {
                        format!("{} {}", item.name, i + 1)
                    };
                    if cfg.pages.iter().any(|p| p.id.eq_ignore_ascii_case(&page.id)) {
                        page.id = format!("{}-{}", page.id, cfg.pages.len() + 1);
                    }
                    cfg.pages.push(page);
                }
                for folder in folders {
                    if !cfg.folders.iter().any(|f| f.id.eq_ignore_ascii_case(&folder.id)) {
                        cfg.folders.push(folder);
                    }
                }
                self.push_config(cfg);
                let _ = self.tx.send(EngineCmd::SelectPage(first_new));
                self.set_toast(format!(
                    "Added {count} page{} from {}",
                    if count == 1 { "" } else { "s" },
                    item.name
                ));
            }
            Err(e) => self.set_toast(e),
        }
    }

    pub(super) fn ui_marketplace_panel(&mut self, ui: &mut egui::Ui, snap: &SharedState) {
        let ctx = ui.ctx().clone();

        // Preview helper: FASTDECK_TAB=installed opens the Installed tab once.
        let env_id = egui::Id::new("plugins_tab_env_applied");
        if !ui.data(|d| d.get_temp::<bool>(env_id)).unwrap_or(false) {
            ui.data_mut(|d| d.insert_temp(env_id, true));
            if std::env::var("FASTDECK_TAB").is_ok_and(|v| v.eq_ignore_ascii_case("installed")) {
                self.plugins_tab = 1;
            }
        }

        // Header: title + subtitle on the left, library search on the right.
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                page_title(ui, "Plugins");
                ui.label(
                    RichText::new(
                        "Extend FastDeck with icon packs, profiles and plugins from the Elgato Marketplace.",
                    )
                    .size(15.0)
                    .color(Theme::TEXT_SECONDARY),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    search_field(ui, &mut self.plugin_query, "Search library…", 300.0);
                });
            });
        });
        ui.add_space(18.0);

        let installed = self.market.items.len();
        plugin_tabs(ui, &mut self.plugins_tab, installed);
        ui.add_space(14.0);

        let items = self.market.items.clone();
        let query = self.plugin_query.trim().to_lowercase();
        let matches_query =
            |i: &LibraryItem| query.is_empty() || i.name.to_lowercase().contains(&query);

        let mut act: Option<Act> = None;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(4.0);
                if self.plugins_tab == 0 {
                    if market_banner(ui, self.logo_tex.as_ref()) {
                        act = Some(Act::OpenMarket);
                    }
                    ui.add_space(28.0);

                    let full_w = ui.available_width();
                    let left_w = 210.0_f32;
                    let gap = 30.0_f32;
                    let right_w = (full_w - left_w - gap).max(200.0);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.allocate_ui_with_layout(
                            vec2(left_w, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(left_w);
                                self.ui_categories(ui, &items, left_w);
                            },
                        );
                        ui.add_space(gap);
                        ui.allocate_ui_with_layout(
                            vec2(right_w, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(right_w);
                                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                                let title = match self.plugin_category {
                                    None => "Your library",
                                    Some(k) => k.label(),
                                };
                                library_header(ui, title, &mut act);
                                ui.add_space(8.0);
                                let shown: Vec<&LibraryItem> = items
                                    .iter()
                                    .filter(|i| self.plugin_category.is_none_or(|k| i.kind == k))
                                    .filter(|i| matches_query(i))
                                    .collect();
                                if items.is_empty() {
                                    empty_library_card(ui, &mut act);
                                } else if shown.is_empty() {
                                    no_matches_card(ui, &query);
                                } else {
                                    self.ui_item_grid(ui, &ctx, &shown, &mut act);
                                }
                            },
                        );
                    });
                } else {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    library_header(ui, &format!("All items ({installed})"), &mut act);
                    ui.add_space(8.0);
                    let mut shown: Vec<&LibraryItem> = Vec::new();
                    for kind in ItemKind::ALL {
                        shown.extend(items.iter().filter(|i| i.kind == kind && matches_query(i)));
                    }
                    if items.is_empty() {
                        empty_library_card(ui, &mut act);
                    } else if shown.is_empty() {
                        no_matches_card(ui, &query);
                    } else {
                        self.ui_installed_list(ui, &ctx, &shown, &mut act);
                    }
                }
                ui.add_space(12.0);
            });

        match act {
            Some(Act::Remove(item)) => match marketplace::remove_item(&item.id, item.kind) {
                Ok(()) => {
                    self.market.items.retain(|i| !(i.id == item.id && i.kind == item.kind));
                    self.market.checked = None;
                    self.set_toast(format!("Removed {}", item.name));
                }
                Err(e) => self.set_toast(e),
            },
            Some(Act::AddPages(item)) => self.add_profile_pages(&item, snap),
            Some(Act::Browse(id)) => {
                self.market.picker_pack = id;
                self.market.picker_open = true;
            }
            Some(Act::OpenFolder(path)) => open_shell(&path.to_string_lossy()),
            Some(Act::OpenMarket) => {
                if let Err(e) = marketplace::launch_window() {
                    self.set_toast(e);
                }
            }
            Some(Act::InstallFile) => {
                if let Some(path) = pick_package_file() {
                    match marketplace::install_file(Path::new(&path)) {
                        Ok(_) => self.market.checked = None,
                        Err(e) => self.set_toast(e),
                    }
                }
            }
            None => {}
        }
    }

    /// Category filter list on the left of the Marketplace tab.
    fn ui_categories(&mut self, ui: &mut egui::Ui, items: &[LibraryItem], width: f32) {
        section_heading(ui, "Categories");
        ui.add_space(10.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        let cats: [(Option<ItemKind>, Icon, &str); 5] = [
            (None, Icon::Grid, "All"),
            (Some(ItemKind::IconPack), kind_icon(ItemKind::IconPack), ItemKind::IconPack.label()),
            (Some(ItemKind::Profile), kind_icon(ItemKind::Profile), ItemKind::Profile.label()),
            (Some(ItemKind::Plugin), kind_icon(ItemKind::Plugin), ItemKind::Plugin.label()),
            (Some(ItemKind::Other), kind_icon(ItemKind::Other), ItemKind::Other.label()),
        ];
        for (kind, icon, label) in cats {
            let count = items.iter().filter(|i| kind.is_none_or(|k| i.kind == k)).count();
            let (rect, resp) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
            let selected = self.plugin_category == kind;
            if ui.is_rect_visible(rect) {
                let painter = ui.painter();
                if selected {
                    painter.rect_filled(rect, CornerRadius::same(8), Theme::ACCENT_SOFT);
                } else if resp.hovered() {
                    painter.rect_filled(rect, CornerRadius::same(8), Theme::BG_HOVER);
                }
                let fg = if selected { Theme::ACCENT_TEXT } else { Theme::TEXT_SECONDARY };
                draw_icon(
                    painter,
                    Rect::from_center_size(pos2(rect.left() + 21.0, rect.center().y), Vec2::splat(18.0)),
                    icon,
                    fg,
                    1.5,
                );
                let font = if selected { semibold(14.5) } else { FontId::proportional(14.5) };
                let galley = painter.layout_no_wrap(label.to_string(), font, Theme::TEXT_PRIMARY);
                painter.galley(
                    pos2(rect.left() + 44.0, rect.center().y - galley.size().y * 0.5),
                    galley,
                    Theme::TEXT_PRIMARY,
                );
                if count > 0 {
                    painter.text(
                        pos2(rect.right() - 12.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        count.to_string(),
                        FontId::proportional(12.5),
                        if selected { Theme::ACCENT_TEXT } else { Theme::TEXT_MUTED },
                    );
                }
            }
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.plugin_category = kind;
            }
        }
    }

    /// Responsive grid of library item cards.
    fn ui_item_grid(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        shown: &[&LibraryItem],
        act: &mut Option<Act>,
    ) {
        let w = ui.available_width();
        let gap = 16.0_f32;
        let min_card = 196.0_f32;
        let cols = (((w + gap) / (min_card + gap)).floor() as usize).clamp(1, 6);
        let card_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let card_h = 226.0_f32;
        for row in shown.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for item in row {
                    let (rect, _) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::hover());
                    if ui.is_rect_visible(rect) {
                        self.ui_item_card(ui, ctx, rect, item, act);
                    }
                }
            });
            ui.add_space(gap - ui.spacing().item_spacing.y);
        }
    }

    fn ui_item_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        rect: Rect,
        item: &LibraryItem,
        act: &mut Option<Act>,
    ) {
        let hovered = ui.rect_contains_pointer(rect);
        ui.painter().rect_filled(rect, CornerRadius::same(12), Theme::BG_SURFACE);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(12),
            Stroke::new(1.0_f32, if hovered { Theme::BORDER_CONTROL } else { Theme::BORDER_SUBTLE }),
            StrokeKind::Inside,
        );
        let inner = rect.shrink(18.0);

        let thumb = Rect::from_min_size(inner.min, Vec2::splat(52.0));
        self.draw_thumb(ui, ctx, thumb, item, 12);

        // Folder / remove shortcuts in the top-right corner.
        let tr = Rect::from_min_max(
            pos2(inner.right() - 60.0, inner.top() - 4.0),
            pos2(inner.right() + 4.0, inner.top() + 24.0),
        );
        let mut corner = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(tr)
                .layout(Layout::right_to_left(Align::Min)),
        );
        corner.spacing_mut().item_spacing.x = 2.0;
        if icon_button(&mut corner, Icon::Trash, vec2(28.0, 28.0), 14.0, false, true)
            .on_hover_text("Remove from FastDeck")
            .clicked()
        {
            *act = Some(Act::Remove(item.clone()));
        }
        if self.has_main_action(item)
            && icon_button(&mut corner, Icon::Folder, vec2(28.0, 28.0), 15.0, false, false)
                .on_hover_text("Open folder")
                .clicked()
        {
            *act = Some(Act::OpenFolder(item.path.clone()));
        }

        // Name, summary and metadata.
        let text_rect = Rect::from_min_max(
            pos2(inner.left(), thumb.bottom() + 14.0),
            pos2(inner.right(), inner.bottom() - 44.0),
        );
        let mut text = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        text.spacing_mut().item_spacing.y = 3.0;
        text.add(egui::Label::new(bold_text(&item.name, 15.5)).truncate());
        let summary = self.item_summary(item);
        text.add(
            egui::Label::new(RichText::new(summary).size(13.0).color(Theme::TEXT_SECONDARY)).truncate(),
        );
        let meta = item_meta(item);
        if !meta.is_empty() {
            text.add(
                egui::Label::new(RichText::new(meta).size(12.0).color(Theme::TEXT_MUTED)).truncate(),
            );
        }

        // Main action pinned to the bottom of the card.
        let brect = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 36.0), inner.max);
        let mut bottom = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(brect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let size = vec2(brect.width(), 36.0);
        self.item_action(&mut bottom, item, size, true, act);
    }

    /// The main action for an item: solid violet in cards, soft violet in rows.
    fn item_action(
        &mut self,
        ui: &mut egui::Ui,
        item: &LibraryItem,
        size: Vec2,
        solid: bool,
        act: &mut Option<Act>,
    ) {
        let button = |ui: &mut egui::Ui, label: &str| {
            if solid {
                primary_button(ui, None, label, size)
            } else {
                soft_button(ui, label, size)
            }
        };
        match item.kind {
            ItemKind::IconPack => {
                let (icons, _) = self.pack_icons(item);
                if icons.is_empty() {
                    if secondary_button(ui, Some(Icon::Folder), "Open folder", size)
                        .on_hover_text("This pack has no icons FastDeck can use yet")
                        .clicked()
                    {
                        *act = Some(Act::OpenFolder(item.path.clone()));
                    }
                } else if button(ui, "Browse icons").clicked() {
                    *act = Some(Act::Browse(item.id.clone()));
                }
            }
            ItemKind::Profile => {
                if button(ui, "Add pages")
                    .on_hover_text("Convert this profile into FastDeck pages")
                    .clicked()
                {
                    *act = Some(Act::AddPages(item.clone()));
                }
            }
            ItemKind::Plugin => {
                let n = marketplace::plugin_actions(item).len();
                installed_chip(ui, size).on_hover_text(format!(
                    "{n} action{} · runs once FastDeck supports Stream Deck plugins",
                    if n == 1 { "" } else { "s" }
                ));
            }
            ItemKind::Other => {
                if secondary_button(ui, Some(Icon::Folder), "Open folder", size).clicked() {
                    *act = Some(Act::OpenFolder(item.path.clone()));
                }
            }
        }
    }

    /// Installed tab: one white card holding a row per library item.
    fn ui_installed_list(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        shown: &[&LibraryItem],
        act: &mut Option<Act>,
    ) {
        card_frame()
            .inner_margin(Margin::symmetric(18, 4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                let w = ui.available_width();
                for (i, item) in shown.iter().enumerate() {
                    ui.allocate_ui_with_layout(
                        vec2(w, 70.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_min_height(70.0);
                            let (thumb, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                            self.draw_thumb(ui, ctx, thumb, item, 10);
                            ui.add_space(14.0);
                            let text_w = (ui.available_width() - 260.0).max(120.0);
                            ui.allocate_ui_with_layout(
                                vec2(text_w, 44.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.add(egui::Label::new(bold_text(&item.name, 15.0)).truncate());
                                    let summary = self.item_summary(item);
                                    let meta = item_meta(item);
                                    let line = if meta.is_empty() {
                                        summary
                                    } else {
                                        format!("{summary} · {meta}")
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(line).size(13.0).color(Theme::TEXT_SECONDARY),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if icon_button(ui, Icon::Trash, vec2(32.0, 32.0), 15.0, false, true)
                                    .on_hover_text("Remove from FastDeck")
                                    .clicked()
                                {
                                    *act = Some(Act::Remove((*item).clone()));
                                }
                                if icon_button(ui, Icon::Folder, vec2(32.0, 32.0), 16.0, false, false)
                                    .on_hover_text("Open folder")
                                    .clicked()
                                {
                                    *act = Some(Act::OpenFolder(item.path.clone()));
                                }
                                ui.add_space(4.0);
                                if self.has_main_action(item) {
                                    self.item_action(ui, item, vec2(124.0, 34.0), false, act);
                                }
                            });
                        },
                    );
                    if i + 1 < shown.len() {
                        let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
                        ui.painter().line_segment(
                            [pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)],
                            Stroke::new(1.0_f32, Theme::BORDER_SUBTLE),
                        );
                    }
                }
            });
    }

    /// Item thumbnail in a rounded tile, or the kind icon on a soft violet tile.
    fn draw_thumb(&mut self, ui: &egui::Ui, ctx: &egui::Context, rect: Rect, item: &LibraryItem, radius: u8) {
        let tex = item.icon.clone().and_then(|p| self.market_thumb(ctx, &p));
        if let Some(tex) = tex {
            ui.painter().rect_filled(rect, CornerRadius::same(radius), Theme::BG_CHIP);
            egui::Image::from_texture((tex.id(), rect.size()))
                .corner_radius(radius)
                .paint_at(ui, rect);
        } else {
            ui.painter().rect_filled(rect, CornerRadius::same(radius), Theme::ACCENT_SOFT);
            draw_icon(
                ui.painter(),
                Rect::from_center_size(rect.center(), rect.size() * 0.46),
                kind_icon(item.kind),
                Theme::ACCENT_TEXT,
                1.7,
            );
        }
    }

    /// True when the item has an action besides opening its folder.
    fn has_main_action(&mut self, item: &LibraryItem) -> bool {
        match item.kind {
            ItemKind::IconPack => !self.pack_icons(item).0.is_empty(),
            ItemKind::Profile | ItemKind::Plugin => true,
            ItemKind::Other => false,
        }
    }

    /// Short, factual description of an item ("Icon pack · 120 icons").
    fn item_summary(&mut self, item: &LibraryItem) -> String {
        match item.kind {
            ItemKind::IconPack => {
                let (icons, unsupported) = self.pack_icons(item);
                let mut s = format!("Icon pack · {} icons", icons.len());
                if unsupported > 0 {
                    s.push_str(&format!(" · {unsupported} SVG not supported"));
                }
                s
            }
            ItemKind::Profile => "Profile · adds as pages".to_string(),
            ItemKind::Plugin => {
                let n = marketplace::plugin_actions(item).len();
                format!("Plugin · {n} action{}", if n == 1 { "" } else { "s" })
            }
            ItemKind::Other => "Downloaded package".to_string(),
        }
    }

    pub(super) fn ui_icon_picker(&mut self, ctx: &egui::Context) {
        if !self.market.picker_open {
            return;
        }
        let packs: Vec<LibraryItem> = self
            .market
            .items
            .iter()
            .filter(|i| i.kind == ItemKind::IconPack)
            .cloned()
            .collect();
        if !packs.iter().any(|p| p.id == self.market.picker_pack) {
            self.market.picker_pack = packs.first().map(|p| p.id.clone()).unwrap_or_default();
        }
        let mut open = true;
        let mut chosen: Option<PathBuf> = None;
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
        egui::Window::new("Icon packs")
            .title_bar(false)
            .frame(frame)
            .collapsible(false)
            .resizable(true)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .default_size(vec2(580.0, 500.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text("Icon packs", 18.0));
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
                if packs.is_empty() {
                    ui.label(
                        RichText::new("No icon packs installed yet.")
                            .size(13.5)
                            .color(Theme::TEXT_SECONDARY),
                    );
                    ui.add_space(10.0);
                    if primary_button(ui, Some(Icon::Store), "Open Marketplace", vec2(180.0, 36.0)).clicked() {
                        if let Err(e) = marketplace::launch_window() {
                            self.set_toast(e);
                        }
                    }
                    return;
                }
                let current = packs
                    .iter()
                    .find(|p| p.id == self.market.picker_pack)
                    .cloned()
                    .unwrap_or_else(|| packs[0].clone());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    egui::ComboBox::from_id_salt("icon_pack_select")
                        .selected_text(&current.name)
                        .width(210.0)
                        .height(300.0)
                        .show_ui(ui, |ui| {
                            for pack in &packs {
                                ui.selectable_value(
                                    &mut self.market.picker_pack,
                                    pack.id.clone(),
                                    &pack.name,
                                );
                            }
                        });
                    let w = ui.available_width();
                    search_field(ui, &mut self.market.picker_query, "Search icons…", w);
                });
                let (icons, unsupported) = self.pack_icons(&current);
                let query = self.market.picker_query.trim().to_lowercase();
                let shown: Vec<&marketplace::PackIcon> = icons
                    .iter()
                    .filter(|i| {
                        query.is_empty()
                            || i.name.to_lowercase().contains(&query)
                            || i.tags.iter().any(|t| t.to_lowercase().contains(&query))
                    })
                    .collect();
                ui.add_space(6.0);
                ui.label(
                    RichText::new(if unsupported > 0 {
                        format!(
                            "{} icons · {unsupported} SVG icons can't be used yet · click one, then Save to deck",
                            shown.len()
                        )
                    } else {
                        format!("{} icons · click one, then Save to deck", shown.len())
                    })
                    .size(12.0)
                    .color(Theme::TEXT_MUTED),
                );
                ui.add_space(8.0);
                let cell = 64.0_f32;
                let gap = 8.0_f32;
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let per_row = ((ui.available_width() + gap) / (cell + gap)).floor().max(1.0) as usize;
                    for row in shown.chunks(per_row) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for icon in row {
                                let (rect, resp) =
                                    ui.allocate_exact_size(vec2(cell, cell), Sense::click());
                                if ui.is_rect_visible(rect) {
                                    let selected = self.draft.image_path
                                        == icon.path.to_string_lossy();
                                    let fill = if selected || resp.hovered() {
                                        Theme::ACCENT_SOFT
                                    } else {
                                        Theme::BG_CHIP
                                    };
                                    ui.painter().rect_filled(rect, CornerRadius::same(10), fill);
                                    let border = if selected {
                                        Stroke::new(1.5_f32, Theme::ACCENT)
                                    } else if resp.hovered() {
                                        Stroke::new(1.0_f32, Theme::ACCENT_BORDER)
                                    } else {
                                        Stroke::new(1.0_f32, Theme::BORDER_SUBTLE)
                                    };
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(10),
                                        border,
                                        StrokeKind::Inside,
                                    );
                                    if let Some(tex) = self.market_thumb(ctx, &icon.path) {
                                        egui::Image::from_texture((tex.id(), Vec2::splat(cell - 16.0)))
                                            .corner_radius(6)
                                            .paint_at(ui, rect.shrink(8.0));
                                    }
                                }
                                if resp
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(&icon.name)
                                    .clicked()
                                {
                                    chosen = Some(icon.path.clone());
                                }
                            }
                        });
                        ui.add_space(gap - ui.spacing().item_spacing.y);
                    }
                });
            });
        if let Some(path) = chosen {
            self.draft.image_path = path.to_string_lossy().into_owned();
            self.set_toast("Icon selected. Press Save to deck to apply it.");
        }
        self.market.picker_open = open;
    }
}

enum Act {
    Remove(LibraryItem),
    AddPages(LibraryItem),
    Browse(String),
    OpenFolder(PathBuf),
    OpenMarket,
    InstallFile,
}

fn kind_icon(kind: ItemKind) -> Icon {
    match kind {
        ItemKind::IconPack => Icon::Palette,
        ItemKind::Profile => Icon::Page,
        ItemKind::Plugin => Icon::Puzzle,
        ItemKind::Other => Icon::Folder,
    }
}

/// "v1.2 · Author" (empty when the package has neither).
fn item_meta(item: &LibraryItem) -> String {
    [
        (!item.version.is_empty()).then(|| format!("v{}", item.version)),
        (!item.author.is_empty()).then(|| item.author.clone()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

/// Rounded white search box with a leading magnifier.
fn search_field(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    Frame::new()
        .fill(Theme::BG_SURFACE)
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::new(1.0_f32, Theme::BORDER_CONTROL))
        .inner_margin(Margin { left: 14, right: 12, top: 10, bottom: 10 })
        .show(ui, |ui| {
            ui.set_width(width - 26.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                draw_icon(ui.painter(), r, Icon::Search, Theme::TEXT_SECONDARY, 1.6);
                ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text(RichText::new(hint).color(Theme::TEXT_MUTED))
                        .frame(false)
                        .font(FontId::proportional(14.5))
                        .desired_width(ui.available_width()),
                )
            })
            .inner
        })
        .inner
}

/// Tab strip like `tab_strip`, with a violet count badge on the Installed tab.
fn plugin_tabs(ui: &mut egui::Ui, selected: &mut usize, installed: usize) {
    let tabs = [
        (Icon::Store, "Marketplace", None),
        (Icon::Layers, "Installed", Some(installed)),
    ];
    let start = ui.cursor().min;
    let full_w = ui.available_width();
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (i, (icon, label, count)) in tabs.into_iter().enumerate() {
            let galley = ui.painter().layout_no_wrap(
                label.to_string(),
                FontId::proportional(14.0),
                Theme::TEXT_PRIMARY,
            );
            let badge_galley = count
                .filter(|n| *n > 0)
                .map(|n| ui.painter().layout_no_wrap(n.to_string(), semibold(11.5), Color32::WHITE));
            let badge_w = badge_galley.as_ref().map_or(0.0, |g| (g.size().x + 12.0).max(20.0));
            let extra = if badge_w > 0.0 { 8.0 + badge_w } else { 0.0 };
            let w = 18.0 + 24.0 + galley.size().x + extra + 18.0;
            let (rect, resp) = ui.allocate_exact_size(vec2(w, 38.0), Sense::click());
            let active = *selected == i;
            if ui.is_rect_visible(rect) {
                let painter = ui.painter();
                if active {
                    painter.rect_filled(rect, CornerRadius::same(9), Theme::ACCENT_SOFT);
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(9),
                        Stroke::new(1.0_f32, Theme::ACCENT_BORDER),
                        StrokeKind::Inside,
                    );
                } else if resp.hovered() {
                    painter.rect_filled(rect, CornerRadius::same(9), Theme::BG_HOVER);
                }
                let fg = if active {
                    Theme::ACCENT_TEXT
                } else if resp.hovered() {
                    Theme::TEXT_PRIMARY
                } else {
                    Theme::TEXT_SECONDARY
                };
                let x0 = rect.left() + 18.0;
                draw_icon(
                    painter,
                    Rect::from_center_size(pos2(x0 + 8.0, rect.center().y), Vec2::splat(17.0)),
                    icon,
                    fg,
                    1.5,
                );
                let text_w = galley.size().x;
                painter.galley(pos2(x0 + 24.0, rect.center().y - galley.size().y * 0.5), galley, fg);
                if let Some(g) = badge_galley {
                    let b = Rect::from_min_size(
                        pos2(x0 + 24.0 + text_w + 8.0, rect.center().y - 10.0),
                        vec2(badge_w, 20.0),
                    );
                    painter.rect_filled(b, CornerRadius::same(10), Theme::ACCENT);
                    painter.galley(b.center() - g.size() * 0.5, g, Color32::WHITE);
                }
            }
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !active {
                *selected = i;
            }
        }
    });
    let y = row.response.rect.bottom() + 3.0;
    ui.painter().line_segment(
        [pos2(start.x, y), pos2(start.x + full_w, y)],
        Stroke::new(1.0_f32, Theme::BORDER_SUBTLE),
    );
    ui.add_space(8.0);
}

/// Featured banner for the Elgato Marketplace. Returns true when "Open
/// Marketplace" was clicked.
fn market_banner(ui: &mut egui::Ui, logo: Option<&TextureHandle>) -> bool {
    let w = ui.available_width();
    let h = 140.0_f32;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let painter = ui.painter_at(rect);

    // Deep indigo -> violet horizontal gradient.
    let left = Color32::from_rgb(46, 42, 84);
    let right = Color32::from_rgb(68, 56, 132);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), left);
    mesh.colored_vertex(rect.right_top(), right);
    mesh.colored_vertex(rect.right_bottom(), right);
    mesh.colored_vertex(rect.left_bottom(), left);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);

    // Soft wave decoration rising toward the right edge.
    let waves = [
        (0.55_f32, 1.05_f32, 0.6_f32, Color32::from_rgba_unmultiplied(104, 82, 208, 80)),
        (0.64, 0.74, 2.2, Color32::from_rgba_unmultiplied(116, 92, 224, 90)),
        (0.76, 0.44, 4.0, Color32::from_rgba_unmultiplied(128, 102, 236, 70)),
    ];
    for (start, height, phase, color) in waves {
        let x0 = rect.left() + w * start;
        let mut m = egui::Mesh::default();
        let n = 60u32;
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        let deep = Color32::from_rgba_unmultiplied(r, g, b, (a as f32 * 1.25).min(255.0) as u8);
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let x = egui::lerp(x0..=rect.right(), t);
            let rise = (t * std::f32::consts::FRAC_PI_2).sin().powf(1.6) * h * height;
            let wobble = (t * 5.0 + phase).sin() * 9.0 * t;
            let y = (rect.bottom() - rise + wobble).clamp(rect.top(), rect.bottom());
            m.colored_vertex(pos2(x, y), color);
            m.colored_vertex(pos2(x, rect.bottom()), deep);
            if i > 0 {
                let k = i * 2;
                m.add_triangle(k - 2, k - 1, k);
                m.add_triangle(k - 1, k + 1, k);
            }
        }
        painter.add(m);
    }
    mask_corners(&painter, rect, 14.0, Theme::BG_WINDOW);

    // Icon tile.
    let tile = Rect::from_center_size(pos2(rect.left() + 32.0 + 44.0, rect.center().y), Vec2::splat(88.0));
    painter.rect_filled(tile, CornerRadius::same(18), Color32::from_rgb(26, 25, 36));
    painter.rect_stroke(
        tile,
        CornerRadius::same(18),
        Stroke::new(1.0_f32, Color32::from_white_alpha(22)),
        StrokeKind::Inside,
    );
    if let Some(logo) = logo {
        egui::Image::from_texture((logo.id(), Vec2::splat(56.0)))
            .corner_radius(12)
            .paint_at(ui, Rect::from_center_size(tile.center(), Vec2::splat(56.0)));
    } else {
        draw_icon(&painter, tile.shrink(24.0), Icon::Store, Color32::WHITE, 2.0);
    }

    // Open Marketplace button on the right.
    let btn = Rect::from_min_size(
        pos2(rect.right() - 32.0 - 168.0, rect.center().y - 23.0),
        vec2(168.0, 46.0),
    );
    let resp = ui
        .interact(btn, ui.id().with("open_marketplace_btn"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Opens the Elgato Marketplace in its own window");
    let fill = if resp.is_pointer_button_down_on() {
        Color32::from_rgb(232, 228, 248)
    } else if resp.hovered() {
        Color32::from_rgb(244, 241, 255)
    } else {
        Color32::WHITE
    };
    painter.rect_filled(btn, CornerRadius::same(10), fill);
    painter.text(
        btn.center(),
        egui::Align2::CENTER_CENTER,
        "Open Marketplace",
        semibold(15.0),
        Theme::TEXT_PRIMARY,
    );

    // Title, badge and description.
    let tx = tile.right() + 26.0;
    let wrap = (btn.left() - 28.0 - tx).max(120.0);
    let title = painter.layout_no_wrap("Elgato Marketplace".into(), semibold(25.0), Color32::WHITE);
    let title_size = title.size();
    let desc_color = Color32::from_rgb(214, 210, 238);
    let desc = painter.layout(
        "Sign in with your Elgato account and get icon packs, profiles and plugins. \
         Press Open in Stream Deck and they install straight into FastDeck."
            .into(),
        FontId::proportional(14.5),
        desc_color,
        wrap,
    );
    let block_h = title_size.y + 8.0 + desc.size().y;
    let ty = rect.center().y - block_h * 0.5;
    painter.galley(pos2(tx, ty), title, Color32::WHITE);
    let badge_fg = Color32::from_rgb(230, 224, 255);
    let bg = painter.layout_no_wrap("Sign in with Elgato".into(), FontId::proportional(12.5), badge_fg);
    let brect = Rect::from_min_size(
        pos2(tx + title_size.x + 14.0, ty + title_size.y * 0.5 - 12.0),
        vec2(bg.size().x + 20.0, 24.0),
    );
    if brect.right() < btn.left() - 12.0 {
        painter.rect_filled(brect, CornerRadius::same(7), Color32::from_rgba_unmultiplied(140, 124, 240, 70));
        painter.rect_stroke(
            brect,
            CornerRadius::same(7),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(170, 150, 255, 50)),
            StrokeKind::Inside,
        );
        painter.galley(brect.center() - bg.size() * 0.5, bg, badge_fg);
    }
    painter.galley(pos2(tx, ty + title_size.y + 8.0), desc, desc_color);

    resp.clicked()
}

/// Paint the four corners outside a rounded rect with `color`, so shapes drawn
/// edge-to-edge inside `rect` appear clipped to rounded corners.
fn mask_corners(painter: &egui::Painter, rect: Rect, r: f32, color: Color32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let corners = [
        (rect.left_top(), rect.left_top() + vec2(r, r), PI),
        (rect.right_top(), rect.right_top() + vec2(-r, r), PI + FRAC_PI_2),
        (rect.right_bottom(), rect.right_bottom() + vec2(-r, -r), 0.0),
        (rect.left_bottom(), rect.left_bottom() + vec2(r, -r), FRAC_PI_2),
    ];
    for (corner, center, a0) in corners {
        let mut m = egui::Mesh::default();
        m.colored_vertex(corner, color);
        let n = 10u32;
        for i in 0..=n {
            let a = a0 + FRAC_PI_2 * i as f32 / n as f32;
            m.colored_vertex(center + vec2(a.cos(), a.sin()) * r, color);
            if i > 0 {
                m.add_triangle(0, i, i + 1);
            }
        }
        painter.add(m);
    }
}

/// Section heading with an "Install from file…" link on the right.
fn library_header(ui: &mut egui::Ui, title: &str, act: &mut Option<Act>) {
    ui.horizontal(|ui| {
        section_heading(ui, title);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let galley = ui
                .painter()
                .layout_no_wrap("Install from file…".into(), semibold(14.0), Theme::ACCENT_TEXT);
            let size = vec2(galley.size().x + 24.0, 26.0);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            let color = if resp.hovered() { Theme::ACCENT_HOVER } else { Theme::ACCENT_TEXT };
            draw_icon(
                ui.painter(),
                Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(15.0)),
                Icon::Upload,
                color,
                1.7,
            );
            let gpos = pos2(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5);
            let gw = galley.size().x;
            ui.painter().galley(gpos, galley, color);
            if resp.hovered() {
                let y = rect.center().y + 9.0;
                ui.painter().line_segment(
                    [pos2(gpos.x, y), pos2(gpos.x + gw, y)],
                    Stroke::new(1.0_f32, color),
                );
            }
            if resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(".streamDeckIconPack, .streamDeckProfile, .streamDeckPlugin or .zip")
                .clicked()
            {
                *act = Some(Act::InstallFile);
            }
        });
    });
}

/// Empty library: explain how the Marketplace hand-off works.
fn empty_library_card(ui: &mut egui::Ui, act: &mut Option<Act>) {
    card_frame().inner_margin(Margin::same(28)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            let (tile, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
            ui.painter().rect_filled(tile, CornerRadius::same(14), Theme::ACCENT_SOFT);
            draw_icon(ui.painter(), tile.shrink(15.0), Icon::Store, Theme::ACCENT, 1.8);
            ui.add_space(10.0);
            ui.label(bold_text("Your library is empty", 17.0));
            ui.add_space(2.0);
            ui.label(
                RichText::new(
                    "Icon packs, profiles and plugins you get from the Elgato Marketplace show up here.",
                )
                .size(13.5)
                .color(Theme::TEXT_SECONDARY),
            );
        });
        ui.add_space(18.0);
        let steps = [
            "Open the Marketplace and sign in with your Elgato account.",
            "Get an item, then press Open in Stream Deck.",
            "It installs into FastDeck instead of the official app.",
        ];
        let block_w = 430.0_f32.min(ui.available_width());
        ui.horizontal(|ui| {
            ui.add_space(((ui.available_width() - block_w) * 0.5).max(0.0));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                for (i, step) in steps.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        let (c, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                        ui.painter().circle_filled(c.center(), 12.0, Theme::ACCENT_SOFT);
                        ui.painter().text(
                            c.center(),
                            egui::Align2::CENTER_CENTER,
                            (i + 1).to_string(),
                            semibold(12.5),
                            Theme::ACCENT_TEXT,
                        );
                        ui.label(RichText::new(*step).size(13.5).color(Theme::TEXT_PRIMARY));
                    });
                }
            });
        });
        ui.add_space(20.0);
        let bw = 184.0 + 12.0 + 176.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.add_space(((ui.available_width() - bw) * 0.5).max(0.0));
            if primary_button(ui, Some(Icon::Store), "Open Marketplace", vec2(184.0, 38.0)).clicked() {
                *act = Some(Act::OpenMarket);
            }
            if secondary_button(ui, Some(Icon::Upload), "Install from file…", vec2(176.0, 38.0))
                .on_hover_text(".streamDeckIconPack, .streamDeckProfile, .streamDeckPlugin or .zip")
                .clicked()
            {
                *act = Some(Act::InstallFile);
            }
        });
    });
}

fn no_matches_card(ui: &mut egui::Ui, query: &str) {
    card_frame().inner_margin(Margin::same(24)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.label(bold_text("Nothing here", 15.5));
            let text = if query.is_empty() {
                "No installed items in this category yet.".to_string()
            } else {
                format!("No installed items match \u{201c}{query}\u{201d}.")
            };
            ui.label(RichText::new(text).size(13.5).color(Theme::TEXT_SECONDARY));
        });
    });
}

/// Soft violet button ("Add pages" in list rows).
fn soft_button(ui: &mut egui::Ui, label: &str, min_size: Vec2) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), semibold(13.5), Theme::ACCENT_TEXT);
    let w = (galley.size().x + 28.0).max(min_size.x);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, min_size.y.max(30.0)), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if resp.is_pointer_button_down_on() {
            Color32::from_rgb(218, 208, 250)
        } else if resp.hovered() {
            Color32::from_rgb(227, 219, 252)
        } else {
            Theme::ACCENT_SOFT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
        ui.painter().galley(rect.center() - galley.size() * 0.5, galley, Theme::ACCENT_TEXT);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Disabled-looking "Installed" chip with a check mark (plugins can't run yet).
fn installed_chip(ui: &mut egui::Ui, size: Vec2) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap("Installed".into(), FontId::proportional(13.5), Theme::TEXT_SECONDARY);
    let content_w = 20.0 + galley.size().x;
    let w = (content_w + 28.0).max(size.x);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, size.y.max(30.0)), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(9), Theme::BG_CHIP);
        p.rect_stroke(
            rect,
            CornerRadius::same(9),
            Stroke::new(1.0_f32, Theme::BORDER_SUBTLE),
            StrokeKind::Inside,
        );
        let x0 = rect.center().x - content_w * 0.5;
        draw_icon(
            p,
            Rect::from_center_size(pos2(x0 + 7.0, rect.center().y), Vec2::splat(14.0)),
            Icon::Check,
            Theme::TEXT_SECONDARY,
            1.8,
        );
        p.galley(pos2(x0 + 20.0, rect.center().y - galley.size().y * 0.5), galley, Theme::TEXT_SECONDARY);
    }
    resp
}
