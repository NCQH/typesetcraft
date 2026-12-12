//! The local project dashboard: the start screen and the project library.
//!
//! The dashboard only reads and mutates [`ProjectStore`] metadata. Archive, trash and remove
//! change registry flags or entries; project files on disk are never touched.

use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

use egui::{Grid, Key, RichText, Ui};
use typesetcraft_project::{ProjectRecord, ProjectStore};

use crate::{TemplateKind, components, theme};

/// A request the dashboard sends to the shell (opening projects stays in the app).
pub(crate) enum DashboardAction {
    Open { root: PathBuf },
    NewProject,
    NewFromTemplate,
    NewFromTemplateKind(crate::TemplateKind),
    ImportProject,
    OpenSample,
    Resume,
    About,
    Shortcuts,
    InstallCompilers,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Section {
    #[default]
    All,
    Favorites,
    Templates,
    Workspace,
    Archive,
    Trash,
}

impl Section {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All projects",
            Self::Favorites => "Favorites",
            Self::Templates => "Templates",
            Self::Workspace => "Workspace",
            Self::Archive => "Archive",
            Self::Trash => "Trash",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::All => crate::icons::FILE,
            Self::Favorites => crate::icons::FAVORITE,
            Self::Templates => crate::icons::TEMPLATE,
            Self::Workspace => crate::icons::FOLDER_OPEN,
            Self::Archive => crate::icons::ARCHIVE,
            Self::Trash => crate::icons::TRASH,
        }
    }

    const ALL: [Self; 6] = [Self::All, Self::Favorites, Self::Templates, Self::Workspace, Self::Archive, Self::Trash];
}

struct Status {
    text: String,
    error: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Rename,
    AddTag,
}

struct Edit {
    id: String,
    kind: EditKind,
    text: String,
    focus: bool,
}

enum RowAction {
    Open(PathBuf),
    Rename(String, String),
    AddTag(String),
    Favorite(String, bool),
    Archive(String, bool),
    Trash(String, bool),
    Remove(String, String),
    Locate(String),
}

/// The project table's order; a header click picks the column.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum SortBy {
    #[default]
    Modified,
    Title,
}

#[derive(Default)]
pub(crate) struct DashboardState {
    search: String,
    template_search: String,
    section: Section,
    tag: Option<String>,
    selected: BTreeSet<String>,
    status: Option<Status>,
    edit: Option<Edit>,
    confirm_remove: Option<(String, String)>,
    needs_refresh: bool,
    focus_search: bool,
    sort: SortBy,
    /// Page-1 pictures of the listed projects' PDFs.
    thumbnails: crate::thumbnails::Thumbnails,
}

impl DashboardState {
    /// Called when the dashboard becomes the visible screen; scans the roots once, not per frame.
    pub(crate) fn enter(&mut self) {
        self.needs_refresh = true;
        self.focus_search = true;
        self.status = None;
    }

