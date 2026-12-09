//! The file tree: its rows and menus, and the file actions they start.

use super::*;

impl TypesetCraftApp {
    /// Files dropped on the window are copied into the project root, as Upload does in Overleaf.
    pub(crate) fn import_dropped_files(&mut self, ctx: &egui::Context) {
        let hovering = ctx.input(|input| !input.raw.hovered_files.is_empty());
        if hovering && self.session.project().is_some() {
            let tokens = theme::tokens_ctx(ctx);
            let screen = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("typesetcraft-drop")));
            painter.rect_filled(screen, 0.0, tokens.frame.gamma_multiply(0.85));
            painter.rect_stroke(screen.shrink(12.0), 12.0, egui::Stroke::new(2.0, tokens.accent), egui::StrokeKind::Inside);
            painter.text(
                screen.center(),
                Align2::CENTER_CENTER,
                i18n::t("Drop files to import them into the project"),
                FontId::proportional(theme::text::TITLE),
                tokens.text_primary,
            );
        }
        let dropped: Vec<PathBuf> = ctx.input(|input| {
            input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).filter(|path| !path.as_os_str().is_empty()).collect()
        });
        if dropped.is_empty() {
            return;
        }
        if self.session.project().is_none() {
            self.notify_error(i18n::t("Open a project before importing files"));
            return;
        }
        let mut imported = Vec::new();
        let mut warnings = Vec::new();
        for source in dropped {
            match self.session.execute("project.file.import", &serde_json::json!({ "source": source })) {
                Ok(value) => {
                    imported.push(value["relative"].as_str().unwrap_or_default().to_string());
                    if let Some(warning) = value["warning"].as_str() {
                        warnings.push(warning.to_owned());
                    }
                }
                Err(error) => {
                    warnings.push(error.to_string());
                    break;
                }
            }
        }
        self.finish_import_batch(&imported, &warnings);
    }

    pub(crate) fn finish_import_batch(&mut self, imported: &[String], warnings: &[String]) {
        if !imported.is_empty() {
            self.tree = self.session.project().map(FileTree::build);
            self.notify(i18n::tf("Imported {file}", &[("file", &imported.join(", "))]));
        }
        if !warnings.is_empty() {
            if imported.is_empty() {
                self.notify_error(warnings.join("\n"));
            } else {
                self.notify_error(i18n::tf(
                    "Imported {file}, with errors or warnings: {error}",
                    &[("file", &imported.join(", ")), ("error", &warnings.join("\n"))],
                ));
            }
        }
    }

    pub(crate) fn show_file_mutation_warning(&mut self, value: &serde_json::Value) {
        if let Some(error) = value["warning"].as_str() {
            self.notify_error(i18n::tf("File operation completed with a warning: {error}", &[("error", error)]));
        }
    }

    pub(crate) fn apply_tree_action(&mut self, ctx: &egui::Context, action: TreeAction) {
        match action {
            TreeAction::Open(path) => self.open_file(path),
            TreeAction::Rename(relative) => {
                self.file_action =
                    Some(FileActionState { action: FileAction::Rename, path: relative.clone(), target: Some(relative), error: None, focus: true });
            }
            TreeAction::Delete(relative) => {
                self.file_action =
                    Some(FileActionState { action: FileAction::Delete, path: relative.clone(), target: Some(relative), error: None, focus: true });
            }
            TreeAction::CopyPath(relative) => {
                ctx.copy_text(relative.clone());
                self.notify(i18n::tf("Copied {path}", &[("path", &relative)]));
            }
            TreeAction::NewFileIn(folder) => {
                let name = if self.is_typst() { "new.typ" } else { "new.tex" };
                let path = if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") };
                self.file_action = Some(FileActionState { action: FileAction::New, path, target: None, error: None, focus: true });
            }
            TreeAction::ImportInto(folder) => {
                let Some(source) = rfd::FileDialog::new().set_title(i18n::t("Import a file into the project")).pick_file() else { return };
                let name = source.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                let path = if folder.is_empty() { name } else { format!("{folder}/{name}") };
                match self.session.execute("project.file.import", &serde_json::json!({ "source": source, "path": path })) {
                    Ok(value) => {
                        self.tree = self.session.project().map(FileTree::build);
                        self.notify(i18n::tf("Imported {file}", &[("file", value["relative"].as_str().unwrap_or_default())]));
                        self.show_file_mutation_warning(&value);
                    }
                    Err(error) => self.notify_error(error.to_string()),
                }
            }
        }
    }
}
/// What the user picked on a file-tree row: a click, or an item of its ⋮ / right-click menu.
pub(crate) enum TreeAction {
    Open(PathBuf),
    Rename(String),
    Delete(String),
    CopyPath(String),
    NewFileIn(String),
    ImportInto(String),
}

