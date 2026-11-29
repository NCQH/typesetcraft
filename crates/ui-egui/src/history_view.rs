//! The full-window History view, laid out as Overleaf's: changed files on the left, the diff in
//! the middle, the snapshot timeline on the right, and "Back to editor" at the top.
//!
//! A snapshot is compared with the one before it, so the view shows what that save changed.
//! Restoring still goes through the app's confirmation dialog.

use std::collections::BTreeMap;

use egui::{Align, Layout, RichText, ScrollArea, Ui};
use typesetcraft_engine::Session;

use crate::diff::{self, Change};
use crate::i18n::{t, tf};
use crate::{HistoryEntry, icons, theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileChange {
    Added,
    Edited,
    Deleted,
}

impl FileChange {
    fn label(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Edited => "Edited",
            Self::Deleted => "Deleted",
        }
    }
}

/// What the app must do after a frame of the History view.
pub(crate) enum HistoryAction {
    Back,
    Restore(String),
}

pub(crate) struct HistoryView {
    entries: Vec<HistoryEntry>,
    selected: usize,
    /// The selected snapshot's files and the previous snapshot's, by project-relative path.
    current: BTreeMap<String, String>,
    previous: BTreeMap<String, String>,
    changed: Vec<(String, FileChange)>,
    file: Option<String>,
    diff: Vec<diff::Line>,
    loaded: Option<usize>,
    /// The oldest snapshot has nothing to compare with; it is shown as plain text.
    initial: bool,
    label_edit: Option<(String, String)>,
    error: Option<String>,
}

impl HistoryView {
    pub(crate) fn new(entries: Vec<HistoryEntry>) -> Self {
        Self {
            entries,
            selected: 0,
            current: BTreeMap::new(),
            previous: BTreeMap::new(),
            changed: Vec::new(),
            file: None,
            diff: Vec::new(),
            loaded: None,
            initial: false,
            label_edit: None,
            error: None,
        }
    }

    fn snapshot(session: &mut Session, id: &str) -> Result<BTreeMap<String, String>, String> {
        let value = session.execute("history.files", &serde_json::json!({ "id": id })).map_err(|error| error.to_string())?;
        let files = value["files"].as_array().cloned().unwrap_or_default();
        Ok(files.into_iter().filter_map(|file| Some((file["path"].as_str()?.replace('\\', "/"), file["text"].as_str()?.to_owned()))).collect())
    }

    fn load(&mut self, session: &mut Session) {
        if self.loaded == Some(self.selected) {
            return;
        }
        self.loaded = Some(self.selected);
        self.error = None;
        let Some(entry) = self.entries.get(self.selected) else { return };
        self.current = match Self::snapshot(session, &entry.id) {
            Ok(files) => files,
            Err(error) => {
                self.error = Some(error);
                BTreeMap::new()
            }
        };
        self.initial = self.entries.get(self.selected + 1).is_none();
        self.previous = match self.entries.get(self.selected + 1) {
            Some(older) => Self::snapshot(session, &older.id).unwrap_or_default(),
            None => BTreeMap::new(),
        };
        self.changed = self
            .current
            .iter()
            .filter_map(|(path, text)| match self.previous.get(path) {
                None => Some((path.clone(), FileChange::Added)),
                Some(before) if before != text => Some((path.clone(), FileChange::Edited)),
                Some(_) => None,
            })
            .chain(self.previous.keys().filter(|path| !self.current.contains_key(*path)).map(|path| (path.clone(), FileChange::Deleted)))
            .collect();
        self.changed.sort_by(|a, b| a.0.cmp(&b.0));
        let keep = self.file.as_ref().filter(|file| self.changed.iter().any(|(path, _)| path == *file)).cloned();
        self.select_file(keep.or_else(|| self.changed.first().map(|(path, _)| path.clone())));
    }

    fn select_file(&mut self, file: Option<String>) {
        self.diff = match &file {
            Some(path) if self.initial => self
                .current
                .get(path)
                .map(|text| {
                    text.lines()
                        .enumerate()
                        .map(|(index, line)| diff::Line { change: Change::Same, text: line.to_owned(), number: Some(index + 1) })
                        .collect()
                })
                .unwrap_or_default(),
            Some(path) => diff::lines(self.previous.get(path).map_or("", String::as_str), self.current.get(path).map_or("", String::as_str)),
            None => Vec::new(),
        };
        self.file = file;
    }