    /// Show the dashboard and return a request for the shell, if any.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        store: &mut Option<ProjectStore>,
        store_error: Option<&str>,
        active_root: Option<&Path>,
    ) -> Option<DashboardAction> {
        self.refresh_if_needed(store);
        if self.thumbnails.cache.is_none() {
            self.thumbnails.cache = crate::recovery_directory().map(|recovery| recovery.with_file_name("thumbnails"));
        }
        self.thumbnails.update(ui.ctx());
        let can_resume = active_root
            .is_some_and(|root| store.as_ref().and_then(|store| store.list().iter().find(|record| record.root == root)).is_none_or(can_open));
        let mut action = None;
        egui::Panel::top("typesetcraft-dashboard-top").show(ui, |ui| {
            self.top_bar(ui, &mut action);
        });
        let tokens = theme::tokens(ui);
        egui::Panel::left("typesetcraft-dashboard-nav")
            .resizable(false)
            .default_size(216.0)
            .frame(
                egui::Frame::new()
                    .fill(tokens.surface)
                    .inner_margin(egui::Margin::symmetric(crate::theme::spacing::MD as i8, crate::theme::spacing::LG as i8)),
            )
            .show(ui, |ui| self.sidebar(ui, store.as_ref(), can_resume, &mut action));
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let width = (ui.available_width() - 48.0).clamp(320.0, 1080.0);
                let margin = ((ui.available_width() - width) * 0.5).max(16.0);
                ui.horizontal(|ui| {
                    ui.add_space(margin);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        self.main(ui, store, store_error, active_root, &mut action);
                    });
                });
            });
        });
        action
    }

    fn refresh_if_needed(&mut self, store: &mut Option<ProjectStore>) {
        if !std::mem::take(&mut self.needs_refresh) {
            return;
        }
        // A new look at the list: PDFs may have been built since.
        self.thumbnails.refresh();
        let Some(store) = store.as_mut() else { return };
        let changed = store.refresh_missing();
        if changed > 0
            && let Err(error) = store.save()
        {
            self.set_error(format!("Could not save the project library: {error}"));
        }
    }

    fn top_bar(&mut self, ui: &mut Ui, action: &mut Option<DashboardAction>) {
        // The sidebar already carries the brand mark; the menu bar holds only menus.
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(crate::i18n::t("File"), |ui| {
                if components::menu_item(ui, crate::i18n::t("New project"), true).clicked() {
                    *action = Some(DashboardAction::NewProject);
                    ui.close();
                }
                if components::menu_item(ui, crate::i18n::t("New from template…"), true).clicked() {
                    *action = Some(DashboardAction::NewFromTemplate);
                    ui.close();
                }
                if components::menu_item(ui, crate::i18n::t("Open folder…"), true).clicked() {
                    *action = Some(DashboardAction::ImportProject);
                    ui.close();
                }
                if components::menu_item(ui, crate::i18n::t("Open sample"), true).clicked() {
                    *action = Some(DashboardAction::OpenSample);
                    ui.close();
                }
            });
            ui.menu_button(crate::i18n::t("Edit"), |ui| {
                egui::global_theme_preference_buttons(ui);
                components::menu_separator(ui);
                ui.menu_button(crate::i18n::t("Language"), |ui| {
                    let current = crate::i18n::language();
                    for (code, name) in crate::i18n::languages() {
                        if components::menu_radio(ui, &name, current == code).clicked() {
                            crate::i18n::set_language(&code);
                            ui.close();
                        }
                    }
                });
            });
            ui.menu_button(crate::i18n::t("Help"), |ui| {
                if components::menu_item(ui, crate::i18n::t("Install compilers…"), true).clicked() {
                    *action = Some(DashboardAction::InstallCompilers);
                    ui.close();
                }
                if components::menu_item(ui, crate::i18n::t("Keyboard shortcuts"), true).clicked() {
                    *action = Some(DashboardAction::Shortcuts);
                    ui.close();
                }
                if components::menu_item(ui, crate::i18n::t("About TypesetCraft"), true).clicked() {
                    *action = Some(DashboardAction::About);
                    ui.close();
                }
            });
        });
    }

    /// The left navigation: sections, then the user's tags with their project counts.
    fn sidebar(&mut self, ui: &mut Ui, store: Option<&ProjectStore>, can_resume: bool, action: &mut Option<DashboardAction>) {
        let tokens = theme::tokens(ui);
        ui.horizontal(|ui| {
            crate::components::brand_mark_on(ui, tokens.surface);
            ui.label(RichText::new("TypesetCraft").text_style(crate::fonts::title()).color(tokens.text_primary));
        });
        ui.add_space(crate::theme::spacing::LG);
        ui.spacing_mut().item_spacing.y = 2.0;
        for section in Section::ALL {
            let selected = self.section == section && self.tag.is_none();
            if nav_item(ui, section.icon(), crate::i18n::t(section.label()), selected).clicked() {
                self.section = section;
                self.tag = None;
            }
        }

        let mut tags: Vec<(String, usize)> = Vec::new();
        for record in store.map(ProjectStore::list).unwrap_or_default() {
            if record.trashed {
                continue;
            }
            for tag in &record.tags {
                match tags.iter_mut().find(|(existing, _)| existing.eq_ignore_ascii_case(tag)) {
                    Some((_, count)) => *count += 1,
                    None => tags.push((tag.clone(), 1)),
                }
            }
        }
        tags.sort_by_key(|(tag, _)| tag.to_lowercase());
        if !tags.is_empty() {
            ui.add_space(crate::theme::spacing::LG);
            ui.label(RichText::new(crate::i18n::t("YOUR TAGS")).small().strong().color(tokens.text_muted));
            ui.add_space(crate::theme::spacing::XS);
            for (tag, count) in tags {
                let active = self.tag.as_deref().is_some_and(|current| current.eq_ignore_ascii_case(&tag));
                if nav_item(ui, crate::icons::TAG, &format!("{tag} ({count})"), active).clicked() {
                    self.tag = if active { None } else { Some(tag) };
                    if self.section == Section::Templates {
                        self.section = Section::All;
                    }
                }
            }
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            if crate::components::button_icon(ui, crate::i18n::t("Open sample"), crate::components::Kind::Ghost, crate::icons::FILE).clicked() {
                *action = Some(DashboardAction::OpenSample);
            }
            if crate::components::button_icon(ui, crate::i18n::t("Open folder…"), crate::components::Kind::Ghost, crate::icons::FOLDER_OPEN).clicked()
            {
                *action = Some(DashboardAction::ImportProject);
            }
            if can_resume
                && crate::components::button_icon(ui, crate::i18n::t("Back to editor"), crate::components::Kind::Ghost, crate::icons::CHEVRON_LEFT)
                    .clicked()
            {
                *action = Some(DashboardAction::Resume);
            }
        });
    }

    /// The page title, the search field and the primary action, as one header block.
    fn header(&mut self, ui: &mut Ui, action: &mut Option<DashboardAction>) -> bool {
        let tokens = theme::tokens(ui);
        let title = match &self.tag {
            Some(tag) => format!("# {tag}"),
            None => crate::i18n::t(self.section.label()).to_owned(),
        };
        ui.add_space(crate::theme::spacing::XL);
        ui.label(RichText::new(&title).text_style(crate::fonts::HEADING).color(tokens.text_primary));
        ui.add_space(crate::theme::spacing::MD);
        let mut enter = false;
        ui.horizontal(|ui| {
            // Templates keep their own query; a project search must not hide every template.
            let templates = self.section == Section::Templates;
            let query = if templates { &mut self.template_search } else { &mut self.search };
            let field = crate::components::field(
                ui,
                crate::i18n::t(if templates { "Search templates" } else { "Search projects" }),
                query,
                crate::components::FieldOptions {
                    search: true,
                    placeholder: Some(crate::i18n::t(if templates { "Search templates…" } else { "Search in all projects…" })),
                    width: Some((ui.available_width() - 150.0).max(160.0)),
                    focus: std::mem::take(&mut self.focus_search),
                    ..Default::default()
                },
            );
            enter = field.submitted;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::components::button_icon(ui, crate::i18n::t("New project"), crate::components::Kind::Primary, crate::icons::PLUS).clicked() {
                    *action = Some(DashboardAction::NewProject);
                }
            });
        });
        enter
    }

    fn main(
        &mut self,
        ui: &mut Ui,
        store: &mut Option<ProjectStore>,
        store_error: Option<&str>,
        active_root: Option<&Path>,
        action: &mut Option<DashboardAction>,
    ) {
        if ui.input(|input| input.key_pressed(Key::Slash)) || ui.input(|input| input.modifiers.command && input.key_pressed(Key::F)) {
            self.focus_search = true;
        }

        let tokens = theme::tokens(ui);
        let enter_search = self.header(ui, action);
        ui.add_space(crate::theme::spacing::LG);

        if self.section == Section::Templates {
            ui.label(RichText::new(crate::i18n::t("START FROM A TEMPLATE")).small().strong().color(tokens.text_muted));
            ui.add_space(crate::theme::spacing::SM);
            let templates: Vec<_> = crate::dialogs::TEMPLATES.into_iter().filter(|kind| template_matches(*kind, &self.template_search)).collect();
            if templates.is_empty() {
                ui.label(RichText::new(crate::i18n::t("No templates match your search.")).color(tokens.text_secondary));
                return;
            }
            // The cards keep a fixed width; narrow windows get fewer columns, not clipping.
            let (card, gap) = (crate::theme::size::TEMPLATE_CARD, crate::theme::size::TEMPLATE_GAP);
            let columns = (((ui.available_width() + gap) / (card + gap)).floor() as usize).clamp(1, 6);
            Grid::new("dashboard-templates").num_columns(columns).spacing([gap, gap]).show(ui, |ui| {
                for (index, kind) in templates.into_iter().enumerate() {
                    if template_card(ui, kind) {
                        *action = Some(DashboardAction::NewFromTemplateKind(kind));
                    }
                    if (index + 1) % columns == 0 {
                        ui.end_row();
                    }
                }
            });
            return;
        }
        if store.is_none() {
            let message = store_error.unwrap_or("The project library is unavailable.");
            let response = ui.label(RichText::new(message).color(ui.visuals().error_fg_color));
            ui.ctx().accesskit_node_builder(response.id, |node| node.set_live(egui::accesskit::Live::Polite));
            ui.label(RichText::new(crate::i18n::t("You can still create or open a project; it will not be remembered here.")).small().weak());
        }
        if let Some(status) = &self.status {
            let color = if status.error { ui.visuals().error_fg_color } else { ui.visuals().weak_text_color() };
            let response = ui.label(RichText::new(&status.text).color(color));
            ui.ctx().accesskit_node_builder(response.id, |node| node.set_live(egui::accesskit::Live::Polite));
        }
        self.show_edit_bar(ui, store);
        self.show_remove_bar(ui, store);

        let mut rows: Vec<ProjectRecord> = store.as_ref().map(|store| store.list().to_vec()).unwrap_or_default();
        let total = rows.iter().filter(|record| record_matches(record, self.section, None, "")).count();
        rows.retain(|record| record_matches(record, self.section, self.tag.as_deref(), &self.search));
        self.selected.retain(|id| rows.iter().any(|record| &record.id == id));
        match self.sort {
            SortBy::Modified => {
                rows.sort_by(|a, b| b.modified_at.cmp(&a.modified_at).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())))
            }
            SortBy::Title => rows.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()).then_with(|| b.modified_at.cmp(&a.modified_at))),
        }
        if enter_search && rows.len() == 1 && can_open(&rows[0]) {
            *action = Some(DashboardAction::Open { root: rows[0].root.clone() });
        }

        let mut bulk = None;
        if !self.selected.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::i18n::tf("{count} selected", &[("count", &self.selected.len().to_string())]));
                let density = components::Density::Compact;
                for action in bulk_actions(self.section, &rows, &self.selected) {
                    let (label, kind) = match action {
                        BulkAction::Archive => ("Archive selected", components::Kind::Secondary),
                        BulkAction::Unarchive => ("Unarchive selected", components::Kind::Secondary),
                        BulkAction::Trash => ("Trash selected", components::Kind::Danger),
                        BulkAction::Restore => ("Restore selected", components::Kind::Secondary),
                    };
                    if components::button_with(ui, crate::i18n::t(label), kind, None, density, true).clicked() {
                        bulk = Some(action);
                    }
                }
                if components::button_with(ui, crate::i18n::t("Clear selection"), components::Kind::Ghost, None, density, true).clicked() {
                    self.selected.clear();
                }
            });
        }

        let mut actions = Vec::new();
        if rows.is_empty() {
            let has_records = store.as_ref().is_some_and(|store| !store.list().is_empty());
            let filtered = !self.search.trim().is_empty() || self.tag.is_some();
            // Each section says what belongs in it; a search or tag with no hits says so instead.
            let (icon, title, body) = match self.section {
                _ if filtered => (crate::icons::SEARCH, "No projects match", "Try another search or tag."),
                Section::Archive => (crate::icons::ARCHIVE, "No archived projects", "Projects you archive appear here."),
                Section::Favorites => (crate::icons::FAVORITE, "No favorite projects", "Projects you bookmark appear here."),
                Section::Trash => (crate::icons::TRASH, "Trash is empty", "Projects you move to the trash appear here."),
                _ if has_records => (crate::icons::FOLDER, "No projects match", "Create a project, import a folder, or open the sample."),
                _ => (crate::icons::FOLDER, "No projects yet", "Create a project, import a folder, or open the sample."),
            };
            let offers = matches!(self.section, Section::All | Section::Workspace) && !filtered;
            let actions: &[(&str, components::Kind)] = if offers {
                &[(crate::i18n::t("New project"), components::Kind::Primary), (crate::i18n::t("Import project…"), components::Kind::Secondary)]
            } else {
                &[]
            };
            match components::empty_state_with(ui, icon, crate::i18n::t(title), crate::i18n::t(body), actions) {
                Some(0) => *action = Some(DashboardAction::NewProject),
                Some(_) => *action = Some(DashboardAction::ImportProject),
                None => {}
            }
        } else {
            let gap = 12.0;
            let row_height = 52.0;
            let shown = rows.len();
            let semibold = egui::FontFamily::Name(crate::fonts::SEMIBOLD.into());
            let line = egui::Stroke::new(1.0, theme::tokens(ui).separator);
            // Row lines and the hover tint are drawn after the card is laid out, so they span its
            // full width even when the grid is wider than the space it was offered.
            let mut separators: Vec<f32> = Vec::new();
            let mut hovered: Option<egui::Rangef> = None;
            let card_shown = egui::Frame::new()
                .fill(theme::tokens(ui).surface)
                .stroke(line)
                .corner_radius(theme::radius::CONTAINER)
                .inner_margin(egui::Margin { left: 12, right: 12, top: 4, bottom: 4 })
                .show(ui, |ui| {
                    // No Owner column: every project here belongs to the one local user.
                    let title_width = (ui.available_width() - 24.0 - 190.0 - 28.0 - gap * 3.0).max(180.0);
                    let mut sort = self.sort;
                    let visible: Vec<String> = rows.iter().map(|record| record.id.clone()).collect();
                    Grid::new("projects_table").num_columns(4).spacing([gap, 0.0]).show(ui, |ui| {
                        // Select all: checked when every listed project is; a click selects them
                        // all, or clears them when they already were.
                        ui.allocate_ui_with_layout(egui::vec2(24.0, 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let all = !visible.is_empty() && visible.iter().all(|id| self.selected.contains(id));
                            let mut checked = all;
                            if crate::components::check(ui, crate::i18n::t("Select all projects"), &mut checked) {
                                if checked {
                                    self.selected.extend(visible.iter().cloned());
                                } else {
                                    for id in &visible {
                                        self.selected.remove(id);
                                    }
                                }
                            }
                        });
                        // Column headers sort the table; the arrow marks the active column.
                        let mut header = |ui: &mut Ui, text: &str, width: f32, key: SortBy| {
                            ui.allocate_ui_with_layout(egui::vec2(width, 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.set_min_width(width);
                                let arrow = if sort == key { if key == SortBy::Modified { " ↓" } else { " ↑" } } else { "" };
                                let label = RichText::new(format!("{text}{arrow}")).strong().family(semibold.clone()).color(tokens.text_secondary);
                                let button =
                                    ui.add(egui::Label::new(label).sense(egui::Sense::click())).on_hover_text(crate::i18n::t("Sort by this column"));
                                button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
                                if button.clicked() {
                                    sort = key;
                                }
                            });
                        };
                        header(ui, crate::i18n::t("Title"), title_width, SortBy::Title);
                        header(ui, crate::i18n::t("Last modified"), 190.0, SortBy::Modified);
                        ui.allocate_ui_with_layout(egui::vec2(28.0, 30.0), egui::Layout::left_to_right(egui::Align::Center), |_ui| {});
                        ui.end_row();
                        let y = ui.cursor().top();
                        separators.push(y);

                        for record in &rows {
                            let mut checked = self.selected.contains(&record.id);
                            let mut row_action = None;
                            let row_top = ui.cursor().top();
                            let gy = |ui: &mut Ui, width: f32, add: &mut dyn FnMut(&mut Ui)| {
                                ui.allocate_ui_with_layout(egui::vec2(width, row_height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    ui.set_min_width(width);
                                    add(ui);
                                });
                            };
                            gy(ui, 24.0, &mut |ui| {
                                crate::components::check(ui, crate::i18n::tf("Select {title}", &[("title", &record.title)]).as_str(), &mut checked);
                            });
                            if checked != self.selected.contains(&record.id) {
                                if checked {
                                    self.selected.insert(record.id.clone());
                                } else {
                                    self.selected.remove(&record.id);
                                }
                            }
                            // The PDF's first page, small, before the title (a faint page while
                            // it renders or when there is no PDF yet).
                            ui.allocate_ui_with_layout(egui::vec2(title_width, row_height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.set_min_width(title_width);
                                let (slot, _) = ui.allocate_exact_size(egui::vec2(THUMB.x, THUMB.y), egui::Sense::hover());
                                match self.thumbnails.get(&record.root) {
                                    Some(texture) => {
                                        let size = texture.size_vec2();
                                        let scale = (THUMB.x / size.x).min(THUMB.y / size.y);
                                        let picture = egui::Rect::from_center_size(slot.center(), size * scale);
                                        ui.painter().image(
                                            texture.id(),
                                            picture,
                                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                            egui::Color32::WHITE,
                                        );
                                        ui.painter().rect_stroke(picture, 1.0, egui::Stroke::new(1.0, tokens.separator), egui::StrokeKind::Outside);
                                    }
                                    None => {
                                        let fill =
                                            if self.thumbnails.waiting(&record.root) { tokens.hover } else { tokens.hover.gamma_multiply(0.5) };
                                        ui.painter().rect(slot, 1.0, fill, egui::Stroke::new(1.0, tokens.separator), egui::StrokeKind::Inside);
                                    }
                                }
                                ui.add_space(crate::theme::spacing::MD);
                                let text_width = (title_width - THUMB.x - crate::theme::spacing::MD - ui.spacing().item_spacing.x).max(80.0);
                                ui.allocate_ui_with_layout(egui::vec2(text_width, row_height), egui::Layout::top_down(egui::Align::Min), |ui| {
                                    ui.set_min_width(text_width);
                                    // Title and path centred in the row: the title line is one text line
                                    // tall (not a 28 px control row), with equal space above and below.
                                    ui.spacing_mut().interact_size.y = 18.0;
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.add_space((row_height - 18.0 - 2.0 - 16.0) / 2.0);
                                    ui.horizontal_wrapped(|ui| {
                                        let title = ui.add_enabled(
                                            can_open(record),
                                            egui::Label::new(
                                                RichText::new(&record.title).strong().family(semibold.clone()).color(tokens.text_primary),
                                            )
                                            .sense(egui::Sense::click()),
                                        );
                                        title.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, can_open(record), &record.title));
                                        ui.ctx().accesskit_node_builder(title.id, |node| {
                                            node.set_label(crate::i18n::tf("Open {title}", &[("title", &record.title)]))
                                        });
                                        title.clone().on_hover_text(record.root.display().to_string());
                                        let enter = title.has_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                                        if can_open(record) && (title.clicked() || enter) {
                                            row_action = Some(RowAction::Open(record.root.clone()));
                                        }
                                        for tag in &record.tags {
                                            crate::components::badge(ui, tag, crate::components::Tone::Neutral);
                                        }
                                        if record.archived {
                                            crate::components::badge(ui, crate::i18n::t("Archived"), crate::components::Tone::Neutral);
                                        }
                                        if record.missing {
                                            ui.label(RichText::new(crate::i18n::t("Missing")).small().color(tokens.warning));
                                            if crate::components::button_with(
                                                ui,
                                                crate::i18n::t("Locate…"),
                                                crate::components::Kind::Secondary,
                                                None,
                                                crate::components::Density::Compact,
                                                true,
                                            )
                                            .clicked()
                                            {
                                                row_action = Some(RowAction::Locate(record.id.clone()));
                                            }
                                        }
                                    });
                                    let path = record.root.display().to_string();
                                    ui.add(egui::Label::new(RichText::new(&path).small().color(tokens.text_secondary)).truncate())
                                        .on_hover_text(path);
                                });
                            });
                            gy(ui, 190.0, &mut |ui| {
                                ui.add(egui::Label::new(RichText::new(crate::relative_time(record.modified_at)).color(tokens.text_secondary)));
                            });
                            gy(ui, 28.0, &mut |ui| {
                                let actions_button = crate::icons::icon_button(
                                    ui,
                                    crate::icons::MORE,
                                    &crate::i18n::tf("Actions for {file}", &[("file", &record.title)]),
                                );
                                let menu = crate::components::menu_for(&actions_button).show(|ui| {
                                    let mut chosen = None;
                                    if components::menu_item(ui, crate::i18n::t("Open"), can_open(record)).clicked() {
                                        chosen = Some(RowAction::Open(record.root.clone()));
                                        ui.close();
                                    }
                                    if components::menu_item(ui, crate::i18n::t("Rename…"), true).clicked() {
                                        chosen = Some(RowAction::Rename(record.id.clone(), record.title.clone()));
                                        ui.close();
                                    }
                                    if components::menu_item(ui, crate::i18n::t("Add tag…"), true).clicked() {
                                        chosen = Some(RowAction::AddTag(record.id.clone()));
                                        ui.close();
                                    }
                                    let favorite = if record.favorite { "Remove from favorites" } else { "Add to favorites" };
                                    if components::menu_item(ui, crate::i18n::t(favorite), true).clicked() {
                                        chosen = Some(RowAction::Favorite(record.id.clone(), !record.favorite));
                                        ui.close();
                                    }
                                    if record.archived {
                                        if components::menu_item(ui, crate::i18n::t("Unarchive"), true).clicked() {
                                            chosen = Some(RowAction::Archive(record.id.clone(), false));
                                            ui.close();
                                        }
                                    } else if components::menu_item(ui, crate::i18n::t("Archive"), true).clicked() {
                                        chosen = Some(RowAction::Archive(record.id.clone(), true));
                                        ui.close();
                                    }
                                    if record.trashed {
                                        if components::menu_item(ui, crate::i18n::t("Restore"), true).clicked() {
                                            chosen = Some(RowAction::Trash(record.id.clone(), false));
                                            ui.close();
                                        }
                                    } else if components::menu_item(ui, crate::i18n::t("Trash"), true).clicked() {
                                        chosen = Some(RowAction::Trash(record.id.clone(), true));
                                        ui.close();
                                    }
                                    if record.missing && components::menu_item(ui, crate::i18n::t("Locate…"), true).clicked() {
                                        chosen = Some(RowAction::Locate(record.id.clone()));
                                        ui.close();
                                    }
                                    components::menu_separator(ui);
                                    if components::menu_item(ui, crate::i18n::t("Remove from list…"), true).clicked() {
                                        chosen = Some(RowAction::Remove(record.id.clone(), record.title.clone()));
                                        ui.close();
                                    }
                                    chosen
                                });
                                if let Some(chosen) = menu.and_then(|response| response.inner) {
                                    row_action = Some(chosen);
                                }
                            });
                            ui.end_row();
                            let row_rect = egui::Rect::from_min_max(
                                egui::pos2(ui.min_rect().left(), row_top),
                                egui::pos2(ui.min_rect().right(), ui.cursor().top()),
                            );
                            if row_rect.contains(ui.input(|input| input.pointer.hover_pos()).unwrap_or_default()) {
                                hovered = Some(row_rect.y_range());
                            }
                            separators.push(row_rect.bottom());
                            if let Some(chosen) = row_action {
                                actions.push(chosen);
                            }
                        }
                    });
                    self.sort = sort;
                });
            let card = card_shown.response.rect.x_range().shrink(1.0);
            if let Some(rows) = hovered {
                ui.painter().rect_filled(egui::Rect::from_x_y_ranges(card, rows), 0.0, tokens.accent.gamma_multiply(0.06));
            }
            // The last row's line would double the card's own border.
            let bottom = card_shown.response.rect.bottom() - 6.0;
            for y in separators.into_iter().filter(|y| *y < bottom) {
                ui.painter().hline(card, y, line);
            }
            ui.add_space(crate::theme::spacing::MD);
            ui.vertical_centered(|ui| {
                let footer =
                    crate::i18n::tf("Showing {shown} out of {total} projects", &[("shown", &shown.to_string()), ("total", &total.to_string())]);
                ui.label(RichText::new(footer).color(tokens.text_secondary));
            });
        }

        for row_action in actions {
            match row_action {
                RowAction::Open(root) => *action = Some(DashboardAction::Open { root }),
                RowAction::Rename(id, title) => {
                    self.edit = Some(Edit { id, kind: EditKind::Rename, text: title, focus: true });
                }
                RowAction::AddTag(id) => {
                    self.edit = Some(Edit { id, kind: EditKind::AddTag, text: String::new(), focus: true });
                }
                RowAction::Favorite(id, favorite) => {
                    let saved = crate::i18n::t(if favorite { "Project added to Favorites." } else { "Project removed from Favorites." });
                    self.mutate(store, saved, |store| store.set_favorite(&id, favorite));
                }
                RowAction::Archive(id, archived) => {
                    let saved = crate::i18n::t(if archived {
                        "Project archived. Files were not changed."
                    } else {
                        "Project unarchived. Files were not changed."
                    });
                    self.mutate(store, saved, |store| store.set_archived(&id, archived));
                }
                RowAction::Trash(id, trashed) => {
                    let saved =
                        crate::i18n::t(if trashed { "Project moved to Trash. Files were not deleted." } else { "Project restored from Trash." });
                    self.mutate(store, saved, |store| {
                        guard_active_trash(store, std::iter::once(id.as_str()), trashed, active_root)?;
                        store.set_trashed(&id, trashed)
                    });
                }
                RowAction::Remove(id, title) => self.confirm_remove = Some((id, title)),
                RowAction::Locate(id) => self.locate(store, &id),
            }
        }

        if let Some(bulk) = bulk {
            let applicable: Vec<String> =
                rows.iter().filter(|record| self.selected.contains(&record.id) && bulk.applies(record)).map(|record| record.id.clone()).collect();
            let count = applicable.len();
            let saved = match bulk {
                BulkAction::Archive => format!("Archived {count} selected project(s). Files were not changed."),
                BulkAction::Unarchive => format!("Unarchived {count} selected project(s). Files were not changed."),
                BulkAction::Trash => format!("Moved {count} selected project(s) to Trash. Files were not deleted."),
                BulkAction::Restore => format!("Restored {count} selected project(s) from Trash."),
            };
            self.mutate(store, &saved, move |store| {
                guard_active_trash(store, applicable.iter().map(String::as_str), bulk == BulkAction::Trash, active_root)?;
                for id in &applicable {
                    match bulk {
                        BulkAction::Archive => store.set_archived(id, true)?,
                        BulkAction::Unarchive => store.set_archived(id, false)?,
                        BulkAction::Trash => store.set_trashed(id, true)?,
                        BulkAction::Restore => store.set_trashed(id, false)?,
                    }
                }
                Ok(())
            });
            self.selected.clear();
        }
    }

    fn show_edit_bar(&mut self, ui: &mut Ui, store: &mut Option<ProjectStore>) {
        let mut submit = None;
        let mut cancel = false;
        if let Some(edit) = &mut self.edit {
            let (heading, label_text) = match edit.kind {
                EditKind::Rename => (crate::i18n::t("Rename project"), crate::i18n::t("Title")),
                EditKind::AddTag => (crate::i18n::t("Add tag"), crate::i18n::t("Tag")),
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::fonts::semibold(heading).strong());
                ui.label(label_text);
                let field = components::field(
                    ui,
                    label_text,
                    &mut edit.text,
                    components::FieldOptions { width: Some(240.0), focus: std::mem::take(&mut edit.focus), ..Default::default() },
                );
                let entered = field.submitted;
                if components::button(ui, crate::i18n::t("Save"), components::Kind::Primary).clicked() || entered {
                    submit = Some((edit.id.clone(), edit.kind, edit.text.clone()));
                }
                if components::button(ui, crate::i18n::t("Cancel"), components::Kind::Ghost).clicked() {
                    cancel = true;
                }
            });
        }
        if cancel {
            self.edit = None;
        }
        if let Some((id, kind, text)) = submit {
            let action = match kind {
                EditKind::Rename => "rename the project",
                EditKind::AddTag => "add the tag",
            };
            let message = match kind {
                EditKind::Rename => "Project renamed.",
                EditKind::AddTag => "Tag added.",
            };
            let result = match store.as_mut() {
                Some(store) => {
                    let update = match kind {
                        EditKind::Rename => store.rename_title(&id, text),
                        EditKind::AddTag => store.add_tag(&id, text),
                    };
                    match update {
                        Ok(()) => store.save(),
                        Err(error) => Err(error),
                    }
                }
                None => Err(io::Error::other("the project library is unavailable")),
            };
            match result {
                Ok(()) => {
                    self.edit = None;
                    self.set_ok(message);
                }
                Err(error) => self.set_error(format!("Could not {action}: {error}")),
            }
        }
    }

    fn show_remove_bar(&mut self, ui: &mut Ui, store: &mut Option<ProjectStore>) {
        let mut remove = None;
        let mut cancel = false;
        if let Some((id, title)) = &self.confirm_remove {
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::i18n::tf("Remove “{title}” from the list? The project files stay on disk.", &[("title", &title.to_string())]));
                if components::button(ui, crate::i18n::t("Remove from list"), components::Kind::Danger).clicked() {
                    remove = Some(id.clone());
                }
                if components::button(ui, crate::i18n::t("Cancel"), components::Kind::Ghost).clicked() {
                    cancel = true;
                }
            });
        }
        if cancel {
            self.confirm_remove = None;
        }
        if let Some(id) = remove {
            self.confirm_remove = None;
            self.selected.remove(&id);
            self.mutate(store, "Removed the project from the list. Its files were not deleted.", |store| store.remove_record(&id));
        }
    }

    fn locate(&mut self, store: &mut Option<ProjectStore>, id: &str) {
        let Some(folder) = rfd::FileDialog::new().set_title("Locate the project folder").pick_folder() else { return };
        let result = match store.as_mut() {
            Some(store) => match store.relocate(id, &folder) {
                Ok(()) => store.save(),
                Err(error) => Err(error),
            },
            None => Err(io::Error::other("the project library is unavailable")),
        };
        match result {
            Ok(()) => {
                self.selected.remove(id);
                self.set_ok("Project relocated.");
            }
            Err(error) => self.set_error(format!("Could not relocate the project: {error}")),
        }
    }

    fn mutate(&mut self, store: &mut Option<ProjectStore>, saved: &str, update: impl FnOnce(&mut ProjectStore) -> io::Result<()>) {
        let result = match store.as_mut() {
            Some(store) => match update(store) {
                Ok(()) => store.save(),
                Err(error) => Err(error),
            },
            None => Err(io::Error::other("the project library is unavailable")),
        };
        match result {
            Ok(()) => self.set_ok(saved),
            Err(error) => self.set_error(format!("Could not update the project library: {error}")),
        }
    }

    fn set_ok(&mut self, text: impl Into<String>) {
        self.status = Some(Status { text: text.into(), error: false });
    }

    fn set_error(&mut self, text: impl Into<String>) {
        self.status = Some(Status { text: text.into(), error: true });
    }
}

