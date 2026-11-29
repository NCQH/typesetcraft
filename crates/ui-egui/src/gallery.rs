//! A developer screen that shows every kit component in every state (`--gallery`), so the whole
//! design can be looked at, screenshotted in both themes and compared in one place. It edits
//! only its own sample state, never a project. Developer-only: its strings are not translated.

use craft_ui::contract::Entry;
use egui::{RichText, ScrollArea, Ui};

use crate::components::{self as kit, Density, Kind, Tone};
use crate::{fonts, icons, theme, widgets};

pub(crate) struct Gallery {
    view: u8,
    filter: u8,
    autosave: bool,
    wrap: bool,
    agree: bool,
    name: String,
    query: String,
    open: bool,
    tab: usize,
    rail: usize,
    invert: bool,
    picked: Option<u8>,
    theme: u8,
    row: bool,
    path: String,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            view: 0,
            filter: 0,
            autosave: true,
            wrap: false,
            agree: true,
            name: "hello".into(),
            query: String::new(),
            open: true,
            theme: 0,
            row: false,
            path: String::new(),
            tab: 0,
            rail: 0,
            invert: false,
            picked: None,
        }
    }
}

impl Gallery {
    pub(crate) fn show(&mut self, ui: &mut Ui) {
        let tokens = theme::tokens(ui);
        egui::Frame::new().fill(tokens.frame).inner_margin(egui::Margin::same(theme::spacing::XL as i8)).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.label(RichText::new("Component gallery").text_style(fonts::HEADING).color(tokens.text_primary));
                ui.label(
                    RichText::new("Every kit component in its states. Developer view; nothing here touches a project.").color(tokens.text_secondary),
                );
                // Two columns, so one window-sized screenshot holds the whole kit.
                ui.columns(2, |columns| {
                    let (left, right) = columns.split_at_mut(1);
                    let (left, right) = (&mut left[0], &mut right[0]);
                    self.typography(left);
                    self.buttons(left);
                    self.choices(left);
                    self.fields(left);
                    self.status(right);
                    self.navigation(right);
                    self.surfaces(right);
                });
            });
        });
    }

    fn section(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
        ui.add_space(theme::spacing::MD);
        kit::section_title(ui, title);
        ui.add_space(theme::spacing::SM);
        kit::card(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    }

    fn typography(&mut self, ui: &mut Ui) {
        Self::section(ui, "Type", |ui| {
            let tokens = theme::tokens(ui);
            ui.label(RichText::new("Heading 24 · All projects").text_style(fonts::HEADING).color(tokens.text_primary));
            ui.label(RichText::new("Title 16 · Settings").text_style(fonts::title()).color(tokens.text_primary));
            ui.label(RichText::new("Label 13 · Compile, Open folder").text_style(fonts::label()).color(tokens.text_primary));
            ui.label(RichText::new("Body 13 · This is a small, original sample project.").color(tokens.text_primary));
            ui.label(RichText::new("Small 12 · /path/to/project · 321 words").small().color(tokens.text_secondary));
            ui.label(RichText::new("Code 13 · \\section{Result} $E = mc^2$").monospace().color(tokens.text_primary));
            ui.label(
                RichText::new("Code small 12 · ! Undefined control sequence. l.42").text_style(fonts::code_small()).color(tokens.text_secondary),
            );
        });
    }

    fn buttons(&mut self, ui: &mut Ui) {
        Self::section(ui, "Buttons", |ui| {
            for density in [Density::Regular, Density::Compact] {
                ui.horizontal(|ui| {
                    for (label, kind) in
                        [("Primary", Kind::Primary), ("Secondary", Kind::Secondary), ("Ghost", Kind::Ghost), ("Delete", Kind::Danger)]
                    {
                        kit::button_with(ui, label, kind, None, density, true);
                    }
                    kit::button_with(ui, "New project", Kind::Primary, Some(icons::PLUS), density, true);
                    kit::button_with(ui, "Disabled", Kind::Secondary, None, density, false);
                });
            }
            ui.add_space(theme::spacing::SM);
            ui.horizontal(|ui| {
                let engines = [Entry::new(0_u8, "latexmk"), Entry::new(1, "pdfLaTeX"), Entry::new(2, "XeLaTeX"), Entry::new(3, "LuaLaTeX")];
                let split = kit::split_button(ui, "Compile", &engines, true);
                if let Some(chosen) = split.chosen {
                    self.picked = Some(chosen);
                }
                if split.activated && self.picked.is_none() {
                    self.picked = Some(0);
                }
                icons::icon_button(ui, icons::SEARCH, "Search");
                widgets::toggle_icon(ui, icons::CONTRAST, "Invert PDF colours", self.invert).clicked().then(|| self.invert = !self.invert);
                if let Some(picked) = self.picked {
                    ui.label(format!("Engine {}", engines[usize::from(picked)].value().copied().unwrap_or_default()));
                }
            });
        });
    }

    fn choices(&mut self, ui: &mut Ui) {
        Self::section(ui, "Choices", |ui| {
            // The editor's Code | Visual switch, as the toolbar draws it.
            if let Some(view) = crate::widgets::toolbar_switch(ui, "gallery-editor-view", &["Code", "Visual"], usize::from(self.view)) {
                self.view = view as u8;
            }
            let filters = [Entry::new(0_u8, "All"), Entry::new(1, "Errors"), Entry::new(2, "Warnings"), Entry::new(3, "Info")];
            kit::segmented(ui, "Problem filter", &mut self.filter, &filters);
            kit::switch(ui, "Autosave", &mut self.autosave);
            kit::switch(ui, "Wrap long lines", &mut self.wrap);
            kit::checkbox(ui, "Select this project", &mut self.agree);
            ui.horizontal(|ui| {
                // A table row's check box: no text of its own, the row names it.
                kit::check(ui, "Select hello", &mut self.row);
                ui.label("hello");
            });
        });
    }

    fn fields(&mut self, ui: &mut Ui) {
        Self::section(ui, "Fields", |ui| {
            // Each field under its visible label, as a form row shows it.
            ui.label("Project name");
            kit::text_field(ui, "Project name", &mut self.name);
            kit::field(
                ui,
                "Search in all projects",
                &mut self.query,
                kit::FieldOptions { search: true, placeholder: Some("Search in all projects…"), ..Default::default() },
            );
            ui.label("Path");
            kit::field(ui, "Path", &mut self.path, kit::FieldOptions { placeholder: Some("sections/new.tex"), mono: true, ..Default::default() });
            ui.label("Theme");
            let themes = [Entry::new(0_u8, "System"), Entry::new(1, "Light"), Entry::new(2, "Dark")];
            kit::select(ui, "Theme", &mut self.theme, &themes);
        });
    }

    fn status(&mut self, ui: &mut Ui) {
        Self::section(ui, "Status", |ui| {
            ui.horizontal(|ui| {
                kit::badge(ui, "main", Tone::Neutral);
                kit::badge(ui, "LaTeX", Tone::Accent);
                kit::badge(ui, "Built", Tone::Good);
                kit::badge(ui, "2 warnings", Tone::Warn);
                kit::badge(ui, "Failed", Tone::Bad);
                kit::count_badge(ui, 3);
                kit::count_badge(ui, 120);
            });
            ui.horizontal(|ui| {
                kit::spinner(ui);
                ui.label("Compiling…");
                kit::kbd(ui, "Ctrl+Enter");
            });
            kit::progress(ui, Some(0.4));
            kit::progress(ui, None);
        });
    }

    fn navigation(&mut self, ui: &mut Ui) {
        Self::section(ui, "Navigation", |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    for (index, (icon, label)) in
                        [(icons::FILE, "File tree"), (icons::SEARCH, "Project search"), (icons::BOOK, "Bibliography")].into_iter().enumerate()
                    {
                        if widgets::rail_tab(ui, icon, label, self.rail == index).clicked() {
                            self.rail = index;
                        }
                    }
                    widgets::rail_button(ui, icons::SETTINGS, "Settings", false);
                });
                ui.add_space(theme::spacing::LG);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        for (index, (name, dirty)) in [("main.tex", false), ("method.tex", true), ("refs.bib", false)].into_iter().enumerate() {
                            let tab = widgets::editor_tab(ui, name, dirty, self.tab == index, &format!("Close {name}"));
                            if tab.tab.clicked() {
                                self.tab = index;
                            }
                        }
                    });
                    ui.add_space(theme::spacing::SM);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let mut nav = widgets::KeyNav::default();
                    let key = ui.make_persistent_id("gallery-folder");
                    let (folder, open) = widgets::persisted_disclosure(ui, key, Some(icons::FOLDER), "sections", 0);
                    nav.add(&folder, None, Some((key, open)));
                    if open {
                        let row = widgets::row(ui, widgets::Row::new("method.tex").icon(icons::FILE).depth(2)).response;
                        nav.add(&row, Some(folder.id), None);
                    }
                    let main = widgets::row(ui, widgets::Row::new("main.tex").icon(icons::FILE_TEX).selected(true).depth(1)).response;
                    nav.add(&main, None, None);
                    nav.finish(ui);
                    self.open = open;
                });
            });
        });
    }

    fn surfaces(&mut self, ui: &mut Ui) {
        Self::section(ui, "Problems", |ui| {
            kit::problem_card(
                ui,
                ui.make_persistent_id("gallery-problem-1"),
                "Error",
                Tone::Bad,
                Some("main.tex:42"),
                "Undefined control sequence \\secton.",
                Some("l.42 \\secton{Result}"),
            );
            ui.add_space(theme::spacing::SM);
            kit::problem_card(
                ui,
                ui.make_persistent_id("gallery-problem-2"),
                "Warning",
                Tone::Warn,
                Some("main.tex:7"),
                "Reference `fig:plot' undefined.",
                None,
            );
        });
        Self::section(ui, "Surfaces", |ui| {
            kit::empty_state(ui, icons::FOLDER, "No archived projects", "Projects you archive appear here.", Some("Open folder"));
            ui.horizontal(|ui| {
                for _ in 0..3 {
                    kit::skeleton(ui, egui::vec2(64.0, 84.0));
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gallery_shows_every_component_with_accessible_names() {
        crate::icons::install();
        let ctx = crate::fonts::test_context();
        ctx.enable_accesskit();
        let mut gallery = Gallery::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 3000.0));
        let mut tree = None;
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| gallery.show(ui));
            output.textures_delta.clear();
            tree = output.platform_output.accesskit_update;
        }
        let tree = tree.unwrap();
        let labels: Vec<&str> = tree.nodes.iter().filter_map(|(_, node)| node.label()).collect();
        for name in [
            "Primary",
            "Delete",
            "Compile",
            "Autosave",
            "Select this project",
            "Project name",
            "Search in all projects",
            "File tree",
            "main.tex",
            "Open folder",
        ] {
            assert!(labels.iter().any(|label| label.contains(name)), "{name} missing from {labels:?}");
        }
        for role in [egui::Role::Switch, egui::Role::CheckBox, egui::Role::Tab, egui::Role::TreeItem, egui::Role::ProgressIndicator] {
            assert!(tree.nodes.iter().any(|(_, node)| node.role() == role), "{role:?}");
        }
    }
}