pub(crate) struct TreePlaces<'a> {
    pub(crate) root: &'a Path,
    pub(crate) active: Option<&'a Path>,
    pub(crate) main: Option<&'a Path>,
}

/// The items of a file's menu, shared by its ⋮ button and its right-click menu.
pub(crate) fn file_menu(ui: &mut Ui, relative: &str, is_main: bool, action: &mut Option<TreeAction>) {
    if components::menu_item(ui, i18n::t("Rename…"), true).clicked() {
        *action = Some(TreeAction::Rename(relative.to_owned()));
        ui.close();
    }
    if components::menu_item(ui, i18n::t("Copy path"), true).clicked() {
        *action = Some(TreeAction::CopyPath(relative.to_owned()));
        ui.close();
    }
    if components::menu_item(ui, i18n::t("Delete…"), !is_main).on_disabled_hover_text(i18n::t("The main file cannot be deleted")).clicked() {
        *action = Some(TreeAction::Delete(relative.to_owned()));
        ui.close();
    }
    components::menu_separator(ui);
    let folder = Path::new(relative).parent().map(|parent| parent.to_string_lossy().into_owned()).unwrap_or_default();
    folder_menu(ui, &folder, action);
}

pub(crate) fn folder_menu(ui: &mut Ui, folder: &str, action: &mut Option<TreeAction>) {
    if components::menu_item(ui, i18n::t("New file…"), true).clicked() {
        *action = Some(TreeAction::NewFileIn(folder.to_owned()));
        ui.close();
    }
    if components::menu_item(ui, i18n::t("Import file…"), true).clicked() {
        *action = Some(TreeAction::ImportInto(folder.to_owned()));
        ui.close();
    }
}

pub(crate) fn show_tree(
    ui: &mut Ui,
    tree: &FileTree,
    prefix: &str,
    parent: Option<Id>,
    places: &TreePlaces<'_>,
    nav: &mut widgets::KeyNav,
    action: &mut Option<TreeAction>,
) {
    let depth = prefix.split('/').filter(|part| !part.is_empty()).count();
    for (name, directory) in &tree.dirs {
        let folder = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        let key = ui.make_persistent_id(("tree-folder", &folder));
        let was_open = ui.data_mut(|data| *data.get_persisted_mut_or(key, true));
        let icon = if was_open { icons::FOLDER_OPEN } else { icons::FOLDER };
        let (header, open) = widgets::persisted_disclosure(ui, key, Some(icon), name, depth);
        nav.add(&header, parent, Some((key, open)));
        header.context_menu(|ui| folder_menu(ui, &folder, action));
        if open {
            show_tree(ui, directory, &folder, Some(header.id), places, nav, action);
        }
    }
    for file in &tree.files {
        let relative = file.path.strip_prefix(places.root).map_or_else(|_| file.name.clone(), |path| path.to_string_lossy().into_owned());
        let is_main = places.main == Some(file.path.as_path());
        let kind = FileKind::from_path(&file.path);
        let icon = match kind {
            FileKind::Tex => icons::FILE_TEX,
            FileKind::Typst => icons::FILE_TYP,
            FileKind::Bib => icons::FILE_BIB,
            FileKind::Image => icons::FILE_IMAGE,
            FileKind::Class | FileKind::Style => icons::FILE,
            FileKind::Other => icons::FILE,
        };
        let selected = places.active == Some(file.path.as_path());
        // Files line up with the folder names above them, past the chevron column.
        let row = widgets::Row::new(&file.name).icon(icon).selected(selected).depth(depth + 1).trailing(if selected { 28.0 } else { 0.0 });
        let widgets::RowResponse { response, after_text } = widgets::row_with_role(ui, row, egui::Role::TreeItem);
        nav.add(&response, parent, None);
        // Non-text files (images, PDFs) cannot open in the editor but keep their menu.
        if response.clicked() && kind.is_text() {
            *action = Some(TreeAction::Open(file.path.clone()));
        }
        response.context_menu(|ui| file_menu(ui, &relative, is_main, action));
        if is_main || selected {
            widgets::overlay(ui, after_text, |ui| {
                if is_main {
                    crate::components::badge(ui, i18n::t("main"), crate::components::Tone::Neutral)
                        .on_hover_text(i18n::t("Main file: compiling starts here"));
                }
                if selected {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let more = icons::icon_button(ui, icons::MORE, &i18n::tf("Actions for {file}", &[("file", &file.name)]));
                        crate::components::menu_for(&more).show(|ui| file_menu(ui, &relative, is_main, action));
                    });
                }
            });
        }
    }
}