/// The size of a project's page-1 thumbnail in the list: a portrait page within the row.
const THUMB: egui::Vec2 = egui::vec2(28.0, 38.0);

/// A full-width navigation row; the selected one carries the accent tint, as in a sidebar.
fn nav_item(ui: &mut Ui, icon: &'static str, text: &str, selected: bool) -> egui::Response {
    crate::widgets::row(ui, crate::widgets::Row::new(text).icon(icon).selected(selected)).response
}

// ponytail: block Trash while a session is open; a future close-and-trash flow must use the close guard.
fn guard_active_trash<'a>(store: &ProjectStore, ids: impl IntoIterator<Item = &'a str>, trashed: bool, active_root: Option<&Path>) -> io::Result<()> {
    if trashed && ids.into_iter().any(|id| store.get(id).is_some_and(|record| Some(record.root.as_path()) == active_root)) {
        return Err(io::Error::other(crate::i18n::t("Close the open project before moving it to Trash.")));
    }
    Ok(())
}

fn can_open(record: &ProjectRecord) -> bool {
    !record.missing && !record.trashed
}

/// A bulk action the current section offers for the selected records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BulkAction {
    Archive,
    Unarchive,
    Trash,
    Restore,
}

impl BulkAction {
    /// Mixed selections only change the records the action applies to.
    fn applies(self, record: &ProjectRecord) -> bool {
        match self {
            BulkAction::Archive => !record.archived && !record.trashed,
            BulkAction::Unarchive => record.archived,
            BulkAction::Trash => !record.trashed,
            BulkAction::Restore => record.trashed,
        }
    }
}

