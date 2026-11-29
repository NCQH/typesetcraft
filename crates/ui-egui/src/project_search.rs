use std::path::PathBuf;

use egui::{ScrollArea, Ui};
use serde_json::json;
use typesetcraft_engine::{SearchReport, Session};

#[derive(Default)]
pub(crate) struct ProjectSearch {
    query: String,
    focus_query: bool,
    running: bool,
    report: Option<SearchReport>,
    submitted: String,
    error: Option<String>,
}

impl ProjectSearch {
    pub fn focus(&mut self) {
        self.focus_query = true;
    }

    pub fn show(&mut self, ui: &mut Ui, session: &mut Session) -> Option<(PathBuf, usize)> {
        let available = ui.is_enabled() && session.project().is_some();
        // A full-width field (Enter searches) with its button on the next line, so neither is cut
        // short in a narrow panel; results grouped by file.
        ui.add_space(crate::theme::spacing::SM);
        let (start, cancel) = ui
            .vertical(|ui| {
                let button = if self.running { crate::i18n::t("Cancel search") } else { crate::i18n::t("Search") };
                let field = ui
                    .add_enabled_ui(available, |ui| {
                        crate::components::field(
                            ui,
                            crate::i18n::t("Find in project"),
                            &mut self.query,
                            crate::components::FieldOptions {
                                search: true,
                                placeholder: Some(crate::i18n::t("Search project")),
                                fill: true,
                                focus: available && std::mem::take(&mut self.focus_query),
                                ..Default::default()
                            },
                        )
                    })
                    .inner;
                let enter = field.submitted;
                ui.add_space(crate::theme::spacing::XS);
                if self.running {
                    let cancel = crate::components::button_with(
                        ui,
                        button,
                        crate::components::Kind::Secondary,
                        None,
                        crate::components::Density::Regular,
                        available,
                    )
                    .clicked();
                    (false, cancel)
                } else {
                    let start = crate::components::button_with(
                        ui,
                        button,
                        crate::components::Kind::Primary,
                        None,
                        crate::components::Density::Regular,
                        available && !self.query.is_empty(),
                    )
                    .clicked()
                        || enter;
                    (start && available && !self.query.is_empty(), false)
                }
            })
            .inner;
        ui.add_space(crate::theme::spacing::XS);
        if start || cancel {
            self.report = None;
            self.error = None;
            let result = if start {
                self.submitted.clone_from(&self.query);
                session.execute("project.search", &json!({"query": self.submitted}))
            } else {
                session.execute("project.search.cancel", &json!({}))
            };
            self.running = match result {
                Ok(_) => start,
                Err(error) => {
                    self.error = Some(error.to_string());
                    false
                }
            };
        }
        if self.running {
            match session.execute("project.search.poll", &json!({})) {
                Ok(result) if result["running"] == true => ui.ctx().request_repaint_after(std::time::Duration::from_millis(50)),
                Ok(mut result) => {
                    self.running = false;
                    if let Some(report) = result.get_mut("report") {
                        match serde_json::from_value(report.take()) {
                            Ok(report) => self.report = Some(report),
                            Err(error) => self.error = Some(error.to_string()),
                        }
                    }
                }
                Err(error) => {
                    self.running = false;
                    self.error = Some(error.to_string());
                }
            }
        }
        let status = if let Some(error) = &self.error {
            error.clone()
        } else if self.running {
            crate::i18n::t("Searching project…").to_owned()
        } else if let Some(report) = &self.report {
            let query = self.submitted.chars().take(80).collect::<String>();
            let mut text = crate::i18n::tf("{count} matches for “{query}”", &[("count", &report.hits.len().to_string()), ("query", &query)]);
            if report.limited {
                text = crate::i18n::tf("Partial results: {text}", &[("text", &text)]);
            }
            if report.skipped > 0 {
                text.push_str(&crate::i18n::tf("; {count} files skipped", &[("count", &report.skipped.to_string())]));
            }
            text
        } else if session.project().is_none() {
            crate::i18n::t("Open a project to search its source files.").to_owned()
        } else {
            crate::i18n::t("Search source files and unsaved edits in this project.").to_owned()
        };
        let status = ui.add(egui::Label::new(egui::RichText::new(status).small().weak()).wrap());
        ui.ctx().accesskit_node_builder(status.id, |node| node.set_live(egui::accesskit::Live::Polite));

        let report = self.report.as_ref()?;
        if report.hits.is_empty() && self.error.is_none() && !self.running {
            crate::components::empty_state(
                ui,
                crate::icons::SEARCH,
                crate::i18n::t("No matches"),
                crate::i18n::t("No source file in this project contains the text."),
                None,
            );
            return None;
        }
        let selected = ScrollArea::vertical()
            .id_salt("project-search-results")
            .show(ui, |ui| {
                let mut selected = None;
                let tokens = crate::theme::tokens(ui);
                let mut current: Option<&std::path::Path> = None;
                for hit in &report.hits {
                    if current != Some(hit.file.as_path()) {
                        current = Some(hit.file.as_path());
                        ui.add_space(crate::theme::spacing::SM);
                        ui.label(crate::fonts::semibold(hit.file.display().to_string()).color(tokens.text_primary));
                    }
                    let text = format!("{}  {}", hit.line, hit.preview.trim());
                    let row = crate::widgets::row(ui, crate::widgets::Row::new(&text).depth(1)).response;
                    ui.ctx().accesskit_node_builder(row.id, |node| {
                        node.set_label(format!("{}:{}  {}", hit.file.display(), hit.line, hit.preview.trim()));
                    });
                    if row.clicked() {
                        selected = Some(hit);
                    }
                }
                selected
            })
            .inner?;
        match session.execute("project.search.open", &json!({"file": selected.file, "line": selected.line, "column": selected.column})) {
            Ok(result) => Some((PathBuf::from(result["path"].as_str()?), usize::try_from(result["offset"].as_u64()?).ok()?)),
            Err(error) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }
}
