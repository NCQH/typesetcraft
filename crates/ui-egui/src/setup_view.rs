//! Install compilers: list what the machine has, show exactly what an install downloads and asks
//! for a confirmation, then follow its progress (docs/TOOLCHAIN-SETUP.vi.md). The download and
//! install run in the engine (`toolchain.setup.*`); closing the dialog cancels a running install.

use egui::{RichText, Ui};
use serde::Deserialize;

use crate::i18n::{t, tf};

use super::*;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetupPlan {
    pub version: String,
    pub from: String,
    pub download_bytes: Option<u64>,
    pub installed_bytes_estimate: u64,
    pub sha256: Option<String>,
    pub destination: String,
    pub licence: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct SetupRow {
    pub component: String,
    pub name: String,
    /// What it provides (Typst, TeX, biber): the row's title, since an installed TeX may not be
    /// the TinyTeX on offer.
    #[serde(default)]
    pub role: String,
    pub installed: Option<String>,
    pub plan: Option<SetupPlan>,
    pub unavailable: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SetupProgress {
    pub stage: String,
    pub done: u64,
    pub total: u64,
}

/// The dialog's state, owned by the dialog and refreshed from the engine each frame.
#[derive(Clone, Debug, Default)]
pub(crate) struct SetupState {
    pub rows: Vec<SetupRow>,
    /// The row whose install is being confirmed or run.
    pub selected: Option<usize>,
    pub running: Option<SetupProgress>,
    /// The last install's outcome: success, and its message.
    pub outcome: Option<(bool, String)>,
    pub focus: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SetupAction {
    Review(usize),
    Back,
    Install(String),
    Cancel,
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// The stage names the engine reports, translated.
fn stage_label(stage: &str) -> &'static str {
    match stage {
        "Downloading" => t("Downloading"),
        "Verifying" => t("Checking SHA-256"),
        "Unpacking" => t("Unpacking"),
        "Installing" => t("Running tlmgr"),
        "Checking" => t("Checking the installed program"),
        _ => t("Starting"),
    }
}

/// The dialog body. Sets `result` for an action and `cancelled` for Close.
pub(crate) fn show(ui: &mut Ui, state: &mut SetupState, result: &mut Option<SetupAction>, cancelled: &mut bool) {
    ui.set_max_width(560.0);
    let focus = std::mem::take(&mut state.focus);
    if let Some(progress) = state.running.clone() {
        running(ui, state, &progress, focus, result);
    } else if let Some(row) = state.selected.and_then(|index| state.rows.get(index)).cloned()
        && let Some(plan) = &row.plan
    {
        confirm(ui, &row, plan, focus, result);
    } else {
        list(ui, state, focus, result, cancelled);
    }
}

fn list(ui: &mut Ui, state: &SetupState, focus: bool, result: &mut Option<SetupAction>, cancelled: &mut bool) {
    ui.add(
        egui::Label::new(
            RichText::new(t("TypesetCraft runs Typst and TeX as separate programs. When one is missing it can download the official release into your user folder. Nothing is downloaded until you confirm.")).weak(),
        )
        .wrap(),
    );
    ui.add_space(crate::theme::spacing::SM);
    if let Some((ok, message)) = &state.outcome {
        let tokens = crate::theme::tokens(ui);
        let label = ui.add(egui::Label::new(RichText::new(message).color(if *ok { tokens.success } else { tokens.error })).wrap());
        ui.ctx().accesskit_node_builder(label.id, |node| node.set_live(egui::accesskit::Live::Polite));
        ui.add_space(crate::theme::spacing::SM);
    }
    for (index, row) in state.rows.iter().enumerate() {
        crate::theme::divider(ui);
        ui.horizontal(|ui| {
            ui.label(crate::fonts::semibold(if row.role.is_empty() { &row.name } else { &row.role }).strong());
            if row.installed.is_some() {
                crate::components::badge(ui, t("Installed"), crate::components::Tone::Good);
            } else {
                crate::components::badge(ui, t("Missing"), crate::components::Tone::Warn);
            }
            if row.plan.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::components::secondary_button(ui, &tf("Install {name}…", &[("name", &row.name)])).clicked() {
                        *result = Some(SetupAction::Review(index));
                    }
                });
            }
        });
        let detail = match (&row.installed, &row.plan, &row.unavailable) {
            (Some(path), _, _) => path.clone(),
            (None, Some(plan), _) => match plan.download_bytes {
                Some(bytes) => tf("Version {version} · {size} download", &[("version", &plan.version), ("size", &megabytes(bytes))]),
                None => plan.from.clone(),
            },
            (None, None, Some(reason)) => reason.clone(),
            (None, None, None) => String::new(),
        };
        ui.add(egui::Label::new(RichText::new(detail).small().weak()).wrap());
    }
    crate::theme::divider(ui);
    ui.add_space(crate::theme::spacing::SM);
    let close = crate::components::secondary_button(ui, t("Close"));
    if focus {
        close.request_focus();
    }
    if close.clicked() {
        *cancelled = true;
    }
}

