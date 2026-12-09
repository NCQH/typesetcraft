//! The optional AI requests: a selection rewrite and a problem explanation, each shown as an exact
//! preview before anything is sent (docs/AI-PLAN.vi.md).

use super::*;

impl TypesetCraftApp {
    pub(crate) fn begin_rewrite(&mut self, action: String, path: PathBuf, start: usize, end: usize) {
        if self.session.active_document().map(|document| &document.path) != Some(&path) {
            self.notify_error(i18n::t("The active file changed; select the text again"));
            return;
        }
        match self.session.execute("editor.rewrite.preview", &serde_json::json!({ "start": start, "end": end, "action": action })) {
            Ok(value) => {
                let original = value["original"].as_str().unwrap_or("").to_string();
                let content = value["content"].as_str().unwrap_or("").to_string();
                let provider = value["provider"].as_str().unwrap_or("the configured provider").to_string();
                let model = value["model"].as_str().unwrap_or("").to_string();
                self.rewrite = Some(RewriteSession { path, start, end, original, action, provider, model, stage: RewriteStage::Preview(content) });
                self.rewrite_focus = true;
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn poll_rewrite(&mut self) {
        let Some(session) = self.rewrite.clone() else { return };
        if !matches!(session.stage, RewriteStage::Running) {
            return;
        }
        match self.session.execute("editor.rewrite.poll", &serde_json::json!({})) {
            Ok(value) if value["running"] == true => {}
            Ok(value) if value["text"].is_string() => {
                let text = value["text"].as_str().unwrap_or("").to_string();
                match self.session.execute(
                    "editor.rewrite.check",
                    &serde_json::json!({ "start": session.start, "end": session.end, "original": session.original, "replacement": text, "action": session.action }),
                ) {
                    Ok(check) => {
                        let violations = check["violations"].as_array().map(|values| values.iter().filter_map(|value| value.as_str().map(str::to_string)).collect()).unwrap_or_default();
                        if let Some(current) = self.rewrite.as_mut() { current.stage = RewriteStage::Result { text, violations }; }
                    }
                    Err(error) => { if let Some(current) = self.rewrite.as_mut() { current.stage = RewriteStage::Error(error.to_string()); } }
                }
            }
            Ok(value) => {
                if let Some(current) = self.rewrite.as_mut() {
                    current.stage = RewriteStage::Error(value["error"].as_str().unwrap_or("the rewrite request failed").to_string());
                }
            }
            Err(error) => {
                if let Some(current) = self.rewrite.as_mut() {
                    current.stage = RewriteStage::Error(error.to_string());
                }
            }
        }
    }

    pub(crate) fn show_rewrite(&mut self, ctx: &egui::Context) {
        self.poll_rewrite();
        let Some(session) = self.rewrite.clone() else { return };
        if matches!(session.stage, RewriteStage::Running) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some(dialogs::AppDialog::Rewrite { session: shown, .. }) = self.dialogs.get_mut::<dialogs::AppDialog>() {
            *shown = session.clone();
        }
        if self.host_has_dialog(dialogs::REWRITE) {
            return;
        }
        self.dialogs.open(dialogs::AppDialog::Rewrite { session, focus: self.rewrite_focus });
    }

    pub(crate) fn explain_diagnostic(&mut self, index: usize) {
        let before = self.session.active_index();
        match self.session.execute("diagnostic.explain", &serde_json::json!({ "index": index })) {
            Ok(value) => {
                // The command can open the problem's file. An explicit Go To line already chosen
                // by the caller must keep its target.
                if self.session.active_index() != before && self.editor_goto.is_none() {
                    self.activate_document();
                }
                match serde_json::from_value::<DiagnosticHelp>(value) {
                    Ok(mut help) => {
                        help.index = index;
                        self.diagnostic_help = Some(help);
                        self.diagnostic_focus = true;
                        self.diagnostic_ai = AiState::Idle;
                    }
                    Err(error) => self.notify_error(i18n::tf("Could not read the explanation: {error}", &[("error", &error.to_string())])),
                }
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn show_diagnostic_help(&mut self, ctx: &egui::Context) {
        let Some(help) = self.diagnostic_help.clone() else { return };
        self.poll_diagnostic_ai(ctx);
        if let Some(dialogs::AppDialog::Diagnostic { ai, .. }) = self.dialogs.get_mut::<dialogs::AppDialog>() {
            *ai = self.diagnostic_ai.clone();
        }
        if self.host_has_dialog(dialogs::DIAGNOSTIC) {
            return;
        }
        self.dialogs.open(dialogs::AppDialog::Diagnostic { help, ai: self.diagnostic_ai.clone(), focus: self.diagnostic_focus });
    }

    pub(crate) fn poll_diagnostic_ai(&mut self, ctx: &egui::Context) {
        if !matches!(self.diagnostic_ai, AiState::Running) {
            return;
        }
        match self.session.execute("diagnostic.ai.poll", &serde_json::json!({})) {
            Ok(value) if value["running"] == true => ctx.request_repaint_after(Duration::from_millis(100)),
            Ok(value) if value["text"].is_string() => self.diagnostic_ai = AiState::Result(value["text"].as_str().unwrap_or("").to_string()),
            Ok(value) => self.diagnostic_ai = AiState::Error(value["error"].as_str().unwrap_or("the AI request failed").to_string()),
            Err(error) => self.diagnostic_ai = AiState::Error(error.to_string()),
        }
    }

    pub(crate) fn apply_diagnostic_fix(&mut self, ctx: &egui::Context, help: &DiagnosticHelp) {
        let Some(fix) = &help.suggestion else { return };
        let Some((path, editor)) = self.editor_id.clone() else {
            self.notify_error(i18n::t("Open the source file before applying a suggestion"));
            return;
        };
        if path != help.path {
            self.notify_error(i18n::t("The active file changed; open the problem again"));
            return;
        }
        let Some(document) = self.session.active_document().filter(|document| document.path == path) else {
            self.notify_error(i18n::t("The source file is no longer active"));
            return;
        };
        let mut state = egui::text_edit::TextEditState::load(ctx, editor).unwrap_or_default();
        let selection = state.cursor.char_range().unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(0)));
        let mut undo = state.undoer();
        undo.add_undo(&(selection, document.text.clone()));
        state.set_undoer(undo);
        match self.session.execute("editor.replace", &serde_json::json!({ "query": fix.before, "start": fix.start, "replacement": fix.after })) {
            Ok(result) => {
                if let Some(cursor) = result["cursor"].as_u64().and_then(|cursor| usize::try_from(cursor).ok()) {
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(cursor))));
                    state.store(ctx, editor);
                }
                ctx.memory_mut(|memory| memory.request_focus(editor));
                self.diagnostic_help = None;
                self.notify(i18n::t("Applied the suggestion. Compile again to confirm."));
                ctx.request_repaint();
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn apply_rewrite(&mut self, ctx: &egui::Context, session: &RewriteSession, text: &str) {
        let Some((path, editor)) = self.editor_id.clone() else {
            self.notify_error(i18n::t("Open the source file before applying a rewrite"));
            return;
        };
        if path != session.path {
            self.notify_error(i18n::t("The active file changed; select the text again"));
            return;
        }
        let Some(document) = self.session.active_document().filter(|document| document.path == path) else {
            self.notify_error(i18n::t("The source file is no longer active"));
            return;
        };
        let mut state = egui::text_edit::TextEditState::load(ctx, editor).unwrap_or_default();
        let selected = egui::text::CCursorRange::two(egui::text::CCursor::new(session.start), egui::text::CCursor::new(session.end));
        let mut undo = state.undoer();
        undo.add_undo(&(selected, document.text.clone()));
        state.set_undoer(undo);
        match self.session.execute(
            "editor.rewrite.apply",
            &serde_json::json!({
                "path": session.path.to_string_lossy(),
                "start": session.start,
                "end": session.end,
                "original": session.original,
                "replacement": text,
            }),
        ) {
            Ok(result) => {
                if let Some(cursor) = result["cursor"].as_u64().and_then(|cursor| usize::try_from(cursor).ok()) {
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(cursor))));
                    state.store(ctx, editor);
                }
                ctx.memory_mut(|memory| memory.request_focus(editor));
                self.rewrite = None;
                self.selection = None;
                self.notify(i18n::t("Applied the rewrite. Compile again to confirm."));
                ctx.request_repaint();
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }
}