fn bulk_actions(section: Section, rows: &[ProjectRecord], selected: &BTreeSet<String>) -> Vec<BulkAction> {
    let records: Vec<&ProjectRecord> = rows.iter().filter(|record| selected.contains(&record.id)).collect();
    match section {
        Section::Trash => records.iter().any(|record| record.trashed).then_some(BulkAction::Restore).into_iter().collect(),
        Section::Archive => records.iter().any(|record| record.archived).then_some(BulkAction::Unarchive).into_iter().collect(),
        _ => {
            let mut actions = Vec::new();
            if records.iter().any(|record| BulkAction::Archive.applies(record)) {
                actions.push(BulkAction::Archive);
            }
            if records.iter().any(|record| BulkAction::Unarchive.applies(record)) {
                actions.push(BulkAction::Unarchive);
            }
            if records.iter().any(|record| BulkAction::Trash.applies(record)) {
                actions.push(BulkAction::Trash);
            }
            actions
        }
    }
}

fn record_matches(record: &ProjectRecord, section: Section, tag: Option<&str>, query: &str) -> bool {
    let in_section = match section {
        // All is the library minus the trash; Archive is the archived subset of it.
        Section::All => !record.trashed,
        Section::Favorites => record.favorite && !record.trashed,
        Section::Templates => false,
        Section::Workspace => !record.archived && can_open(record),
        Section::Archive => record.archived && !record.trashed,
        Section::Trash => record.trashed,
    };
    if !in_section {
        return false;
    }
    if let Some(tag) = tag
        && !record.tags.iter().any(|existing| existing.eq_ignore_ascii_case(tag))
    {
        return false;
    }
    let query = query.trim().to_lowercase();
    query.is_empty()
        || record.title.to_lowercase().contains(&query)
        || record.root.to_string_lossy().to_lowercase().contains(&query)
        || record.tags.iter().any(|tag| tag.to_lowercase().contains(&query))
}