fn confirm(ui: &mut Ui, row: &SetupRow, plan: &SetupPlan, focus: bool, result: &mut Option<SetupAction>) {
    ui.label(crate::fonts::semibold(format!("{} {}", row.name, plan.version)).strong());
    ui.add_space(crate::theme::spacing::SM);
    let field = |ui: &mut Ui, name: &str, value: &str, mono: bool| {
        ui.label(RichText::new(name).small().weak());
        let text = if mono { RichText::new(value).monospace() } else { RichText::new(value) };
        ui.add(egui::Label::new(text).wrap().selectable(true));
        ui.add_space(crate::theme::spacing::XS);
    };
    field(ui, t("From"), &plan.from, true);
    if let Some(bytes) = plan.download_bytes {
        field(ui, t("Download size"), &megabytes(bytes), false);
    }
    field(ui, t("Space after install (about)"), &megabytes(plan.installed_bytes_estimate), false);
    match &plan.sha256 {
        Some(sha256) => field(ui, t("SHA-256, checked before anything is unpacked"), sha256, true),
        None => field(ui, t("Integrity"), t("tlmgr checks every package against TeX Live's signed package database"), false),
    }
    field(ui, t("Installed into"), &plan.destination, true);
    field(ui, t("Licence"), &plan.licence, false);
    ui.add(
        egui::Label::new(
            RichText::new(t("Only this folder is written; PATH and system settings are not changed. Remove the folder to uninstall.")).small().weak(),
        )
        .wrap(),
    );
    ui.add_space(crate::theme::spacing::SM);
    ui.horizontal(|ui| {
        let back = crate::components::secondary_button(ui, t("Back"));
        if focus {
            back.request_focus();
        }
        if back.clicked() {
            *result = Some(SetupAction::Back);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::components::primary_button(ui, t("Download and install")).clicked() {
                *result = Some(SetupAction::Install(row.component.clone()));
            }
        });
    });
}

fn running(ui: &mut Ui, state: &SetupState, progress: &SetupProgress, focus: bool, result: &mut Option<SetupAction>) {
    let name = state.selected.and_then(|index| state.rows.get(index)).map_or("", |row| row.name.as_str());
    let status = if progress.total > 0 {
        tf(
            "{stage} {name}: {done} of {total}",
            &[
                ("stage", stage_label(&progress.stage)),
                ("name", name),
                ("done", &megabytes(progress.done.min(progress.total))),
                ("total", &megabytes(progress.total)),
            ],
        )
    } else {
        tf("{stage} {name}…", &[("stage", stage_label(&progress.stage)), ("name", name)])
    };
    let label = ui.add(egui::Label::new(status).wrap());
    ui.ctx().accesskit_node_builder(label.id, |node| node.set_live(egui::accesskit::Live::Polite));
    ui.add_space(crate::theme::spacing::SM);
    let fraction = (progress.total > 0).then(|| (progress.done as f32 / progress.total as f32).clamp(0.0, 1.0));
    crate::components::progress(ui, fraction);
    ui.add_space(crate::theme::spacing::SM);
    ui.add(egui::Label::new(RichText::new(t("Closing this window cancels the install.")).small().weak()).wrap());
    ui.add_space(crate::theme::spacing::SM);
    let cancel = crate::components::secondary_button(ui, t("Cancel"));
    if focus {
        cancel.request_focus();
    }
    if cancel.clicked() {
        *result = Some(SetupAction::Cancel);
    }
}

