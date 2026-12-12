//! The source editor pane: its toolbar, the two editors, formatting commands and spelling.

use super::*;

impl TypesetCraftApp {
    /// The buffer was replaced or kept after an external change: old undo must not restore it.
    pub(crate) fn reset_editor_after_disk_change(&mut self, ctx: &egui::Context, path: PathBuf) {
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique(("external-reload", &path)), true));
        if let Some((editor_path, id)) = &self.editor_id
            && *editor_path == path
        {
            egui::text_edit::TextEditState::default().store(ctx, *id);
        }
        self.visual_editor.forget_document(&path);
        if let Some(editor) = self.line_editor.as_mut() {
            editor.forget_document(&path);
        }
        self.selection = None;
        self.search.invalidate_match();
        self.activate_document();
    }

    pub(crate) fn resolve_conflict(&mut self, ctx: &egui::Context, theirs: &str, action: dialogs::ConflictAction) {
        let Some(path) = self.session.active_document().map(|document| document.path.clone()) else { return };
        if action == dialogs::ConflictAction::Merge {
            match self.session.execute("file.merge_preview", &serde_json::json!({})) {
                Ok(value) => {
                    self.dialogs.open(dialogs::AppDialog::MergePreview {
                        merged: value["merged"].as_str().unwrap_or_default().to_owned(),
                        conflict: value["conflict"] == true,
                        token: value["token"].as_u64().unwrap_or_default(),
                    });
                }
                Err(error) => self.notify_error(error.to_string()),
            }
            return;
        }
        let command = match action {
            dialogs::ConflictAction::TakeDisk => "file.take_disk",
            dialogs::ConflictAction::KeepMine => "file.keep_mine",
            dialogs::ConflictAction::SaveCopy => "file.save_conflict_copy",
            dialogs::ConflictAction::Merge => return,
        };
        match self.session.execute(command, &serde_json::json!({ "theirs": theirs })) {
            Ok(result) => match action {
                dialogs::ConflictAction::TakeDisk if result["changed"] == true => {
                    self.reset_editor_after_disk_change(ctx, path);
                    self.notify(i18n::t("Loaded the disk version."));
                }
                dialogs::ConflictAction::KeepMine if result["changed"] == true => {
                    self.reset_editor_after_disk_change(ctx, path);
                    self.notify(i18n::t("Saved your version over the disk file."));
                }
                dialogs::ConflictAction::SaveCopy => {
                    self.notify(i18n::tf("Saved your version as {path}.", &[("path", result["path"].as_str().unwrap_or_default())]));
                }
                _ => {}
            },
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    /// Bounded background poll: reload clean files, announce a dirty conflict once.
    pub(crate) fn poll_external_changes(&mut self, ctx: &egui::Context) {
        if self.screen != Screen::Editor || self.pending.is_some() || self.quit_approved || !self.dialogs.open_dialogs().is_empty() {
            return;
        }
        let now = Instant::now();
        if self.external_check_due.is_some_and(|due| now < due) {
            return;
        }
        self.external_check_due = Some(now + Duration::from_secs(2));
        ctx.request_repaint_after(Duration::from_secs(2));
        let Ok(status) = self.session.execute("file.external_status", &serde_json::json!({})) else { return };
        let Some(rows) = status["documents"].as_array() else { return };
        let mut still_changed = std::collections::HashSet::new();
        for row in rows {
            let Some(path) = row["path"].as_str().map(PathBuf::from) else { continue };
            let Some(index) = row["index"].as_u64().and_then(|index| usize::try_from(index).ok()) else { continue };
            if row["deleted"] == true && row["dirty"] == true {
                still_changed.insert(path.clone());
                if self.external_notified.insert(path.clone()) {
                    self.notify_error(i18n::tf(
                        "A source file was deleted on disk: {path}. Your unsaved edits are kept.",
                        &[("path", &path.display().to_string())],
                    ));
                }
                continue;
            }
            if row["changed"] != true {
                continue;
            }
            if row["dirty"] == true {
                still_changed.insert(path.clone());
                if self.external_notified.insert(path.clone()) {
                    self.notify_error(i18n::tf(
                        "A source file changed on disk: {path}. Use File → Compare file with disk.",
                        &[("path", &path.display().to_string())],
                    ));
                }
            } else if self.session.execute("file.reload_clean", &serde_json::json!({ "index": index })).is_ok() {
                if self.session.active_index() == Some(index) {
                    self.reset_editor_after_disk_change(ctx, path.clone());
                } else {
                    self.visual_editor.forget_document(&path);
                    if let Some(editor) = self.line_editor.as_mut() {
                        editor.forget_document(&path);
                    }
                }
            }
        }
        self.external_notified.retain(|path| still_changed.contains(path));
    }

    /// Insert a figure designer result only when its image is a real file inside the project.
    pub(crate) fn insert_figure_snippet(&mut self, path: &str, source: &str) {
        let Some(root) = self.session.project().map(|project| project.root().to_path_buf()) else {
            self.notify_error(i18n::t("Open a project before inserting a figure"));
            return;
        };
        let image = root.join(path);
        let ok = image.canonicalize().ok().is_some_and(|image| image.starts_with(&root) && image.is_file());
        if !ok {
            self.notify_error(i18n::tf("Image not found in the project: {path}", &[("path", path)]));
            return;
        }
        self.insert_text_at_cursor(source);
    }

    /// Semantic details for the citation or reference under the caret.
    pub(crate) fn open_semantic_info(&mut self) {
        match self.semantic_text(self.cursor_char) {
            Ok(Some(text)) => {
                self.dialogs.open(dialogs::AppDialog::SemanticInfo { text });
            }
            Ok(None) => {
                self.dialogs.open(dialogs::AppDialog::SemanticInfo { text: i18n::t("Nothing under the caret.").to_owned() });
            }
            Err(error) => self.notify_error(error),
        }
    }

    /// Citation or label information at char `offset`; `None` when the token is neither.
    pub(crate) fn semantic_text(&mut self, offset: usize) -> Result<Option<String>, String> {
        let result = self.session.execute("semantic.hover", &serde_json::json!({ "offset": offset })).map_err(|error| error.to_string())?;
        let text = match &result["result"] {
            serde_json::Value::Null => return Ok(None),
            value if value["kind"] == "markdown" => value["markdown"].as_str().unwrap_or_default().to_owned(),
            value if value["kind"] == "citation" => format!(
                "{} ({})\n{}\n{}:{}",
                value["title"].as_str().unwrap_or("Untitled"),
                value["year"].as_str().unwrap_or(""),
                value["author"].as_str().unwrap_or(""),
                value["file"].as_str().unwrap_or(""),
                value["line"].as_u64().unwrap_or(0)
            ),
            value => {
                let key = value["key"].as_str().unwrap_or_default();
                if value["defined"].as_bool() == Some(true) {
                    i18n::tf("Label {key} is defined in the project.", &[("key", key)])
                } else {
                    i18n::tf("Label {key} is not defined in the project.", &[("key", key)])
                }
            }
        };
        Ok(Some(text))
    }

    /// Compile one built-in template in a throwaway folder and show its first page.
    pub(crate) fn render_template_preview(&mut self, ctx: &egui::Context, kind: TemplateKind) {
        // The templates are compiled into the binary, so one render per kind is good for the session.
        if let Some(texture) = self.template_previews.get(&kind) {
            self.dialogs.open(dialogs::AppDialog::TemplatePreview { texture: texture.clone() });
            return;
        }
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |age| age.as_nanos());
        let dir = std::env::temp_dir().join(format!("typesetcraft-template-{}-{stamp}", std::process::id()));
        let build = (|| -> Result<egui::TextureHandle, String> {
            std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
            std::fs::write(dir.join(kind.file()), kind.content()).map_err(|error| error.to_string())?;
            for (relative, body) in kind.files() {
                let path = dir.join(relative);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                std::fs::write(path, body).map_err(|error| error.to_string())?;
            }
            let project = typesetcraft_project::Project::open(&dir).map_err(|error| error.to_string())?;
            let toolchain = typesetcraft_build::Toolchain::detect();
            let plan = typesetcraft_build::plan_trusted(&project, &toolchain, None).map_err(|error| error.to_string())?;
            let outcome =
                typesetcraft_build::run(&plan, std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false))).map_err(|error| error.to_string())?;
            if !outcome.success || !outcome.pdf_ready {
                return Err("the template did not compile; check the compiler is installed".into());
            }
            let bytes = std::fs::read(&plan.pdf_path).map_err(|error| error.to_string())?;
            let image = crate::math_preview::rasterize_width(&bytes, 480.0)?;
            Ok(ctx.load_texture("template-preview", image, egui::TextureOptions::LINEAR))
        })();
        let _ = std::fs::remove_dir_all(&dir);
        match build {
            Ok(texture) => {
                self.template_previews.insert(kind, texture.clone());
                self.dialogs.open(dialogs::AppDialog::TemplatePreview { texture });
            }
            Err(error) => self.notify_error(i18n::tf("Could not render the template: {error}", &[("error", &error)])),
        }
    }

    /// Import a ZIP as a new project folder, then open it through the normal close guard.
    pub(crate) fn import_zip_project(&mut self, ctx: &egui::Context) {
        let Some(zip) = rfd::FileDialog::new().add_filter(i18n::t("ZIP archive"), &["zip"]).pick_file() else { return };
        let Some(parent) = rfd::FileDialog::new().set_title(i18n::t("Choose where to create the project")).pick_folder() else { return };
        let stem = zip.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into());
        let dest = parent.join(stem);
        match self.session.execute("project.import_zip", &serde_json::json!({ "zip": zip, "dest": dest })) {
            Ok(value) => {
                let count = value["files"].as_u64().unwrap_or(0);
                self.notify(i18n::tf("Imported {count} file(s)", &[("count", &count.to_string())]));
                self.request_release(ctx, Release::Open { root: dest, main: None });
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    /// Move stored comment anchors after a transaction that changed these files.
    pub(crate) fn relocate_comment_anchors(&mut self, paths: &[PathBuf]) {
        let (Some(root), Some(directory)) = (self.session.project().map(|project| project.root().to_path_buf()), crate::recovery_directory()) else {
            return;
        };
        let file = crate::comments_store::path(&directory, &root);
        let mut comments = crate::comments_store::load(&file);
        if comments.is_empty() {
            return;
        }
        let mut changed = false;
        for comment in &mut comments {
            let Some(target) =
                paths.iter().find(|path| path.strip_prefix(&root).ok().is_some_and(|relative| relative.to_string_lossy() == comment.file))
            else {
                continue;
            };
            let text = self
                .session
                .documents()
                .iter()
                .find(|document| &document.path == target)
                .map(|document| document.text.clone())
                .or_else(|| self.session.project().and_then(|project| project.read_text(target).ok()));
            let Some(text) = text else { continue };
            let moved = crate::comments_store::relocate(comment, &text);
            if moved != *comment {
                *comment = moved;
                changed = true;
            }
        }
        if changed {
            let _ = crate::comments_store::save(&file, &comments);
        }
    }

    /// Local review comments with quote anchors and visible stale state.
    pub(crate) fn open_comments(&mut self) {
        let (Some(root), Some(directory)) = (self.session.project().map(|project| project.root().to_path_buf()), crate::recovery_directory()) else {
            self.notify_error(i18n::t("Open a project before adding comments"));
            return;
        };
        let path = crate::comments_store::path(&directory, &root);
        let list = crate::comments_store::load(&path);
        let anchor = self.selection.as_ref().and_then(|(path, start, end)| {
            let document = self.session.active_document()?;
            if document.path != *path || end <= start {
                return None;
            }
            let chars: Vec<char> = document.text.chars().collect();
            if *end > chars.len() {
                return None;
            }
            Some((document.relative.clone(), *start, *end, chars[*start..*end].iter().collect()))
        });
        let stale: Vec<bool> = list
            .iter()
            .map(|comment| {
                let text = self
                    .session
                    .documents()
                    .iter()
                    .find(|document| document.relative == comment.file)
                    .map(|document| document.text.clone())
                    .or_else(|| self.session.project().and_then(|project| project.read_text(&root.join(&comment.file)).ok()));
                text.is_none_or(|text| !crate::comments_store::anchored(comment, &text))
            })
            .collect();
        self.dialogs.open(dialogs::AppDialog::Comments { list, stale, selected: None, text: String::new(), anchor, focus: true });
    }

    /// User snippets stored next to the recovery drafts.
    pub(crate) fn open_snippets(&mut self) {
        let Some(path) = crate::recovery_directory().map(|directory| directory.join("snippets.json")) else {
            self.notify_error(i18n::t("The user settings folder is unavailable"));
            return;
        };
        let list = crate::snippets_store::load(&path);
        self.dialogs.open(dialogs::AppDialog::Snippets { list, name: String::new(), body: String::new(), selected: None, focus: true });
    }

    /// Structured table-cell editor: only the chosen cell's bytes change.
    pub(crate) fn open_table_cells(&mut self) {
        let value = match self.session.execute("tables.cells", &serde_json::json!({})) {
            Ok(value) => value,
            Err(error) => {
                self.notify_error(error.to_string());
                return;
            }
        };
        let file = value["file"].as_str().unwrap_or_default().to_owned();
        let mut cells = Vec::new();
        for table in value["tables"].as_array().into_iter().flatten() {
            let number = table["index"].as_u64().unwrap_or(1) as usize;
            for cell in table["cells"].as_array().into_iter().flatten() {
                cells.push(dialogs::TableCellRow {
                    table: number,
                    row: cell["row"].as_u64().unwrap_or(1) as usize,
                    column: cell["column"].as_u64().unwrap_or(1) as usize,
                    text: cell["text"].as_str().unwrap_or_default().to_owned(),
                    start: cell["start"].as_u64().unwrap_or(0) as usize,
                    end: cell["end"].as_u64().unwrap_or(0) as usize,
                });
            }
        }
        if cells.is_empty() {
            self.notify_error(i18n::t("No editable table cells found"));
            return;
        }
        self.dialogs.open(dialogs::AppDialog::TableCells { file, cells, selected: None, text: String::new() });
    }

    /// Structured section-title editor: only the heading's title bytes change.
    pub(crate) fn open_headings(&mut self) {
        let value = match self.session.execute("headings.list", &serde_json::json!({})) {
            Ok(value) => value,
            Err(error) => {
                self.notify_error(error.to_string());
                return;
            }
        };
        let file = value["file"].as_str().unwrap_or_default().to_owned();
        let headings: Vec<dialogs::HeadingRow> = value["headings"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|heading| dialogs::HeadingRow {
                line: heading["line"].as_u64().unwrap_or(0) as u32,
                level: heading["level"].as_u64().unwrap_or(1) as u8,
                title: heading["title"].as_str().unwrap_or_default().to_owned(),
                start: heading["start"].as_u64().unwrap_or(0) as usize,
                end: heading["end"].as_u64().unwrap_or(0) as usize,
            })
            .collect();
        if headings.is_empty() {
            self.notify_error(i18n::t("No section headings found"));
            return;
        }
        self.dialogs.open(dialogs::AppDialog::Headings { file, headings, selected: None, title: String::new() });
    }

    /// Keeps the Equation designer's live preview in step with the formula typed there; stale
    /// runs are cancelled by [`math_preview::MathPreview`] and never touch the source.
    pub(crate) fn poll_equation_preview(&mut self, ctx: &egui::Context) {
        let dialog = craft_ui::dialog::dialog_id("equation-designer");
        // Compiling is a build action: without the project's approval the dialog keeps its hint.
        let trusted = self.build_trusted;
        let formula = self.dialogs.get_mut_by_id::<dialogs::AppDialog>(dialog).and_then(|dialog| match dialog {
            dialogs::AppDialog::EquationDesigner { state, .. } => Some(state.formula.clone()),
            _ => None,
        });
        let body = if trusted { formula } else { None }.filter(|formula| !formula.trim().is_empty()).map(|formula| {
            let formula = formula.trim();
            if formula.starts_with("\\begin{") { format!("\n{formula}\n") } else { format!("\\[\n{formula}\n\\]\n") }
        });
        let TypesetCraftApp { equation_designer_preview, session, .. } = self;
        if trusted {
            equation_designer_preview.update(ctx, body, || math_inputs(session));
        } else {
            equation_designer_preview.clear();
        }
        let shown = equation_designer_preview.shown().cloned();
        if let Some(dialogs::AppDialog::EquationDesigner { preview, preview_enabled, .. }) = self.dialogs.get_mut_by_id::<dialogs::AppDialog>(dialog)
        {
            *preview = shown;
            *preview_enabled = trusted;
        }
    }

    /// Show local Git status; every action stays local and opt-in.
    pub(crate) fn open_git(&mut self) {
        let value = match self.session.execute("git.status", &serde_json::json!({})) {
            Ok(value) => value,
            Err(error) => {
                self.notify_error(error.to_string());
                return;
            }
        };
        self.dialogs.open(dialogs::AppDialog::Git {
            available: value["available"] == true,
            repository: value["repository"] == true,
            status: value["status"].as_str().unwrap_or_default().to_owned(),
            history: value["history"].as_str().unwrap_or_default().to_owned(),
            diff: value["diff"].as_str().unwrap_or_default().to_owned(),
            message: String::new(),
            focus: true,
        });
    }

    /// Run the conservative submission scan and open its issue list.
    pub(crate) fn open_preflight(&mut self) {
        self.refresh_pdf_freshness();
        let stale = self.loaded_pdf.is_some() && self.pdf_freshness != PdfFreshness::UpToDate;
        let value = match self.session.execute("project.preflight", &serde_json::json!({})) {
            Ok(value) => value,
            Err(error) => {
                self.notify_error(error.to_string());
                return;
            }
        };
        let Some(root) = self.session.project().map(|project| project.root().to_path_buf()) else { return };
        let mut issues = Vec::new();
        for issue in value["issues"].as_array().into_iter().flatten() {
            let key = issue["key"].as_str().unwrap_or_default();
            let message = match issue["kind"].as_str() {
                Some("citation") => i18n::tf("Citation {key} is not in the bibliography", &[("key", key)]),
                Some("reference") => i18n::tf("Reference {key} has no label", &[("key", key)]),
                Some("writing") => i18n::tf("Repeated word “{key}”", &[("key", key)]),
                Some("typeset") => key.to_owned(),
                _ => i18n::tf("Image {path} does not exist", &[("path", key)]),
            };
            let file = issue["file"].as_str().map(|relative| root.join(relative));
            issues.push(dialogs::PreflightIssue { message, file, line: issue["line"].as_u64().unwrap_or(0) as u32 });
        }
        if stale {
            issues.push(dialogs::PreflightIssue {
                message: i18n::t("The PDF is not current; compile before submitting.").to_owned(),
                file: None,
                line: 0,
            });
        }
        self.dialogs.open(dialogs::AppDialog::Preflight { issues });
    }

    /// Reload the active file from disk when it is clean.
    pub(crate) fn reload_clean_file(&mut self, ctx: &egui::Context) {
        let Some(path) = self.session.active_document().map(|document| document.path.clone()) else { return };
        match self.session.execute("file.reload_clean", &serde_json::json!({})) {
            Ok(result) if result["changed"] == true => self.reset_editor_after_disk_change(ctx, path),
            Ok(_) => {}
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn undo_redo(&mut self, ctx: &egui::Context, redo: bool) {
        let Some(active) = self.session.active_index() else { return };
        let Some((_, editor)) = self.editor_id.clone() else { return };
        let custom = if self.editor_mode == EditorMode::Visual { Some(&mut self.visual_editor) } else { self.line_editor.as_mut() };
        if let Some(line_editor) = custom {
            let Some(document) = self.session.document_mut(active) else { return };
            if line_editor.undo_redo(ctx, editor, &mut document.text, redo) {
                self.session.mark_dirty(active);
                self.autosave_revision = self.session.revision();
            }
            ctx.memory_mut(|memory| memory.request_focus(editor));
            return;
        }
        let Some(document) = self.session.document(active) else { return };
        let mut state = egui::text_edit::TextEditState::load(ctx, editor).unwrap_or_default();
        let current =
            (state.cursor.char_range().unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(0))), document.text.clone());
        let mut undo = state.undoer();
        let next = if redo { undo.redo(&current) } else { undo.undo(&current) }.cloned();
        let Some((range, text)) = next else { return };
        let Some(document) = self.session.document_mut(active) else { return };
        document.text = text;
        self.session.mark_dirty(active);
        self.autosave_revision = self.session.revision();
        state.cursor.set_char_range(Some(range));
        state.set_undoer(undo);
        state.store(ctx, editor);
        ctx.memory_mut(|memory| memory.request_focus(editor));
    }

    /// Applies a Format or Insert command to the selection (or the cursor) of the active file.
    pub(crate) fn apply_format(&mut self, action: format::FormatAction) {
        let Some(document) = self.session.active_document() else {
            self.notify_error(i18n::t("Open a source file before inserting text"));
            return;
        };
        let path = document.path.clone();
        let text = document.text.clone();
        let typst = FileKind::from_path(&path) == FileKind::Typst;
        let (start, end) = match &self.selection {
            Some((selected, start, end)) if *selected == path => (*start, *end),
            _ => (self.cursor_char, self.cursor_char),
        };
        let edit = format::apply(action, &text, start, end, typst);
        let original: String = text.chars().skip(edit.start).take(edit.end - edit.start).collect();
        if original == edit.text {
            return;
        }
        let result = if edit.start == edit.end {
            self.session.execute("file.insert", &serde_json::json!({ "offset": edit.start, "text": edit.text }))
        } else {
            self.session.execute(
                "editor.replace_range",
                &serde_json::json!({ "path": path, "start": edit.start, "end": edit.end, "original": original, "replacement": edit.text }),
            )
        };
        match result {
            Ok(_) => {
                self.selection = None;
                self.editor_cursor = Some((path, edit.cursor));
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn select_all(&mut self, ctx: &egui::Context) {
        let Some((_, editor)) = self.editor_id.clone() else { return };
        let Some(count) = self.session.active_document().map(|document| document.text.chars().count()) else { return };
        let mut state = egui::text_edit::TextEditState::load(ctx, editor).unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(count))));
        state.store(ctx, editor);
        ctx.memory_mut(|memory| memory.request_focus(editor));
    }

    pub(crate) fn insert_text_at_cursor(&mut self, text: &str) {
        let Some(document) = self.session.active_document() else {
            self.notify_error(i18n::t("Open a source file before inserting text"));
            return;
        };
        let path = document.path.clone();
        match self.session.execute("file.insert", &serde_json::json!({ "offset": self.cursor_char, "text": text })) {
            Ok(value) => {
                if let Some(offset) = value.get("offset").and_then(serde_json::Value::as_u64) {
                    self.editor_cursor = Some((path, offset as usize));
                }
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn insert_citation(&mut self, key: &str) {
        let Some(document) = self.session.active_document() else {
            self.notify_error(i18n::t("Open a .tex file before inserting a citation"));
            return;
        };
        let path = document.path.clone();
        let text = format!("\\cite{{{key}}}");
        let params = serde_json::json!({ "offset": self.cursor_char, "text": text });
        match self.session.execute("file.insert", &params) {
            Ok(value) => {
                if let Some(offset) = value.get("offset").and_then(serde_json::Value::as_u64) {
                    self.editor_cursor = Some((path, offset as usize));
                }
                self.cite_open = false;
                self.notify(i18n::tf("Inserted citation {key}", &[("key", key)]));
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn show_editor(&mut self, ui: &mut Ui) {
        let Some(active) = self.session.active_index() else {
            self.show_welcome(ui);
            return;
        };

        let tabs: Vec<(String, bool)> = self.session.documents().iter().map(|document| (document.relative.clone(), document.dirty)).collect();
        let mut switch_to = None;
        let mut close = None;
        let mut tab_ids = Vec::new();
        let actions_height = theme::size::TAB_BAR;
        // New files come from the file panel's +; the tab row holds only tabs.
        ui.horizontal(|ui| {
            ui.add_space(theme::size::PAD);
            let full_width = ui.available_width();
            ui.allocate_ui_with_layout(vec2(full_width, actions_height), Layout::left_to_right(Align::Center), |ui| {
                ScrollArea::horizontal().id_salt("editor-tabs").max_height(actions_height).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (index, (label, dirty)) in tabs.iter().enumerate() {
                            let close_label = i18n::tf("Close {file}", &[("file", label)]);
                            let response = widgets::editor_tab(ui, label, *dirty, active == index, &close_label);
                            tab_ids.push(response.tab.id);
                            if response.tab.clicked() {
                                switch_to = Some(index);
                            }
                            if response.close.clicked() {
                                close = Some(index);
                            }
                        }
                    });
                });
            });
        });
        theme::rule(ui);
        let mut toolbar_insert = None;
        let mut toolbar_cite = false;
        let mut toolbar_format = None;
        // The formatting row: the same side padding as the tab row, 4 px between the buttons of a
        // group and a hairline between groups: [Undo Redo] | [H] | [B I …] … [Code Reading] | [Find Settings].
        Frame::new().inner_margin(Margin::symmetric(theme::size::PAD as i8, 0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(theme::size::TOOLBAR);
                ui.spacing_mut().item_spacing.x = theme::spacing::XS;
                if icons::icon_button(ui, icons::UNDO, i18n::t("Undo")).clicked() {
                    self.undo_redo(ui.ctx(), false);
                }
                if icons::icon_button(ui, icons::REDO, i18n::t("Redo")).clicked() {
                    self.undo_redo(ui.ctx(), true);
                }
                theme::vrule(ui);
                // As in Overleaf: heading level ▾, bold, italic, then the rest behind "…".
                let heading = components::menu_button(ui, "H", None);
                heading.response.clone().on_hover_text(i18n::t("Section heading level"));
                components::menu_for(&heading).show(|ui| {
                    if let Some(action) = heading_menu(ui) {
                        toolbar_format = Some(action);
                    }
                });
                theme::vrule(ui);
                if icons::icon_button(ui, icons::BOLD, i18n::t("Bold")).clicked() {
                    toolbar_format = Some(format::FormatAction::Bold);
                }
                if icons::icon_button(ui, icons::ITALIC, i18n::t("Italic")).clicked() {
                    toolbar_format = Some(format::FormatAction::Italic);
                }
                let more = icons::icon_button(ui, icons::MORE, i18n::t("More editor toolbar items"));
                components::menu_for(&more).show(|ui| {
                    let typst = self.is_typst();
                    ui.horizontal(|ui| {
                        if icons::icon_button(ui, icons::MATH, i18n::t("Math")).clicked() {
                            toolbar_format = Some(format::FormatAction::Math);
                            ui.close();
                        }
                        if !typst && icons::icon_button(ui, icons::FONT_SYMBOL, i18n::t("Symbol")).clicked() {
                            self.symbol_open = true;
                            self.symbol_focus = true;
                            ui.close();
                        }
                        if icons::icon_button(ui, icons::LINK, i18n::t("Link")).clicked() {
                            toolbar_format = Some(format::FormatAction::Link);
                            ui.close();
                        }
                        if icons::icon_button(ui, icons::CROSS_REFERENCE, i18n::t("Cross reference")).clicked() {
                            toolbar_format = Some(format::FormatAction::CrossReference);
                            ui.close();
                        }
                        if icons::icon_button_enabled(ui, icons::CITE, i18n::t("Citation"), !typst).clicked() {
                            toolbar_cite = true;
                            ui.close();
                        }
                        if icons::icon_button(ui, icons::FILE_IMAGE, i18n::t("Figure")).clicked() {
                            toolbar_insert = Some(if typst { TYPST_FIGURE } else { LATEX_FIGURE });
                            ui.close();
                        }
                        if icons::icon_button(ui, icons::TABLE, i18n::t("Table")).clicked() {
                            toolbar_insert = Some(if typst { TYPST_TABLE } else { LATEX_TABLE });
                            ui.close();
                        }
                        if icons::icon_button(ui, icons::LIST, i18n::t("Bullet list")).clicked() {
                            toolbar_format = Some(format::FormatAction::BulletList);
                            ui.close();
                        }
                        if icons::icon_button(ui, icons::LIST_NUMBERED, i18n::t("Numbered list")).clicked() {
                            toolbar_format = Some(format::FormatAction::NumberedList);
                            ui.close();
                        }
                    });
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icons::icon_button(ui, icons::SEARCH, i18n::t("Find in file")).clicked() {
                        self.search.open(false);
                    }
                    // Editor options live in Settings; the old "Editing" menu duplicated them and read
                    // like Overleaf's track-changes mode.
                    if icons::icon_button(ui, icons::SETTINGS, i18n::t("Editor settings")).clicked() {
                        self.open_settings(ui.ctx(), dialogs::SettingsTab::Editor);
                    }
                    theme::vrule(ui);
                    // Code edits; Reading is the read-only formatted view. Laid out right to left, so
                    // the entries are listed in reading order and the control keeps it.
                    let selected = usize::from(self.editor_mode == EditorMode::Visual);
                    if let Some(index) = widgets::toolbar_switch(ui, "typesetcraft-editor-view", &[i18n::t("Code"), i18n::t("Visual")], selected) {
                        self.editor_mode = if index == 1 { EditorMode::Visual } else { EditorMode::Source };
                    }
                    // The file and section path fills the space between the two groups.
                    if self.show_breadcrumbs {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| self.show_breadcrumbs(ui));
                    }
                });
            })
        });
        if let Some(text) = toolbar_insert {
            self.insert_text_at_cursor(text);
        }
        if let Some(action) = toolbar_format {
            self.apply_format(action);
        }
        if toolbar_cite {
            self.cite_open = true;
            self.cite_query.clear();
        }
        theme::rule(ui);
        if let Some(index) = switch_to {
            self.set_active_document(index);
        }
        if let Some(index) = close {
            self.request_release(ui.ctx(), Release::CloseTab(index));
            if self.pending.is_some() {
                ui.disable();
            }
        }
        let Some(active) = self.session.active_index() else {
            self.show_welcome(ui);
            return;
        };

        let goto = self.editor_goto.clone();
        let mut goto_line = None;
        if let Some((path, line)) = &goto
            && self.session.documents().get(active).is_some_and(|document| &document.path == path)
        {
            goto_line = Some(*line);
            self.editor_goto = None;
        }
        let cursor_target = self.editor_cursor.clone();
        let mut target_char = None;
        if let Some((path, offset)) = &cursor_target
            && self.session.documents().get(active).is_some_and(|document| &document.path == path)
        {
            target_char = Some(*offset);
            self.editor_cursor = None;
        }

        let active_path = self.session.document(active).map(|document| document.path.clone());
        let spell_ranges = self.spell_char_ranges(active_path.as_deref());
        let selected = self.selection.clone().filter(|(path, start, end)| Some(path) == active_path.as_ref() && start < end);
        let mut rewrite_request = None;
        if self.pending.is_some() {
            ui.disable();
        }

        let palette = highlight::Palette::from_visuals(ui.visuals());
        let font = FontId::monospace(self.editor_font_size);
        let line_height = ui.text_style_height(&TextStyle::Monospace) * self.editor_font_size / 13.0;
        let mut cursor = self.cursor;
        let mut cursor_char = self.cursor_char;
        // egui reports the cursor only while the editor has focus; keep the last selection so a
        // Format menu or toolbar click (which takes focus) still acts on it.
        let mut selection = self.selection.clone();
        let mut dirty = false;
        let pending_draft = self.session.document(active).is_some_and(|document| self.session.has_pending_draft(&document.path));
        if pending_draft {
            ui.label(i18n::t("This file has an unsaved draft. Use File → Restore Unsaved Changes to continue editing."));
        }

        if let Some(path) = self.session.document(active).map(|document| document.path.clone()) {
            let id = ui.make_persistent_id(("typesetcraft-source", &path));
            if ui.ctx().data_mut(|data| data.remove_temp::<bool>(egui::Id::unique(("external-reload", &path)))).unwrap_or(false) {
                egui::text_edit::TextEditState::default().store(ui.ctx(), id);
            }
            self.editor_id = Some((path.clone(), id));
            let search_target = match self.search.show(ui, id, &mut self.session) {
                Ok(target) => target,
                Err(error) => {
                    self.notify_error(error.to_string());
                    None
                }
            };
            if let Some((path, start, end)) = &selected {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(i18n::t("Rewrite selection")).small().weak());
                    let (kind, density) = (components::Kind::Secondary, components::Density::Compact);
                    if components::button_with(ui, i18n::t("Fix grammar"), kind, None, density, true).clicked() {
                        rewrite_request = Some(("grammar".to_string(), path.clone(), *start, *end));
                    }
                    if components::button_with(ui, i18n::t("Make concise"), kind, None, density, true).clicked() {
                        rewrite_request = Some(("concise".to_string(), path.clone(), *start, *end));
                    }
                });
            }
            if let Some((action, path, start, end)) = rewrite_request.take() {
                self.begin_rewrite(action, path, start, end);
            }
            if !pending_draft
                && goto_line.is_none()
                && target_char.is_none()
                && search_target.is_none()
                && let Err(error) = self.suggestions.show(ui, id, &mut self.session)
            {
                self.notify_error(error.to_string());
            }
            if self.editor_mode == EditorMode::Visual {
                let errors: Vec<_> = self.visual_assets.errors().map(str::to_owned).collect();
                if !errors.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(i18n::t("Visual preview failed")).on_hover_text(errors.join("\n"));
                        if components::button_with(
                            ui,
                            i18n::t("Retry visual previews"),
                            components::Kind::Secondary,
                            None,
                            components::Density::Compact,
                            true,
                        )
                        .clicked()
                        {
                            self.visual_assets.retry_failed();
                        }
                    });
                }
            }
            let workspace_restoring = self.workspace_restore_pending;
            let Some(document) = self.session.document_mut(active) else { return };
            let is_typst = FileKind::from_path(&path) == FileKind::Typst;
            let index = self.text_index.update(&document.text);
            let char_count = index.char_count();
            let (target_offset, target_line) = if let Some(offset) = target_char {
                let offset = offset.min(char_count);
                (Some(offset), Some(line_col(&document.text, offset).0))
            } else if let Some(line) = goto_line {
                (Some(char_offset_for_line(&document.text, line).min(char_count)), Some(line))
            } else {
                (None, None)
            };
            if let Some(offset) = target_offset {
                let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(offset))));
                state.store(ui.ctx(), id);
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            let saved_scroll = self.workspace_scroll_pending.take_if(|(pending, _)| pending == &path);
            let target_line = search_target
                .map(|offset| line_col(&document.text, offset).0)
                .or_else(|| if saved_scroll.is_some() && goto_line.is_none() { None } else { target_line });
            let scroll_offset = target_line.map(|line| ((line.saturating_sub(1)) as f32 * line_height - ui.available_height() * 0.45).max(0.0));
            // The equation preview runs TeX, so it waits for the same approval as a build.
            let math_enabled = self.equation_preview && self.build_trusted && !is_typst;
            let math_hint = self.equation_preview && !self.build_trusted && !is_typst;
            let mut math_found: Option<(String, egui::Pos2)> = None;
            let mut visual_wanted: Vec<visual_assets::Asset> = Vec::new();
            let wrap = self.line_wrap;
            let longest_line = index.longest_line();
            let content_width = if wrap { ui.available_width() } else { (64.0 + longest_line as f32 * 8.0).max(ui.available_width()) };
            let mut scroll =
                if wrap { ScrollArea::vertical() } else { ScrollArea::both() }.id_salt(("typesetcraft-editor", &path)).auto_shrink([false, false]);
            if let Some(offset) = scroll_offset {
                scroll = scroll.vertical_scroll_offset(offset);
            } else if let Some((_, offset)) = saved_scroll {
                scroll = scroll.scroll_offset(egui::vec2(offset[0], offset[1]));
            }
            // The code sits straight on the editor's card, whose `surface` fill is the code colour
            // (`palette.background`). A second filled frame here drew its own bottom corners over
            // the card's and left a half-tone square outside the 6 px curve.
            debug_assert_eq!(palette.background, theme::tokens(ui).surface, "the card fill must be the code colour");
            let mut hover_probe: Option<(usize, egui::Pos2)> = None;
            ui.scope(|ui| {
                let output = scroll.show(ui, |ui| {
                    ui.set_width(content_width);
                    ui.add_space(theme::spacing::XS);
                    let highlight_cache = &mut self.highlight_cache;
                    let text_index = &mut self.text_index;
                    // `--line-editor`: the P2b spike in place of `TextEdit`.
                    // Visual always runs on the line editor; Code on it too with `--line-editor`.
                    let visual = self.editor_mode == EditorMode::Visual;
                    let editor = if visual { Some(&mut self.visual_editor) } else { self.line_editor.as_mut() };
                    if let Some(line_editor) = editor {
                        let options = line_editor::Options {
                            visual,
                            font: &font,
                            palette: &palette,
                            typst: is_typst,
                            wrap,
                            interactive: !pending_draft,
                            escape: self.suggestions.visible(),
                            spelling: &spell_ranges,
                            spelling_color: theme::error(ui),
                            pictures: visual.then(|| self.visual_assets.ready()),
                            math_note: Some(if self.build_trusted {
                                i18n::t("Typesetting the formula…")
                            } else {
                                i18n::t("Approve compiling to see the typeset formula")
                            }),
                        };
                        let output = line_editor.show(ui, id, &path, &mut document.text, highlight_cache, text_index, &options);
                        visual_wanted = output.wanted.clone();
                        let editor_name = i18n::tf("Source of {file}", &[("file", &document.relative)]);
                        ui.ctx().accesskit_node_builder(output.response.id, |node| node.set_label(editor_name));
                        if output.changed {
                            dirty = true;
                        }
                        if let Some((index, secondary)) = output.cursor {
                            selection = (index != secondary).then(|| (path.clone(), index.min(secondary), index.max(secondary)));
                            cursor = text_index.update(&document.text).line_col(index);
                            cursor_char = index;
                        }
                        if (math_enabled || math_hint)
                            && output.response.has_focus()
                            && let Some(caret) = output.caret
                            && let Some(formula) =
                                math_preview::math_at_byte(&document.text, text_index.update(&document.text).char_to_byte(cursor_char))
                        {
                            math_found = Some((formula, caret.left_bottom() + vec2(0.0, 6.0)));
                        }
                        return;
                    }
                    let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, wrap_width: f32| {
                        let text = text.as_str();
                        // While typing there are no spelling marks (they belong to the checked
                        // revision), so the line-by-line layout covers every keystroke.
                        if spell_ranges.is_empty() {
                            return highlight_cache.line_galley(ui.ctx(), text, is_typst, &font, &palette, wrap.then_some(wrap_width));
                        }
                        let underline = theme::error(ui);
                        let wrap_key = if wrap { wrap_width.to_bits() } else { 0 };
                        let extra = {
                            use std::hash::{Hash, Hasher};
                            let mut hasher = std::collections::hash_map::DefaultHasher::new();
                            (wrap_key, &spell_ranges, underline.to_array()).hash(&mut hasher);
                            hasher.finish()
                        };
                        highlight_cache.galley(ui.ctx(), text, is_typst, &font, &palette, extra, |job| {
                            if wrap {
                                job.wrap.max_width = wrap_width;
                            }
                            if !spell_ranges.is_empty() {
                                let ranges: Vec<std::ops::Range<usize>> = spell_ranges
                                    .iter()
                                    .filter_map(|(start, end)| {
                                        let start = char_to_byte(text, *start);
                                        let end = char_to_byte(text, *end);
                                        (start < end).then_some(start..end)
                                    })
                                    .collect();
                                highlight::underline(job, &ranges, underline);
                            }
                        })
                    };
                    let output = TextEdit::multiline(&mut document.text)
                        .id(id)
                        .interactive(!pending_draft)
                        .code_editor()
                        .event_filter(egui::EventFilter {
                            tab: true,
                            vertical_arrows: true,
                            horizontal_arrows: true,
                            escape: self.suggestions.visible(),
                        })
                        // Wrapped text fills the pane (leaving room for the scrollbar); unwrapped text keeps
                        // the gutter allowance so the longest line stays reachable.
                        .desired_width((content_width - if wrap { 14.0 } else { 56.0 }).max(80.0))
                        .frame(Frame::new().inner_margin(Margin { left: 48, right: 8, top: 8, bottom: 8 }))
                        .layouter(&mut layouter)
                        .show(ui);
                    // Screen readers name the editor after its file.
                    let editor_name = i18n::tf("Source of {file}", &[("file", &document.relative)]);
                    ui.ctx().accesskit_node_builder(output.response.id, |node| node.set_label(editor_name));
                    if output.response.changed() {
                        dirty = true;
                    }
                    if let Some(range) = output.cursor_range {
                        let index: usize = range.primary.index.into();
                        let secondary: usize = range.secondary.index.into();
                        selection = (index != secondary).then(|| (path.clone(), index.min(secondary), index.max(secondary)));
                        if cursor_char != index {
                            ui.ctx().request_repaint();
                        }
                        cursor = text_index.update(&document.text).line_col(index);
                        cursor_char = index;
                    }
                    if (math_enabled || math_hint)
                        && output.response.has_focus()
                        && let Some(formula) = math_preview::math_at_byte(&document.text, text_index.update(&document.text).char_to_byte(cursor_char))
                    {
                        let rect = output.galley.pos_from_cursor(egui::text::CCursor::new(cursor_char));
                        math_found = Some((formula, output.galley_pos + rect.left_bottom().to_vec2() + vec2(0.0, 6.0)));
                    }
                    // The token under the mouse; the engine lookup waits until the pointer rests.
                    if !pending_draft
                        && output.response.hovered()
                        && !ui.input(|input| input.pointer.any_down())
                        && let Some(pointer) = ui.input(|input| input.pointer.hover_pos())
                    {
                        let local = pointer - output.galley_pos;
                        if local.x >= 0.0 && local.y >= 0.0 && local.x <= output.galley.size().x && local.y <= output.galley.size().y {
                            let index: usize = output.galley.cursor_from_pos(local).index.into();
                            hover_probe = Some((index, pointer));
                        }
                    }
                    let clip = output.response.rect.expand2(vec2(64.0, 0.0));
                    let painter = ui.painter().with_clip_rect(clip);
                    // With wrapping, one source line spans several galley rows: number only its first row and
                    // highlight all of them for the cursor's line.
                    // Only the rows on screen are painted: numbering every row of a long file was most
                    // of the frame (9 ms of 10 on 5,000 lines).
                    let visible = ui.clip_rect();
                    let mut line_number = 1u32;
                    let mut line_start = true;
                    for row in &output.galley.rows {
                        let y = output.galley_pos.y + row.pos.y;
                        if y > visible.bottom() {
                            break;
                        }
                        if y + row.size.y < visible.top() {
                            line_start = row.ends_with_newline;
                            if line_start {
                                line_number += 1;
                            }
                            continue;
                        }
                        if line_number == cursor.0 {
                            painter.rect_filled(
                                egui::Rect::from_min_size(pos2(output.response.rect.left(), y), vec2(output.response.rect.width(), row.size.y)),
                                0.0,
                                theme::editor_active_line(ui),
                            );
                        }
                        if line_start && y <= output.response.rect.bottom() {
                            let color = if line_number == cursor.0 { palette.text } else { palette.gutter };
                            painter.text(pos2(output.galley_pos.x - 12.0, y), Align2::RIGHT_TOP, line_number.to_string(), font.clone(), color);
                        }
                        line_start = row.ends_with_newline;
                        if line_start {
                            line_number += 1;
                        }
                    }
                    let gutter_x = output.galley_pos.x - 6.0;
                    painter.line_segment(
                        [pos2(gutter_x, output.response.rect.top()), pos2(gutter_x, output.response.rect.bottom())],
                        egui::Stroke::new(1.0, theme::editor_gutter_line(ui)),
                    );
                });
                if !workspace_restoring {
                    let tab = self.workspace_tabs.entry(path.clone()).or_default();
                    tab.scroll = [output.state.clamped_offset().x, output.state.clamped_offset().y];
                    tab.caret = cursor_char;
                }
            });
            match hover_probe {
                Some((offset, pointer)) => {
                    let key = (path.clone(), offset);
                    if self.hover_key.as_ref() != Some(&key) {
                        self.hover_key = Some(key);
                        self.hover_since = Some(Instant::now());
                        self.hover_semantic = None;
                    }
                    if self.hover_semantic.is_none()
                        && let Some(since) = self.hover_since
                    {
                        let wait = Duration::from_millis(120).saturating_sub(since.elapsed());
                        if wait.is_zero() {
                            self.hover_semantic = self.semantic_text(offset).ok().flatten();
                        } else {
                            ui.ctx().request_repaint_after(wait);
                        }
                    }
                    if let Some(text) = &self.hover_semantic {
                        show_semantic_hover(ui.ctx(), pointer, text);
                    }
                }
                None => {
                    self.hover_key = None;
                    self.hover_since = None;
                    self.hover_semantic = None;
                }
            }
            // Visual's pictures: formulas once builds are approved, figures from the main file's folder.
            if self.editor_mode == EditorMode::Visual && !is_typst {
                // Formulas are made again when the preamble's macros change.
                let revision = self.session.revision();
                if self.visual_math_key.is_none_or(|(seen, _)| seen != revision) {
                    let (_, macros) = math_inputs(&mut self.session);
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    std::hash::Hash::hash(&macros, &mut hasher);
                    self.visual_math_key = Some((revision, std::hash::Hasher::finish(&hasher)));
                }
                if let Some((_, key)) = self.visual_math_key {
                    self.visual_assets.set_math_key(key);
                }
                self.visual_assets.request(visual_wanted);
                let folder = self.session.project().and_then(|project| project.main().parent().map(std::path::Path::to_path_buf));
                let session = &mut self.session;
                self.visual_assets.update(ui.ctx(), folder.as_deref(), self.build_trusted, || math_inputs(session));
            }
            if math_enabled {
                let formula = math_found.as_ref().map(|(formula, _)| formula.clone());
                let session = &mut self.session;
                self.math_preview.update(ui.ctx(), formula, || math_inputs(session));
                if let Some((_, anchor)) = &math_found {
                    self.math_preview.show(ui.ctx(), *anchor);
                }
            } else {
                self.math_preview.clear();
                if let Some((_, anchor)) = math_found {
                    math_preview::show_hint(ui.ctx(), anchor, i18n::t("Approve compiling to see equation previews"));
                }
            }
        }

        if dirty {
            self.session.mark_dirty(active);
            self.suggestions.edited();
            self.search.edited();
            ui.ctx().request_repaint();
        }
        self.cursor = cursor;
        self.cursor_char = cursor_char;
        self.selection = selection;
    }

    pub(crate) fn check_spelling(&mut self) {
        if self.spell_languages.is_empty()
            && let Ok(value) = self.session.execute("spell.languages", &serde_json::json!({}))
        {
            self.spell_languages = serde_json::from_value(value["languages"].clone()).unwrap_or_default();
            self.spell_default = value["default"].as_str().map(str::to_owned);
        }
        let params = self.spell_language.as_ref().map_or_else(|| serde_json::json!({}), |language| serde_json::json!({ "language": language }));
        match self.session.execute("spell.check", &params) {
            Ok(value) => {
                self.spell_issues = serde_json::from_value(value["issues"].clone()).unwrap_or_default();
                self.spell_path = self.session.active_document().map(|document| document.path.clone());
                self.spell_revision = Some(self.session.revision());
                self.spell_open = true;
                self.spell_focus = true;
                let count = self.spell_issues.len();
                if count == 0 {
                    self.notify(i18n::t("No possible spelling issues"));
                } else {
                    self.notify(if count == 1 {
                        i18n::t("1 possible spelling issue").to_string()
                    } else {
                        i18n::tf("{count} possible spelling issues", &[("count", &count.to_string())])
                    });
                }
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn spell_char_ranges(&self, path: Option<&Path>) -> Vec<(usize, usize)> {
        if path != self.spell_path.as_deref() || self.spell_revision != Some(self.session.revision()) {
            return Vec::new();
        }
        self.spell_issues.iter().map(|issue| (issue.start, issue.end)).collect()
    }

    pub(crate) fn spelling_is_current(&self, path: &Path) -> bool {
        self.spell_path.as_deref() == Some(path) && self.spell_revision == Some(self.session.revision())
    }

    pub(crate) fn add_to_spelling_dictionary(&mut self, word: &str) {
        match self.session.execute("spell.ignore", &serde_json::json!({ "word": word })) {
            Ok(_) => {
                self.spell_issues.retain(|issue| !issue.word.eq_ignore_ascii_case(word));
                self.notify(i18n::tf("Added {word} to the spelling dictionary", &[("word", word)]));
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn goto_spelling_issue(&mut self, index: usize) {
        let Some(issue) = self.spell_issues.get(index) else { return };
        let Some(path) = self.session.active_document().map(|document| document.path.clone()) else { return };
        if !self.spelling_is_current(&path) {
            self.notify_error(i18n::t("The spelling check belongs to another file or the text changed; recheck spelling."));
            return;
        }
        self.editor_cursor = Some((path.clone(), issue.start));
        self.editor_goto = Some((path, issue.line));
    }

    pub(crate) fn apply_spelling(&mut self, index: usize, suggestion: String) {
        let Some(issue) = self.spell_issues.get(index).cloned() else { return };
        let Some(path) = self.session.active_document().map(|document| document.path.clone()) else { return };
        if !self.spelling_is_current(&path) {
            self.notify_error(i18n::t("The spelling check belongs to another file or the text changed; recheck spelling."));
            return;
        }
        let params = serde_json::json!({
            "path": path,
            "start": issue.start,
            "end": issue.end,
            "original": issue.word,
            "replacement": suggestion,
        });
        match self.session.execute("editor.replace_range", &params) {
            Ok(value) => {
                if let Some(cursor) = value["cursor"].as_u64().and_then(|cursor| usize::try_from(cursor).ok()) {
                    self.editor_cursor = Some((path, cursor));
                }
                self.check_spelling();
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn show_spelling(&mut self, _ctx: &egui::Context) {
        if !self.spell_open || self.host_has_dialog(dialogs::SPELLING) {
            return;
        }
        self.dialogs.open(dialogs::AppDialog::Spelling {
            issues: self.spell_issues.clone(),
            languages: self.spell_languages.clone(),
            language: self.spell_language.clone(),
            path: self.spell_path.as_ref().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned()),
            focus: self.spell_focus,
        });
    }

    /// `file › Section › Subsection` above the editor; each part jumps to its line.
    pub(crate) fn show_breadcrumbs(&mut self, ui: &mut Ui) {
        let Some(document) = self.session.active_document() else { return };
        let (path, relative) = (document.path.clone(), document.relative.clone());
        let mut chain: Vec<&OutlineEntry> = Vec::new();
        if let Some(current) = self.current_outline() {
            for entry in self.outline[..=current].iter().filter(|entry| entry.file == path) {
                while chain.last().is_some_and(|last| last.level >= entry.level) {
                    chain.pop();
                }
                chain.push(entry);
            }
        }
        let tokens = theme::tokens(ui);
        let mut jump = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::spacing::XS;
            ui.add_space(theme::spacing::SM);
            // The tab already names the file; the path is shown only for files in a folder.
            let nested = relative.contains('/');
            if nested {
                ui.add(egui::Label::new(RichText::new(&relative).small().color(tokens.text_secondary)).truncate());
            }
            for (index, entry) in chain.iter().enumerate() {
                if nested || index > 0 {
                    ui.label(RichText::new("›").small().color(tokens.text_muted));
                }
                let link =
                    ui.add(egui::Label::new(RichText::new(&entry.title).small().color(tokens.text_secondary)).truncate().sense(egui::Sense::click()));
                link.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &entry.title));
                if link.clicked() {
                    jump = Some(entry.line);
                }
            }
        });
        if let Some(line) = jump {
            self.open_file_at(&path, line);
        }
    }

    /// The outline entry of the section holding the cursor in the active file.
    pub(crate) fn current_outline(&self) -> Option<usize> {
        let path = self.session.active_document().map(|document| document.path.clone())?;
        self.outline.iter().enumerate().filter(|(_, entry)| entry.file == path && entry.line <= self.cursor.0).map(|(index, _)| index).next_back()
    }

    pub(crate) fn go_to_definition(&mut self) {
        match self.session.execute("editor.definition", &serde_json::json!({ "cursor": self.cursor_char })) {
            Ok(value) => match value["path"].as_str() {
                Some(path) => {
                    let line = value["line"].as_u64().unwrap_or(1) as u32;
                    let column = value["column"].as_u64().unwrap_or(1) as usize;
                    let path = PathBuf::from(path);
                    self.open_file_at(&path, line);
                    if let Some(document) = self.session.active_document()
                        && document.path == path
                    {
                        let offset = char_offset_for_line(&document.text, line);
                        let offset = offset + column.saturating_sub(1);
                        self.editor_cursor = Some((document.path.clone(), offset.min(document.text.chars().count())));
                    }
                }
                None => self.notify_error(i18n::t("No definition found for this key")),
            },
            Err(error) => self.notify_error(error.to_string()),
        }
    }
}
/// Heading levels, Normal … Subparagraph, as Overleaf's Format menu lists them.
pub(crate) fn heading_menu(ui: &mut Ui) -> Option<format::FormatAction> {
    let mut chosen = None;
    for (level, label) in format::HEADING_LABELS.iter().enumerate() {
        if components::menu_item(ui, i18n::t(label), true).clicked() {
            chosen = Some(format::FormatAction::Heading(level as u8));
            ui.close();
        }
    }
    chosen
}

pub(crate) fn format_menu(ui: &mut Ui) -> Option<format::FormatAction> {
    let mut chosen = None;
    // Ctrl/⌘ B and I, as Overleaf binds them.
    for (label, action, key) in [("Bold", format::FormatAction::Bold, "B"), ("Italics", format::FormatAction::Italic, "I")] {
        if components::menu_item_key(ui, i18n::t(label), &components::chord(key), true).clicked() {
            chosen = Some(action);
            ui.close();
        }
    }
    components::menu_separator(ui);
    for (label, action) in [
        ("Bullet list", format::FormatAction::BulletList),
        ("Numbered list", format::FormatAction::NumberedList),
        ("Increase indentation", format::FormatAction::Indent),
        ("Decrease indentation", format::FormatAction::Outdent),
    ] {
        if components::menu_item(ui, i18n::t(label), true).clicked() {
            chosen = Some(action);
            ui.close();
        }
    }
    components::menu_separator(ui);
    if let Some(action) = heading_menu(ui) {
        chosen = Some(action);
    }
    chosen
}

/// A citation or label card beside the mouse, after the pointer rested on a token.
fn show_semantic_hover(ctx: &egui::Context, pointer: egui::Pos2, text: &str) {
    let tokens = crate::theme::tokens_ctx(ctx);
    egui::Area::new(egui::Id::unique("typesetcraft-semantic-hover"))
        .order(egui::Order::Tooltip)
        .fixed_pos(pointer + vec2(12.0, 16.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(tokens.raised)
                .stroke(egui::Stroke::new(1.0, tokens.separator))
                .corner_radius(crate::theme::radius::MD)
                .inner_margin(egui::Margin::same(crate::theme::spacing::SM as i8))
                .show(ui, |ui| {
                    ui.set_max_width(360.0);
                    ui.label(egui::RichText::new(text).small().color(tokens.text_secondary));
                });
        });
}

/// What a formula needs to compile: the toolchain, and the macros the main file's preamble defines.
fn math_inputs(session: &mut Session) -> (typesetcraft_build::Toolchain, String) {
    let toolchain = session.toolchain().clone();
    let main = session.project().map(|project| project.main().to_path_buf());
    let preamble = main
        .and_then(|main| {
            session
                .documents()
                .iter()
                .find(|document| document.path == main)
                .map(|document| document.text.clone())
                .or_else(|| std::fs::read_to_string(main).ok())
        })
        .unwrap_or_default();
    (toolchain, math_preview::macros(&preamble))
}
