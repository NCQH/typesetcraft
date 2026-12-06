//! The app's dialogs as a flow: confirmations (unsaved files, trust, release of a project), the
//! dialog host and what each dialog's result does, and the Settings dialog.

use super::*;

impl TypesetCraftApp {
    pub(crate) fn confirm(&mut self, ctx: &egui::Context, confirmation: Confirmation) {
        let previous_focus = self.restore_focus.take().or_else(|| ctx.memory(|memory| memory.focused()));
        ctx.memory_mut(|memory| memory.stop_text_input());
        self.pending = Some(Pending { confirmation, previous_focus, focus_cancel: true });
        ctx.request_repaint();
    }

    pub(crate) fn request_release(&mut self, ctx: &egui::Context, release: Release) {
        if self.pending.is_some() || self.quit_approved {
            return;
        }
        if matches!(release, Release::Dashboard) {
            self.finish_release(ctx, release, false);
            return;
        }
        let dirty = match release {
            Release::CloseTab(index) => self.session.document(index).is_some_and(|document| document.dirty),
            _ => self.any_dirty(),
        };
        if dirty {
            self.confirm(ctx, Confirmation::Release(release));
        } else {
            self.finish_release(ctx, release, false);
        }
    }

    pub(crate) fn finish_release(&mut self, ctx: &egui::Context, release: Release, discard: bool) {
        match release {
            Release::Open { root, main } => {
                if self.open_project(root, main, discard) && self.session.pending_recovery_count() > 0 {
                    self.confirm(ctx, Confirmation::RecoverDrafts);
                }
            }
            Release::NewProject(root, template_kind) => {
                let name = template_kind.file();
                let main = root.join(name);
                let create = (|| -> std::io::Result<()> {
                    if main.exists() {
                        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, format!("{} already exists", main.display())));
                    }
                    let mut staged = tempfile::Builder::new()
                        .prefix(".typesetcraft-stage-")
                        .suffix(if name.ends_with(".typ") { ".typ" } else { ".tex" })
                        .tempfile_in(&root)?;
                    staged.write_all(template_kind.content().as_bytes())?;
                    staged.as_file().sync_all()?;
                    let project = typesetcraft_project::Project::open_with_main(&root, Some(staged.path()))
                        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()))?;
                    if project.files().len() >= 4000 {
                        return Err(std::io::Error::other("new main would exceed the project scan file limit"));
                    }
                    staged.persist_noclobber(&main).map_err(|error| error.error)?;
                    Ok(())
                })();
                match create {
                    Ok(()) => {
                        if self.open_project(root, Some(PathBuf::from(name)), discard) {
                            if self.session.pending_recovery_count() > 0 {
                                self.confirm(ctx, Confirmation::RecoverDrafts);
                            }
                        } else {
                            // Publication committed. Never unlink a path another process may have replaced.
                            let error = self.toast.as_ref().map(|toast| toast.message.clone()).unwrap_or_default();
                            self.notify_error(i18n::tf(
                                "Created {path}, but could not open it: {error}. The file was preserved.",
                                &[("path", &main.display().to_string()), ("error", &error)],
                            ));
                        }
                    }
                    Err(error) => self.notify_error(i18n::tf("Could not create the project: {error}", &[("error", &error.to_string())])),
                }
            }
            Release::CloseTab(index) => {
                if let Err(error) = self.session.execute("file.close", &serde_json::json!({ "index": index, "discard": discard })) {
                    self.notify_error(error.to_string());
                }
            }
            Release::Dashboard => self.enter_dashboard(),
            Release::Quit => {
                if let Err(error) = self.session.execute("recovery.finish", &serde_json::json!({ "discard": discard })) {
                    self.notify_error(error.to_string());
                    return;
                }
                self.quit_approved = true;
                if self.session.has_build_worker() {
                    self.cancel_build();
                }
                self.finish_quit(ctx);
            }
        }
    }

    pub(crate) fn finish_quit(&self, ctx: &egui::Context) {
        if self.quit_approved && !self.session.has_build_worker() && !ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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

    pub(crate) fn apply_confirmation(&mut self, ctx: &egui::Context, choice: dialogs::ConfirmChoice) {
        let Some(pending) = self.pending.take() else { return };
        self.restore_focus = pending.previous_focus;
        ctx.request_repaint();
        if choice == dialogs::ConfirmChoice::Cancel {
            return;
        }
        match pending.confirmation {
            Confirmation::Release(release) => {
                if choice == dialogs::ConfirmChoice::Continue || self.write_files(true) {
                    self.finish_release(ctx, release, choice == dialogs::ConfirmChoice::Continue);
                }
            }
            Confirmation::RecoverDrafts => {
                let command = if choice == dialogs::ConfirmChoice::Save { "recovery.discard" } else { "recovery.restore" };
                match self.session.execute(command, &serde_json::json!({})) {
                    Ok(_) if choice == dialogs::ConfirmChoice::Save => self.notify(i18n::t("Recovery drafts discarded")),
                    Ok(result) if result["conflicts"].as_u64().unwrap_or(0) > 0 => {
                        self.notify_error(i18n::t(
                            "Drafts restored. Some source files changed on disk; copy those drafts elsewhere before discarding them.",
                        ));
                    }
                    Ok(_) => self.notify(i18n::t("Drafts restored as unsaved changes")),
                    Err(error) => self.notify_error(error.to_string()),
                }
            }
            Confirmation::RestoreHistory(id) => {
                if choice == dialogs::ConfirmChoice::Continue {
                    match self.session.execute("history.restore", &serde_json::json!({ "id": id })) {
                        Ok(value) => {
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
            if let Some(pending) = self.pending.take() {
                self.restore_focus = pending.previous_focus;
            }
            self.dialogs.cancel::<dialogs::AppDialog>(ui.ctx());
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
                if state.action == FileAction::Rename
                    && let (Some(store), Some(project)) = (self.store.as_mut(), self.session.project())
                {
                    let record =
                        store.list().iter().find(|record| record.root == project.root() && record.main.is_some()).map(|record| record.id.clone());
                    if let Some(id) = record {
                        let result = store.set_main(&id, PathBuf::from(project.main_relative())).and_then(|_| store.save());
                        if let Err(error) = result {
                            self.notify_error(error.to_string());
                            return;
                        }
                    }
                }
                self.file_action = None;
                self.notify(match state.action {
                    FileAction::New => i18n::t("File created"),
                    FileAction::Rename => i18n::t("File renamed"),
                    FileAction::Delete => i18n::t("File deleted"),
                });
                self.show_file_mutation_warning(&value);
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
            craft_ui::dialog::DialogResult::Ok(dialogs::AppDialogResult::Template(template)) => {
                self.template_open = false;
                if let Some(root) = rfd::FileDialog::new().set_title(format!("Choose a folder for the new {}", template.label())).pick_folder() {
                    self.request_release(ctx, Release::NewProject(root, template));
                }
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
                        match self.session.execute("diagnostic.ai.explain", &serde_json::json!({ "index": help.index })) {
                            Ok(_) => self.diagnostic_ai = AiState::Running,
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
                Some(dialogs::CONFIRMATION) => {
                    if let Some(pending) = self.pending.take() {
                        if let Some(id) = pending.previous_focus {
                            ctx.memory_mut(|memory| memory.request_focus(id));
                        }
                        self.restore_focus = pending.previous_focus;
                        ctx.request_repaint();
                    }
                }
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
