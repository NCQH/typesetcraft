//! The app's dialogs as a flow: confirmations (unsaved files, trust, release of a project), the
//! dialog host and what each dialog's result does, and the Settings dialog. The release/quit
//! state machine itself lives in `lifecycle`.

use super::*;

impl TypesetCraftApp {
    pub(crate) fn confirm(&mut self, ctx: &egui::Context, confirmation: Confirmation) {
        // A confirmation replaces whatever dialog is open, so keep the wizard's live edits.
        self.preserve_new_project_state();
        if matches!(confirmation, Confirmation::RecoverDrafts) {
            if self.recovery_tabs.is_empty() {
                self.recovery_tabs = self
                    .workspace_tabs
                    .iter()
                    .filter(|(path, _)| self.session.has_pending_draft(path))
                    .map(|(path, tab)| (path.clone(), tab.clone()))
                    .collect();
            }
            if !self.workspace_restore_pending {
                self.workspace_recovery_active = self.session.active_document().map(|doc| doc.path.clone());
            }
        }
        let previous_focus = self.restore_focus.take().or_else(|| ctx.memory(|memory| memory.focused()));
        ctx.memory_mut(|memory| memory.stop_text_input());
        self.pending = Some(Pending { confirmation, previous_focus, focus_cancel: true });
        ctx.request_repaint();
    }

    fn preserve_new_project_state(&mut self) {
        if let Some(dialogs::AppDialog::NewProject { state }) = self.dialogs.get_mut::<dialogs::AppDialog>() {
            // Host cancellation drops the owned dialog before it can return its edited draft.
            let mut draft = state.clone();
            draft.error = None;
            self.new_project_draft = Some(draft);
        }
    }

    pub(crate) fn reopen_new_project_draft(&mut self, error: Option<String>) {
        if let Some(state) = self.new_project_draft.as_mut() {
            state.error = error;
            state.focus = true;
            self.dialogs.open(dialogs::AppDialog::NewProject { state: state.clone() });
        }
    }

    pub(crate) fn show_confirmation(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending else { return };
        if self.host_has_dialog(dialogs::CONFIRMATION) {
            return;
        }
        let _ = ctx;
        let (title, message, save_label, continue_label) = match &pending.confirmation {
            Confirmation::Release(release) => {
                let message = match release {
                    Release::Open { .. } | Release::NewProject(..) => i18n::t("Save your changes before switching projects?").to_string(),
                    Release::Dashboard => i18n::t("Save your changes before going to the Dashboard?").to_string(),
                    Release::Quit => i18n::t("Save your changes before quitting?").to_string(),
                    Release::CloseTab(index) => {
                        let file = self.session.document(*index).map_or(i18n::t("this file"), |document| document.relative.as_str());
                        i18n::tf("Save changes before closing {file}? Discard affects only that file.", &[("file", file)])
                    }
                };
                (i18n::t("Unsaved changes"), message, Some(i18n::t("Save all")), i18n::t("Discard"))
            }
            Confirmation::RestoreHistory(_) => (
                i18n::t("Restore history snapshot?"),
                i18n::t(
                    "Replace the project files with this snapshot? The current files, including unsaved changes, are kept as a new snapshot first.",
                )
                .to_string(),
                None,
                i18n::t("Restore"),
            ),
            Confirmation::RecoverDrafts => (
                i18n::t("Restore unsaved changes?"),
                i18n::tf(
                    "Found {count} local drafts for this project. Restore opens them as unsaved edits without writing source files. Discard permanently removes the drafts.",
                    &[("count", &self.session.pending_recovery_count().to_string())],
                ),
                Some(i18n::t("Discard drafts")),
                i18n::t("Restore drafts"),
            ),
            Confirmation::BuildDirty => (
                i18n::t("Compile project"),
                i18n::t("Some files have unsaved changes. Choose whether to save them before compiling.").to_string(),
                Some(i18n::t("Save and compile")),
                i18n::t("Compile saved files"),
            ),
            Confirmation::BuildTrust { save } => {
                let root = self.session.project().map(|project| project.root().display().to_string()).unwrap_or_default();
                let risk = if self.session.project().is_some_and(Project::is_typst) {
                    i18n::t("The external Typst compiler can read project files and resolve packages over the network.")
                } else {
                    i18n::t("LaTeX files and compile settings can run programs with your permissions.")
                };
                (
                    i18n::t("Trust this project?"),
                    // The folder on a line of its own, so the path does not crowd the sentence.
                    format!(
                        "{risk}\n\n{root}\n\n{}",
                        i18n::t("Trust this folder only if you trust its contents. Approval lasts until you open another project.")
                    ),
                    None,
                    if *save { i18n::t("Trust, save and compile") } else { i18n::t("Trust and compile") },
                )
            }
            Confirmation::RenameCitation { from, to, files, total } => (
                i18n::t("Rename citation key"),
                i18n::tf(
                    "Rename {from} to {to} in {count} place(s)? Open files become unsaved; disk files change only when you save. Files: {files}",
                    &[("from", from), ("to", to), ("count", &total.to_string()), ("files", files)],
                ),
                None,
                i18n::t("Rename"),
            ),
            Confirmation::ReplaceInProject { query, replacement, regex, files, total } => (
                i18n::t("Replace in open files"),
                format!(
                    "{}{}",
                    i18n::tf(
                        "Replace {count} occurrence(s) of “{query}” with “{replacement}”? Open files become unsaved; disk files change only when you save. Files: {files}",
                        &[("count", &total.to_string()), ("query", query), ("replacement", replacement), ("files", files)],
                    ),
                    if *regex { format!("\n\n{}", i18n::t("Matches use a regular expression.")) } else { String::new() },
                ),
                None,
                i18n::t("Replace"),
            ),
            Confirmation::PreviewTemplate(_) => (
                i18n::t("Preview template"),
                i18n::t("Compile this template once to render its first page? The external compiler runs locally and nothing is installed.")
                    .to_string(),
                None,
                i18n::t("Render"),
            ),
            Confirmation::ExportStalePdf => (
                i18n::t("Export a PDF that may be outdated?"),
                i18n::t("The preview did not come from a successful build in this session, or the sources changed after it. Export the file anyway?")
                    .to_string(),
                None,
                i18n::t("Export anyway"),
            ),
        };
        self.dialogs.open(dialogs::AppDialog::Confirmation {
            confirmation: pending.confirmation.clone(),
            title: title.to_owned(),
            message,
            save_label,
            continue_label,
            focus: pending.focus_cancel,
        });
    }

