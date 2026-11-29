//! Small local UI preferences: theme, language and panel layout.
//!
//! These are per-user, not per-project. A missing or corrupt file falls back to defaults; a write
//! replaces the file atomically. Nothing secret is stored here.

use std::path::Path;

use serde::{Deserialize, Serialize};
use typesetcraft_project::Engine;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ThemeChoice {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemeChoice {
    pub(crate) fn preference(self) -> egui::ThemePreference {
        match self {
            ThemeChoice::Light => egui::ThemePreference::Light,
            ThemeChoice::Dark => egui::ThemePreference::Dark,
            ThemeChoice::System => egui::ThemePreference::System,
        }
    }

    pub(crate) fn from_preference(preference: egui::ThemePreference) -> Self {
        match preference {
            egui::ThemePreference::Light => ThemeChoice::Light,
            egui::ThemePreference::Dark => ThemeChoice::Dark,
            egui::ThemePreference::System => ThemeChoice::System,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct UiSettings {
    pub theme: ThemeChoice,
    pub language: Option<String>,
    pub show_left: bool,
    pub build_on_save: bool,
    pub engine: Option<Engine>,
    /// Wrap long source lines to the editor width, as the editor does by default.
    pub line_wrap: bool,
    pub pane_layout: crate::PaneLayout,
    /// Code or Visual, as last chosen.
    pub editor_view: crate::EditorMode,
    pub breadcrumbs: bool,
    pub equation_preview: bool,
    pub autosave: bool,
    pub editor_font_size: f32,
    pub halt_on_error: bool,
    pub draft_mode: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::System,
            language: None,
            show_left: true,
            build_on_save: false,
            engine: None,
            line_wrap: true,
            pane_layout: crate::PaneLayout::Split,
            editor_view: crate::EditorMode::Source,
            breadcrumbs: true,
            equation_preview: true,
            autosave: true,
            editor_font_size: 13.0,
            halt_on_error: false,
            draft_mode: false,
        }
    }
}

pub(crate) fn load(dir: &Path) -> UiSettings {
    std::fs::read_to_string(dir.join("ui.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

pub(crate) fn save(dir: &Path, settings: &UiSettings) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let Ok(text) = serde_json::to_string_pretty(settings) else { return };
    let path = dir.join("ui.json");
    let temp = dir.join("ui.json.tmp");
    if std::fs::write(&temp, text).is_ok() {
        let _ = std::fs::rename(temp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_corrupt_files_fall_back_to_defaults() {
        let dir = std::env::temp_dir().join(format!("typesetcraft-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load(&dir), UiSettings::default());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ui.json"), "{ not json").unwrap();
        assert_eq!(load(&dir), UiSettings::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