fn template_matches(kind: TemplateKind, search: &str) -> bool {
    let query = search.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let engine = if kind.label().starts_with("Typst") { "typst" } else { "latex" };
    kind.label().to_lowercase().contains(query.as_str())
        || kind.description().to_lowercase().contains(query.as_str())
        // The card shows the translated description, so that text must match too.
        || crate::i18n::t(kind.description()).to_lowercase().contains(query.as_str())
        // The engine word filters a whole engine; a stray letter must not.
        || engine == query
}

fn template_card(ui: &mut Ui, kind: TemplateKind) -> bool {
    let tokens = theme::tokens(ui);
    let frame = egui::Frame::new()
        .fill(tokens.surface)
        .stroke(egui::Stroke::new(1.0, tokens.separator))
        .corner_radius(theme::radius::CONTAINER)
        .inner_margin(egui::Margin::symmetric(crate::theme::spacing::MD as i8, crate::theme::spacing::MD as i8));
    let response = frame.show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_width(136.0);
            template_thumbnail(ui, kind);
            ui.add_space(crate::theme::spacing::SM);
            ui.label(crate::fonts::semibold(kind.label()).strong().color(tokens.text_primary));
            let tag = if kind.label().starts_with("Typst") { "Typst" } else { "LaTeX" };
            ui.label(RichText::new(tag).small().color(tokens.accent));
            ui.add(egui::Label::new(RichText::new(crate::i18n::t(kind.description())).small().color(tokens.text_secondary)).wrap());
        });
    });
    let response = response.response.interact(egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_stroke(response.rect, 10.0, egui::Stroke::new(1.0, tokens.accent), egui::StrokeKind::Inside);
    }
    response.clicked()
}