    fn refresh_entries(&mut self, value: &serde_json::Value) {
        let selected_id = self.entries.get(self.selected).map(|entry| entry.id.clone());
        self.entries = serde_json::from_value(value["entries"].clone()).unwrap_or_default();
        self.selected = selected_id.and_then(|id| self.entries.iter().position(|entry| entry.id == id)).unwrap_or(0);
        self.loaded = None;
    }

    /// `modal` is true while a dialog is open over the view; Escape then belongs to the dialog.
    pub(crate) fn show(&mut self, ui: &mut Ui, session: &mut Session, modal: bool) -> Option<HistoryAction> {
        self.load(session);
        let tokens = theme::tokens(ui);
        let mut action = None;

        // Escape first cancels a label being typed; it leaves the view only when nothing else wants it.
        let escape = !modal && crate::widgets::escape_pressed(ui);
        let escape_back = escape && self.label_edit.take().is_none();
        egui::Panel::top("typesetcraft-history-top").show(ui, |ui| {
            ui.horizontal(|ui| {
                if crate::components::button_icon(ui, t("Back to editor"), crate::components::Kind::Ghost, icons::CHEVRON_LEFT).clicked()
                    || escape_back
                {
                    action = Some(HistoryAction::Back);
                }
                theme::vrule(ui);
                if let Some(entry) = self.entries.get(self.selected) {
                    ui.label(RichText::new(tf("Viewing {time}", &[("time", &crate::relative_time(entry.created))])).strong());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.initial {
                        ui.label(RichText::new(t("First snapshot: nothing earlier to compare with")).color(tokens.text_secondary));
                    } else if let Some(file) = &self.file {
                        let (added, removed) = diff::counts(&self.diff);
                        ui.label(tf(
                            "{added} added, {removed} removed in {file}",
                            &[("added", &added.to_string()), ("removed", &removed.to_string()), ("file", file)],
                        ));
                    }
                });
            });
        });

        egui::Panel::left("typesetcraft-history-files").resizable(true).default_size(220.0).show(ui, |ui| {
            ui.add_space(crate::theme::spacing::SM);
            ui.label(RichText::new(t("Changes")).strong());
            ui.add_space(crate::theme::spacing::XS);
            if self.changed.is_empty() {
                ui.label(RichText::new(t("No file changed in this snapshot.")).weak());
            }
            let mut picked = None;
            for (path, change) in &self.changed {
                let selected = self.file.as_deref() == Some(path.as_str());
                // The file name stays whole and the folders give way first ("…/method.tex"); the
                // full path is the tooltip and the accessible name.
                let shown = match path.rsplit_once('/') {
                    Some((_, name)) => format!("…/{name}"),
                    None => path.clone(),
                };
                let row = crate::widgets::row(ui, crate::widgets::Row::new(&shown).icon(icons::FILE).selected(selected).trailing(60.0));
                let full = path.clone();
                ui.ctx().accesskit_node_builder(row.response.id, |node| node.set_label(full));
                if row.response.on_hover_text(path.as_str()).clicked() {
                    picked = Some(path.clone());
                }
                // A badge, not coloured text: its own fill keeps it readable on a selected row.
                let tone = match change {
                    FileChange::Added => crate::components::Tone::Good,
                    FileChange::Edited => crate::components::Tone::Neutral,
                    FileChange::Deleted => crate::components::Tone::Bad,
                };
                crate::widgets::overlay(ui, row.after_text, |ui| crate::components::badge(ui, t(change.label()), tone));
            }
            if let Some(path) = picked {
                self.select_file(Some(path));
            }
        });

