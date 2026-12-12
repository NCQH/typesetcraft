use std::{ops::Range, path::PathBuf};

use egui::{
    Id, Key, Ui,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use serde_json::json;
use typesetcraft_engine::{EngineError, Session};

#[derive(Default)]
pub(crate) struct Search {
    open: bool,
    replace: bool,
    focus_query: bool,
    query: String,
    replacement: String,
    path: Option<PathBuf>,
    found: Option<Range<usize>>,
    status: String,
}

impl Search {
    pub(crate) fn invalidate_match(&mut self) {
        self.found = None;
        self.status.clear();
    }

    pub fn open(&mut self, replace: bool) {
        self.open = true;
        self.replace = replace;
        self.focus_query = true;
    }

    pub fn show(&mut self, ui: &mut Ui, editor: Id, session: &mut Session) -> Result<Option<usize>, EngineError> {
        if !self.open || !ui.is_enabled() {
            return Ok(None);
        }
        let Some(document) = session.active_document() else { return Ok(None) };
        if self.path.as_ref() != Some(&document.path) {
            self.path = Some(document.path.clone());
            self.found = None;
            self.status.clear();
        }
        let editable = !session.has_pending_draft(&document.path);
        // Escape closes the bar from the editor or from its own fields; craft-ui keeps a focused
        // field's Escape from the window, so its pressed-this-pass report counts too.
        let mut close = crate::widgets::escape_pressed(ui) || craft_ui::runtime::keys::escape_mods(ui.ctx()).is_some();
        let mut direction = ui.input(|input| (input.key_pressed(Key::F3) && !self.query.is_empty()).then_some(input.modifiers.shift));
        let mut replace = false;
        let mut replace_all = false;
        // The find bar floats over the code on the raised layer, like Overleaf's search panel.
        let tokens = crate::theme::tokens(ui);
        egui::Frame::new()
            .fill(tokens.raised)
            .stroke(egui::Stroke::new(1.0, tokens.separator))
            .corner_radius(crate::theme::radius::FLOATING)
            .shadow(crate::theme::elevation::floating(ui.visuals().dark_mode))
            .inner_margin(egui::Margin::symmetric(crate::theme::spacing::SM as i8, crate::theme::spacing::XS as i8))
            .outer_margin(egui::Margin::symmetric(crate::theme::spacing::SM as i8, crate::theme::spacing::XS as i8))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(crate::i18n::t("Find"));
                    let input = crate::components::field(
                        ui,
                        crate::i18n::t("Find"),
                        &mut self.query,
                        crate::components::FieldOptions { width: Some(150.0), focus: std::mem::take(&mut self.focus_query), ..Default::default() },
                    );
                    if input.changed {
                        self.found = None;
                        self.status.clear();
                        if self.query.is_empty() {
                            direction = None;
                        }
                    }
                    let enabled = !self.query.is_empty();
                    // Enter finds the next match, Shift+Enter the previous one.
                    if enabled && input.submitted {
                        direction = Some(ui.input(|input| input.modifiers.shift));
                    }
                    // The Enter that ran the search must not reach the editor, which takes the focus
                    // back in this pass and would replace the match it just selected.
                    if input.submitted {
                        ui.input_mut(|input| {
                            input.consume_key(egui::Modifiers::NONE, Key::Enter);
                            input.consume_key(egui::Modifiers::SHIFT, Key::Enter);
                        });
                    }
                    if crate::icons::icon_button_enabled(ui, crate::icons::CHEVRON_UP, crate::i18n::t("Previous"), enabled).clicked() {
                        direction = Some(true);
                    }
                    if crate::icons::icon_button_enabled(ui, crate::icons::CHEVRON_DOWN, crate::i18n::t("Next"), enabled).clicked() {
                        direction = Some(false);
                    }
                    close |= crate::icons::icon_button(ui, crate::icons::CLOSE, crate::i18n::t("Close find")).clicked();
                });
                if self.replace {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(crate::i18n::t("Replace with"));
                        crate::components::field(
                            ui,
                            crate::i18n::t("Replace with"),
                            &mut self.replacement,
                            crate::components::FieldOptions { width: Some(150.0), ..Default::default() },
                        );
                        let enabled = editable && !self.query.is_empty();
                        let (kind, density) = (crate::components::Kind::Secondary, crate::components::Density::Compact);
                        replace = crate::components::button_with(ui, crate::i18n::t("Replace"), kind, None, density, enabled).clicked();
                        replace_all =
                            crate::components::button_with(ui, crate::i18n::t("Replace all in file"), kind, None, density, enabled).clicked();
                    });
                }
            });
        if close {
            self.open = false;
            self.found = None;
            ui.memory_mut(|memory| memory.request_focus(editor));
            ui.ctx().request_repaint();
            return Ok(None);
        }

        if direction.is_none() && !replace_all && !replace {
            self.show_status(ui);
            return Ok(None);
        }
        let mut target = None;
        let mut state = TextEditState::load(ui.ctx(), editor).unwrap_or_default();
        let selection = state.cursor.char_range();
        let caret = selection.map_or(0, |range| usize::from(range.primary.index));
        if let Some(backward) = direction {
            let cursor = self.found.as_ref().map_or(caret, |range| if backward { range.start } else { range.end });
            self.find(session, cursor, backward)?;
            target = self.found.clone();
        } else if replace_all || replace {
            if !replace_all && self.found.is_none() {
                self.find(session, caret, false)?;
            }
            if replace_all || self.found.is_some() {
                let doc = session.active_document().ok_or(EngineError::NoProject)?;
                let before =
                    (self.query != self.replacement).then(|| (selection.unwrap_or_else(|| CCursorRange::one(CCursor::new(caret))), doc.text.clone()));
                let start = self.found.as_ref().map(|range| range.start);
                let command = if replace_all { "editor.replace_all" } else { "editor.replace" };
                let result = session.execute(command, &json!({ "query": self.query, "replacement": self.replacement, "start": start }))?;
                let count = result["count"].as_u64().unwrap_or(0);
                if let Some(before) = before.filter(|_| count > 0) {
                    let mut undo = state.undoer();
                    undo.add_undo(&before);
                    state.set_undoer(undo);
                }
                self.found = None;
                if replace_all {
                    let caret = caret.min(session.active_document().map_or(0, |document| document.text.chars().count()));
                    target = Some(caret..caret);
                    self.status = if count == 0 { "No matches in this file".into() } else { format!("Replaced {count} matches in this file") };
                } else {
                    let cursor = result["cursor"].as_u64().and_then(|cursor| usize::try_from(cursor).ok()).unwrap_or(caret);
                    self.find(session, cursor, false)?;
                    target = self.found.clone().or(Some(cursor..cursor));
                    self.status = format!("Replaced 1 match. {}", self.status);
                }
            }
        }
        self.show_status(ui);
        if let Some(range) = target {
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(range.start), CCursor::new(range.end))));
            state.store(ui.ctx(), editor);
            ui.memory_mut(|memory| memory.request_focus(editor));
            ui.ctx().request_repaint();
            Ok(Some(range.start))
        } else {
            Ok(None)
        }
    }

    fn show_status(&self, ui: &mut Ui) {
        if !self.status.is_empty() {
            let response = ui.label(&self.status);
            ui.ctx().accesskit_node_builder(response.id, |node| node.set_live(egui::accesskit::Live::Polite));
        }
    }

    fn find(&mut self, session: &mut Session, cursor: usize, backward: bool) -> Result<(), EngineError> {
        let result = session.execute("editor.find", &json!({ "query": self.query, "cursor": cursor, "backward": backward }))?;
        self.found = serde_json::from_value::<Option<[usize; 2]>>(result["range"].clone()).ok().flatten().map(|[start, end]| start..end);
        let count = result["count"].as_u64().unwrap_or(0);
        self.status = if count == 0 { "No matches in this file".into() } else { format!("{count} matches in this file") };
        Ok(())
    }

    pub fn edited(&mut self) {
        self.found = None;
        self.status.clear();
    }
}
