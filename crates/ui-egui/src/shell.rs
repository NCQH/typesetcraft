//! The window frame around the panes: top bar, rail, side panel, status bar, palette and toasts.

use super::*;

/// Whether the user resized a panel this frame by pointer or by the AccessKit handle.
pub(crate) fn splitter_moved(ui: &Ui, salt: &str) -> bool {
    let handle = ui.scope_id().with_salt(egui::IdSalt::new(salt)).with("__resize");
    ui.ctx().read_response(handle).is_some_and(|response| response.dragged() || response.drag_stopped() || response.double_clicked())
        || ui.input(|input| {
            [egui::accesskit::Action::Increment, egui::accesskit::Action::Decrement, egui::accesskit::Action::SetValue]
                .iter()
                .any(|action| input.has_accesskit_action_request(handle, *action))
        })
}

impl TypesetCraftApp {
    pub(crate) fn show_top_bar(&mut self, ui: &mut Ui) {
        // No rule under the bar: a hairline the width of the window read as a stripe across the
        // background; the bar's colour already sets it apart from the panes below.
        egui::Panel::top("typesetcraft-top").exact_size(theme::size::TOP_BAR).show_separator_line(false).show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                components::brand_mark(ui);
                ui.add_space(theme::spacing::XS);
                ui.menu_button(i18n::t("File"), |ui| {
                    if components::menu_item(ui, i18n::t("Restore unsaved changes…"), self.session.pending_recovery_count() > 0).clicked() {
                        self.confirm(ui.ctx(), Confirmation::RecoverDrafts);
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("History…"), self.session.project().is_some()).clicked() {
                        self.open_history();
                        ui.close();
                    }
                    if components::menu_item_key(ui, i18n::t("Open project…"), &components::chord("O"), true).clicked() {
                        self.show_project_dialog(ui.ctx());
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Open file…"), true).clicked() {
                        self.show_file_dialog(ui.ctx());
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Import project from ZIP…"), true).clicked() {
                        self.import_zip_project(ui.ctx());
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Import file…"), self.session.project().is_some()).clicked() {
                        self.show_import_dialog(ui.ctx());
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Export PDF…"), self.loaded_pdf.is_some()).clicked() {
                        self.export_pdf(ui.ctx());
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Download source (.zip)…"), self.session.project().is_some()).clicked() {
                        self.download_source();
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Version control…"), self.session.project().is_some()).clicked() {
                        self.open_git();
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Check for submission…"), self.session.project().is_some()).clicked() {
                        self.open_preflight();
                        ui.close();
                    }
                    // Opt-in per build; the external toolchain stays the default and there is no fallback.
                    components::checkbox(ui, i18n::t("Compile with retex (experimental)"), &mut self.build_retex);
                    if components::menu_item(ui, i18n::t("Word count"), self.session.active_document().is_some()).clicked() {
                        self.open_word_count();
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("New LaTeX project…"), true).clicked() {
                        self.show_new_project_dialog(ui.ctx(), TemplateKind::Article);
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("New Typst project…"), true).clicked() {
                        self.show_new_project_dialog(ui.ctx(), TemplateKind::TypstNote);
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("New from template…"), true).clicked() {
                        self.template_open = true;
                        self.template_focus = true;
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Open sample"), true).clicked() {
                        self.show_sample(ui.ctx());
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Dashboard"), true).clicked() {
                        self.request_release(ui.ctx(), Release::Dashboard);
                        ui.close();
                    }
                    components::menu_separator(ui);
                    let can_save = self.session.active_document().is_some_and(|document| document.dirty);
                    let any_dirty = self.session.documents().iter().any(|document| document.dirty);
                    if components::menu_item_key(ui, i18n::t("Save"), &components::chord("S"), can_save).clicked() {
                        self.save(ui.ctx(), false);
                        ui.close();
                    }
                    if components::menu_item_key(ui, i18n::t("Save all"), &components::chord("Shift+S"), any_dirty).clicked() {
                        self.save(ui.ctx(), true);
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Compare file with disk"), self.session.active_document().is_some()).clicked() {
                        match self.session.execute("file.compare_disk", &serde_json::json!({})) {
                            Ok(snapshot) => {
                                self.dialogs.open(dialogs::AppDialog::FileComparison {
                                    ours: snapshot["ours"].as_str().unwrap_or_default().to_owned(),
                                    theirs: snapshot["theirs"].as_str().unwrap_or_default().to_owned(),
                                    dirty: snapshot["dirty"] == true,
                                });
                            }
                            Err(error) => self.notify_error(error.to_string()),
                        }
                        ui.close();
                    }
                    let can_reload =
                        self.session.active_document().is_some_and(|document| !document.dirty && !self.session.has_pending_draft(&document.path));
                    if components::menu_item(ui, i18n::t("Reload clean file from disk"), can_reload).clicked() {
                        self.reload_clean_file(ui.ctx());
                        ui.close();
                    }
                    components::menu_separator(ui);
                    if components::menu_item(ui, i18n::t("Quit"), true).clicked() {
                        self.request_release(ui.ctx(), Release::Quit);
                        ui.close();
                    }
                });

                ui.menu_button(i18n::t("Edit"), |ui| {
                    let enabled = self.session.active_document().is_some();
                    if components::menu_item_key(ui, i18n::t("Undo"), &components::chord("Z"), enabled).clicked() {
                        self.undo_redo(ui.ctx(), false);
                        ui.close();
                    }
                    if components::menu_item_key(ui, i18n::t("Redo"), &components::chord("Shift+Z"), enabled).clicked() {
                        self.undo_redo(ui.ctx(), true);
                        ui.close();
                    }
                    if components::menu_item_key(ui, i18n::t("Select all"), &components::chord("A"), enabled).clicked() {
                        self.select_all(ui.ctx());
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Toggle comment"), enabled).clicked() {
                        self.apply_format(format::FormatAction::ToggleComment);
                        ui.close();
                    }
                    components::menu_separator(ui);
                    if components::menu_item_key(ui, i18n::t("Find…"), &components::chord("F"), enabled).clicked() {
                        self.search.open(false);
                        ui.close();
                    }
                    if components::menu_item_key(ui, i18n::t("Find and replace…"), &components::chord("Shift+F"), enabled).clicked() {
                        self.search.open(true);
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Replace in open files…"), enabled).clicked() {
                        self.dialogs.open(dialogs::AppDialog::ReplaceInProject {
                            query: String::new(),
                            replacement: String::new(),
                            regex: false,
                            focus: true,
                        });
                        ui.close();
                    }
                    if components::menu_item_key(ui, i18n::t("Find in project…"), &components::chord("Shift+G"), self.session.project().is_some())
                        .clicked()
                    {
                        self.open_project_search();
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Find in PDF…"), self.loaded_pdf.is_some()).clicked() {
                        self.right_tab = RightTab::Preview;
                        self.pdf.open_search();
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Check spelling…"), enabled).clicked() {
                        self.check_spelling();
                        ui.close();
                    }
                    components::menu_separator(ui);
                    components::menu_check(ui, &mut self.autosave, i18n::t("Autosave"));
                    if components::menu_item(ui, i18n::t("Settings…"), true).clicked() {
                        self.open_settings(ui.ctx(), dialogs::SettingsTab::Editor);
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("AI settings…"), true).clicked() {
                        self.open_settings(ui.ctx(), dialogs::SettingsTab::Ai);
                        ui.close();
                    }
                });

                ui.menu_button(i18n::t("View"), |ui| self.view_menu(ui));

                ui.menu_button(i18n::t("Insert"), |ui| {
                    if !self.is_typst() {
                        let can_cite = self.session.active_document().is_some() && self.session.bibliography().entry_count() > 0;
                        if components::menu_item(ui, i18n::t("Citation…"), can_cite).clicked() {
                            self.cite_open = true;
                            self.cite_query.clear();
                            ui.close();
                        }
                        if components::menu_item(ui, i18n::t("Refresh bibliography"), true).clicked() {
                            self.refresh_bibliography();
                            ui.close();
                        }
                    }
                    if components::menu_item(ui, i18n::t("Import DOI…"), self.session.project().is_some()).clicked() {
                        self.doi_open = true;
                        self.doi_focus = true;
                        self.doi_preview = None;
                        self.doi_error = None;
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Import from Zotero…"), self.session.project().is_some()).clicked() {
                        self.zotero_open = true;
                        self.zotero_focus = true;
                        self.zotero_items.clear();
                        self.zotero_error = None;
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Import bibliography file…"), self.session.project().is_some()).clicked() {
                        self.import_bib_file();
                        ui.close();
                    }
                    if !self.is_typst() {
                        components::menu_separator(ui);
                    }
                    if components::menu_item(ui, i18n::t("Math"), true).clicked() {
                        self.apply_format(format::FormatAction::Math);
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Link"), true).clicked() {
                        self.apply_format(format::FormatAction::Link);
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Cross reference"), true).clicked() {
                        self.apply_format(format::FormatAction::CrossReference);
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Figure"), true).clicked() {
                        self.insert_text_at_cursor(if self.is_typst() { TYPST_FIGURE } else { LATEX_FIGURE });
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Table"), true).clicked() {
                        self.insert_text_at_cursor(if self.is_typst() { TYPST_TABLE } else { LATEX_TABLE });
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Equation"), true).clicked() {
                        self.insert_text_at_cursor(if self.is_typst() { TYPST_EQUATION } else { LATEX_EQUATION });
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Snippets…"), true).clicked() {
                        self.open_snippets();
                        ui.close();
                    }
                    if !self.is_typst() {
                        components::menu_separator(ui);
                        if components::menu_item(ui, i18n::t("Figure designer…"), true).clicked() {
                            match self.session.project().map(|project| project.root().to_path_buf()) {
                                Some(root) => {
                                    self.dialogs
                                        .open(dialogs::AppDialog::FigureDesigner { state: crate::designers::FigureDesigner::default(), root });
                                }
                                None => self.notify_error(i18n::t("Open a project before inserting a figure")),
                            }
                            ui.close();
                        }
                        if components::menu_item(ui, i18n::t("Table designer…"), true).clicked() {
                            self.dialogs.open(dialogs::AppDialog::TableDesigner { state: crate::designers::TableDesigner::default() });
                            ui.close();
                        }
                        if components::menu_item(ui, i18n::t("Equation designer…"), true).clicked() {
                            self.dialogs.open(dialogs::AppDialog::EquationDesigner {
                                state: crate::designers::EquationDesigner::default(),
                                preview: None,
                                preview_enabled: self.build_trusted,
                            });
                            ui.close();
                        }
                        if components::menu_item(ui, i18n::t("Symbol…"), true).clicked() {
                            self.symbol_open = true;
                            self.symbol_focus = true;
                            ui.close();
                        }
                    }
                });

                ui.menu_button(i18n::t("Format"), |ui| {
                    let enabled = self.session.active_document().is_some();
                    ui.add_enabled_ui(enabled, |ui| {
                        if let Some(action) = format_menu(ui) {
                            self.apply_format(action);
                        }
                    });
                });

                ui.menu_button(i18n::t("Help"), |ui| {
                    if components::menu_item(ui, i18n::t("Install compilers…"), true).clicked() {
                        self.open_setup(None);
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("Keyboard shortcuts"), true).clicked() {
                        self.shortcuts_open = true;
                        ui.close();
                    }
                    if components::menu_item(ui, i18n::t("About TypesetCraft"), true).clicked() {
                        self.about_open = true;
                        ui.close();
                    }
                });
                if let Some((title, root)) = self.session.project().map(|project| {
                    let folder = project.root().file_name().and_then(|name| name.to_str()).unwrap_or("Project").to_string();
                    (self.project_title().unwrap_or(folder), project.root().display().to_string())
                }) {
                    // Centred on the window, whatever the menus on either side take. A horizontal
                    // layout does not centre its content, so the button is placed in a box of the
                    // width it took last frame (and the frame repaints once when that changes).
                    let bar = ui.max_rect();
                    let width_id = ui.scope_id().with("project-title-width");
                    let width = ui.data(|data| data.get_temp::<f32>(width_id)).unwrap_or(bar.width() * 0.2);
                    let centre = egui::Rect::from_center_size(bar.center(), vec2(width, bar.height()));
                    let layout = Layout::left_to_right(Align::Center);
                    let project = ui
                        .scope_builder(egui::UiBuilder::new().max_rect(centre).layout(layout), |ui| components::menu_button(ui, &title, None))
                        .inner;
                    if (project.rect.width() - width).abs() > 0.5 {
                        ui.data_mut(|data| data.insert_temp(width_id, project.rect.width()));
                        ui.ctx().request_repaint();
                    }
                    components::menu_for(&project).show(|ui| {
                        ui.label(RichText::new(root).small().weak());
                        components::menu_separator(ui);
                        if components::menu_item(ui, i18n::t("Main document…"), true).clicked() {
                            self.open_main_selector();
                            ui.close();
                        }
                        if components::menu_item(ui, i18n::t("Project history…"), true).clicked() {
                            self.open_history();
                            ui.close();
                        }
                        if components::menu_item(ui, i18n::t("Rename project…"), self.store.is_some()).clicked() {
                            self.open_rename_project(title.clone());
                            ui.close();
                        }
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let layout = crate::components::button_icon(ui, i18n::t("Layout"), crate::components::Kind::Ghost, icons::LAYOUT);
                    crate::components::menu_for(&layout).show(|ui| self.layout_menu(ui));
                    if crate::components::button_icon(ui, i18n::t("History"), crate::components::Kind::Ghost, icons::HISTORY).clicked() {
                        self.open_history();
                    }
                });
            });
        });
    }

    pub(crate) fn show_rail(&mut self, ui: &mut Ui) {
        let tokens = theme::tokens(ui);
        // The rail is the start of the file panel's card: rounded on its outer corners and joined
        // to the panel with no gap, or a card of its own while the panel is hidden.
        let round = theme::radius::PANE as u8;
        let joined = self.show_left;
        let corners = egui::CornerRadius { nw: round, sw: round, ne: if joined { 0 } else { round }, se: if joined { 0 } else { round } };
        egui::Panel::left("typesetcraft-rail")
            .exact_size(theme::size::RAIL)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(tokens.rail).corner_radius(corners).outer_margin(pane_margin(true, false)).inner_margin(Margin {
                top: theme::size::PAD as i8,
                bottom: theme::size::PAD as i8,
                ..Margin::ZERO
            }))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = theme::size::UNIT;
                // Buttons centred in the rail's width.
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    if widgets::rail_tab(ui, icons::FILE, i18n::t("File tree"), self.show_left && self.side_tab == SideTab::Files).clicked() {
                        self.select_side_tab(SideTab::Files);
                    }
                    if widgets::rail_tab(ui, icons::SEARCH, i18n::t("Project search"), self.show_left && self.side_tab == SideTab::Search).clicked() {
                        if self.show_left && self.side_tab == SideTab::Search {
                            self.show_left = false;
                        } else {
                            self.open_project_search();
                        }
                    }
                    if !self.is_typst()
                        && widgets::rail_tab(ui, icons::BOOK, i18n::t("Bibliography"), self.show_left && self.side_tab == SideTab::Bibliography)
                            .clicked()
                    {
                        self.select_side_tab(SideTab::Bibliography);
                    }
                    ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                        if widgets::rail_button(ui, icons::HELP, i18n::t("Help"), false).clicked() {
                            self.about_open = true;
                        }
                        if widgets::rail_button(ui, icons::SETTINGS, i18n::t("Settings"), self.settings_dialog.is_some()).clicked() {
                            self.open_settings(ui.ctx(), dialogs::SettingsTab::Editor);
                        }
                    });
                });
            });
    }

    pub(crate) fn show_left_panel(&mut self, ui: &mut Ui) -> egui::Rect {
        let mut file_request = None;
        let mut tree_action = None;
        let tokens = theme::tokens(ui);
        let panel_id = ui.scope_id().with("typesetcraft-left");
        if std::mem::take(&mut self.workspace_panels_pending[0]) {
            ui.ctx().data_mut(|data| data.remove::<egui::containers::panel::PanelState>(panel_id));
        }
        let panel = egui::Panel::left("typesetcraft-left")
            // The gap between the cards separates them; a hairline in it would be noise.
            .show_separator_line(false)
            .resizable(true)
            .default_size(self.workspace_panels[0])
            .frame(
                Frame::new()
                    .fill(tokens.surface)
                    // The end of the rail's card: square where it joins the rail, rounded at the
                    // other side; the editor's margin makes the gap after it.
                    .corner_radius(egui::CornerRadius { nw: 0, sw: 0, ne: theme::radius::PANE as u8, se: theme::radius::PANE as u8 })
                    .outer_margin(pane_margin(false, false))
                    .inner_margin(Margin::symmetric(theme::size::PAD as i8, 2)),
            )
            .show(ui, |ui| {
                let title = match self.side_tab {
                    SideTab::Files => i18n::t("File tree"),
                    SideTab::Search => i18n::t("Search"),
                    SideTab::Bibliography => i18n::t("Bibliography"),
                };
                // Exactly as tall as the editor's tab row (less the card's 2 px top padding and the
                // item gap before the rule), so the two header rules meet at one height; the title
                // starts where the rows' content does.
                let header = vec2(ui.available_width(), theme::size::TAB_BAR - 2.0 - ui.spacing().item_spacing.y);
                ui.allocate_ui_with_layout(header, Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = theme::spacing::XS;
                    ui.add_space(theme::spacing::SM + theme::spacing::XS);
                    ui.label(crate::fonts::semibold(title).strong().color(tokens.text_secondary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icons::icon_button(ui, icons::CLOSE, i18n::t("Hide panel")).clicked() {
                            self.show_left = false;
                        }
                        if self.side_tab == SideTab::Files && self.session.project().is_some() {
                            if icons::icon_button(ui, icons::UPLOAD, i18n::t("Import file")).clicked() {
                                self.show_import_dialog(ui.ctx());
                            }
                            if icons::icon_button(ui, icons::PLUS, i18n::t("New file")).clicked() {
                                file_request = Some(FileAction::New);
                            }
                        }
                    });
                });
                theme::rule(ui);
                match self.side_tab {
                    SideTab::Files => {}
                    SideTab::Search => {
                        if let Some(target) = self.project_search.show(ui, &mut self.session) {
                            self.editor_cursor = Some(target);
                        }
                        return;
                    }
                    SideTab::Bibliography => {
                        self.show_bibliography(ui);
                        return;
                    }
                }
                let Some(main) = self.session.project().map(|project| project.main().to_path_buf()) else {
                    ui.label(RichText::new(i18n::t("No project is open.")).weak());
                    return;
                };
                let warnings: Vec<String> = self.session.project().map(|project| project.warnings().to_vec()).unwrap_or_default();
                let active_path = self.session.active_document().map(|document| document.path.clone());
                for warning in &warnings {
                    ui.colored_label(theme::warning(ui), warning);
                }
                // The tree takes what its files need, up to a little over half the panel; the
                // outline gets the rest instead of a fixed split that left a gap and cut it off.
                let tree_max = (ui.available_height() * 0.55).max(120.0);
                let root = self.session.project().map(|project| project.root().to_path_buf()).unwrap_or_default();
                ScrollArea::vertical().id_salt("project-tree").max_height(tree_max).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if let Some(tree) = &self.tree {
                        let places = TreePlaces { root: &root, active: active_path.as_deref(), main: Some(main.as_path()) };
                        let mut nav = widgets::KeyNav::default();
                        show_tree(ui, tree, "", None, &places, &mut nav, &mut tree_action);
                        nav.finish(ui);
                    }
                });
                theme::rule(ui);
                let mut goto = None;
                let outline_id = ui.make_persistent_id("file-outline-open");
                let (outline_header, outline_open) = widgets::persisted_disclosure(ui, outline_id, None, i18n::t("File outline"), 0);
                let mut outline_nav = widgets::KeyNav::default();
                outline_nav.add(&outline_header, None, Some((outline_id, outline_open)));
                if outline_open {
                    if self.outline.is_empty() {
                        ui.label(RichText::new(i18n::t("We can't find any sections or subsections in this file.")).small().weak());
                    } else {
                        let current = self.current_outline();
                        ScrollArea::vertical().id_salt("file-outline").auto_shrink([false, false]).show(ui, |ui| {
                            // Indent relative to the top level present, so a document of sections
                            // does not start one level deep.
                            let top = self.outline.iter().map(|entry| entry.level).min().unwrap_or(1);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for (index, entry) in self.outline.iter().enumerate() {
                                // As in Overleaf, the section holding the cursor is highlighted.
                                let row = widgets::Row::new(&entry.title)
                                    .selected(current == Some(index))
                                    .depth(1 + usize::from(entry.level.saturating_sub(top)));
                                let response = widgets::row(ui, row).response.on_hover_text(&entry.relative);
                                outline_nav.add(&response, Some(outline_header.id), None);
                                if response.clicked() {
                                    goto = Some((entry.file.clone(), entry.line));
                                }
                            }
                        });
                    }
                }
                outline_nav.finish(ui);
                if let Some((path, line)) = goto {
                    self.open_file_at(&path, line);
                }
            });
        if let Some(action) = file_request {
            let active = self.session.active_document().map(|document| document.relative.clone());
            let path = match action {
                FileAction::New => self
                    .session
                    .project()
                    .map(|project| if project.is_typst() { "new.typ".to_string() } else { "new.tex".to_string() })
                    .unwrap_or_default(),
                FileAction::Rename | FileAction::Delete => active.unwrap_or_default(),
            };
            self.file_action = Some(FileActionState { action, target: None, path, error: None, focus: true });
        }
        if let Some(action) = tree_action {
            self.apply_tree_action(ui.ctx(), action);
        }
        // Only a user resize is the preferred width; a narrow window clamps the drawn panel.
        if splitter_moved(ui, "typesetcraft-left") {
            self.workspace_panels[0] = panel.response.rect.width().clamp(80.0, 4096.0);
        }
        panel.response.rect
    }

    /// Re-reads the outline from the open buffers, at most every 300 ms while editing; the file
    /// panel and the breadcrumbs both use it, so it runs whether or not the panel is shown.
    pub(crate) fn refresh_outline(&mut self, ctx: &egui::Context) {
        let revision = self.session.revision();
        if self.session.project().is_some() && self.outline_revision != Some(revision) {
            let due = *self.outline_due.get_or_insert_with(|| Instant::now() + Duration::from_millis(300));
            if Instant::now() >= due {
                if let Ok(value) = self.session.execute("project.outline", &serde_json::json!({})) {
                    self.outline = serde_json::from_value(value["entries"].clone()).unwrap_or_default();
                }
                self.outline_revision = Some(revision);
                self.outline_due = None;
            } else {
                ctx.request_repaint_after(due - Instant::now());
            }
        }
    }

    pub(crate) fn show_status_bar(&mut self, ui: &mut Ui) {
        // Counting words walks the whole file (5 ms on 5,000 lines), so while typing the count
        // waits until the text has rested for a moment; a new file is counted at once.
        const WORD_COUNT_REST: std::time::Duration = std::time::Duration::from_millis(500);
        let revision = self.session.revision();
        if self.word_count_revision != Some(revision) {
            let now = std::time::Instant::now();
            let since = match self.word_count_pending {
                Some((pending, since)) if pending == revision => since,
                _ => {
                    self.word_count_pending = Some((revision, now));
                    now
                }
            };
            let rested = now - since;
            let file = self.session.active_document().map(|document| document.path.clone());
            if self.word_count_revision.is_none() || self.word_count_file != file || rested >= WORD_COUNT_REST {
                self.word_count_file = file;
                if let Ok(stats) = self.session.execute("document.stats", &serde_json::json!({})) {
                    self.word_count = stats["words"].as_u64().unwrap_or(0);
                }
                self.word_count_revision = Some(revision);
                self.word_count_pending = None;
            } else {
                ui.ctx().request_repaint_after(WORD_COUNT_REST - rested);
            }
        }
        // The panel's default frame pads 8 px above and below, which left 15 px of a 24 px bar for
        // the text and clipped it; this frame pads the sides only and centres one row.
        let frame = Frame::new().fill(ui.visuals().panel_fill).inner_margin(Margin::symmetric(theme::spacing::SM as i8, 0));
        // No rule above it either: like the top bar's, it crossed the whole window.
        egui::Panel::bottom("typesetcraft-status").exact_size(theme::size::STATUS_BAR).show_separator_line(false).frame(frame).show(ui, |ui| {
            let row = vec2(ui.available_width(), theme::size::STATUS_BAR);
            ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
                let status = self.session.status();
                let color = theme::status(ui, status);
                // A small status dot and the status in the bar's own text size; the open file is
                // already named by its tab and the breadcrumbs.
                let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.5, color);
                let seconds = self.session.last_duration().as_secs_f32();
                let name = i18n::t(status.label());
                let label = match (status, self.session.build_progress()) {
                    (BuildStatus::Running, Some(progress)) => format!("{name} · {progress}"),
                    _ if matches!(status, BuildStatus::Succeeded | BuildStatus::Failed) && seconds >= 0.05 => {
                        format!("{name} · {seconds:.1}s")
                    }
                    _ => name.to_owned(),
                };
                ui.label(RichText::new(label).small().color(color));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let engine = if self.is_typst() { "Typst" } else { self.engine_choice.map_or("LaTeX", Engine::label) };
                    ui.label(RichText::new(engine).small().weak());
                    theme::vrule(ui);
                    ui.label(RichText::new(i18n::tf("{count} words", &[("count", &self.word_count.to_string())])).small().weak());
                    theme::vrule(ui);
                    ui.label(
                        RichText::new(i18n::tf(
                            "Ln {line}, Col {column}",
                            &[("line", &self.cursor.0.to_string()), ("column", &self.cursor.1.to_string())],
                        ))
                        .small()
                        .weak(),
                    );
                });
            });
        });
    }

    pub(crate) fn show_welcome(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(theme::spacing::XXL * 2.0);
            ui.heading("TypesetCraft");
            ui.label(i18n::t("A local-first authoring environment for LaTeX and Typst."));
            ui.add_space(theme::spacing::SM);
            ui.label(RichText::new(i18n::t("Compiling uses your installed TeX or Typst tools and needs your approval.")).weak());
            ui.add_space(theme::spacing::XL);
            if components::button(ui, i18n::t("New project…"), components::Kind::Primary).clicked() {
                self.show_new_project_dialog(ui.ctx(), TemplateKind::Article);
            }
            if components::button(ui, i18n::t("Open project…"), components::Kind::Secondary).clicked() {
                self.show_project_dialog(ui.ctx());
            }
            if components::button(ui, i18n::t("Open file…"), components::Kind::Secondary).clicked() {
                self.show_file_dialog(ui.ctx());
            }
            if components::button(ui, i18n::t("Open sample"), components::Kind::Ghost).clicked() {
                self.show_sample(ui.ctx());
            }
            ui.add_space(theme::spacing::XL);
            ui.label(RichText::new(i18n::t("Prototype: PDF preview and diagnostics after compiling; SyncTeX for LaTeX only.")).small().weak());
        });
    }

    pub(crate) fn view_menu(&mut self, ui: &mut Ui) {
        if components::menu_item_key(ui, i18n::t("Command palette…"), &components::chord("K"), true).clicked() {
            self.palette.open();
            ui.close();
        }
        components::menu_separator(ui);
        if components::menu_item(ui, i18n::t("Symbol info"), self.session.active_document().is_some()).clicked() {
            self.open_semantic_info();
            ui.close();
        }
        if components::menu_item(ui, i18n::t("Comments…"), self.session.project().is_some()).clicked() {
            self.open_comments();
            ui.close();
        }
        if components::menu_item(ui, i18n::t("Table cells…"), self.session.active_document().is_some() && !self.is_typst()).clicked() {
            self.open_table_cells();
            ui.close();
        }
        if components::menu_item(ui, i18n::t("Headings…"), self.session.active_document().is_some() && !self.is_typst()).clicked() {
            self.open_headings();
            ui.close();
        }
        components::menu_separator(ui);
        egui::global_theme_preference_buttons(ui);
        components::menu_separator(ui);
        ui.menu_button(i18n::t("Language"), |ui| {
            let current = i18n::language();
            for (code, name) in i18n::languages() {
                if components::menu_radio(ui, &name, current == code).clicked() {
                    i18n::set_language(&code);
                    ui.close();
                }
            }
        });
        components::menu_separator(ui);
        self.layout_menu(ui);
        components::menu_separator(ui);
        // Same predicate as the palette and shortcuts.
        let pdf = self.loaded_pdf.is_some();
        if components::menu_item(ui, i18n::t("Zoom in"), pdf).clicked() {
            self.pdf.zoom_in();
            ui.close();
        }
        if components::menu_item(ui, i18n::t("Zoom out"), pdf).clicked() {
            self.pdf.zoom_out();
            ui.close();
        }
        if components::menu_item(ui, i18n::t("Present"), pdf && self.pdf.page_count() > 0).clicked() {
            self.start_presenting(ui.ctx());
            ui.close();
        }
        if components::menu_item(ui, i18n::t("Fit width"), pdf).clicked() {
            self.pdf.fit_width();
            ui.close();
        }
        if self.session.project().is_some() {
            components::menu_separator(ui);
            if components::menu_item(ui, i18n::t("Go to definition"), self.session.active_document().is_some()).clicked() {
                self.go_to_definition();
                ui.close();
            }
            if !self.is_typst() && components::menu_item(ui, i18n::t("Jump PDF to cursor"), self.pdf_freshness == PdfFreshness::UpToDate).clicked() {
                self.sync_forward();
                ui.close();
            }
        }
    }

    pub(crate) fn layout_menu(&mut self, ui: &mut Ui) {
        theme::outline_controls(ui);
        for layout in PaneLayout::ALL {
            if components::menu_radio(ui, i18n::t(layout.label()), self.pane_layout == layout).clicked() {
                self.pane_layout = layout;
                ui.close();
            }
        }
        components::menu_separator(ui);
        components::menu_check(ui, &mut self.show_left, i18n::t("Project and outline"));
        components::menu_check(ui, &mut self.show_breadcrumbs, i18n::t("Show breadcrumbs"));
        components::menu_check(ui, &mut self.equation_preview, i18n::t("Show equation preview"));
    }

    pub(crate) fn show_toast(&mut self, ctx: &egui::Context) {
        if self.dialog_open() {
            return;
        }
        let Some(toast) = &self.toast else { return };
        // Errors stay long enough to read; confirmations get out of the way.
        let lifetime = Duration::from_secs(if toast.error { 8 } else { 4 });
        let age = toast.at.elapsed();
        if age > lifetime {
            self.toast = None;
            return;
        }
        let tokens = theme::tokens_ctx(ctx);
        let (icon, color) = if toast.error { (icons::ERROR, tokens.error) } else { (icons::CHECK, tokens.success) };
        // Bottom left, above the status bar: over the side panel's end rather than the code or PDF.
        let offset = vec2(theme::size::RAIL + theme::spacing::SM, -(theme::size::STATUS_BAR + theme::spacing::MD));
        egui::Area::new(Id::unique("typesetcraft-toast")).anchor(Align2::LEFT_BOTTOM, offset).order(egui::Order::Middle).show(ctx, |ui| {
            Frame::new()
                .fill(theme::toast_background(ui))
                .stroke(egui::Stroke::new(1.0, tokens.separator))
                .corner_radius(theme::radius::FLOATING)
                .shadow(theme::elevation::floating(ui.visuals().dark_mode))
                .inner_margin(Margin::symmetric(theme::spacing::MD as i8, theme::spacing::SM as i8))
                .show(ui, |ui| {
                    ui.set_min_width(160.0);
                    ui.horizontal(|ui| {
                        // The status shows in the icon; the message stays body text, readable on any toast.
                        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                        widgets::paint_symbol(ui, icon, rect, color);
                        let response =
                            ui.add(egui::Label::new(RichText::new(&toast.message).color(tokens.text_primary)).wrap_mode(egui::TextWrapMode::Extend));
                        ui.ctx().accesskit_node_builder(response.id, |node| node.set_live(egui::accesskit::Live::Polite));
                    });
                });
        });
        // One wake-up when the toast expires, not a poll while it shows.
        ctx.request_repaint_after(lifetime.saturating_sub(age));
    }

    pub(crate) fn show_palette(&mut self, ctx: &egui::Context) {
        if !self.palette.is_open() {
            return;
        }
        let files: Vec<(PathBuf, String)> = self
            .session
            .project()
            .map(|project| project.files().iter().filter(|file| file.kind.is_text()).map(|file| (file.path.clone(), file.relative.clone())).collect())
            .unwrap_or_default();
        let entries = self.palette_entries();
        let Some(pick) = self.palette.show(ctx, &entries, &files) else { return };
        match pick {
            palette::Pick::File(path) => self.open_file_at(&path, 1),
            palette::Pick::Command(command) => self.run_command(ctx, command),
        }
    }

    /// The one handler for a palette command, shared with menus and shortcuts.
    pub(crate) fn run_command(&mut self, ctx: &egui::Context, command: palette::Command) {
        use palette::Command as C;
        match command {
            C::Compile => self.build(ctx),
            C::CancelBuild => self.cancel_build(),
            C::Save => self.save(ctx, false),
            C::SaveAll => self.save(ctx, true),
            C::Find => self.search.open(false),
            C::FindReplace => self.search.open(true),
            C::FindInProject => self.open_project_search(),
            C::ShowPdf => self.right_tab = RightTab::Preview,
            C::ShowLog => self.right_tab = RightTab::Log,
            C::OpenProject => self.show_project_dialog(ctx),
            C::NewFromTemplate => {
                self.template_open = true;
                self.template_focus = true;
            }
            C::Settings => self.open_settings(ctx, dialogs::SettingsTab::Editor),
            C::History => self.open_history(),
            C::WordCount => self.open_word_count(),
            C::CheckSpelling => self.check_spelling(),
            C::DownloadSource => self.download_source(),
            C::ExportPdf => self.export_pdf(ctx),
            C::ZoomIn => self.pdf.zoom_in(),
            C::ZoomOut => self.pdf.zoom_out(),
            C::FitWidth => self.pdf.fit_width(),
            C::Dashboard => self.request_release(ctx, Release::Dashboard),
        }
    }

    /// Whether the shared catalog lets `command` run now.
    pub(crate) fn command_enabled(&self, command: palette::Command) -> bool {
        self.palette_entries().iter().any(|entry| entry.command == command && entry.enabled)
    }

    /// The command palette's rows: every command with the shortcut its menu item shows and
    /// whether it can run now.
    pub(crate) fn palette_entries(&self) -> Vec<palette::Entry> {
        use palette::Command as C;
        let project = self.session.project().is_some();
        let document = self.session.active_document().is_some();
        let dirty = self.session.active_document().is_some_and(|document| document.dirty);
        let any_dirty = self.session.documents().iter().any(|document| document.dirty);
        let running = self.session.status().is_running();
        // `load_pdf` clears this on a read error, so it means a parsed PDF. Pages are not required:
        // Export copies the file, and the pane may be hidden while it loads.
        let pdf = self.loaded_pdf.is_some();
        let key = |keys: &str| Some(components::chord(keys));
        [
            (C::Compile, "Compile", key("Enter"), project && !running),
            (C::CancelBuild, "Stop compiling", None, running),
            (C::Save, "Save", key("S"), dirty),
            (C::SaveAll, "Save all", key("Shift+S"), any_dirty),
            (C::Find, "Find…", key("F"), document),
            (C::FindReplace, "Find and replace…", key("Shift+F"), document),
            (C::FindInProject, "Find in project…", key("Shift+G"), project),
            (C::ShowPdf, "Show PDF", key("Shift+P"), project),
            (C::ShowLog, "Show compile log", key("Shift+L"), project),
            (C::OpenProject, "Open project…", key("O"), true),
            (C::NewFromTemplate, "New from template…", None, true),
            (C::Settings, "Settings…", None, true),
            (C::History, "History…", None, project),
            (C::WordCount, "Word count", None, document),
            (C::CheckSpelling, "Check spelling…", None, document),
            (C::DownloadSource, "Download source (.zip)…", None, project),
            (C::ExportPdf, "Export PDF…", None, pdf),
            (C::ZoomIn, "Zoom in", key("="), pdf),
            (C::ZoomOut, "Zoom out", key("-"), pdf),
            (C::FitWidth, "Fit width", key("0"), pdf),
            (C::Dashboard, "Dashboard", None, true),
        ]
        .into_iter()
        .map(|(command, label, shortcut, enabled)| palette::Entry { command, label, shortcut, enabled })
        .collect()
    }

    pub(crate) fn frame(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        craft_ui::shell::embed::before_ui(ui.ctx(), frame);
        self.poll_equation_preview(ui.ctx());
        self.checkpoint_workspace(false);
        // Typing bumps the revision on every key; wait until the burst settles before hashing.
        let now = Instant::now();
        if self.session.revision() != self.pdf_freshness_revision {
            self.pdf_freshness_revision = self.session.revision();
            self.pdf_freshness_due = Some(now + Duration::from_secs(1));
        }
        let changed = self.pdf_freshness_due.is_some_and(|due| now >= due);
        if changed || self.pdf_freshness_checked.is_none_or(|at| at.elapsed() >= Duration::from_secs(5)) {
            self.pdf_freshness_due = None;
            self.pdf_freshness_checked = Some(now);
            self.refresh_pdf_freshness();
        }
        if let Some(due) = self.pdf_freshness_due {
            ui.ctx().request_repaint_after(due - now);
        } else if self.pdf_session_built && self.loaded_pdf.is_some() {
            // External edits must update the banner without waiting for the next mouse move.
            ui.ctx().request_repaint_after(Duration::from_secs(5));
        }
        // Comment anchors follow typing once the burst settles; the quote search keeps a moved
        // comment on its text without transaction marks.
        if self.session.revision() != self.comments_revision {
            self.comments_revision = self.session.revision();
            self.comments_due = Some(now + Duration::from_secs(1));
        }
        if self.comments_due.is_some_and(|due| now >= due) {
            self.comments_due = None;
            let paths: Vec<PathBuf> = self.session.documents().iter().map(|document| document.path.clone()).collect();
            self.relocate_comment_anchors(&paths);
        }
        if let Some(due) = self.comments_due {
            ui.ctx().request_repaint_after(due - now);
        }
        if self.workspace_dir.is_some() && self.session.project().is_some() {
            // One settle frame after the last input reaches the next checkpoint without waking
            // an idle window every two seconds.
            if ui.ctx().input(|input| !input.events.is_empty()) {
                self.workspace_active = Some(Instant::now());
            }
            if self.workspace_active.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
                ui.ctx().request_repaint_after(Duration::from_secs(2));
            }
        }
        if self.pdf.page_count() > 0
            && let Some(page) = self.workspace_pdf_pending.take()
        {
            self.pdf.go_to_page(page);
        }
        if self.pending.is_none() && !self.quit_approved {
            self.autosave_tick(ui.ctx());
        }
        if self.screen == Screen::Gallery {
            self.gallery.show(ui);
            return;
        }
        if self.screen == Screen::Dashboard {
            self.show_dashboard_screen(ui);
            self.sync_settings(ui.ctx());
            return;
        }
        if self.history_view.is_some() {
            self.show_history_screen(ui);
            return;
        }
        if self.presenting {
            self.presenter_keys(ui.ctx());
        } else if !self.lifecycle_blocked() && self.dialogs.open_dialogs().is_empty() {
            let command = ui.ctx().input(|input| input.modifiers.command);
            if command && ui.ctx().input(|input| input.modifiers.shift && input.key_pressed(egui::Key::G)) {
                if self.command_enabled(palette::Command::FindInProject) {
                    self.run_command(ui.ctx(), palette::Command::FindInProject);
                }
            } else if command && ui.ctx().input(|input| input.key_pressed(egui::Key::F)) {
                let replace = ui.ctx().input(|input| input.modifiers.shift);
                let target = if replace { palette::Command::FindReplace } else { palette::Command::Find };
                if self.command_enabled(target) {
                    self.run_command(ui.ctx(), target);
                }
            } else if command && ui.ctx().input(|input| input.key_pressed(egui::Key::S)) {
                let all = ui.ctx().input(|input| input.modifiers.shift);
                self.run_command(ui.ctx(), if all { palette::Command::SaveAll } else { palette::Command::Save });
            // As Overleaf: Ctrl/⌘ Enter compiles, Ctrl/⌘ B and I make the selection bold and
            // italic. The keys are consumed so the editor below does not see them too.
            } else if command && ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)) {
                if self.command_enabled(palette::Command::Compile) {
                    self.run_command(ui.ctx(), palette::Command::Compile);
                }
            } else if command
                && self.session.active_document().is_some()
                && ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::B))
            {
                self.apply_format(format::FormatAction::Bold);
            } else if command
                && self.session.active_document().is_some()
                && ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::I))
            {
                self.apply_format(format::FormatAction::Italic);
            } else if command && ui.ctx().input(|input| input.key_pressed(egui::Key::O)) {
                self.run_command(ui.ctx(), palette::Command::OpenProject);
            // Ctrl+W and Ctrl+K are consumed: egui's text editor would otherwise also delete the
            // previous word or the rest of the line in the same frame.
            } else if command && ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::W)) {
                self.close_active_tab(ui.ctx());
            } else if command && ui.ctx().input(|input| input.key_pressed(egui::Key::Tab)) {
                let backwards = ui.ctx().input(|input| input.modifiers.shift);
                self.select_relative_tab(if backwards { -1 } else { 1 });
            // Zoom shortcuts follow the menu/palette predicate: no PDF, no zoom change.
            } else if command && ui.ctx().input(|input| input.key_pressed(egui::Key::Equals) || input.key_pressed(egui::Key::Plus)) {
                if self.command_enabled(palette::Command::ZoomIn) {
                    self.run_command(ui.ctx(), palette::Command::ZoomIn);
                }
            } else if command && ui.ctx().input(|input| input.key_pressed(egui::Key::Minus)) {
                if self.command_enabled(palette::Command::ZoomOut) {
                    self.run_command(ui.ctx(), palette::Command::ZoomOut);
                }
            } else if command && ui.ctx().input(|input| input.key_pressed(egui::Key::Num0)) {
                if self.command_enabled(palette::Command::FitWidth) {
                    self.run_command(ui.ctx(), palette::Command::FitWidth);
                }
            } else if command && self.select_numbered_tab(ui.ctx()) {
            } else if command && ui.ctx().input(|input| input.modifiers.shift && input.key_pressed(egui::Key::L)) {
                if self.command_enabled(palette::Command::ShowLog) {
                    self.run_command(ui.ctx(), palette::Command::ShowLog);
                }
            } else if command && ui.ctx().input(|input| input.modifiers.shift && input.key_pressed(egui::Key::P)) {
                if self.command_enabled(palette::Command::ShowPdf) {
                    self.run_command(ui.ctx(), palette::Command::ShowPdf);
                }
            } else if command && ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
                self.palette.open();
            } else if ui.ctx().input(|input| input.key_pressed(egui::Key::F12)) {
                self.go_to_definition();
            }
        }

        // While a confirmation is open the window behind it is disabled, but not the dialog
        // layer itself: disabling the root `Ui` also faded the dialog's own buttons.
        let blocked = self.pending.is_some() || self.quit_approved;
        ui.scope(|ui| {
            if blocked {
                ui.disable();
            }
            ui.painter().rect_filled(ui.max_rect(), 0.0, theme::tokens(ui).frame);
            self.show_top_bar(ui);
            self.show_status_bar(ui);
            self.refresh_outline(ui.ctx());
            // The rail stays visible so its Files button can bring the hidden file panel back.
            self.show_rail(ui);
            if self.show_left {
                self.show_left_panel(ui);
            }
            let pdf_rect = if self.pane_layout == PaneLayout::Split { Some(self.show_right_panel(ui)) } else { None };
            let editor_fill = theme::tokens(ui).surface;
            let center_fill =
                if self.pane_layout == PaneLayout::PdfOnly && self.right_tab == RightTab::Preview { theme::tokens(ui).canvas } else { editor_fill };
            // The editor's card keeps the gap on both sides: after the file panel (or the rail), and
            // before the PDF's card or the window's edge.
            let center = Frame::new().fill(center_fill).corner_radius(theme::radius::PANE).outer_margin(pane_margin(true, true));
            egui::CentralPanel::default().frame(center).show(ui, |ui| {
                if let Some(error) = &self.recovery_error {
                    ui.colored_label(theme::error(ui), error);
                }
                if self.pane_layout == PaneLayout::PdfOnly {
                    self.show_pdf_pane(ui);
                } else {
                    self.show_editor(ui);
                }
            });
            if let Some(rect) = pdf_rect {
                self.show_sync_buttons(ui.ctx(), rect);
            }
        });
        self.import_dropped_files(ui.ctx());
        self.show_toast(ui.ctx());
        if self.pending.is_none() && !self.quit_approved {
            self.show_palette(ui.ctx());
            self.show_spelling(ui.ctx());
            self.show_doi_window(ui.ctx());
            self.show_zotero_window(ui.ctx());
            self.show_bib_import_window(ui.ctx());
            self.show_bib_editor(ui.ctx());
            self.show_cite_window(ui.ctx());
            self.show_diagnostic_help(ui.ctx());
            self.show_rewrite(ui.ctx());
            self.show_file_action(ui.ctx());
            self.show_setup(ui.ctx());
            // The modal layer also blocks background widgets for one pass after dismissal.
            if let Some(id) = self.restore_focus.take() {
                ui.ctx().memory_mut(|memory| memory.request_focus(id));
                ui.ctx().request_repaint();
            }
        }
        self.show_confirmation(ui.ctx());
        self.show_dialogs(ui);
        self.checkpoint_recovery(ui.ctx());
        self.sync_settings(ui.ctx());
    }
}

/// The outer margin of a pane card: the gap (`size::UNIT`) on the sides asked for and above the
/// status bar, none under the top bar, which the cards meet directly.
pub(crate) fn pane_margin(left: bool, right: bool) -> Margin {
    let gap = theme::size::UNIT as i8;
    Margin { left: if left { gap } else { 0 }, right: if right { gap } else { 0 }, top: 0, bottom: gap }
}