        egui::Panel::right("typesetcraft-history-timeline").resizable(true).default_size(300.0).show(ui, |ui| {
            ui.add_space(crate::theme::spacing::SM);
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("All history")).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if crate::components::button_with(
                        ui,
                        t("Snapshot now"),
                        crate::components::Kind::Secondary,
                        None,
                        crate::components::Density::Compact,
                        true,
                    )
                    .clicked()
                    {
                        match session
                            .execute("history.capture", &serde_json::json!({}))
                            .and_then(|_| session.execute("history.list", &serde_json::json!({})))
                        {
                            Ok(value) => {
                                self.refresh_entries(&value);
                                self.selected = 0;
                            }
                            Err(error) => self.error = Some(error.to_string()),
                        }
                    }
                });
            });
            ui.add_space(crate::theme::spacing::XS);
            if self.entries.is_empty() {
                crate::components::empty_state(
                    ui,
                    icons::HISTORY,
                    t("No snapshots yet"),
                    t("No snapshots yet. A snapshot is taken when a file is saved."),
                    None,
                );
            }
            ScrollArea::vertical().id_salt("history-timeline").auto_shrink([false, false]).show(ui, |ui| {
                let mut select = None;
                let mut label_save = None;
                for (index, entry) in self.entries.iter().enumerate() {
                    let selected = index == self.selected;
                    // The shared item states: the selected snapshot takes the selected fill and the
                    // accent bar, like a selected row.
                    let frame = egui::Frame::new()
                        .fill(if selected { tokens.selected } else { tokens.surface })
                        .stroke(egui::Stroke::new(1.0, tokens.separator))
                        .corner_radius(theme::radius::MD)
                        .inner_margin(egui::Margin::same(crate::theme::spacing::SM as i8));
                    let card = frame.show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(crate::relative_time(entry.created)).strong());
                        if let Some(label) = &entry.label {
                            crate::components::badge(ui, label, crate::components::Tone::Neutral);
                        }
                        ui.label(RichText::new(tf("{count} files", &[("count", &entry.files.to_string())])).small().weak());
                        if selected {
                            match &mut self.label_edit {
                                Some((id, text)) if *id == entry.id => {
                                    let field = crate::components::field(
                                        ui,
                                        t("Label name"),
                                        text,
                                        crate::components::FieldOptions { placeholder: Some(t("Label name")), fill: true, ..Default::default() },
                                    );
                                    ui.horizontal(|ui| {
                                        if crate::components::button_with(
                                            ui,
                                            t("Save"),
                                            crate::components::Kind::Primary,
                                            None,
                                            crate::components::Density::Compact,
                                            true,
                                        )
                                        .clicked()
                                            || field.submitted
                                        {
                                            label_save = Some((id.clone(), text.clone()));
                                        }
                                        if crate::components::button_with(
                                            ui,
                                            t("Cancel"),
                                            crate::components::Kind::Ghost,
                                            None,
                                            crate::components::Density::Compact,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            label_save = Some((String::new(), String::new()));
                                        }
                                    });
                                }
                                _ => {
                                    ui.horizontal(|ui| {
                                        let restore = crate::components::button_with(
                                            ui,
                                            t("Restore"),
                                            crate::components::Kind::Secondary,
                                            None,
                                            crate::components::Density::Compact,
                                            true,
                                        );
                                        let name = crate::relative_time(entry.created);
                                        ui.ctx().accesskit_node_builder(restore.response.id, |node| {
                                            node.set_label(tf("Restore snapshot from {time}", &[("time", &name)]))
                                        });
                                        if restore.clicked() {
                                            action = Some(HistoryAction::Restore(entry.id.clone()));
                                        }
                                        let label = if entry.label.is_some() { t("Rename label") } else { t("Add label") };
                                        if crate::components::button_with(
                                            ui,
                                            label,
                                            crate::components::Kind::Ghost,
                                            None,
                                            crate::components::Density::Compact,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            self.label_edit = Some((entry.id.clone(), entry.label.clone().unwrap_or_default()));
                                        }
                                    });
                                }
                            }
                        }
                    });
                    if selected {
                        let rect = card.response.rect;
                        let bar = egui::Rect::from_min_size(
                            egui::pos2(rect.left(), rect.top() + theme::radius::MD),
                            egui::vec2(3.0, rect.height() - 2.0 * theme::radius::MD),
                        );
                        ui.painter().rect_filled(bar, theme::radius::SM, tokens.accent_text);
                    }
                    if !selected && card.response.interact(egui::Sense::click()).clicked() {
                        select = Some(index);
                    }
                    ui.add_space(crate::theme::spacing::SM);
                }
                if let Some(index) = select {
                    self.selected = index;
                    self.label_edit = None;
                }
                if let Some((id, label)) = label_save {
                    self.label_edit = None;
                    if !id.is_empty() {
                        match session.execute("history.label", &serde_json::json!({ "id": id, "label": label })) {
                            Ok(value) => self.refresh_entries(&value),
                            Err(error) => self.error = Some(error.to_string()),
                        }
                    }
                }
            });
        });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(tokens.surface).inner_margin(egui::Margin::same(crate::theme::spacing::SM as i8)))
            .show(ui, |ui| {
                if let Some(error) = &self.error {
                    ui.colored_label(theme::error(ui), error);
                }
                if self.file.is_none() {
                    ui.label(RichText::new(t("Choose a snapshot on the right to see what it changed.")).weak());
                    return;
                }
                let font = egui::FontId::monospace(crate::theme::text::CODE);
                // Long lines scroll sideways instead of being cut, and only the rows in view are laid out.
                let row = ui.fonts_mut(|fonts| fonts.row_height(&font));
                // The scroll bars stay drawn, so a line cut at the right edge says it scrolls on.
                ScrollArea::both()
                    .id_salt("history-diff")
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .show_rows(ui, row, self.diff.len(), |ui, range| {
                        // Code lines, not controls: one line tall, not the 28 px control height.
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.spacing_mut().interact_size.y = row;
                        for line in &self.diff[range] {
                            let (fill, mark) = match line.change {
                                Change::Added => (tokens.success.gamma_multiply(0.18), "+"),
                                Change::Removed => (tokens.error.gamma_multiply(0.18), "−"),
                                Change::Same => (egui::Color32::TRANSPARENT, " "),
                            };
                            egui::Frame::new().fill(fill).show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let number = line.number.map_or_else(String::new, |number| number.to_string());
                                    ui.add_sized([44.0, row], egui::Label::new(RichText::new(number).font(font.clone()).color(tokens.text_muted)));
                                    ui.label(RichText::new(mark).font(font.clone()).color(tokens.text_secondary));
                                    let mut text = RichText::new(&line.text).font(font.clone()).color(tokens.text_primary);
                                    if line.change == Change::Removed {
                                        text = text.strikethrough();
                                    }
                                    ui.add(egui::Label::new(text).extend());
                                });
                            });
                        }
                    });
            });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame in which Escape is pressed and released, as a keyboard sends it. craft-ui's runtime
    /// counts a press without a release in between as a held key, and a held Escape cancels once.
    fn escape_frame(view: &mut HistoryView, session: &mut Session, ctx: &egui::Context, modal: bool) -> Option<HistoryAction> {
        let key = |pressed| egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        let mut action = None;
        crate::fonts::craft_input(ctx);
        let mut output =
            ctx.run_ui(egui::RawInput { events: vec![key(true), key(false)], ..Default::default() }, |ui| action = view.show(ui, session, modal));
        output.textures_delta.clear();
        action
    }

    #[test]
    fn escape_cancels_a_label_first_and_never_closes_under_a_dialog() {
        let ctx = crate::fonts::test_context();
        // craft-ui's runtime routes keys from its second pass on, as in the running app.
        crate::fonts::craft_input(&ctx);
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let mut session = Session::new();
        let mut view = HistoryView::new(Vec::new());
        assert!(escape_frame(&mut view, &mut session, &ctx, true).is_none());
        view.label_edit = Some(("1-abc".into(), "Draft".into()));
        assert!(escape_frame(&mut view, &mut session, &ctx, false).is_none());
        assert!(view.label_edit.is_none());
        assert!(matches!(escape_frame(&mut view, &mut session, &ctx, false), Some(HistoryAction::Back)));
    }

    #[test]
    fn compares_a_snapshot_with_the_one_before() {
        let mut view = HistoryView::new(Vec::new());
        view.current = BTreeMap::from([("main.tex".into(), "a\nB".into()), ("new.tex".into(), "x".into())]);
        view.previous = BTreeMap::from([("main.tex".into(), "a\nb".into()), ("old.tex".into(), "y".into())]);
        view.changed = vec![("main.tex".into(), FileChange::Edited)];
        view.select_file(Some("main.tex".into()));
        assert_eq!(diff::counts(&view.diff), (1, 1));
        view.select_file(Some("new.tex".into()));
        assert_eq!(diff::counts(&view.diff), (1, 0));
        view.select_file(Some("old.tex".into()));
        assert_eq!(diff::counts(&view.diff), (0, 1));
    }
}
