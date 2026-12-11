//! The bibliography panel and its windows: entry editor, DOI lookup, .bib import and Zotero.

use super::*;

/// A DOI or Zotero request on a worker thread, so a slow network never freezes the window.
pub(crate) struct BibFetch {
    rx: std::sync::mpsc::Receiver<Result<serde_json::Value, String>>,
}

impl BibFetch {
    pub(crate) fn spawn(job: impl FnOnce() -> typesetcraft_engine::Result<serde_json::Value> + Send + 'static) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(job().map_err(|error| error.to_string()));
        });
        Self { rx }
    }

    /// The result once the worker is done; `None` while it is still running.
    fn finished(&self) -> Option<Result<serde_json::Value, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(i18n::t("The request stopped unexpectedly").to_string())),
        }
    }
}

impl TypesetCraftApp {
    pub(crate) fn refresh_bibliography(&mut self) {
        match self.session.execute("bib.refresh", &serde_json::json!({})) {
            Ok(value) => {
                let entries = value.get("entries").and_then(serde_json::Value::as_u64).unwrap_or(0);
                let errors = value.get("errors").and_then(serde_json::Value::as_u64).unwrap_or(0);
                self.notify(i18n::tf(
                    "Bibliography: {entries} entries, {errors} errors",
                    &[("entries", &entries.to_string()), ("errors", &errors.to_string())],
                ));
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn show_cite_window(&mut self, _ctx: &egui::Context) {
        if !self.cite_open || self.host_has_dialog(dialogs::CITE) {
            return;
        }
        let query = self.cite_query.clone();
        let bibliography = self.session.live_bibliography();
        let rows: Vec<(String, String, String)> = bibliography
            .entries()
            .map(|(_, entry)| (entry.key.clone(), entry.title().unwrap_or("Untitled").to_string(), entry.year().unwrap_or("").to_string()))
            .collect();
        self.dialogs.open(dialogs::AppDialog::Cite { query, rows, focus: true });
    }

    pub(crate) fn show_bibliography(&mut self, ui: &mut Ui) {
        // Citation counts follow the open buffers; rescanning at most once a second keeps typing cheap.
        let revision = self.session.revision();
        if self.bib_usage_revision != Some(revision) && self.bib_usage_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            if let Ok(value) = self.session.execute("bib.usage", &serde_json::json!({})) {
                self.bib_usage = value["counts"]
                    .as_object()
                    .map(|counts| counts.iter().filter_map(|(key, count)| Some((key.clone(), count.as_u64()?))).collect())
                    .unwrap_or_default();
                self.bib_usage_revision = Some(revision);
            }
            self.bib_usage_at = Some(Instant::now());
        }
        enum Action {
            Cite(String),
            Edit(String),
            CopyKey(String),
            Rename(String),
            Open(PathBuf, u32),
        }
        let mut action = None;
        let bibliography = self.session.live_bibliography();
        let issues: Vec<(IssueSeverity, String, PathBuf, u32)> =
            bibliography.issues.iter().map(|issue| (issue.severity, issue.message.clone(), issue.file.clone(), issue.line)).collect();
        let mut rows: Vec<(String, String, String, String, PathBuf, u32)> = {
            let query = self.bib_search.to_lowercase();
            bibliography
                .entries()
                .filter(|(_, entry)| {
                    query.is_empty()
                        || entry.key.to_lowercase().contains(&query)
                        || entry.entry_type.to_lowercase().contains(&query)
                        || entry.title().is_some_and(|title| title.to_lowercase().contains(&query))
                        || entry.author().is_some_and(|author| author.to_lowercase().contains(&query))
                        || entry.year().is_some_and(|year| year.to_lowercase().contains(&query))
                })
                .map(|(file, entry)| {
                    (
                        entry.key.clone(),
                        entry.entry_type.clone(),
                        entry.title().unwrap_or("Untitled").to_string(),
                        entry.year().unwrap_or("").to_string(),
                        file.path.clone(),
                        entry.start_line,
                    )
                })
                .collect()
        };

        ui.add_space(theme::spacing::SM);
        ui.horizontal(|ui| {
            components::field(
                ui,
                i18n::t("Search bibliography"),
                &mut self.bib_search,
                components::FieldOptions {
                    search: true,
                    placeholder: Some(i18n::t("key, title, author, year")),
                    width: Some((ui.available_width() - 34.0).max(80.0)),
                    ..Default::default()
                },
            );
            if icons::icon_button(ui, icons::REFRESH, i18n::t("Refresh bibliography")).clicked() {
                self.refresh_bibliography();
            }
        });
        let entries = [Entry::new(0_u32, i18n::t("Key")), Entry::new(1_u32, i18n::t("Year (newest)")), Entry::new(2_u32, i18n::t("Title"))];
        let mut sort = u32::from(self.bib_sort);
        components::select(ui, i18n::t("Sort bibliography"), &mut sort, &entries);
        self.bib_sort = sort.min(2) as u8;
        match self.bib_sort {
            1 => rows.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.0.cmp(&b.0))),
            2 => rows.sort_by(|a, b| a.2.to_lowercase().cmp(&b.2.to_lowercase()).then_with(|| a.0.cmp(&b.0))),
            _ => rows.sort_by_key(|row| row.0.to_lowercase()),
        }
        // The count only when there is something to count; the empty state says the rest.
        if !rows.is_empty() {
            ui.label(RichText::new(i18n::tf("{count} entries", &[("count", &rows.len().to_string())])).small().weak());
        }
        if !issues.is_empty() {
            let key = ui.make_persistent_id("bibliography-issues-open");
            let title = i18n::tf("Bibliography issues ({count})", &[("count", &issues.len().to_string())]);
            ui.spacing_mut().item_spacing.y = 0.0;
            let (_, open) = widgets::persisted_disclosure(ui, key, None, &title, 0);
            if open {
                for (severity, message, file, line) in &issues {
                    let icon = match severity {
                        IssueSeverity::Error => icons::ERROR,
                        IssueSeverity::Warning => icons::INFO,
                    };
                    let label =
                        format!("{file_name}:{line}  {message}", file_name = file.file_name().and_then(|name| name.to_str()).unwrap_or("bib"));
                    if widgets::row(ui, widgets::Row::new(&label).icon(icon).depth(1)).response.clicked() {
                        action = Some(Action::Open(file.clone(), *line));
                    }
                }
            }
        }
        if rows.is_empty() {
            if components::empty_state(
                ui,
                icons::BOOK,
                i18n::t("No bibliography yet"),
                i18n::t("Import a .bib file, or a DOI from the File menu."),
                Some(i18n::t("Import .bib file…")),
            ) {
                self.import_bib_file();
            }
            return;
        }
        // One card per entry, sized for the side panel: key and year, the title, then the actions.
        let tokens = theme::tokens(ui);
        ScrollArea::vertical().id_salt("bibliography").auto_shrink([false, false]).show(ui, |ui| {
            for (key, entry_type, title, year, file, line) in &rows {
                Frame::new()
                    .fill(theme::tokens(ui).surface)
                    .stroke(egui::Stroke::new(1.0, theme::tokens(ui).separator))
                    .corner_radius(theme::radius::MD)
                    .inner_margin(Margin::same(theme::spacing::SM as i8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            // The key opens the entry in its .bib file.
                            let key_label = ui.add(
                                egui::Label::new(RichText::new(truncate(key, 24)).monospace().color(tokens.accent_text)).sense(egui::Sense::click()),
                            );
                            key_label.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, key));
                            key_label.clone().on_hover_text(format!("{key}\n{entry_type}"));
                            if key_label.clicked() {
                                action = Some(Action::Open(file.clone(), *line));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(year).small().color(tokens.text_secondary));
                                let uses = self.bib_usage.get(key).copied().unwrap_or(0);
                                ui.label(
                                    RichText::new(i18n::tf("{count} cites", &[("count", &uses.to_string())])).small().color(tokens.text_secondary),
                                )
                                .on_hover_text(i18n::t("Citations in open files"));
                            });
                        });
                        ui.add(egui::Label::new(RichText::new(title).small().color(tokens.text_secondary)).wrap());
                        ui.horizontal(|ui| {
                            if components::button_with(ui, i18n::t("Cite"), components::Kind::Secondary, None, components::Density::Compact, true)
                                .clicked()
                            {
                                action = Some(Action::Cite(key.clone()));
                            }
                            if components::button_with(ui, i18n::t("Edit"), components::Kind::Secondary, None, components::Density::Compact, true)
                                .clicked()
                            {
                                action = Some(Action::Edit(key.clone()));
                            }
                            if components::button_with(ui, i18n::t("Copy key"), components::Kind::Ghost, None, components::Density::Compact, true)
                                .clicked()
                            {
                                action = Some(Action::CopyKey(key.clone()));
                            }
                            if components::button_with(ui, i18n::t("Rename…"), components::Kind::Ghost, None, components::Density::Compact, true)
                                .clicked()
                            {
                                action = Some(Action::Rename(key.clone()));
                            }
                        });
                    });
                ui.add_space(theme::spacing::XS);
            }
        });
        match action {
            Some(Action::Cite(key)) => self.insert_citation(&key),
            Some(Action::Edit(key)) => self.open_bib_editor(&key),
            Some(Action::Rename(key)) => {
                self.dialogs.open(dialogs::AppDialog::RenameCitation { from: key, to: String::new(), focus: true });
            }
            Some(Action::CopyKey(key)) => {
                ui.ctx().copy_text(key.clone());
                self.notify(i18n::tf("Copied {key}", &[("key", &key)]));
            }
            Some(Action::Open(file, line)) => self.open_file_at(&file, line),
            None => {}
        }
    }

    pub(crate) fn open_bib_editor(&mut self, key: &str) {
        let bibliography = self.session.live_bibliography();
        let Some((_, entry)) = bibliography.find(key) else { return };
        self.bib_edit = Some(BibEditState {
            key: entry.key.clone(),
            entry_type: entry.entry_type.clone(),
            title: entry.title().unwrap_or_default().to_string(),
            author: entry.author().unwrap_or_default().to_string(),
            year: entry.year().unwrap_or_default().to_string(),
            venue: entry.venue().unwrap_or_default().to_string(),
            error: None,
            focus: true,
        });
    }

    pub(crate) fn refresh_doi_preview(&mut self) {
        self.doi_preview = None;
        if self.doi_input.trim().is_empty() {
            self.doi_url = None;
            self.doi_error = None;
            return;
        }
        match self.session.execute("bib.doi.preview", &serde_json::json!({ "doi": self.doi_input })) {
            Ok(value) => {
                self.doi_url = value["url"].as_str().map(str::to_string);
                self.doi_error = None;
            }
            Err(error) => {
                self.doi_url = None;
                self.doi_error = Some(error.to_string());
            }
        }
    }

    /// Starts the Crossref request on a worker thread; [`Self::poll_bib_fetch`] shows the result.
    pub(crate) fn fetch_doi(&mut self) {
        if self.doi_fetch.is_some() {
            return;
        }
        self.doi_preview = None;
        self.doi_error = None;
        self.doi_fetch = Some(BibFetch::spawn(self.session.doi_fetch_job(&self.doi_input)));
        self.sync_bib_fetch_dialogs();
    }

    fn finish_doi(&mut self, result: Result<serde_json::Value, String>) {
        match result {
            Ok(value) => match serde_json::from_value::<DoiPreview>(value) {
                Ok(preview) => {
                    self.doi_url = Some(preview.url.clone());
                    self.doi_error = None;
                    self.doi_preview = Some(preview);
                }
                Err(error) => self.doi_error = Some(format!("could not read the Crossref result: {error}")),
            },
            Err(error) => self.doi_error = Some(error),
        }
    }

    pub(crate) fn add_doi(&mut self) {
        let Some(preview) = self.doi_preview.clone() else { return };
        match self.session.execute("bib.add_entry", &serde_json::json!({ "entry": preview.entry, "key": preview.key })) {
            Ok(value) => {
                self.doi_open = false;
                self.refresh_bibliography();
                self.notify(i18n::tf(
                    "Added {key} to {file}",
                    &[("key", &preview.key), ("file", value["relative"].as_str().unwrap_or(i18n::t("the bibliography")))],
                ));
            }
            Err(error) => self.doi_error = Some(error.to_string()),
        }
    }

    pub(crate) fn import_bib_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import a RIS or CSL-JSON bibliography")
            .add_filter("Bibliography exports", &["ris", "json"])
            .pick_file()
        else {
            return;
        };
        match self.session.execute("bib.import.file", &serde_json::json!({ "path": path })) {
            Ok(value) => {
                self.bib_import_items = serde_json::from_value(value["items"].clone()).unwrap_or_default();
                self.bib_import_open = true;
                self.bib_import_focus = true;
                self.bib_import_error = None;
                if self.bib_import_items.is_empty() {
                    self.bib_import_error = Some("No importable records were found".into());
                }
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn add_bib_import_item(&mut self, index: usize) {
        let Some(item) = self.bib_import_items.get(index).cloned() else { return };
        match self.session.execute("bib.add_entry", &serde_json::json!({ "entry": item.entry, "key": item.key })) {
            Ok(value) => {
                self.bib_import_items.remove(index);
                self.refresh_bibliography();
                self.notify(i18n::tf(
                    "Added {key} to {file}",
                    &[("key", &item.key), ("file", value["relative"].as_str().unwrap_or(i18n::t("the bibliography")))],
                ));
            }
            Err(error) => self.bib_import_error = Some(error.to_string()),
        }
    }

    pub(crate) fn show_bib_import_window(&mut self, _ctx: &egui::Context) {
        if !self.bib_import_open || self.host_has_dialog(dialogs::BIB_IMPORT) {
            return;
        }
        self.dialogs.open(dialogs::AppDialog::BibImport {
            items: self.bib_import_items.clone(),
            error: self.bib_import_error.clone(),
            focus: self.bib_import_focus,
        });
    }

    /// Starts the Zotero request on a worker thread; [`Self::poll_bib_fetch`] shows the result.
    pub(crate) fn fetch_zotero(&mut self) {
        if self.zotero_fetch.is_some() {
            return;
        }
        self.zotero_error = None;
        self.zotero_fetch = Some(BibFetch::spawn(self.session.zotero_fetch_job()));
        self.sync_bib_fetch_dialogs();
    }

    fn finish_zotero(&mut self, result: Result<serde_json::Value, String>) {
        match result {
            Ok(value) => {
                self.zotero_items = serde_json::from_value(value["items"].clone()).unwrap_or_default();
                self.zotero_error = None;
            }
            Err(error) => {
                self.zotero_items.clear();
                self.zotero_error = Some(error);
            }
        }
    }

    /// Applies finished DOI and Zotero requests and refreshes their dialogs if they are open.
    pub(crate) fn poll_bib_fetch(&mut self, ctx: &egui::Context) {
        let mut changed = false;
        if let Some(result) = self.doi_fetch.as_ref().and_then(BibFetch::finished) {
            self.doi_fetch = None;
            self.finish_doi(result);
            changed = true;
        }
        if let Some(result) = self.zotero_fetch.as_ref().and_then(BibFetch::finished) {
            self.zotero_fetch = None;
            self.finish_zotero(result);
            changed = true;
        }
        if changed {
            self.sync_bib_fetch_dialogs();
            ctx.request_repaint();
        }
        if self.doi_fetch.is_some() || self.zotero_fetch.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// Copies the request state into the open DOI and Zotero dialogs (found by key, so another
    /// dialog over them does not hide them), leaving the typed DOI alone.
    fn sync_bib_fetch_dialogs(&mut self) {
        let doi_busy = self.doi_fetch.is_some();
        if let Some(dialogs::AppDialog::Doi { url, error, preview, busy, .. }) =
            self.dialogs.get_mut_by_id::<dialogs::AppDialog>(craft_ui::dialog::dialog_id(dialogs::DOI))
        {
            url.clone_from(&self.doi_url);
            error.clone_from(&self.doi_error);
            preview.clone_from(&self.doi_preview);
            *busy = doi_busy;
        }
        let zotero_busy = self.zotero_fetch.is_some();
        if let Some(dialogs::AppDialog::Zotero { items, error, busy, .. }) =
            self.dialogs.get_mut_by_id::<dialogs::AppDialog>(craft_ui::dialog::dialog_id(dialogs::ZOTERO))
        {
            items.clone_from(&self.zotero_items);
            error.clone_from(&self.zotero_error);
            *busy = zotero_busy;
        }
    }

    pub(crate) fn add_zotero_item(&mut self, index: usize) {
        let Some(item) = self.zotero_items.get(index).cloned() else { return };
        match self.session.execute("bib.add_entry", &serde_json::json!({ "entry": item.entry, "key": item.key })) {
            Ok(value) => {
                self.zotero_items.remove(index);
                self.refresh_bibliography();
                self.notify(i18n::tf(
                    "Added {key} to {file}",
                    &[("key", &item.key), ("file", value["relative"].as_str().unwrap_or(i18n::t("the bibliography")))],
                ));
            }
            Err(error) => self.zotero_error = Some(error.to_string()),
        }
    }

    pub(crate) fn show_zotero_window(&mut self, _ctx: &egui::Context) {
        if !self.zotero_open || self.host_has_dialog(dialogs::ZOTERO) {
            return;
        }
        self.dialogs.open(dialogs::AppDialog::Zotero {
            items: self.zotero_items.clone(),
            error: self.zotero_error.clone(),
            busy: self.zotero_fetch.is_some(),
            focus: self.zotero_focus,
        });
    }

    pub(crate) fn show_doi_window(&mut self, ctx: &egui::Context) {
        // Polled here, every frame, whether or not a dialog is open (as the AI flows are).
        self.poll_bib_fetch(ctx);
        if !self.doi_open || self.host_has_dialog(dialogs::DOI) {
            return;
        }
        self.dialogs.open(dialogs::AppDialog::Doi {
            input: self.doi_input.clone(),
            url: self.doi_url.clone(),
            error: self.doi_error.clone(),
            preview: self.doi_preview.clone(),
            busy: self.doi_fetch.is_some(),
            focus: self.doi_focus,
        });
    }

    pub(crate) fn save_bib_edit(&mut self) {
        let Some(edit) = self.bib_edit.clone() else { return };
        let fields = serde_json::json!({
            "title": edit.title,
            "author": edit.author,
            "year": edit.year,
            "venue": edit.venue,
        });
        match self.session.execute("bib.update_entry", &serde_json::json!({ "key": edit.key, "fields": fields })) {
            Ok(_) => {
                self.bib_edit = None;
                self.refresh_bibliography();
                self.notify(i18n::tf("Updated bibliography entry {key}", &[("key", &edit.key.to_string())]));
            }
            Err(error) => {
                if let Some(edit) = self.bib_edit.as_mut() {
                    edit.error = Some(error.to_string());
                }
            }
        }
    }

    pub(crate) fn show_bib_editor(&mut self, _ctx: &egui::Context) {
        let Some(edit) = self.bib_edit.clone() else { return };
        if self.host_has_dialog(dialogs::BIB_EDIT) {
            return;
        }
        self.dialogs.open(dialogs::AppDialog::BibEdit { state: edit });
    }
}