impl TypesetCraftApp {
    /// Opens Install compilers, on the confirmation for `component` when it can be installed.
    pub(crate) fn open_setup(&mut self, component: Option<&str>) {
        let rows = self.setup_rows();
        let selected = component.and_then(|id| rows.iter().position(|row| row.component == id && row.plan.is_some()));
        let running = self.setup.as_ref().and_then(|state| state.running.clone());
        self.setup = Some(SetupState { rows, selected, running, outcome: None, focus: true });
    }

    fn setup_rows(&mut self) -> Vec<SetupRow> {
        match self.session.execute("toolchain.setup.status", &serde_json::json!({})) {
            Ok(value) => serde_json::from_value(value["components"].clone()).unwrap_or_default(),
            Err(error) => {
                self.notify_error(error.to_string());
                Vec::new()
            }
        }
    }

    /// Polls a running install and keeps the open dialog in step; called every frame.
    pub(crate) fn show_setup(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.setup.take() else { return };
        if state.running.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
            match self.session.execute("toolchain.setup.poll", &serde_json::json!({})) {
                Ok(value) if value["running"] == true => {
                    state.running = Some(SetupProgress {
                        stage: value["stage"].as_str().unwrap_or("").to_string(),
                        done: value["done"].as_u64().unwrap_or(0),
                        total: value["total"].as_u64().unwrap_or(0),
                    });
                }
                Ok(value) => {
                    let name = state.selected.and_then(|index| state.rows.get(index)).map(|row| row.name.clone()).unwrap_or_default();
                    state.running = None;
                    state.selected = None;
                    state.outcome = Some(match value["installed"]["version"].as_str() {
                        Some(version) => {
                            let message = tf("{name} is installed: {version}", &[("name", &name), ("version", version)]);
                            self.notify(message.clone());
                            (true, message)
                        }
                        None => (false, value["error"].as_str().unwrap_or(t("The install stopped unexpectedly.")).to_string()),
                    });
                    state.rows = self.setup_rows();
                    state.focus = true;
                }
                Err(error) => {
                    state.running = None;
                    state.outcome = Some((false, error.to_string()));
                }
            }
        }
        if let Some(dialogs::AppDialog::Setup { state: shown }) =
            self.dialogs.get_mut_by_id::<dialogs::AppDialog>(craft_ui::dialog::dialog_id(dialogs::SETUP))
        {
            let focus = shown.focus || state.focus;
            *shown = state.clone();
            shown.focus = focus;
            state.focus = false;
        } else if !self.host_has_dialog(dialogs::SETUP) {
            self.dialogs.open(dialogs::AppDialog::Setup { state: state.clone() });
            state.focus = false;
        }
        self.setup = Some(state);
    }

    pub(crate) fn apply_setup(&mut self, action: SetupAction) {
        let Some(state) = self.setup.as_mut() else { return };
        state.focus = true;
        match action {
            SetupAction::Review(index) => {
                state.selected = Some(index);
                state.outcome = None;
            }
            SetupAction::Back => state.selected = None,
            SetupAction::Install(component) => {
                match self.session.execute("toolchain.setup.install", &serde_json::json!({ "component": component, "confirmed": true })) {
                    Ok(_) => {
                        if let Some(state) = self.setup.as_mut() {
                            state.running = Some(SetupProgress { stage: String::new(), done: 0, total: 0 });
                        }
                    }
                    Err(error) => {
                        if let Some(state) = self.setup.as_mut() {
                            state.selected = None;
                            state.outcome = Some((false, error.to_string()));
                        }
                    }
                }
            }
            SetupAction::Cancel => {
                let _ = self.session.execute("toolchain.setup.cancel", &serde_json::json!({}));
                state.running = None;
                state.selected = None;
                state.outcome = Some((false, t("Install cancelled; nothing was installed.").to_owned()));
            }
        }
    }

    /// The dialog was closed: stop any running install.
    pub(crate) fn close_setup(&mut self) {
        if self.setup.as_ref().is_some_and(|state| state.running.is_some()) {
            let _ = self.session.execute("toolchain.setup.cancel", &serde_json::json!({}));
            self.notify(t("Install cancelled"));
        }
        self.setup = None;
    }
}