fn template_thumbnail(ui: &mut Ui, kind: TemplateKind) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(136.0, 86.0), egui::Sense::hover());
    let painter = ui.painter();
    let tokens = theme::tokens(ui);
    let paper = theme::pdf_page(ui);
    painter.rect_filled(rect, 3.0, paper);
    painter.rect_stroke(rect, 3.0, egui::Stroke::new(1.0, theme::pdf_page_border(ui)), egui::StrokeKind::Inside);
    let ink = theme::pdf_page_text(ui);
    let accent = tokens.accent;
    let left = rect.left() + 12.0;
    let right = rect.right() - 12.0;
    let mut y = rect.top() + 14.0;
    let line = |at: f32, from: f32, to: f32, color: egui::Color32, width: f32| {
        painter.line_segment([egui::pos2(from, at), egui::pos2(to, at)], egui::Stroke::new(width, color));
    };
    match kind {
        TemplateKind::Beamer => {
            painter.rect_stroke(rect.shrink(7.0), 2.0, egui::Stroke::new(1.0, accent), egui::StrokeKind::Inside);
            line(y, left, right - 20.0, accent, 2.5);
            y += 12.0;
            for _ in 0..3 {
                painter.circle_filled(egui::pos2(left + 2.0, y), 1.5, ink);
                line(y, left + 8.0, right - 20.0, ink, 1.2);
                y += 9.0;
            }
        }
        TemplateKind::Letter => {
            line(y, right - 54.0, right, ink, 1.2);
            y += 8.0;
            line(y, right - 44.0, right, ink, 1.2);
            y += 16.0;
            for width in [1.0, 0.92, 0.96, 0.7] {
                line(y, left, left + (right - left) * width, ink, 1.2);
                y += 8.0;
            }
        }
        _ => {
            if kind.label().starts_with("Typst") {
                painter.rect_filled(egui::Rect::from_min_size(egui::pos2(left, y - 4.0), egui::vec2(38.0, 5.0)), 2.0, accent);
                y += 8.0;
            } else {
                line(y, left, left + 58.0, accent, 2.5);
                y += 8.0;
            }
            line(y, left, left + 34.0, ink, 1.6);
            y += 12.0;
            for (width, gap) in [(1.0, 7.0), (0.92, 7.0), (0.98, 7.0), (0.64, 12.0), (0.9, 7.0), (0.76, 7.0)] {
                line(y, left, left + (right - left) * width, ink, 1.2);
                y += gap;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit;

    fn record(title: &str, tags: &[&str], archived: bool, trashed: bool, missing: bool) -> ProjectRecord {
        ProjectRecord {
            id: title.to_lowercase(),
            root: PathBuf::from("/projects").join(title),
            main: None,
            title: title.into(),
            tags: tags.iter().map(|tag| (*tag).to_string()).collect(),
            favorite: false,
            owner: "You".into(),
            created_at: 0,
            modified_at: 0,
            last_opened_at: 0,
            archived,
            trashed,
            missing,
        }
    }

    #[test]
    fn favorites_follow_the_registry_flag_and_hide_trash() {
        let mut paper = record("Paper", &[], false, false, false);
        let other = record("Other", &[], false, false, false);
        assert!(!record_matches(&paper, Section::Favorites, None, ""));
        paper.favorite = true;
        assert!(record_matches(&paper, Section::Favorites, None, ""));
        assert!(!record_matches(&other, Section::Favorites, None, ""));
        let mut binned = record("Bin", &[], false, true, false);
        binned.favorite = true;
        assert!(!record_matches(&binned, Section::Favorites, None, ""));
    }

    #[test]
    fn bulk_actions_follow_section_and_record_state() {
        let paper = record("Paper", &[], false, false, false);
        let archived = record("Archived", &[], true, false, false);
        let trashed = record("Trashed", &[], false, true, false);
        let rows = vec![paper.clone(), archived.clone()];
        let selected: BTreeSet<String> = rows.iter().map(|record| record.id.clone()).collect();
        assert_eq!(bulk_actions(Section::All, &rows, &selected), vec![BulkAction::Archive, BulkAction::Unarchive, BulkAction::Trash]);
        assert_eq!(bulk_actions(Section::Archive, &rows, &selected), vec![BulkAction::Unarchive]);
        let only_trashed: BTreeSet<String> = [trashed.id.clone()].into_iter().collect();
        assert_eq!(bulk_actions(Section::Trash, std::slice::from_ref(&trashed), &only_trashed), vec![BulkAction::Restore]);
        // Mixed selections skip records the action would not change.
        assert!(!BulkAction::Archive.applies(&archived));
        assert!(!BulkAction::Unarchive.applies(&paper));
        assert!(!BulkAction::Trash.applies(&trashed));
        assert!(!BulkAction::Restore.applies(&paper));
    }

    #[test]
    fn trash_guard_checks_entire_selection_before_metadata_changes() {
        let library = tempfile::tempdir().unwrap();
        let active = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut store = ProjectStore::open(library.path()).unwrap();
        let active_record = store.upsert(active.path(), None).unwrap().clone();
        let other_id = store.upsert(other.path(), None).unwrap().id.clone();
        let ids = [other_id.as_str(), active_record.id.as_str()];
        assert!(guard_active_trash(&store, ids, true, Some(&active_record.root)).is_err());
        assert!(!store.get(&other_id).unwrap().trashed);
        assert!(!store.get(&active_record.id).unwrap().trashed);
        assert!(guard_active_trash(&store, [other_id.as_str()], true, Some(&active_record.root)).is_ok());
        assert!(guard_active_trash(&store, ids, false, Some(&active_record.root)).is_ok());
        assert!(guard_active_trash(&store, ids, true, None).is_ok());
        store.set_archived(&active_record.id, true).unwrap();
        assert!(can_open(store.get(&active_record.id).unwrap()));
        assert!(guard_active_trash(&store, ids, true, Some(&active_record.root)).is_err());
    }

    #[test]
    fn bulk_trash_rejects_open_project_and_announces_error() {
        let ctx = crate::fonts::test_context();
        ctx.enable_accesskit();
        let library = tempfile::tempdir().unwrap();
        let active = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let source = active.path().join("main.tex");
        std::fs::write(&source, "unchanged source").unwrap();
        let mut opened = ProjectStore::open(library.path()).unwrap();
        let active_record = opened.upsert(active.path(), None).unwrap().clone();
        let other_id = opened.upsert(other.path(), None).unwrap().id.clone();
        opened.save().unwrap();
        let mut store = Some(opened);
        let mut state = DashboardState::default();
        state.selected.extend([other_id.clone(), active_record.id.clone()]);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let run = |state: &mut DashboardState, store: &mut Option<ProjectStore>, events| {
            let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                state.show(ui, store, None, Some(&active_record.root));
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update.expect("accesskit tree")
        };
        run(&mut state, &mut store, vec![]);
        let tree = run(&mut state, &mut store, vec![]);
        let target = tree
            .nodes
            .iter()
            .find_map(|(id, node)| (node.role() == accesskit::Role::Button && node.label() == Some("Trash selected")).then_some(*id))
            .unwrap();
        run(
            &mut state,
            &mut store,
            vec![egui::Event::AccessKitActionRequest(accesskit::ActionRequest {
                action: accesskit::Action::Click,
                target_node: target,
                target_tree: accesskit::TreeId::ROOT,
                data: None,
            })],
        );
        assert!(state.status.as_ref().is_some_and(|status| status.error && status.text.contains("Close the open project")));
        let tree = run(&mut state, &mut store, vec![]);
        assert!(
            tree.nodes.iter().any(|(_, node)| node.live() == Some(accesskit::Live::Polite)
                && node.label().or(node.value()).is_some_and(|label| label.contains("Close the open project"))),
            "{:#?}",
            tree.nodes
        );
        assert!(!store.as_ref().unwrap().get(&active_record.id).unwrap().trashed);
        assert!(!store.as_ref().unwrap().get(&other_id).unwrap().trashed);
        drop(store.take());
        let persisted = ProjectStore::open(library.path()).unwrap();
        assert!(!persisted.get(&active_record.id).unwrap().trashed);
        assert!(!persisted.get(&other_id).unwrap().trashed);
        store = Some(persisted);
        assert_eq!(std::fs::read_to_string(source).unwrap(), "unchanged source");
        store.as_mut().unwrap().set_trashed(&active_record.id, true).unwrap();
        run(&mut state, &mut store, vec![]);
        let tree = run(&mut state, &mut store, vec![]);
        assert!(!tree.nodes.iter().any(|(_, node)| node.label() == Some("Back to editor")));
    }

    #[test]
    fn filtering_clears_hidden_selection() {
        let ctx = crate::fonts::test_context();
        let library = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let mut store = ProjectStore::open(library.path()).unwrap();
        let a_id = store.upsert(a.path(), Some("Alpha".into())).unwrap().id.clone();
        let b_id = store.upsert(b.path(), Some("Beta".into())).unwrap().id.clone();
        let mut store = Some(store);
        let mut state = DashboardState::default();
        state.selected.extend([a_id.clone(), b_id.clone()]);
        state.search = "Beta".into();
        let mut output = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))), ..Default::default() },
            |ui| {
                state.show(ui, &mut store, None, None);
            },
        );
        output.textures_delta.clear();
        assert!(!state.selected.contains(&a_id));
        assert!(state.selected.contains(&b_id));
    }

    #[test]
    fn opening_requires_present_non_trashed_record() {
        assert!(can_open(&record("Available", &[], false, false, false)));
        assert!(can_open(&record("Archived", &[], true, false, false)));
        assert!(!can_open(&record("Missing", &[], false, false, true)));
        assert!(!can_open(&record("Trashed", &[], false, true, false)));
        assert!(!can_open(&record("Both", &[], false, true, true)));
    }

    #[test]
    fn template_search_matches_labels_descriptions_and_engine() {
        assert!(template_matches(TemplateKind::TypstNote, "typst"));
        assert!(template_matches(TemplateKind::Article, "LaTeX"));
        assert!(template_matches(TemplateKind::Letter, "signature"));
        assert!(template_matches(TemplateKind::Book, "  "));
        assert!(!template_matches(TemplateKind::TypstLetter, "beamer"));
        // A stray letter is not the engine word ("LaTeX article" itself contains an x).
        assert!(!template_matches(TemplateKind::Article, "q"));
        assert!(!template_matches(TemplateKind::TypstNote, "z"));
    }

    #[test]
    fn sections_tags_and_search_filter_records() {
        let paper = record("Paper", &["Thesis"], false, false, false);
        let old = record("Old", &[], true, false, false);
        let gone = record("Gone", &[], false, false, true);
        let bin = record("Bin", &[], false, true, false);

        assert!(record_matches(&paper, Section::All, None, ""));
        assert!(record_matches(&paper, Section::Workspace, None, ""));
        assert!(record_matches(&old, Section::All, None, ""));
        assert!(record_matches(&old, Section::Archive, None, ""));
        assert!(!record_matches(&old, Section::Workspace, None, ""));
        assert!(!record_matches(&gone, Section::Workspace, None, ""));
        assert!(record_matches(&gone, Section::All, None, ""));
        assert!(record_matches(&bin, Section::Trash, None, ""));
        assert!(!record_matches(&bin, Section::All, None, ""));

        assert!(record_matches(&paper, Section::All, Some("thesis"), ""));
        assert!(!record_matches(&paper, Section::All, Some("draft"), ""));
        assert!(record_matches(&paper, Section::All, None, "thesis"));
        assert!(record_matches(&paper, Section::All, None, "projects/paper"));
        assert!(!record_matches(&paper, Section::All, None, "nothing"));
    }

    #[test]
    fn dashboard_without_a_store_shows_an_error() {
        let ctx = crate::fonts::test_context();
        ctx.enable_accesskit();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let mut state = DashboardState::default();
        let mut store: Option<ProjectStore> = None;
        let mut run = || {
            let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                state.show(ui, &mut store, None, None);
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update
        };
        run();
        let tree = run().expect("accesskit tree");
        let labels: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
        assert!(labels.iter().any(|label| label.contains("project library is unavailable")));
        assert!(tree.nodes.iter().any(|(_, node)| node.role() == accesskit::Role::Button && node.label() == Some("New project")));
    }

    #[test]
    fn table_has_no_owner_column_and_sorts_by_header() {
        let ctx = crate::fonts::test_context();
        ctx.enable_accesskit();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let library = tempfile::tempdir().unwrap();
        let (zeta, alpha) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut opened = ProjectStore::open(library.path()).unwrap();
        opened.upsert(zeta.path(), Some("Zeta".into())).unwrap();
        opened.upsert(alpha.path(), Some("Alpha".into())).unwrap();
        let mut store = Some(opened);
        let mut state = DashboardState::default();
        let mut run = |state: &mut DashboardState, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                state.show(ui, &mut store, None, None);
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update.expect("accesskit tree")
        };
        run(&mut state, vec![]);
        let tree = run(&mut state, vec![]);
        assert!(!tree.nodes.iter().any(|(_, node)| node.label().or(node.value()) == Some("Owner")));
        let title = tree
            .nodes
            .iter()
            .find_map(|(id, node)| (node.role() == accesskit::Role::Button && node.label() == Some("Title")).then_some(*id))
            .unwrap();
        let click = egui::Event::AccessKitActionRequest(accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_node: title,
            target_tree: accesskit::TreeId::ROOT,
            data: None,
        });
        run(&mut state, vec![click]);
        assert!(state.sort == SortBy::Title);
    }

    #[test]
    fn empty_state_buttons_sit_under_the_heading_centre() {
        let ctx = crate::fonts::test_context();
        ctx.enable_accesskit();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let mut state = DashboardState::default();
        let mut store: Option<ProjectStore> = None;
        let mut run = || {
            let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                state.show(ui, &mut store, None, None);
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update
        };
        run();
        run();
        let tree = run().expect("accesskit tree");
        let bounds = |label: &str| {
            tree.nodes.iter().filter(|(_, node)| node.label().or(node.value()) == Some(label)).filter_map(|(_, node)| node.bounds()).next_back()
        };
        let heading = bounds("No projects yet").expect("heading");
        let import = bounds("Import project…").expect("import button");
        // The empty-state "New project" is the one on the same row as Import.
        let new = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.label() == Some("New project"))
            .filter_map(|(_, node)| node.bounds())
            .find(|rect| (rect.y0 - import.y0).abs() < 2.0)
            .expect("empty-state new project button");
        let pair = (new.x0 + import.x1) / 2.0;
        let middle = (heading.x0 + heading.x1) / 2.0;
        assert!((pair - middle).abs() < 4.0, "buttons centred at {pair}, heading at {middle}");
    }
}
