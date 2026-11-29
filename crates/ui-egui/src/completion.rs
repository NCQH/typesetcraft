use egui::{
    Event, EventFilter, Id, Key, Modifiers, Ui,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use serde_json::json;
use typesetcraft_engine::{EngineError, Session};

#[derive(Default)]
pub(crate) struct Suggestions {
    editor: Option<Id>,
    buttons: Vec<Id>,
    dismissed: Option<usize>,
}

impl Suggestions {
    pub fn visible(&self) -> bool {
        !self.buttons.is_empty()
    }

    pub fn edited(&mut self) {
        self.dismissed = None;
    }

    pub fn show(&mut self, ui: &mut Ui, editor: Id, session: &mut Session) -> Result<(), EngineError> {
        if self.editor != Some(editor) {
            *self = Self { editor: Some(editor), ..Self::default() };
        }
        // egui can clear focus on Escape before a newly focused widget installs its filter.
        let escape_pressed = ui.input(|input| input.key_pressed(Key::Escape) && input.modifiers.is_none());
        let (editing, selected) = ui.memory(|memory| {
            let focused = memory.focused();
            let escaped = focused.is_none() && escape_pressed;
            let selected = self.buttons.iter().position(|id| Some(*id) == focused || (escaped && memory.had_focus_last_frame(*id)));
            (focused == Some(editor) || (escaped && memory.had_focus_last_frame(editor)), selected)
        });
        let was_visible = self.visible();
        self.buttons.clear();
        if !ui.is_enabled() || (!editing && selected.is_none()) {
            self.dismissed = None;
            return Ok(());
        }
        let Some(mut state) = TextEditState::load(ui.ctx(), editor) else { return Ok(()) };
        let Some(range) = state.cursor.char_range().filter(CCursorRange::is_empty) else { return Ok(()) };
        let cursor: usize = range.primary.index.into();
        if self.dismissed == Some(cursor) {
            return Ok(());
        }
        self.dismissed = None;
        let names = session.completions(cursor);
        if names.is_empty() {
            if selected.is_some() {
                ui.memory_mut(|memory| memory.request_focus(editor));
            }
            return Ok(());
        }

        let return_to_editor = selected.is_some()
            && ui.input(|input| input.events.iter().any(|event| matches!(event, Event::Text(_) | Event::Paste(_) | Event::Ime(_))));
        let (pressed, target) = ui.input_mut(|input| {
            let key = |input: &mut egui::InputState, key| input.consume_key(Modifiers::NONE, key);
            if !was_visible || !input.modifiers.is_none() {
                (None, None)
            } else if key(input, Key::Escape) {
                (Some(Key::Escape), None)
            } else if return_to_editor {
                (None, None)
            } else if key(input, Key::ArrowDown) {
                (None, Some(selected.map_or(0, |index| (index + 1) % names.len())))
            } else if key(input, Key::ArrowUp) {
                (None, Some(selected.map_or(names.len() - 1, |index| (index + names.len() - 1) % names.len())))
            } else if editing && key(input, Key::Tab) {
                (Some(Key::Tab), None)
            } else {
                (None, None)
            }
        });
        if pressed == Some(Key::Escape) || return_to_editor {
            self.dismissed = (pressed == Some(Key::Escape)).then_some(cursor);
            ui.memory_mut(|memory| memory.request_focus(editor));
            return Ok(());
        }

        let mut picked = (pressed == Some(Key::Tab)).then(|| names[0].clone());
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(crate::i18n::t("Command suggestions"));
            ui.ctx().accesskit_node_builder(label.id, |node| node.set_live(egui::accesskit::Live::Polite));
            for (index, name) in names.into_iter().enumerate() {
                let response = crate::components::chip(ui, &name);
                self.buttons.push(response.id);
                if target == Some(index) {
                    response.request_focus();
                }
                if response.has_focus() {
                    ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, suggestion_keys()));
                }
                if response.clicked() {
                    picked = Some(name.clone());
                }
            }
        });
        if let Some(name) = picked {
            if let Some(document) = session.active_document() {
                let mut undo = state.undoer();
                undo.add_undo(&(range, document.text.clone()));
                state.set_undoer(undo);
            }
            let result = session.execute("editor.complete", &json!({"cursor": cursor, "name": name}))?;
            if let Some(cursor) = result["cursor"].as_u64().and_then(|cursor| usize::try_from(cursor).ok()) {
                state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(cursor))));
                state.store(ui.ctx(), editor);
            }
            ui.memory_mut(|memory| memory.request_focus(editor));
            ui.ctx().request_repaint();
        }
        Ok(())
    }
}

fn suggestion_keys() -> EventFilter {
    EventFilter { vertical_arrows: true, escape: true, ..EventFilter::default() }
}