    /// Inserts or deletes the row holding `start`, then reopens the cell list on the new text.
    fn change_table(&mut self, ctx: &egui::Context, command: &str, start: usize) {
        match self.session.execute(command, &serde_json::json!({ "start": start })) {
            Ok(_) => {
                if let Some(path) = self.session.active_document().map(|document| document.path.clone()) {
                    self.reset_editor_after_disk_change(ctx, path.clone());
                    self.relocate_comment_anchors(&[path]);
                }
                self.open_table_cells();
                self.notify(i18n::t("Updated table rows"));
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    fn preview_replace_in_project(&mut self, ctx: &egui::Context, query: &str, replacement: &str, regex: bool) {
        match self.session.execute("project.replace_preview", &serde_json::json!({ "query": query, "replacement": replacement, "regex": regex })) {
            Ok(value) => {
                let files = value["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|file| Some(format!("{} ({})", file["file"].as_str()?, file["count"].as_u64()?)))
                    .collect::<Vec<_>>()
                    .join(", ");
                let total = value["total"].as_u64().unwrap_or(0) as usize;
                self.confirm(
                    ctx,
                    Confirmation::ReplaceInProject { query: query.to_owned(), replacement: replacement.to_owned(), regex, files, total },
                );
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    fn preview_rename_citation(&mut self, ctx: &egui::Context, from: &str, to: &str) {
        match self.session.execute("bib.rename.preview", &serde_json::json!({ "from": from, "to": to })) {
            Ok(value) => {
                let files = value["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|file| Some(format!("{} ({})", file["file"].as_str()?, file["count"].as_u64()?)))
                    .collect::<Vec<_>>()
                    .join(", ");
                let total = value["total"].as_u64().unwrap_or(0) as usize;
                self.confirm(ctx, Confirmation::RenameCitation { from: from.to_owned(), to: to.to_owned(), files, total });
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn apply_confirmation(&mut self, ctx: &egui::Context, choice: dialogs::ConfirmChoice) {
        let Some(pending) = self.pending.take() else { return };
        self.restore_focus = pending.previous_focus;
        ctx.request_repaint();
        if choice == dialogs::ConfirmChoice::Cancel {
            self.main_reset_pending = None;
            if matches!(pending.confirmation, Confirmation::RecoverDrafts) {
                // "Later": disk text stays, so the saved workspace caret now applies to it.
                self.workspace_restore_pending = false;
                self.workspace_recovery_active = None;
            }
            if matches!(pending.confirmation, Confirmation::Release(Release::NewProject(..))) {
                self.reopen_new_project_draft(None);
            }
            return;
        }
        match pending.confirmation {
            Confirmation::Release(release) => {
                if choice == dialogs::ConfirmChoice::Continue || self.write_files(true) {
                    self.finish_release(ctx, release, choice == dialogs::ConfirmChoice::Continue);
                } else {
                    self.main_reset_pending = None;
                    if matches!(release, Release::NewProject(..)) {
                        let error = self.toast.as_ref().map(|toast| toast.message.clone());
                        self.reopen_new_project_draft(error);
                    }
                }
            }
            Confirmation::RecoverDrafts => {
                let command = if choice == dialogs::ConfirmChoice::Save { "recovery.discard" } else { "recovery.restore" };
                let revision = self.session.revision();
                let outcome = self.session.execute(command, &serde_json::json!({}));
                let restored: Vec<PathBuf> = outcome
                    .as_ref()
                    .ok()
                    .and_then(|value| value["restored"].as_array())
                    .map(|paths| paths.iter().filter_map(|path| path.as_str()).map(PathBuf::from).collect())
                    .unwrap_or_default();
                match outcome {
                    Ok(_) if choice == dialogs::ConfirmChoice::Save => {
                        self.recovery_tabs.clear();
                        self.recovery_autosave.clear();
                        self.notify(i18n::t("Recovery drafts discarded"));
                    }
                    Ok(result) if result["conflicts"].as_u64().unwrap_or(0) > 0 => {
                        self.notify_error(i18n::t(
                            "Drafts restored. Some source files changed on disk; copy those drafts elsewhere before discarding them.",
                        ));
                    }
                    Ok(_) => self.notify(i18n::t("Drafts restored as unsaved changes")),
                    Err(error) => self.notify_error(error.to_string()),
                }
                // Restoring buffers invalidates outline/count caches, but must not arm autosave.
                if self.session.revision() != revision {
                    // Recovered buffers are dirty but wait for an explicit Save; the exclusion
                    // keeps an autosave already scheduled for other files alive.
                    self.recovery_autosave.extend(restored);
                }
                // The prompt is answered even if the command failed; persistence must resume.
                self.finish_workspace_recovery();
            }
            Confirmation::RenameCitation { from, to, .. } => {
                if choice == dialogs::ConfirmChoice::Continue {
                    match self.session.execute("bib.rename.apply", &serde_json::json!({ "from": from, "to": to })) {
                        Ok(value) => {
                            // The buffer text changed outside the editor: its old undo must not
                            // bring back the previous key together with later edits.
                            if let Some(root) = self.session.project().map(|project| project.root().to_path_buf())
                                && let Some(files) = value["files"].as_array()
                            {
                                let paths: Vec<PathBuf> = files.iter().filter_map(|file| Some(root.join(file["file"].as_str()?))).collect();
                                for path in &paths {
                                    self.reset_editor_after_disk_change(ctx, path.clone());
                                }
                                self.relocate_comment_anchors(&paths);
                            }
                            self.notify(i18n::tf("Renamed in {count} place(s)", &[("count", &value["total"].to_string())]));
                        }
                        Err(error) => self.notify_error(error.to_string()),
                    }
                }
            }
            Confirmation::ReplaceInProject { query, replacement, regex, .. } => {
                if choice == dialogs::ConfirmChoice::Continue {
                    match self
                        .session
                        .execute("project.replace_apply", &serde_json::json!({ "query": query, "replacement": replacement, "regex": regex }))
                    {
                        Ok(value) => {
                            if let Some(root) = self.session.project().map(|project| project.root().to_path_buf())
                                && let Some(files) = value["files"].as_array()
                            {
                                let paths: Vec<PathBuf> = files.iter().filter_map(|file| Some(root.join(file["file"].as_str()?))).collect();
                                for path in &paths {
                                    self.reset_editor_after_disk_change(ctx, path.clone());
                                }
                                self.relocate_comment_anchors(&paths);
                            }
                            self.notify(i18n::tf("Replaced {count} occurrence(s)", &[("count", &value["total"].to_string())]));
                        }
                        Err(error) => self.notify_error(error.to_string()),
                    }
                }
            }
            Confirmation::RestoreHistory(id) => {
                if choice == dialogs::ConfirmChoice::Continue {
                    match self.session.execute("history.restore", &serde_json::json!({ "id": id })) {
                        Ok(value) => {
                            // Buffers the snapshot did not replace stay dirty and stay excluded.
                            let dirty: std::collections::HashSet<PathBuf> =
                                self.session.documents().iter().filter(|document| document.dirty).map(|document| document.path.clone()).collect();
                            self.recovery_autosave.retain(|path| dirty.contains(path));
                            self.recovery_tabs.retain(|path, _| self.session.has_pending_draft(path));
                            self.tree = self.session.project().map(FileTree::build);
                            self.cursor = (1, 1);
                            self.cursor_char = 0;
                            self.editor_goto = None;
                            self.editor_cursor = None;
                            self.load_pdf();
                            // Back to the editor to see the restored files, as Overleaf does.
                            self.history_view = None;
                            self.notify(i18n::tf(
                                "Restored snapshot ({count} files)",
                                &[("count", &value["restored"].as_u64().unwrap_or(0).to_string())],
                            ));
                        }
                        Err(error) => self.notify_error(error.to_string()),
                    }
                }
            }
            Confirmation::PreviewTemplate(kind) => {
                if choice == dialogs::ConfirmChoice::Continue {
                    self.render_template_preview(ctx, kind);
                }
            }
            Confirmation::ExportStalePdf => self.export_pdf_now(),
            Confirmation::BuildDirty => self.request_build(ctx, choice == dialogs::ConfirmChoice::Save),
            Confirmation::BuildTrust { save } => {
                self.build_trusted = true;
                self.request_build(ctx, save);
            }
        }
    }

    pub(crate) fn dialog_open(&self) -> bool {
        // Host dialogs (Word count, Settings, Rename project…) count too.
        self.pending.is_some()
            || !self.dialogs.open_dialogs().is_empty()
            || self.about_open
            || self.settings_dialog.is_some()
            || self.shortcuts_open
            || self.spell_open
            || self.doi_open
            || self.zotero_open
            || self.bib_import_open
            || self.bib_edit.is_some()
            || self.cite_open
            || self.diagnostic_help.is_some()
            || self.rewrite.is_some()
            || self.file_action.is_some()
            || self.template_open
            || self.symbol_open
    }

    pub(crate) fn open_word_count(&mut self) {
        let Some(file) = self.session.active_document().map(|document| document.relative.clone()) else { return };
        match self.session.execute("document.stats", &serde_json::json!({})) {
            Ok(value) => {
                let count = |key: &str| value[key].as_u64().unwrap_or(0);
                let stats = dialogs::WordCount {
                    file,
                    words: count("words"),
                    headers: count("headers"),
                    math_inline: count("mathInline"),
                    math_display: count("mathDisplay"),
                    characters: count("characters"),
                    characters_no_spaces: count("charactersNoSpaces"),
                    lines: count("paragraphs"),
                };
                self.dialogs.open(dialogs::AppDialog::WordCount { stats });
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn open_rename_project(&mut self, title: String) {
        let Some(id) = self.project_record_id() else { return };
        self.dialogs.open(dialogs::AppDialog::RenameProject { id, title, focus: true });
    }

    pub(crate) fn rename_project(&mut self, id: &str, title: &str) {
        let Some(store) = self.store.as_mut() else { return };
        match store.rename_title(id, title).and_then(|()| store.save()) {
            Ok(()) => self.notify(i18n::t("Project renamed. Files and folder were not changed.")),
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    /// Opens the Settings dialog at `tab` with a copy of the current preferences.
    pub(crate) fn open_settings(&mut self, ctx: &egui::Context, tab: dialogs::SettingsTab) {
        if self.spell_languages.is_empty()
            && let Ok(value) = self.session.execute("spell.languages", &serde_json::json!({}))
        {
            self.spell_languages = serde_json::from_value(value["languages"].clone()).unwrap_or_default();
            self.spell_default = value["default"].as_str().map(str::to_owned);
        }
        let project_engine = self.session.project().and_then(|project| project.config().engine()).unwrap_or(Engine::Latexmk);
        let ai = self.session.execute("ai.settings", &serde_json::json!({})).ok().and_then(|value| serde_json::from_value::<AiSettings>(value).ok());
        self.settings_dialog = Some(dialogs::Preferences {
            tab,
            autosave: self.autosave,
            line_wrap: self.line_wrap,
            equation_preview: self.equation_preview,
            font_size: self.editor_font_size,
            auto_compile: self.build_on_save,
            halt_on_error: self.halt_on_error,
            draft: self.draft_mode,
            engine: self.engine_choice,
            typst: self.is_typst(),
            spell_language: self.spell_language.clone(),
            spell_languages: self.spell_languages.clone(),
            spell_default: self.spell_default.clone(),
            project_engine,
            theme: settings::ThemeChoice::from_preference(ctx.options(|options| options.theme_preference)),
            language: i18n::language().to_owned(),
            languages: i18n::languages(),
            ai,
        });
        self.settings_focus = true;
    }

    pub(crate) fn apply_settings(&mut self, ctx: &egui::Context, prefs: dialogs::Preferences) {
        self.settings_dialog = None;
        self.autosave = prefs.autosave;
        self.line_wrap = prefs.line_wrap;
        self.equation_preview = prefs.equation_preview;
        self.editor_font_size = prefs.font_size.clamp(10.0, 22.0);
        self.build_on_save = prefs.auto_compile;
        self.halt_on_error = prefs.halt_on_error;
        self.draft_mode = prefs.draft;
        self.session.set_build_options(self.build_options());
        if !prefs.typst && prefs.engine != self.engine_choice {
            self.engine_choice = prefs.engine;
            self.preferred_engine = prefs.engine;
            self.session.set_engine(prefs.engine);
        }
        self.spell_language = prefs.spell_language;
        ctx.set_theme(prefs.theme.preference());
        if prefs.language != i18n::language() {
            i18n::set_language(&prefs.language);
        }
        if let Some(ai) = prefs.ai {
            match self.session.execute("ai.configure", &serde_json::json!({ "provider": ai.provider, "model": ai.model, "baseUrl": ai.base_url })) {
                Ok(value) => self.ai_settings = serde_json::from_value::<AiSettings>(value).ok(),
                Err(error) => {
                    self.notify_error(error.to_string());
                    return;
                }
            }
        }
        self.notify(i18n::t("Settings saved"));
    }

    pub(crate) fn show_file_action(&mut self, _ctx: &egui::Context) {
        let Some(state) = self.file_action.clone() else { return };
        if self.host_has_dialog(dialogs::FILE_ACTION) {
            return;
        }
        self.dialogs.open(dialogs::AppDialog::FileAction { state });
    }

    pub(crate) fn host_has_dialog(&self, key: &str) -> bool {
        self.dialogs.open_dialogs().iter().any(|dialog| dialog.id == craft_ui::dialog::dialog_id(key))
    }

    pub(crate) fn show_dialogs(&mut self, ui: &mut Ui) {
        if ui.ctx().input(|input| input.key_pressed(egui::Key::Escape)) {
            let confirmation = self.host_has_dialog(dialogs::CONFIRMATION);
            self.preserve_new_project_state();
            self.dialogs.cancel::<dialogs::AppDialog>(ui.ctx());
            if confirmation {
                self.apply_confirmation(ui.ctx(), dialogs::ConfirmChoice::Cancel);
            }
            ui.ctx().request_repaint();
        }
        if self.template_open && !self.host_has_dialog(dialogs::TEMPLATE) {
            self.dialogs.open(dialogs::AppDialog::Template { focus: self.template_focus });
        }
        if self.symbol_open && !self.host_has_dialog(dialogs::SYMBOL) {
            self.dialogs.open(dialogs::AppDialog::Symbol { focus: self.symbol_focus });
        }
        if let Some(prefs) = &self.settings_dialog
            && !self.host_has_dialog(dialogs::SETTINGS)
        {
            self.dialogs.open(dialogs::AppDialog::Settings { prefs: prefs.clone(), focus: self.settings_focus });
            self.settings_focus = false;
        }
        if self.about_open && !self.host_has_dialog(dialogs::ABOUT) {
            self.dialogs.open(dialogs::AppDialog::About);
        }
        if self.shortcuts_open && !self.host_has_dialog(dialogs::SHORTCUTS_ID) {
            self.dialogs.open(dialogs::AppDialog::Shortcuts);
        }
        self.dialogs.run(ui);
        while let Some((result, key)) = self.dialogs.take_keyed::<dialogs::AppDialog>() {
            self.apply_dialog(ui.ctx(), result, key.as_deref());
        }
    }

    pub(crate) fn apply_file_action(&mut self, mut state: FileActionState) {
        let delete_old = if state.action == FileAction::Delete {
            let path = state.target.clone().or_else(|| self.session.active_document().map(|document| document.relative.clone())).unwrap_or_default();
            self.session.project().map(|project| project.root().join(&path)).and_then(|path| path.canonicalize().ok())
        } else {
            None
        };
        let rename_old = if state.action == FileAction::Rename {
            let from = state.target.clone().or_else(|| self.session.active_document().map(|document| document.relative.clone())).unwrap_or_default();
            self.session.project().map(|project| project.root().join(&from)).and_then(|path| path.canonicalize().ok())
        } else {
            None
        };
        let result = match state.action {
            FileAction::New => {
                let text = new_file_text(&state.path);
                self.session.execute("project.file.create", &serde_json::json!({ "path": state.path, "text": text }))
            }
            FileAction::Rename => {
                let from =
                    state.target.clone().or_else(|| self.session.active_document().map(|document| document.relative.clone())).unwrap_or_default();
                self.session.execute("project.file.rename", &serde_json::json!({ "from": from, "to": state.path }))
            }
            FileAction::Delete => {
                let path =
                    state.target.clone().or_else(|| self.session.active_document().map(|document| document.relative.clone())).unwrap_or_default();
                self.session.execute("project.file.delete", &serde_json::json!({ "path": path }))
            }
        };
        match result {
            Ok(value) => {
                self.tree = self.session.project().map(FileTree::build);
                self.editor_goto = None;
                self.editor_cursor = None;
                self.cursor = (1, 1);
                self.cursor_char = 0;
                if state.action == FileAction::New
                    && let Some(path) = value["path"].as_str()
                {
                    self.open_file(PathBuf::from(path));
                }
                let mut library_error = None;
                if state.action == FileAction::Rename
                    && let (Some(store), Some(project)) = (self.store.as_mut(), self.session.project())
                {
                    let record =
                        store.list().iter().find(|record| record.root == project.root() && record.main.is_some()).map(|record| record.id.clone());
                    if let Some(id) = record {
                        let result = store.set_main(&id, PathBuf::from(project.main_relative())).and_then(|_| store.save());
                        if let Err(error) = result {
                            // The rename already committed; keep the dialog closed and report it.
                            library_error = Some(error.to_string());
                        }
                    }
                }
                if let Some(old) = delete_old {
                    self.recovery_autosave.remove(&old);
                    self.recovery_tabs.remove(&old);
                    self.workspace_tabs.remove(&old);
                }
                if let Some(old) = rename_old
                    && let Some(new) = value["path"].as_str().map(PathBuf::from)
                {
                    // The autosave exclusion and saved position follow the document's new path.
                    if self.recovery_autosave.remove(&old) {
                        self.recovery_autosave.insert(new.clone());
                    }
                    if let Some(tab) = self.recovery_tabs.remove(&old) {
                        self.recovery_tabs.insert(new.clone(), tab);
                    }
                    if let Some(tab) = self.workspace_tabs.remove(&old) {
                        self.workspace_tabs.insert(new.clone(), tab);
                    }
                    // Only the active editor is keyed by path; a tree rename must not steal focus.
                    if self.session.active_document().is_some_and(|document| document.path == new) {
                        self.activate_document();
                    }
                }
                self.file_action = None;
                self.notify(match state.action {
                    FileAction::New => i18n::t("File created"),
                    FileAction::Rename => i18n::t("File renamed"),
                    FileAction::Delete => i18n::t("File deleted"),
                });
                self.show_file_mutation_warning(&value);
                if let Some(error) = library_error {
                    self.notify_error(error);
                }
            }
            Err(error) => {
                state.error = Some(error.to_string());
                self.file_action = Some(state);
            }
        }
    }

    pub(crate) fn apply_dialog(&mut self, ctx: &egui::Context, result: craft_ui::dialog::DialogResult<dialogs::AppDialogResult>, key: Option<&str>) {
        let key = key.or_else(|| match &result {
            craft_ui::dialog::DialogResult::Ok(value) => Some(value.key()),
            craft_ui::dialog::DialogResult::Cancel => None,
            _ => None,
        });
        match result {
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::NewProject(state)) => {
                self.new_project_draft = Some(state.clone());
                match state.target() {
                    Ok(root) => {
                        // Only confirmation proceeds to filesystem creation.
                        self.request_release(ctx, Release::NewProject(root, state.template));
                    }
                    Err(error) => {
                        let mut state = state;
                        state.error = Some(error);
                        self.dialogs.open(dialogs::AppDialog::NewProject { state });
                    }
                }
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::NewProjectCancelled(mut state)) => {
                // A validation message belongs to the submission that produced it.
                state.error = None;
                self.new_project_draft = Some(state);
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::MainReset(root)) => match Project::open(&root) {
                Ok(project) => self.request_main_reset(ctx, root, PathBuf::from(project.main_relative())),
                Err(typesetcraft_project::ProjectError::AmbiguousMain(_)) => match typesetcraft_project::main_candidates(&root) {
                    Ok(files) if files.is_empty() => self.notify_error(i18n::t("The main candidates changed; open the project again.")),
                    Ok(files) => {
                        self.dialogs.open(dialogs::AppDialog::MainResolver {
                            root,
                            candidates: files.into_iter().map(|file| PathBuf::from(file.relative)).collect(),
                            reset: true,
                        });
                    }
                    Err(error) => self.notify_error(error.to_string()),
                },
                Err(error) => self.notify_error(error.to_string()),
            },
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::MainResetSelected(root, main)) => {
                self.request_main_reset(ctx, root, main);
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::MainSelected(root, main)) => {
                self.request_release(ctx, Release::Open { root, main: Some(main) });
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Template(template)) => {
                self.template_open = false;
                self.show_new_project_dialog(ctx, template);
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Symbol(command)) => {
                self.symbol_open = false;
                self.insert_text_at_cursor(command);
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Confirmation(choice)) => {
                self.apply_confirmation(ctx, choice);
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Cite(key)) => {
                self.cite_open = false;
                self.insert_citation(&key);
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::BibImport(index)) => self.add_bib_import_item(index),
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::ZoteroFetch) => {
                self.fetch_zotero();
                self.zotero_open = true;
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Zotero(index)) => {
                self.add_zotero_item(index);
                self.zotero_open = true;
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::DoiFetch(input)) => {
                self.doi_input = input;
                self.refresh_doi_preview();
                self.fetch_doi();
                self.doi_open = true;
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::DoiAdd) => {
                self.add_doi();
                self.doi_open = false;
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::FileSubmit(state)) => self.apply_file_action(state),
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::BibSave(state)) => {
                self.bib_edit = Some(state);
                self.save_bib_edit();
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::RenameProject(id, title)) => self.rename_project(&id, &title),
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Conflict(theirs, action)) => self.resolve_conflict(ctx, &theirs, action),
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::MergeApply(token)) => {
                match self.session.execute("file.merge_apply", &serde_json::json!({ "token": token })) {
                    Ok(value) => {
                        if value["changed"] == true
                            && let Some(path) = self.session.active_document().map(|document| document.path.clone())
                        {
                            self.reset_editor_after_disk_change(ctx, path);
                        }
                        self.notify(i18n::t("Merged the disk changes."));
                    }
                    Err(error) => self.notify_error(error.to_string()),
                }
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::TableSnippet(source))
            | craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::EquationSnippet(source)) => {
                self.insert_text_at_cursor(&source);
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::FigureSnippet(path, source)) => {
                self.insert_figure_snippet(&path, &source);
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::PreflightOpen(path, line)) => self.open_file_at(&path, line),
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::RenameCitation(from, to)) => self.preview_rename_citation(ctx, &from, &to),
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::ReplaceProject(query, replacement, regex)) => {
                self.preview_replace_in_project(ctx, &query, &replacement, regex)
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::PreviewTemplate(kind)) => {
                self.confirm(ctx, Confirmation::PreviewTemplate(kind));
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::CommentJump(file, start)) => {
                if let Some(root) = self.session.project().map(|project| project.root().to_path_buf()) {
                    let path = root.join(&file);
                    let text = self.session.project().and_then(|project| project.read_text(&path).ok()).unwrap_or_default();
                    let line = text.chars().take(start).filter(|ch| *ch == '\n').count() as u32 + 1;
                    self.open_file_at(&path, line);
                }
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Comments(list)) => {
                if let (Some(root), Some(directory)) =
                    (self.session.project().map(|project| project.root().to_path_buf()), crate::recovery_directory())
                {
                    match crate::comments_store::save(&crate::comments_store::path(&directory, &root), &list) {
                        Ok(()) => self.notify(i18n::t("Comments saved")),
                        Err(error) => self.notify_error(i18n::tf("Could not save comments: {error}", &[("error", &error.to_string())])),
                    }
                }
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Snippets(list, insert)) => {
                if let Some(path) = crate::recovery_directory().map(|directory| directory.join("snippets.json"))
                    && let Err(error) = crate::snippets_store::save(&path, &list)
                {
                    self.notify_error(i18n::tf("Could not save snippets: {error}", &[("error", &error.to_string())]));
                    return;
                }
                if let Some(body) = insert {
                    self.insert_text_at_cursor(&crate::snippets_store::expand(&body));
                }
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::SetTableCell { start, end, original, text }) => {
                match self.session.execute("tables.set_cell", &serde_json::json!({ "start": start, "end": end, "original": original, "text": text }))
                {
                    Ok(_) => {
                        if let Some(path) = self.session.active_document().map(|document| document.path.clone()) {
                            self.reset_editor_after_disk_change(ctx, path.clone());
                            self.relocate_comment_anchors(&[path]);
                        }
                        self.notify(i18n::t("Updated table cell"));
                    }
                    Err(error) => self.notify_error(error.to_string()),
                }
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::InsertTableRow(start)) => self.change_table(ctx, "tables.insert_row", start),
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::DeleteTableRow(start)) => self.change_table(ctx, "tables.delete_row", start),
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::InsertTableColumn(start)) => {
                self.change_table(ctx, "tables.insert_column", start)
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::DeleteTableColumn(start)) => {
                self.change_table(ctx, "tables.delete_column", start)
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::RenameHeading { start, end, original, title }) => {
                match self
                    .session
                    .execute("headings.rename", &serde_json::json!({ "start": start, "end": end, "original": original, "title": title }))
                {
                    Ok(_) => {
                        if let Some(path) = self.session.active_document().map(|document| document.path.clone()) {
                            self.reset_editor_after_disk_change(ctx, path.clone());
                            self.relocate_comment_anchors(&[path]);
                        }
                        self.notify(i18n::t("Renamed heading"));
                    }
                    Err(error) => self.notify_error(error.to_string()),
                }
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::GitInit) => {
                match self.session.execute("git.init", &serde_json::json!({ "confirmed": true })) {
                    Ok(_) => {
                        self.notify(i18n::t("Git repository created."));
                        self.open_git();
                    }
                    Err(error) => self.notify_error(error.to_string()),
                }
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::GitCommit(message)) => {
                match self.session.execute("git.commit", &serde_json::json!({ "message": message })) {
                    Ok(_) => {
                        self.notify(i18n::t("Committed locally."));
                        self.open_git();
                    }
                    Err(error) => self.notify_error(error.to_string()),
                }
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Setup(action)) => self.apply_setup(action),
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Settings(prefs)) => {
                self.apply_settings(ctx, *prefs);
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Rewrite(action)) => match action {
                RewriteAction::Send => {
                    let Some(session) = self.rewrite.clone() else { return };
                    match self.session.execute(
                        "editor.rewrite.explain",
                        &serde_json::json!({ "start": session.start, "end": session.end, "action": session.action }),
                    ) {
                        Ok(_) => {
                            if let Some(current) = self.rewrite.as_mut() {
                                current.stage = RewriteStage::Running;
                            }
                        }
                        Err(error) => {
                            if let Some(current) = self.rewrite.as_mut() {
                                current.stage = RewriteStage::Error(error.to_string());
                            }
                        }
                    }
                }
                RewriteAction::Cancel => {
                    let _ = self.session.execute("editor.rewrite.cancel", &serde_json::json!({}));
                    self.rewrite = None;
                }
                RewriteAction::Apply => {
                    if let Some(session) = self.rewrite.clone()
                        && let RewriteStage::Result { text, .. } = &session.stage
                    {
                        self.apply_rewrite(ctx, &session, text);
                    }
                }
            },
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Diagnostic(action)) => {
                let Some(help) = self.diagnostic_help.clone() else { return };
                match action {
                    dialogs::DiagnosticAction::Preview => {
                        match self.session.execute("diagnostic.ai.preview", &serde_json::json!({ "index": help.index })) {
                            Ok(value) => {
                                self.diagnostic_ai = AiState::Preview {
                                    content: value["content"].as_str().unwrap_or("").to_string(),
                                    provider: value["provider"].as_str().unwrap_or("the configured provider").to_string(),
                                    model: value["model"].as_str().unwrap_or("").to_string(),
                                };
                            }
                            Err(error) => self.diagnostic_ai = AiState::Error(error.to_string()),
                        }
                    }
                    dialogs::DiagnosticAction::Send => {
                        let before = self.session.active_index();
                        match self.session.execute("diagnostic.ai.explain", &serde_json::json!({ "index": help.index })) {
                            Ok(_) => {
                                if self.session.active_index() != before && self.editor_goto.is_none() {
                                    self.activate_document();
                                }
                                self.diagnostic_ai = AiState::Running;
                            }
                            Err(error) => self.diagnostic_ai = AiState::Error(error.to_string()),
                        }
                    }
                    dialogs::DiagnosticAction::CancelAi => {
                        let _ = self.session.execute("diagnostic.ai.cancel", &serde_json::json!({}));
                        self.diagnostic_ai = AiState::Idle;
                    }
                    dialogs::DiagnosticAction::Apply => {
                        self.diagnostic_ai = AiState::Idle;
                        self.apply_diagnostic_fix(ctx, &help);
                    }
                }
                if self.diagnostic_help.is_some() {
                    self.diagnostic_help = Some(help);
                }
            }
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Spelling(action)) => match action {
                dialogs::SpellAction::GoTo(index) => self.goto_spelling_issue(index),
                dialogs::SpellAction::Apply(index, suggestion) => self.apply_spelling(index, suggestion),
                dialogs::SpellAction::Ignore(index, word, all) => {
                    if all {
                        self.spell_issues.retain(|issue| issue.word != word);
                    } else if index < self.spell_issues.len() {
                        self.spell_issues.remove(index);
                    }
                    self.spell_open = true;
                }
                dialogs::SpellAction::AddWord(word) => {
                    self.add_to_spelling_dictionary(&word);
                    self.spell_open = true;
                }
                dialogs::SpellAction::Recheck => self.check_spelling(),
                dialogs::SpellAction::Language(language) => {
                    self.spell_language = language;
                    self.check_spelling();
                }
            },
            craft_ui::dialog::DialogResult::Cancel => match key {
                Some(dialogs::TEMPLATE) => self.template_open = false,
                Some(dialogs::SYMBOL) => self.symbol_open = false,
                Some(dialogs::ABOUT) => self.about_open = false,
                Some(dialogs::SETTINGS) => self.settings_dialog = None,
                Some(dialogs::SHORTCUTS_ID) => self.shortcuts_open = false,
                Some(dialogs::CONFIRMATION) => self.apply_confirmation(ctx, dialogs::ConfirmChoice::Cancel),
                Some(dialogs::CITE) => self.cite_open = false,
                Some(dialogs::BIB_IMPORT) => self.bib_import_open = false,
                Some(dialogs::ZOTERO) => self.zotero_open = false,
                Some(dialogs::DOI) => self.doi_open = false,
                Some(dialogs::FILE_ACTION) => self.file_action = None,
                Some(dialogs::BIB_EDIT) => self.bib_edit = None,
                Some(dialogs::REWRITE) => {
                    let _ = self.session.execute("editor.rewrite.cancel", &serde_json::json!({}));
                    self.rewrite = None;
                }
                Some(dialogs::DIAGNOSTIC) => {
                    let _ = self.session.execute("diagnostic.ai.cancel", &serde_json::json!({}));
                    self.diagnostic_ai = AiState::Idle;
                    self.diagnostic_help = None;
                }
                Some(dialogs::SPELLING) => self.spell_open = false,
                Some(dialogs::SETUP) => self.close_setup(),
                _ => {}
            },
            _ => {}
        }
    }
}

#[cfg(test)]
mod review_regressions {
    use super::*;
    use craft_ui::dialog::{DialogResult, dialog_id};
    use eframe::App;

    fn context() -> egui::Context {
        let ctx = crate::fonts::test_context();
        ctx.enable_accesskit();
        craft_ui::shell::embed::before_input(&ctx, |_| craft_ui::runtime::frame::FrameInput::new(crate::theme::root_env(craft_theme::Mode::Light)));
        ctx
    }

    fn frame(ctx: &egui::Context, app: &mut TypesetCraftApp, events: Vec<egui::Event>) -> egui::accesskit::TreeUpdate {
        crate::fonts::craft_input(ctx);
        let mut host = eframe::Frame::_new_kittest();
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))),
                ..Default::default()
            },
            |ui| app.ui(ui, &mut host),
        );
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    }

    /// Reads the registry from disk, briefly releasing the app's own lock on it.
    fn persisted_main(app: &mut TypesetCraftApp, base: &Path) -> Option<PathBuf> {
        app.store = None;
        let store = typesetcraft_project::ProjectStore::open(base).unwrap();
        let main = store.list()[0].main.clone();
        app.store = Some(store);
        main
    }

    fn escape() -> egui::Event {
        egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    fn click(tree: &egui::accesskit::TreeUpdate, label: &str) -> egui::Event {
        let target_node = tree.nodes.iter().find(|(_, node)| node.role() == egui::Role::Button && node.label() == Some(label)).unwrap().0;
        egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_node,
            target_tree: egui::accesskit::TreeId::ROOT,
            data: None,
        })
    }

    #[test]
    fn cancel_button_and_escape_preserve_latest_owned_wizard_edits() {
        for use_escape in [false, true] {
            let ctx = context();
            let parent = tempfile::tempdir().unwrap();
            let mut app = TypesetCraftApp::empty();
            let mut old = project_flow::NewProject::new(TemplateKind::Article);
            old.name = "Old draft".into();
            app.new_project_draft = Some(old);
            app.show_new_project_dialog(&ctx, TemplateKind::Article);
            frame(&ctx, &mut app, vec![]);
            let Some(dialogs::AppDialog::NewProject { state }) = app.dialogs.get_mut_by_id::<dialogs::AppDialog>(dialog_id(dialogs::NEW_PROJECT))
            else {
                panic!("wizard not open");
            };
            state.name = "Edited draft".into();
            state.location = parent.path().display().to_string();
            state.template = TemplateKind::TypstReport;
            let tree = frame(&ctx, &mut app, vec![]);
            frame(&ctx, &mut app, vec![if use_escape { escape() } else { click(&tree, "Cancel") }]);
            assert!(!app.host_has_dialog(dialogs::NEW_PROJECT));
            assert!(app.pending.is_none());
            assert!(app.session.project().is_none());
            assert!(!parent.path().join("Edited draft").exists());
            app.show_new_project_dialog(&ctx, TemplateKind::Article);
            let Some(dialogs::AppDialog::NewProject { state }) = app.dialogs.get_mut_by_id::<dialogs::AppDialog>(dialog_id(dialogs::NEW_PROJECT))
            else {
                panic!("wizard not reopened");
            };
            assert_eq!(state.name, "Edited draft");
            assert_eq!(state.location, parent.path().display().to_string());
            // The reopening entry point names the template; name and location survive.
            assert!(state.template == TemplateKind::Article);
        }
    }

    fn ambiguous_project() -> (TypesetCraftApp, tempfile::TempDir, tempfile::TempDir) {
        let root = tempfile::tempdir().unwrap();
        let library = tempfile::tempdir().unwrap();
        for name in ["a.tex", "b.tex"] {
            std::fs::write(root.path().join(name), "\\documentclass{article}\\begin{document}source\\end{document}").unwrap();
        }
        assert!(matches!(Project::open(root.path()), Err(typesetcraft_project::ProjectError::AmbiguousMain(_))));
        let mut app = TypesetCraftApp::empty();
        app.store = Some(typesetcraft_project::ProjectStore::open(library.path()).unwrap());
        assert!(app.open_project(root.path().into(), Some("b.tex".into()), false));
        (app, root, library)
    }

    fn reset(ctx: &egui::Context, app: &mut TypesetCraftApp, root: &Path) {
        app.apply_dialog(ctx, DialogResult::Ok(dialogs::AppDialogResult::MainReset(root.into())), None);
        assert!(matches!(
            app.dialogs.get_mut_by_id::<dialogs::AppDialog>(dialog_id(dialogs::MAIN_RESOLVER)),
            Some(dialogs::AppDialog::MainResolver { reset: true, .. })
        ));
        assert!(app.main_reset_pending.is_none());
        assert_eq!(app.store.as_ref().unwrap().list()[0].main.as_deref(), Some(Path::new("b.tex")));
    }

    #[test]
    fn cancelling_the_wizard_drops_its_stale_validation_error() {
        let ctx = context();
        let mut app = TypesetCraftApp::empty();
        let mut state = project_flow::NewProject::new(TemplateKind::Article);
        state.name = "a/b".into();
        state.error = Some("bad name".into());
        app.apply_dialog(&ctx, DialogResult::Ok(dialogs::AppDialogResult::NewProjectCancelled(state)), None);
        assert_eq!(app.new_project_draft.as_ref().unwrap().name, "a/b");
        assert!(app.new_project_draft.as_ref().unwrap().error.is_none());
    }

    #[test]
    fn ambiguous_reset_resolver_cancel_and_escape_keep_override_and_dirty_buffer() {
        for use_escape in [false, true] {
            let ctx = context();
            let (mut app, root, _library) = ambiguous_project();
            app.session.execute("file.insert", &serde_json::json!({"text":"dirty"})).unwrap();
            reset(&ctx, &mut app, root.path());
            frame(&ctx, &mut app, vec![]);
            let tree = frame(&ctx, &mut app, vec![]);
            frame(&ctx, &mut app, vec![if use_escape { escape() } else { click(&tree, "Cancel") }]);
            assert!(!app.host_has_dialog(dialogs::MAIN_RESOLVER));
            assert!(app.main_reset_pending.is_none());
            assert!(app.pending.is_none());
            assert!(app.session.active_document().unwrap().dirty);
            assert_eq!(app.session.project().unwrap().main_relative(), "b.tex");
            assert_eq!(app.store.as_ref().unwrap().list()[0].main.as_deref(), Some(Path::new("b.tex")));
        }
    }

    #[test]
    fn ambiguous_reset_carries_intent_through_dirty_confirmation_until_success() {
        for choice in [dialogs::ConfirmChoice::Cancel, dialogs::ConfirmChoice::Continue] {
            let ctx = context();
            let (mut app, root, library) = ambiguous_project();
            app.session.execute("file.insert", &serde_json::json!({"text":"dirty"})).unwrap();
            reset(&ctx, &mut app, root.path());
            frame(&ctx, &mut app, vec![]);
            let tree = frame(&ctx, &mut app, vec![]);
            frame(&ctx, &mut app, vec![click(&tree, "a.tex")]);
            assert!(app.pending.is_some());
            assert_eq!(app.main_reset_pending.as_deref(), Some(root.path()));
            assert_eq!(app.store.as_ref().unwrap().list()[0].main.as_deref(), Some(Path::new("b.tex")));
            app.apply_confirmation(&ctx, choice);
            assert!(app.main_reset_pending.is_none());
            let persisted = persisted_main(&mut app, library.path());
            if choice == dialogs::ConfirmChoice::Cancel {
                assert_eq!(app.session.project().unwrap().main_relative(), "b.tex");
                assert!(app.session.active_document().unwrap().dirty);
                assert_eq!(persisted.as_deref(), Some(Path::new("b.tex")));
            } else {
                assert_eq!(app.session.project().unwrap().main_relative(), "a.tex");
                assert!(persisted.is_none());
            }
        }
    }

    #[test]
    fn ambiguous_reset_failed_transition_keeps_registry_override() {
        let ctx = context();
        let (mut app, root, library) = ambiguous_project();
        app.session.execute("file.insert", &serde_json::json!({"text":"dirty"})).unwrap();
        reset(&ctx, &mut app, root.path());
        app.apply_dialog(&ctx, DialogResult::Ok(dialogs::AppDialogResult::MainResetSelected(root.path().into(), "a.tex".into())), None);
        assert!(app.pending.is_some());
        std::fs::remove_file(root.path().join("a.tex")).unwrap();
        app.apply_confirmation(&ctx, dialogs::ConfirmChoice::Continue);
        assert!(app.main_reset_pending.is_none());
        assert_eq!(app.session.project().unwrap().main_relative(), "b.tex");
        assert!(app.session.active_document().unwrap().dirty);
        assert_eq!(persisted_main(&mut app, library.path()).as_deref(), Some(Path::new("b.tex")));
    }

    #[test]
    fn ambiguous_reset_to_current_main_resumes_without_losing_edits() {
        let ctx = context();
        let (mut app, root, library) = ambiguous_project();
        app.session.execute("file.insert", &serde_json::json!({"text":"dirty"})).unwrap();
        reset(&ctx, &mut app, root.path());
        app.apply_dialog(&ctx, DialogResult::Ok(dialogs::AppDialogResult::MainResetSelected(root.path().into(), "b.tex".into())), None);
        assert!(app.main_reset_pending.is_none());
        assert!(app.pending.is_none());
        assert!(app.session.active_document().unwrap().dirty);
        assert!(persisted_main(&mut app, library.path()).is_none());
    }
}
