//! Dialogs hosted by craft-ui's `DialogHost`.
//!
//! Each dialog owns the state it edits and returns a result the app applies after the host run.
//! Static dialogs (about, shortcuts) only report Cancel. Dialogs that still borrow the session
//! directly remain on the egui modal host until their state is moved here.

use craft_ui::contract::{Bind, Entry, ShowContainer as _};
use craft_ui::dialog::{Dialog, DialogId, DialogResult, StackDialog, dialog_id};
use egui::Ui;

use crate::i18n::{t, tf};

use crate::{
    AiSettings, AiState, BibEditState, Confirmation, DiagnosticHelp, DoiPreview, FileAction, FileActionState, RewriteAction, RewriteSession, SYMBOLS,
    SpellIssue, TemplateKind,
};

pub(crate) const TEMPLATE: &str = "template";
pub(crate) const NEW_PROJECT: &str = "new-project";
pub(crate) const MAIN_RESOLVER: &str = "main-resolver";
pub(crate) const MAIN_SELECTOR: &str = "main-selector";
pub(crate) const SYMBOL: &str = "symbol";
pub(crate) const ABOUT: &str = "about";
pub(crate) const SHORTCUTS_ID: &str = "shortcuts";
pub(crate) const CONFIRMATION: &str = "confirmation";
pub(crate) const CITE: &str = "cite";
pub(crate) const BIB_IMPORT: &str = "bib-import";
pub(crate) const ZOTERO: &str = "zotero";
pub(crate) const DOI: &str = "doi";
pub(crate) const FILE_ACTION: &str = "file-action";
pub(crate) const BIB_EDIT: &str = "bib-edit";
pub(crate) const REWRITE: &str = "rewrite";
pub(crate) const DIAGNOSTIC: &str = "diagnostic";
pub(crate) const SPELLING: &str = "spelling";
pub(crate) const SETTINGS: &str = "settings";
pub(crate) const WORD_COUNT: &str = "word-count";
pub(crate) const RENAME_PROJECT: &str = "rename-project";
pub(crate) const SETUP: &str = "setup";

#[derive(Clone)]
pub(crate) enum AppDialog {
    NewProject {
        state: crate::project_flow::NewProject,
    },
    MainResolver {
        root: std::path::PathBuf,
        candidates: Vec<std::path::PathBuf>,
        reset: bool,
    },
    MainSelector {
        root: std::path::PathBuf,
        candidates: Vec<std::path::PathBuf>,
        current: String,
        source: String,
        query: String,
        focus: bool,
    },
    FileComparison {
        ours: String,
        theirs: String,
        dirty: bool,
    },
    MergePreview {
        merged: String,
        conflict: bool,
        token: u64,
    },
    TableDesigner {
        state: crate::designers::TableDesigner,
    },
    EquationDesigner {
        state: crate::designers::EquationDesigner,
        preview: Option<Result<egui::TextureHandle, String>>,
        preview_enabled: bool,
    },
    FigureDesigner {
        state: crate::designers::FigureDesigner,
        root: std::path::PathBuf,
    },
    Preflight {
        issues: Vec<PreflightIssue>,
    },
    Git {
        available: bool,
        repository: bool,
        status: String,
        history: String,
        diff: String,
        message: String,
        focus: bool,
    },
    RenameCitation {
        from: String,
        to: String,
        focus: bool,
    },
    ReplaceInProject {
        query: String,
        replacement: String,
        regex: bool,
        focus: bool,
    },
    Headings {
        file: String,
        headings: Vec<HeadingRow>,
        selected: Option<usize>,
        title: String,
    },
    TableCells {
        file: String,
        cells: Vec<TableCellRow>,
        selected: Option<usize>,
        text: String,
    },
    Snippets {
        list: Vec<crate::snippets_store::Snippet>,
        name: String,
        body: String,
        selected: Option<usize>,
        focus: bool,
    },
    TemplatePreview {
        texture: egui::TextureHandle,
    },
    SemanticInfo {
        text: String,
    },
    Comments {
        list: Vec<crate::comments_store::Comment>,
        stale: Vec<bool>,
        selected: Option<usize>,
        text: String,
        anchor: Option<(String, usize, usize, String)>,
        focus: bool,
    },
    Template {
        focus: bool,
    },
    Symbol {
        focus: bool,
    },
    Confirmation {
        confirmation: Confirmation,
        title: String,
        message: String,
        save_label: Option<&'static str>,
        continue_label: &'static str,
        focus: bool,
    },
    Cite {
        query: String,
        rows: Vec<(String, String, String)>,
        focus: bool,
    },
    BibImport {
        items: Vec<DoiPreview>,
        error: Option<String>,
        focus: bool,
    },
    Zotero {
        items: Vec<DoiPreview>,
        error: Option<String>,
        /// The request is running; Connect is disabled until it finishes.
        busy: bool,
        focus: bool,
    },
    Doi {
        input: String,
        url: Option<String>,
        error: Option<String>,
        preview: Option<DoiPreview>,
        /// The Crossref request is running; Fetch is disabled until it finishes.
        busy: bool,
        focus: bool,
    },
    FileAction {
        state: FileActionState,
    },
    BibEdit {
        state: BibEditState,
    },
    Rewrite {
        session: RewriteSession,
        focus: bool,
    },
    Diagnostic {
        help: DiagnosticHelp,
        ai: AiState,
        focus: bool,
    },
    Spelling {
        issues: Vec<SpellIssue>,
        languages: Vec<String>,
        language: Option<String>,
        path: Option<String>,
        focus: bool,
    },
    Settings {
        prefs: Preferences,
        focus: bool,
    },
    WordCount {
        stats: WordCount,
    },
    RenameProject {
        id: String,
        title: String,
        focus: bool,
    },
    Setup {
        state: crate::setup_view::SetupState,
    },
    About,
    Shortcuts,
}

/// The figures the Word count dialog shows, as Overleaf lists them, for the active file.
#[derive(Clone)]
pub(crate) struct WordCount {
    pub file: String,
    pub words: u64,
    pub headers: u64,
    pub math_inline: u64,
    pub math_display: u64,
    pub characters: u64,
    pub characters_no_spaces: u64,
    pub lines: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfirmChoice {
    Cancel,
    Save,
    Continue,
}

impl AppDialog {
    fn key(&self) -> &'static str {
        match self {
            AppDialog::NewProject { .. } => NEW_PROJECT,
            AppDialog::MainResolver { .. } => MAIN_RESOLVER,
            AppDialog::MainSelector { .. } => MAIN_SELECTOR,
            AppDialog::FileComparison { .. } => "file-comparison",
            AppDialog::MergePreview { .. } => "file-merge",
            AppDialog::TableDesigner { .. } => "table-designer",
            AppDialog::EquationDesigner { .. } => "equation-designer",
            AppDialog::FigureDesigner { .. } => "figure-designer",
            AppDialog::Preflight { .. } => "preflight",
            AppDialog::Git { .. } => "git",
            AppDialog::RenameCitation { .. } => "rename-citation",
            AppDialog::ReplaceInProject { .. } => "replace-project",
            AppDialog::Headings { .. } => "headings",
            AppDialog::TableCells { .. } => "table-cells",
            AppDialog::Snippets { .. } => "snippets",
            AppDialog::Comments { .. } => "comments",
            AppDialog::TemplatePreview { .. } => "template-preview",
            AppDialog::SemanticInfo { .. } => "semantic-info",
            AppDialog::Template { .. } => TEMPLATE,
            AppDialog::Symbol { .. } => SYMBOL,
            AppDialog::Confirmation { .. } => CONFIRMATION,
            AppDialog::Cite { .. } => CITE,
            AppDialog::BibImport { .. } => BIB_IMPORT,
            AppDialog::Zotero { .. } => ZOTERO,
            AppDialog::Doi { .. } => DOI,
            AppDialog::FileAction { .. } => FILE_ACTION,
            AppDialog::BibEdit { .. } => BIB_EDIT,
            AppDialog::Rewrite { .. } => REWRITE,
            AppDialog::Diagnostic { .. } => DIAGNOSTIC,
            AppDialog::Spelling { .. } => SPELLING,
            AppDialog::Settings { .. } => SETTINGS,
            AppDialog::WordCount { .. } => WORD_COUNT,
            AppDialog::RenameProject { .. } => RENAME_PROJECT,
            AppDialog::Setup { .. } => SETUP,
            AppDialog::About => ABOUT,
            AppDialog::Shortcuts => SHORTCUTS_ID,
        }
    }

    fn title(&self) -> String {
        match self {
            AppDialog::NewProject { .. } => t("New project").to_owned(),
            AppDialog::MainResolver { .. } => t("Choose main document").to_owned(),
            AppDialog::MainSelector { .. } => t("Main document").to_owned(),
            AppDialog::FileComparison { .. } => t("Compare file with disk").to_owned(),
            AppDialog::MergePreview { .. } => t("Three-way merge").to_owned(),
            AppDialog::TableDesigner { .. } => t("Table designer").to_owned(),
            AppDialog::EquationDesigner { .. } => t("Equation designer").to_owned(),
            AppDialog::FigureDesigner { .. } => t("Figure designer").to_owned(),
            AppDialog::Preflight { .. } => t("Submission check").to_owned(),
            AppDialog::Git { .. } => t("Version control").to_owned(),
            AppDialog::RenameCitation { .. } => t("Rename citation key").to_owned(),
            AppDialog::ReplaceInProject { .. } => t("Replace in open files").to_owned(),
            AppDialog::Headings { .. } => t("Section headings").to_owned(),
            AppDialog::TableCells { .. } => t("Table cells").to_owned(),
            AppDialog::Snippets { .. } => t("Snippets").to_owned(),
            AppDialog::Comments { .. } => t("Comments").to_owned(),
            AppDialog::TemplatePreview { .. } => t("Template preview").to_owned(),
            AppDialog::SemanticInfo { .. } => t("Symbol info").to_owned(),
            AppDialog::Template { .. } => t("New from template").to_owned(),
            AppDialog::Symbol { .. } => t("Insert symbol").to_owned(),
            AppDialog::Confirmation { title, .. } => title.clone(),
            AppDialog::Cite { .. } => t("Insert citation").to_owned(),
            AppDialog::BibImport { .. } => t("Import bibliography").to_owned(),
            AppDialog::Zotero { .. } => t("Import from Zotero").to_owned(),
            AppDialog::Doi { .. } => t("Import DOI").to_owned(),
            AppDialog::FileAction { state } => match state.action {
                FileAction::New => t("New file").to_owned(),
                FileAction::Rename => t("Rename file").to_owned(),
                FileAction::Delete => t("Delete file").to_owned(),
            },
            AppDialog::BibEdit { .. } => t("Edit bibliography entry").to_owned(),
            AppDialog::Rewrite { .. } => t("Rewrite selection").to_owned(),
            AppDialog::Diagnostic { .. } => t("Problem explanation").to_owned(),
            AppDialog::Spelling { .. } => t("Spelling").to_owned(),
            AppDialog::Settings { .. } => t("Settings").to_owned(),
            AppDialog::WordCount { .. } => t("Word count").to_owned(),
            AppDialog::RenameProject { .. } => t("Rename project").to_owned(),
            AppDialog::Setup { .. } => t("Install compilers").to_owned(),
            AppDialog::About => t("About TypesetCraft").to_owned(),
            AppDialog::Shortcuts => t("Keyboard shortcuts").to_owned(),
        }
    }
}

/// One section heading offered by the structured editor.
#[derive(Clone)]
pub(crate) struct HeadingRow {
    pub line: u32,
    pub level: u8,
    pub title: String,
    pub start: usize,
    pub end: usize,
}

/// One editable table cell with its exact source range.
#[derive(Clone)]
pub(crate) struct TableCellRow {
    pub table: usize,
    pub row: usize,
    pub column: usize,
    pub text: String,
    pub start: usize,
    pub end: usize,
}

/// One preflight row: what is wrong and where its source lives.
#[derive(Clone)]
pub(crate) struct PreflightIssue {
    pub message: String,
    pub file: Option<std::path::PathBuf>,
    pub line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConflictAction {
    TakeDisk,
    KeepMine,
    SaveCopy,
    Merge,
}

pub(crate) enum AppDialogResult {
    NewProject(crate::project_flow::NewProject),
    NewProjectCancelled(crate::project_flow::NewProject),
    MainSelected(std::path::PathBuf, std::path::PathBuf),
    MainResetSelected(std::path::PathBuf, std::path::PathBuf),
    MainReset(std::path::PathBuf),
    Template(TemplateKind),
    Symbol(&'static str),
    Confirmation(ConfirmChoice),
    Cite(String),
    BibImport(usize),
    ZoteroFetch,
    Zotero(usize),
    DoiFetch(String),
    DoiAdd,
    FileSubmit(FileActionState),
    BibSave(BibEditState),
    Rewrite(RewriteAction),
    Diagnostic(DiagnosticAction),
    Spelling(SpellAction),
    Settings(Box<Preferences>),
    RenameProject(String, String),
    Conflict(String, ConflictAction),
    MergeApply(u64),
    TableSnippet(String),
    EquationSnippet(String),
    FigureSnippet(String, String),
    PreflightOpen(std::path::PathBuf, u32),
    GitInit,
    GitCommit(String),
    RenameCitation(String, String),
    ReplaceProject(String, String, bool),
    RenameHeading { start: usize, end: usize, original: String, title: String },
    SetTableCell { start: usize, end: usize, original: String, text: String },
    InsertTableRow(usize),
    DeleteTableRow(usize),
    InsertTableColumn(usize),
    DeleteTableColumn(usize),
    Snippets(Vec<crate::snippets_store::Snippet>, Option<String>),
    Comments(Vec<crate::comments_store::Comment>),
    CommentJump(String, usize),
    PreviewTemplate(crate::TemplateKind),
    Setup(crate::setup_view::SetupAction),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiagnosticAction {
    Preview,
    Send,
    CancelAi,
    Apply,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum SpellAction {
    GoTo(usize),
    Apply(usize, String),
    Ignore(usize, String, bool),
    AddWord(String),
    Recheck,
    Language(Option<String>),
}

impl AppDialogResult {
    pub(crate) fn key(&self) -> &'static str {
        match self {
            AppDialogResult::NewProject(_) | AppDialogResult::NewProjectCancelled(_) => NEW_PROJECT,
            AppDialogResult::MainSelected(..) | AppDialogResult::MainResetSelected(..) => MAIN_RESOLVER,
            AppDialogResult::MainReset(..) => MAIN_SELECTOR,
            AppDialogResult::Template(_) => TEMPLATE,
            AppDialogResult::Symbol(_) => SYMBOL,
            AppDialogResult::Confirmation(_) => CONFIRMATION,
            AppDialogResult::Conflict(..) => "file-comparison",
            AppDialogResult::MergeApply(_) => "file-merge",
            AppDialogResult::TableSnippet(_) => "table-designer",
            AppDialogResult::EquationSnippet(_) => "equation-designer",
            AppDialogResult::FigureSnippet(..) => "figure-designer",
            AppDialogResult::PreflightOpen(..) => "preflight",
            AppDialogResult::GitInit | AppDialogResult::GitCommit(_) => "git",
            AppDialogResult::RenameCitation(..) => "rename-citation",
            AppDialogResult::ReplaceProject(..) => "replace-project",
            AppDialogResult::RenameHeading { .. } => "headings",
            AppDialogResult::SetTableCell { .. }
            | AppDialogResult::InsertTableRow(_)
            | AppDialogResult::DeleteTableRow(_)
            | AppDialogResult::InsertTableColumn(_)
            | AppDialogResult::DeleteTableColumn(_) => "table-cells",
            AppDialogResult::Snippets(..) => "snippets",
            AppDialogResult::Comments(_) => "comments",
            AppDialogResult::CommentJump(..) => "comments",
            AppDialogResult::PreviewTemplate(_) => "template-preview",
            AppDialogResult::Cite(_) => CITE,
            AppDialogResult::BibImport(_) => BIB_IMPORT,
            AppDialogResult::ZoteroFetch | AppDialogResult::Zotero(_) => ZOTERO,
            AppDialogResult::DoiFetch(_) | AppDialogResult::DoiAdd => DOI,
            AppDialogResult::FileSubmit(_) => FILE_ACTION,
            AppDialogResult::BibSave(_) => BIB_EDIT,
            AppDialogResult::Rewrite(_) => REWRITE,
            AppDialogResult::Diagnostic(_) => DIAGNOSTIC,
            AppDialogResult::Spelling(_) => SPELLING,
            AppDialogResult::Settings(_) => SETTINGS,
            AppDialogResult::RenameProject(..) => RENAME_PROJECT,
            AppDialogResult::Setup(_) => SETUP,
        }
    }
}

impl StackDialog for AppDialog {
    type Result = AppDialogResult;

    fn id(&self) -> DialogId {
        dialog_id(self.key())
    }

    fn key(&self) -> Option<&str> {
        Some(self.key())
    }

    fn show(&mut self, ui: &mut Ui, _stack: &craft_ui::dialog::DialogStack) -> Option<DialogResult<Self::Result>> {
        let mut open = true;
        let mut cancelled = false;
        let mut result = None;
        let title = self.title();
        // `roomy`: the 20 px frame margin of docs/DESIGN-SYSTEM.vi.md (the default is 8 px, which
        // put text against the edge).
        let shown = Dialog::new(title).roomy(true).opened(Bind::bound(&mut open)).show(ui, |ui, _cx| {
            // The first frame a dialog shows, craft-ui lays its body out twice in one pass: a
            // measuring run off-screen for its size, then the real run. Run with the same widget
            // IDs, every widget of the body was used twice (egui's debug build drew a red "ID
            // clash" label on each), and the measuring run spent one-shot state such as a focus
            // request. The measuring run gets a copy under IDs of its own, and its clicks and
            // results are dropped.
            if craft_ui::runtime::measure::active(ui.ctx()) {
                let mut copy = self.clone();
                ui.push_id("measuring", |ui| copy.body(ui));
            } else {
                (result, cancelled) = self.body(ui);
            }
        });
        if let Some(result) = result {
            return Some(DialogResult::Ok(result));
        }
        if cancelled || !open || shown.output.closed.is_some() {
            Some(match self {
                AppDialog::NewProject { state } => DialogResult::Ok(AppDialogResult::NewProjectCancelled(state.clone())),
                _ => DialogResult::Cancel,
            })
        } else {
            None
        }
    }
}

impl AppDialog {
    /// The dialog's content: the result it chose, and whether it asked to close.
    fn body(&mut self, ui: &mut Ui) -> (Option<AppDialogResult>, bool) {
        let mut cancelled = false;
        let mut result = None;
        match self {
            AppDialog::Setup { state } => {
                let mut action = None;
                crate::setup_view::show(ui, state, &mut action, &mut cancelled);
                result = action.map(AppDialogResult::Setup);
            }
            AppDialog::NewProject { state } => {
                ui.set_max_width(crate::theme::size::PDF_PANE.min(ui.available_width()));
                ui.label(t("Project name"));
                crate::components::field(
                    ui,
                    t("Project name"),
                    &mut state.name,
                    crate::components::FieldOptions { focus: std::mem::take(&mut state.focus), ..Default::default() },
                );
                ui.label(t("Parent folder"));
                crate::components::field(
                    ui,
                    t("Parent folder"),
                    &mut state.location,
                    crate::components::FieldOptions { mono: true, ..Default::default() },
                );
                if crate::components::button(ui, t("Choose folder…"), crate::components::Kind::Secondary).clicked()
                    && let Some(folder) = rfd::FileDialog::new().pick_folder()
                {
                    state.location = folder.display().to_string();
                }
                let mut selected = TEMPLATES.iter().position(|template| *template == state.template).unwrap_or(0) as u32;
                let entries: Vec<_> = TEMPLATES.iter().enumerate().map(|(index, template)| Entry::new(index as u32, template.label())).collect();
                crate::components::select(ui, t("Template"), &mut selected, &entries);
                state.template = TEMPLATES[selected as usize];
                ui.label(egui::RichText::new(t("Template preview")).small().weak());
                let preview: String = state.template.content().lines().take(24).collect::<Vec<_>>().join("\n");
                egui::ScrollArea::vertical().max_height(crate::theme::size::TEMPLATE_PREVIEW).id_salt("template-preview").show(ui, |ui| {
                    // Read-only: picking the template is the only way it reaches a file.
                    ui.add(egui::Label::new(egui::RichText::new(preview).monospace().small()).wrap());
                });
                if !state.template.files().is_empty() {
                    let files: Vec<&str> =
                        std::iter::once(state.template.file()).chain(state.template.files().iter().map(|(path, _)| *path)).collect();
                    ui.label(egui::RichText::new(tf("Template files: {files}", &[("files", &files.join(", "))])).small().weak());
                }
                ui.label(egui::RichText::new(state.template.provenance()).small().weak());
                ui.label(t("A new subfolder will be created. Compilers can be installed later; no build runs automatically."));
                // Validation is read-only and shown as the user types; create waits for a valid target.
                let target = state.target();
                let inline_error = (!state.name.trim().is_empty()).then(|| target.as_ref().err()).flatten();
                if let Ok(target) = &target {
                    ui.label(target.display().to_string());
                }
                if let Some(error) = inline_error.or(state.error.as_ref()) {
                    let response = ui.label(egui::RichText::new(error).color(crate::theme::error(ui)));
                    ui.ctx().accesskit_node_builder(response.id, |node| node.set_live(egui::accesskit::Live::Polite));
                }
                if crate::components::button(ui, t("Render preview…"), crate::components::Kind::Secondary).clicked() {
                    result = Some(AppDialogResult::PreviewTemplate(state.template));
                }
                let (cancel, create) =
                    crate::components::dialog_footer(ui, t("Cancel"), t("Create"), crate::components::Confirm::Primary, target.is_ok());
                if cancel.clicked() {
                    cancelled = true;
                }
                if create.clicked() {
                    match state.target() {
                        Ok(_) => result = Some(AppDialogResult::NewProject(state.clone())),
                        Err(error) => state.error = Some(error),
                    }
                }
            }
            AppDialog::MainSelector { root, candidates, current, source, query, focus } => {
                ui.label(tf("Current main: {main}", &[("main", current)]));
                ui.label(tf("Selection source: {source}", &[("source", source)]));
                crate::components::field(
                    ui,
                    t("Search source files"),
                    query,
                    crate::components::FieldOptions {
                        search: true,
                        placeholder: Some(t("Filter by path…")),
                        focus: std::mem::take(focus),
                        ..Default::default()
                    },
                );
                let needle = query.trim().to_lowercase();
                // A book can list thousands of sources; the list scrolls and filters.
                egui::ScrollArea::vertical().max_height(crate::theme::size::SOURCE_LIST).id_salt("main-selector").show(ui, |ui| {
                    let mut shown = false;
                    for main in candidates.iter().filter(|main| needle.is_empty() || main.to_string_lossy().to_lowercase().contains(&needle)) {
                        shown = true;
                        if crate::components::button(ui, &main.display().to_string(), crate::components::Kind::Secondary).clicked() {
                            result = Some(AppDialogResult::MainSelected(root.clone(), main.clone()));
                        }
                    }
                    if !shown {
                        ui.label(t("No source files match your search."));
                    }
                });
                if crate::components::button(ui, t("Reset to project default"), crate::components::Kind::Secondary).clicked() {
                    result = Some(AppDialogResult::MainReset(root.clone()));
                }
                if crate::components::button(ui, t("Cancel"), crate::components::Kind::Secondary).clicked() {
                    cancelled = true;
                }
            }
            AppDialog::MainResolver { root, candidates, reset } => {
                ui.label(t(
                    "More than one source can be the main document. Choose one; existing unsaved work is kept until the switch is confirmed.",
                ));
                // A book can list many candidates; Cancel must stay reachable.
                egui::ScrollArea::vertical().max_height(crate::theme::size::SOURCE_LIST).id_salt("main-resolver").show(ui, |ui| {
                    for main in candidates.iter() {
                        if crate::components::button(ui, &main.display().to_string(), crate::components::Kind::Secondary).clicked() {
                            result = Some(if *reset {
                                AppDialogResult::MainResetSelected(root.clone(), main.clone())
                            } else {
                                AppDialogResult::MainSelected(root.clone(), main.clone())
                            });
                        }
                    }
                });
                if crate::components::button(ui, t("Cancel"), crate::components::Kind::Secondary).clicked() {
                    cancelled = true;
                }
            }
            AppDialog::Template { focus } => {
                ui.set_max_width(420.0);
                ui.label(egui::RichText::new(t("Templates are small and local; they do not download packages.")).small().weak());
                for template in TEMPLATES {
                    if crate::components::button(ui, template.label(), crate::components::Kind::Secondary).clicked() {
                        result = Some(AppDialogResult::Template(template));
                    }
                }
                let cancel = crate::components::button(ui, t("Cancel"), crate::components::Kind::Secondary);
                if *focus {
                    cancel.request_focus();
                    *focus = false;
                }
                if cancel.clicked() {
                    cancelled = true;
                }
            }
            AppDialog::Symbol { focus } => {
                ui.set_max_width(360.0);
                egui::Grid::new("symbol-grid").num_columns(4).spacing([8.0, 8.0]).show(ui, |ui| {
                    for (index, (glyph, command)) in SYMBOLS.iter().enumerate() {
                        let button = crate::components::button_with(
                            ui,
                            glyph,
                            crate::components::Kind::Ghost,
                            None,
                            crate::components::Density::Compact,
                            true,
                        );
                        button.response.clone().on_hover_text(*command);
                        ui.ctx().accesskit_node_builder(button.response.id, |node| node.set_label(*command));
                        if button.clicked() {
                            result = Some(AppDialogResult::Symbol(command));
                        }
                        if (index + 1) % 4 == 0 {
                            ui.end_row();
                        }
                    }
                });
                let cancel = crate::components::button(ui, t("Cancel"), crate::components::Kind::Secondary);
                if *focus {
                    cancel.request_focus();
                    *focus = false;
                }
                if cancel.clicked() {
                    cancelled = true;
                }
            }
            AppDialog::Confirmation { confirmation, message, save_label, continue_label, focus, .. } => {
                ui.set_max_width(440.0);
                ui.label(message.as_str());
                ui.add_space(crate::theme::spacing::SM);
                // Which choice throws work away: Discard (leaving unsaved files), Discard drafts, or a
                // history restore that overwrites the project. That one is drawn as a danger action.
                let (save_danger, continue_danger) = match confirmation {
                    Confirmation::Release(_) | Confirmation::RestoreHistory(_) => (false, true),
                    Confirmation::RecoverDrafts => (true, false),
                    Confirmation::BuildDirty
                    | Confirmation::BuildTrust { .. }
                    | Confirmation::ExportStalePdf
                    | Confirmation::RenameCitation { .. }
                    | Confirmation::ReplaceInProject { .. }
                    | Confirmation::PreviewTemplate(_) => (false, false),
                };
                ui.horizontal(|ui| {
                    let cancel = crate::components::secondary_button(
                        ui,
                        if matches!(confirmation, Confirmation::RecoverDrafts) { t("Later") } else { t("Cancel") },
                    );
                    if *focus && cancel.enabled() {
                        cancel.request_focus();
                    }
                    if cancel.clicked() {
                        result = Some(AppDialogResult::Confirmation(ConfirmChoice::Cancel));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let go = if continue_danger {
                            crate::components::danger_button(ui, continue_label)
                        } else {
                            crate::components::primary_button(ui, continue_label)
                        };
                        if go.clicked() {
                            result = Some(AppDialogResult::Confirmation(ConfirmChoice::Continue));
                        }
                        if let Some(label) = save_label {
                            let save = if save_danger {
                                crate::components::danger_button(ui, label)
                            } else {
                                crate::components::secondary_button(ui, label)
                            };
                            if save.clicked() {
                                result = Some(AppDialogResult::Confirmation(ConfirmChoice::Save));
                            }
                        }
                    });
                });
            }
            AppDialog::Cite { query, rows, focus } => {
                ui.set_max_width(420.0);
                crate::components::field(
                    ui,
                    t("Search citations"),
                    query,
                    crate::components::FieldOptions {
                        search: true,
                        placeholder: Some(t("Search by key, title or author")),
                        fill: true,
                        focus: std::mem::take(focus),
                        ..Default::default()
                    },
                );
                let needle = query.to_lowercase();
                let mut any = false;
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for (key, title, year) in rows.iter() {
                        if !needle.is_empty() && !key.to_lowercase().contains(&needle) && !title.to_lowercase().contains(&needle) {
                            continue;
                        }
                        any = true;
                        let label = if year.is_empty() { format!("{key} — {title}") } else { format!("{key} — {title} ({year})") };
                        if crate::widgets::row(ui, crate::widgets::Row::new(&label).icon(crate::icons::CITE)).response.clicked() {
                            result = Some(AppDialogResult::Cite(key.clone()));
                        }
                    }
                });
                if !any {
                    ui.label(egui::RichText::new(t("No matching bibliography entries.")).weak());
                }
                ui.label(egui::RichText::new(t("The citation is inserted at the editor cursor.")).small().weak());
            }
            AppDialog::BibImport { items, error, focus } => {
                ui.label(
                    egui::RichText::new(t("Imported entries are added one at a time. Review the generated BibTeX before adding.")).small().weak(),
                );
                if let Some(error) = error {
                    ui.colored_label(crate::theme::error(ui), error);
                }
                egui::ScrollArea::vertical().id_salt("bib-import-items").max_height(380.0).show(ui, |ui| {
                    for (index, item) in items.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(crate::fonts::semibold(&item.title).strong());
                            if crate::components::button_with(
                                ui,
                                t("Add"),
                                crate::components::Kind::Secondary,
                                None,
                                crate::components::Density::Compact,
                                true,
                            )
                            .clicked()
                            {
                                result = Some(AppDialogResult::BibImport(index));
                            }
                        });
                        ui.label(egui::RichText::new(format!("{} · {}", item.key, item.doi)).small().weak());
                        crate::theme::divider(ui);
                    }
                });
                let close = crate::components::button(ui, t("Close"), crate::components::Kind::Secondary);
                if *focus {
                    close.request_focus();
                    *focus = false;
                }
                if close.clicked() {
                    cancelled = true;
                }
            }
            AppDialog::Zotero { items, error, busy, focus } => {
                ui.label(
                    egui::RichText::new(t(
                        "Zotero must be running with its local API. The request stays on localhost; no account or cloud data is used.",
                    ))
                    .small()
                    .weak(),
                );
                if let Some(error) = error {
                    ui.colored_label(crate::theme::error(ui), error);
                }
                ui.horizontal(|ui| {
                    if crate::components::button_with(
                        ui,
                        t("Connect"),
                        crate::components::Kind::Primary,
                        None,
                        crate::components::Density::Regular,
                        !*busy,
                    )
                    .clicked()
                    {
                        result = Some(AppDialogResult::ZoteroFetch);
                    }
                    if *busy {
                        ui.label(egui::RichText::new(t("Connecting to Zotero…")).small().weak());
                    }
                    let close = crate::components::button(ui, t("Close"), crate::components::Kind::Secondary);
                    if *focus {
                        close.request_focus();
                        *focus = false;
                    }
                    if close.clicked() {
                        cancelled = true;
                    }
                });
                if !items.is_empty() {
                    crate::theme::divider(ui);
                    egui::ScrollArea::vertical().id_salt("zotero-items").max_height(360.0).show(ui, |ui| {
                        for (index, item) in items.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(crate::fonts::semibold(&item.title).strong());
                                if crate::components::button_with(
                                    ui,
                                    t("Add"),
                                    crate::components::Kind::Secondary,
                                    None,
                                    crate::components::Density::Compact,
                                    true,
                                )
                                .clicked()
                                {
                                    result = Some(AppDialogResult::Zotero(index));
                                }
                            });
                            ui.label(egui::RichText::new(format!("{} · {}", item.key, item.doi)).small().weak());
                            crate::theme::divider(ui);
                        }
                    });
                }
            }
            AppDialog::Doi { input, url, error, preview, busy, focus } => {
                ui.label(egui::RichText::new(t("Crossref is contacted only after Fetch metadata. No project file is sent.")).small().weak());
                ui.horizontal(|ui| {
                    ui.label(t("DOI"));
                    crate::components::field(
                        ui,
                        t("DOI"),
                        input,
                        crate::components::FieldOptions { width: Some(360.0), mono: true, focus: std::mem::take(focus), ..Default::default() },
                    );
                });
                if let Some(url) = url {
                    ui.label(egui::RichText::new(crate::i18n::tf("Will request {url}", &[("url", &url.to_string())])).small().weak());
                }
                if let Some(error) = error {
                    ui.colored_label(crate::theme::error(ui), error);
                }
                if let Some(preview) = preview {
                    crate::theme::divider(ui);
                    ui.label(crate::fonts::semibold(&preview.title).strong());
                    ui.label(egui::RichText::new(format!("{} · {}", preview.key, preview.doi)).small().weak());
                    egui::ScrollArea::vertical().id_salt("doi-preview").max_height(220.0).show(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(&preview.entry).text_style(crate::fonts::code_small())).selectable(true).wrap());
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if crate::components::button_with(
                        ui,
                        t("Fetch metadata"),
                        crate::components::Kind::Primary,
                        None,
                        crate::components::Density::Regular,
                        !*busy && !input.trim().is_empty(),
                    )
                    .clicked()
                    {
                        result = Some(AppDialogResult::DoiFetch(input.clone()));
                    }
                    if *busy {
                        ui.label(egui::RichText::new(t("Contacting Crossref…")).small().weak());
                    }
                    if preview.is_some() && crate::components::button(ui, t("Add to bibliography"), crate::components::Kind::Primary).clicked() {
                        result = Some(AppDialogResult::DoiAdd);
                    }
                    if crate::components::button(ui, t("Close"), crate::components::Kind::Secondary).clicked() {
                        cancelled = true;
                    }
                });
            }
            AppDialog::FileAction { state } => {
                ui.set_max_width(440.0);
                if state.action == FileAction::Delete {
                    ui.label(crate::i18n::tf("Delete {path}? This cannot be undone.", &[("path", &state.path.to_string())]));
                } else {
                    ui.label(t("Path"));
                    crate::components::field(
                        ui,
                        t("Path"),
                        &mut state.path,
                        crate::components::FieldOptions {
                            width: Some(360.0),
                            mono: true,
                            focus: std::mem::take(&mut state.focus),
                            ..Default::default()
                        },
                    );
                    ui.label(egui::RichText::new(t("Use a path inside the project, for example sections/new.tex.")).small().weak());
                }
                if let Some(error) = &state.error {
                    ui.label(egui::RichText::new(error.as_str()).color(crate::theme::error(ui)));
                }
                let (submit, emphasis) = match state.action {
                    FileAction::New => (t("Create"), crate::components::Confirm::Primary),
                    FileAction::Rename => (t("Rename"), crate::components::Confirm::Primary),
                    FileAction::Delete => (t("Delete"), crate::components::Confirm::Danger),
                };
                let (cancel, confirm) = crate::components::dialog_footer(ui, t("Cancel"), submit, emphasis, true);
                if cancel.clicked() {
                    cancelled = true;
                }
                if confirm.clicked() {
                    result = Some(AppDialogResult::FileSubmit(state.clone()));
                }
            }
            AppDialog::BibEdit { state } => {
                ui.label(egui::RichText::new(format!("{} · {}", state.key, state.entry_type)).monospace().weak());
                for (label, value) in
                    [("Title", &mut state.title), ("Author", &mut state.author), ("Year", &mut state.year), ("Venue", &mut state.venue)]
                {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        crate::components::field(ui, label, value, crate::components::FieldOptions { width: Some(360.0), ..Default::default() });
                    });
                }
                if let Some(error) = &state.error {
                    ui.colored_label(crate::theme::error(ui), error);
                }
                let (cancel, save) = crate::components::dialog_footer(ui, t("Cancel"), t("Save"), crate::components::Confirm::Primary, true);
                if state.focus {
                    cancel.request_focus();
                    state.focus = false;
                }
                if cancel.clicked() {
                    cancelled = true;
                }
                if save.clicked() {
                    result = Some(AppDialogResult::BibSave(state.clone()));
                }
            }
            AppDialog::Rewrite { session, focus } => {
                ui.set_max_width(520.0);
                ui.label(crate::fonts::semibold(if session.action == "grammar" { "Fix grammar" } else { "Make concise" }).strong());
                ui.label(
                    egui::RichText::new(
                        t("Sends only the selected passage to the provider you chose, which returns text for you to review. No full project files, log, settings or credentials. Keys come from the environment and are never stored. Nothing is applied until you choose Apply."),
                    )
                    .small()
                    .weak(),
                );
                match &session.stage {
                    crate::RewriteStage::Preview(content) => {
                        ui.label(crate::i18n::tf(
                            "Sends to {provider} ({model}). This exact request will be sent:",
                            &[("provider", &session.provider.to_string()), ("model", &session.model.to_string())],
                        ));
                        egui::ScrollArea::vertical().id_salt("rewrite-request").max_height(170.0).show(ui, |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(content.as_str()).text_style(crate::fonts::code_small()))
                                    .selectable(true)
                                    .wrap(),
                            );
                        });
                        ui.horizontal_wrapped(|ui| {
                            if crate::components::button(ui, t("Send request"), crate::components::Kind::Primary).clicked() {
                                result = Some(AppDialogResult::Rewrite(RewriteAction::Send));
                            }
                            if crate::components::button(ui, t("Cancel AI rewrite"), crate::components::Kind::Ghost).clicked() {
                                result = Some(AppDialogResult::Rewrite(RewriteAction::Cancel));
                            }
                        });
                    }
                    crate::RewriteStage::Running => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(t("Waiting for the provider…"));
                            if crate::components::button(ui, t("Cancel AI rewrite"), crate::components::Kind::Ghost).clicked() {
                                result = Some(AppDialogResult::Rewrite(RewriteAction::Cancel));
                            }
                        });
                    }
                    crate::RewriteStage::Result { text, violations } => {
                        crate::theme::divider(ui);
                        ui.label(crate::fonts::semibold(t("Before")).strong());
                        egui::ScrollArea::vertical().id_salt("rewrite-before").max_height(120.0).show(ui, |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(&session.original).text_style(crate::fonts::code_small()))
                                    .selectable(true)
                                    .wrap(),
                            );
                        });
                        ui.label(crate::fonts::semibold(t("After (unverified)")).strong());
                        egui::ScrollArea::vertical().id_salt("rewrite-after").max_height(120.0).show(ui, |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(text.as_str()).text_style(crate::fonts::code_small())).selectable(true).wrap(),
                            );
                        });
                        if violations.is_empty() {
                            if crate::components::button(ui, t("Apply rewrite"), crate::components::Kind::Primary).clicked() {
                                result = Some(AppDialogResult::Rewrite(RewriteAction::Apply));
                            }
                        } else {
                            let warning = ui
                                .label(egui::RichText::new(t("Not applied: the rewrite changed protected content.")).color(crate::theme::error(ui)));
                            ui.ctx().accesskit_node_builder(warning.id, |node| node.set_live(egui::accesskit::Live::Polite));
                            for violation in violations {
                                ui.label(egui::RichText::new(format!("• {violation}")).small());
                            }
                        }
                    }
                    crate::RewriteStage::Error(error) => {
                        ui.label(egui::RichText::new(error.as_str()).color(crate::theme::error(ui)));
                        if crate::components::button(ui, t("Back"), crate::components::Kind::Ghost).clicked() {
                            result = Some(AppDialogResult::Rewrite(RewriteAction::Cancel));
                        }
                    }
                }
                let close = crate::components::button(ui, t("Close"), crate::components::Kind::Secondary);
                if *focus {
                    close.request_focus();
                    *focus = false;
                }
                if close.clicked() {
                    cancelled = true;
                }
            }
            AppDialog::Diagnostic { help, ai, focus } => {
                ui.set_max_width(460.0);
                ui.label(crate::fonts::semibold(format!("{}:{}", help.file.display(), help.line)).strong());
                let explanation = ui.label(&help.explanation);
                ui.ctx().accesskit_node_builder(explanation.id, |node| node.set_live(egui::accesskit::Live::Polite));
                ui.add_space(crate::theme::spacing::XS);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(if help.line_text.is_empty() { "(source line not available)" } else { &help.line_text }).monospace(),
                    )
                    .selectable(true)
                    .wrap_mode(egui::TextWrapMode::Extend),
                );
                ui.add_space(crate::theme::spacing::XS);
                if let Some(fix) = &help.suggestion {
                    ui.label(crate::i18n::tf(
                        "Replace “{before}” with “{after}”.",
                        &[("before", &fix.before.to_string()), ("after", &fix.after.to_string())],
                    ));
                    if crate::components::button(ui, t("Apply suggestion"), crate::components::Kind::Primary).clicked() {
                        result = Some(AppDialogResult::Diagnostic(DiagnosticAction::Apply));
                    }
                } else {
                    ui.label(egui::RichText::new(t("No safe automatic fix. Edit the source line, then compile again.")).weak());
                }
                crate::theme::divider(ui);
                ui.label(crate::fonts::semibold(t("AI explanation (optional)")).strong());
                ui.label(
                    egui::RichText::new(
                        t("Sends only the problem, relative file name, line and source excerpt to the provider you chose. No full project files, log, settings or credentials. Keys come from the environment and are never stored. The answer is text only and is never applied to the document."),
                    )
                    .small()
                    .weak(),
                );
                match ai {
                    crate::AiState::Idle => {
                        if crate::components::button(ui, t("Ask AI…"), crate::components::Kind::Secondary).clicked() {
                            result = Some(AppDialogResult::Diagnostic(DiagnosticAction::Preview));
                        }
                    }
                    crate::AiState::Preview { content, provider, model } => {
                        ui.label(crate::i18n::tf(
                            "Sends to {provider} ({model}). This exact request will be sent:",
                            &[("provider", &provider.to_string()), ("model", &model.to_string())],
                        ));
                        egui::ScrollArea::vertical().id_salt("ai-request-preview").max_height(140.0).show(ui, |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(content.as_str()).text_style(crate::fonts::code_small()))
                                    .selectable(true)
                                    .wrap(),
                            );
                        });
                        ui.horizontal_wrapped(|ui| {
                            if crate::components::button(ui, t("Send request"), crate::components::Kind::Primary).clicked() {
                                result = Some(AppDialogResult::Diagnostic(DiagnosticAction::Send));
                            }
                            if crate::components::button(ui, t("Cancel AI request"), crate::components::Kind::Ghost).clicked() {
                                result = Some(AppDialogResult::Diagnostic(DiagnosticAction::CancelAi));
                            }
                        });
                    }
                    crate::AiState::Running => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(t("Waiting for the provider…"));
                            if crate::components::button(ui, t("Cancel AI request"), crate::components::Kind::Ghost).clicked() {
                                result = Some(AppDialogResult::Diagnostic(DiagnosticAction::CancelAi));
                            }
                        });
                    }
                    crate::AiState::Result(text) => {
                        let label = ui.label(crate::fonts::semibold(t("AI explanation (unverified)")).strong());
                        ui.ctx().accesskit_node_builder(label.id, |node| node.set_live(egui::accesskit::Live::Polite));
                        egui::ScrollArea::vertical().id_salt("ai-answer").max_height(220.0).show(ui, |ui| {
                            ui.add(egui::Label::new(text.as_str()).selectable(true).wrap());
                        });
                        if crate::components::button(ui, t("Dismiss AI answer"), crate::components::Kind::Ghost).clicked() {
                            result = Some(AppDialogResult::Diagnostic(DiagnosticAction::CancelAi));
                        }
                    }
                    crate::AiState::Error(error) => {
                        ui.label(egui::RichText::new(error.as_str()).color(crate::theme::error(ui)));
                        if crate::components::button(ui, t("Back"), crate::components::Kind::Ghost).clicked() {
                            result = Some(AppDialogResult::Diagnostic(DiagnosticAction::CancelAi));
                        }
                    }
                }
                let close = crate::components::button(ui, t("Close"), crate::components::Kind::Secondary);
                if *focus {
                    close.request_focus();
                    *focus = false;
                }
                if close.clicked() {
                    cancelled = true;
                }
            }
            AppDialog::Spelling { issues, languages, language, path, focus } => {
                ui.label(
                    egui::RichText::new(t("Checked with the local aspell command. Suggestions are never applied automatically.")).small().weak(),
                );
                if let Some(path) = path {
                    ui.label(egui::RichText::new(crate::i18n::tf("Checked {path}", &[("path", &path.to_string())])).weak());
                }
                ui.horizontal(|ui| {
                    ui.label(t("Language"));
                    let mut chosen = language.clone();
                    let mut entries = vec![Entry::new(None, t("Default"))];
                    entries.extend(languages.iter().map(|item| Entry::new(Some(item.clone()), item.clone())));
                    if crate::components::select(ui, t("Language"), &mut chosen, &entries) {
                        result = Some(AppDialogResult::Spelling(SpellAction::Language(chosen.clone())));
                    }
                    *language = chosen;
                });
                if issues.is_empty() {
                    ui.label(t("No possible spelling issues."));
                }
                egui::ScrollArea::vertical().id_salt("spell-list").max_height(360.0).show(ui, |ui| {
                    for (index, issue) in issues.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let location = crate::components::button_with(
                                ui,
                                &format!("{}:{}", issue.line, issue.column),
                                crate::components::Kind::Ghost,
                                None,
                                crate::components::Density::Compact,
                                true,
                            );
                            location
                                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tf("Go to {word}", &[("word", &issue.word)])));
                            if location.clicked() {
                                result = Some(AppDialogResult::Spelling(SpellAction::GoTo(index)));
                            }
                            ui.label(crate::fonts::semibold(&issue.word).strong());
                        });
                        ui.horizontal_wrapped(|ui| {
                            for suggestion in &issue.suggestions {
                                if crate::components::button_with(
                                    ui,
                                    suggestion,
                                    crate::components::Kind::Secondary,
                                    None,
                                    crate::components::Density::Compact,
                                    true,
                                )
                                .clicked()
                                {
                                    result = Some(AppDialogResult::Spelling(SpellAction::Apply(index, suggestion.clone())));
                                }
                            }
                            if crate::components::button_with(
                                ui,
                                t("Ignore"),
                                crate::components::Kind::Secondary,
                                None,
                                crate::components::Density::Compact,
                                true,
                            )
                            .clicked()
                            {
                                result = Some(AppDialogResult::Spelling(SpellAction::Ignore(index, issue.word.clone(), false)));
                            }
                            if crate::components::button_with(
                                ui,
                                t("Ignore all"),
                                crate::components::Kind::Secondary,
                                None,
                                crate::components::Density::Compact,
                                true,
                            )
                            .clicked()
                            {
                                result = Some(AppDialogResult::Spelling(SpellAction::Ignore(index, issue.word.clone(), true)));
                            }
                            if crate::components::button_with(
                                ui,
                                t("Add to dictionary"),
                                crate::components::Kind::Secondary,
                                None,
                                crate::components::Density::Compact,
                                true,
                            )
                            .clicked()
                            {
                                result = Some(AppDialogResult::Spelling(SpellAction::AddWord(issue.word.clone())));
                            }
                        });
                        crate::theme::divider(ui);
                    }
                });
                ui.horizontal(|ui| {
                    if crate::components::button(ui, t("Recheck"), crate::components::Kind::Secondary).clicked() {
                        result = Some(AppDialogResult::Spelling(SpellAction::Recheck));
                    }
                    let close = crate::components::button(ui, t("Close"), crate::components::Kind::Secondary);
                    if *focus {
                        close.request_focus();
                        *focus = false;
                    }
                    if close.clicked() {
                        cancelled = true;
                    }
                });
            }
            AppDialog::Settings { prefs, focus } => {
                // Fixed size: the page column scrolls, so switching tabs never resizes the dialog
                // and the buttons stay in place.
                // The large dialog width (720) of docs/UI-PLAN.vi.md §2.4.
                ui.set_width(720.0);
                ui.allocate_ui_with_layout(egui::vec2(720.0, 320.0), egui::Layout::left_to_right(egui::Align::Min), |ui| {
                    ui.set_height(320.0);
                    ui.vertical(|ui| {
                        ui.set_width(200.0);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for tab in SettingsTab::ALL {
                            let row = crate::widgets::Row::new(t(tab.label())).icon(tab.icon()).selected(prefs.tab == tab);
                            if crate::widgets::row(ui, row).response.clicked() {
                                prefs.tab = tab;
                            }
                        }
                    });
                    // The navigation and the page are two columns with a hairline between them.
                    ui.add_space(crate::theme::spacing::SM);
                    crate::theme::vdivider(ui, 320.0);
                    ui.add_space(crate::theme::spacing::SM);
                    ui.vertical(|ui| {
                        ui.set_width(500.0);
                        crate::components::section_title(ui, t(prefs.tab.label()));
                        ui.add_space(crate::theme::spacing::SM);
                        egui::ScrollArea::vertical().id_salt("settings-page").auto_shrink([false, true]).max_height(280.0).show(ui, |ui| {
                            settings_page(ui, prefs);
                        });
                    });
                });
                crate::theme::divider(ui);
                ui.add_space(crate::theme::spacing::SM);
                let (cancel, save) = crate::components::dialog_footer(ui, t("Cancel"), t("Save"), crate::components::Confirm::Primary, true);
                if *focus {
                    cancel.request_focus();
                    *focus = false;
                }
                if cancel.clicked() {
                    cancelled = true;
                }
                if save.clicked() {
                    result = Some(AppDialogResult::Settings(Box::new(prefs.clone())));
                }
            }
            AppDialog::RenameProject { id, title, focus } => {
                ui.label(
                    egui::RichText::new(t("Changes the name shown in the project list. The folder and its files keep their names.")).small().weak(),
                );
                ui.add_space(crate::theme::spacing::SM);
                let enter = crate::components::field(
                    ui,
                    t("Project name"),
                    title,
                    crate::components::FieldOptions { width: Some(320.0), focus: std::mem::take(focus), ..Default::default() },
                )
                .submitted;
                ui.add_space(crate::theme::spacing::SM);
                let valid = !title.trim().is_empty();
                let (cancel, rename) = crate::components::dialog_footer(ui, t("Cancel"), t("Rename"), crate::components::Confirm::Primary, valid);
                if cancel.clicked() {
                    cancelled = true;
                }
                if (rename.clicked() || (enter && valid)) && result.is_none() {
                    result = Some(AppDialogResult::RenameProject(id.clone(), title.trim().to_owned()));
                }
            }
            AppDialog::FileComparison { ours, theirs, dirty } => {
                if *dirty {
                    crate::components::section_title(ui, t("The file changed on disk. Choose what to keep; a newer disk edit is refused."));
                } else {
                    crate::components::section_title(ui, t("Read-only snapshot. Nothing is saved or applied."));
                }
                for (label, text) in [("Editor buffer", ours), ("File on disk", theirs)] {
                    crate::components::source_snapshot(ui, t(label), text);
                }
                if *dirty {
                    ui.horizontal_wrapped(|ui| {
                        if crate::components::button(ui, t("Keep my version"), crate::components::Kind::Primary).clicked() {
                            result = Some(AppDialogResult::Conflict(theirs.clone(), ConflictAction::KeepMine));
                        }
                        if crate::components::button(ui, t("Save my version as copy"), crate::components::Kind::Secondary).clicked() {
                            result = Some(AppDialogResult::Conflict(theirs.clone(), ConflictAction::SaveCopy));
                        }
                        if crate::components::button(ui, t("Merge…"), crate::components::Kind::Secondary).clicked() {
                            result = Some(AppDialogResult::Conflict(theirs.clone(), ConflictAction::Merge));
                        }
                        if crate::components::button(ui, t("Use disk version"), crate::components::Kind::Danger).clicked() {
                            result = Some(AppDialogResult::Conflict(theirs.clone(), ConflictAction::TakeDisk));
                        }
                    });
                }
                if crate::components::button(ui, t("Close"), crate::components::Kind::Secondary).clicked() {
                    cancelled = true;
                }
            }
            AppDialog::MergePreview { merged, conflict, token } => {
                if *conflict {
                    ui.label(egui::RichText::new(t("Conflicts need a manual choice; the merge was not applied.")).color(crate::theme::error(ui)));
                } else {
                    ui.label(t("The changes merge cleanly."));
                }
                egui::ScrollArea::vertical().id_salt("merge-preview").max_height(320.0).show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(merged.as_str()).monospace().small()).wrap());
                });
                ui.label(egui::RichText::new(t("Only the editor buffer changes; saving writes it.")).small().weak());
                let (cancel, apply) =
                    crate::components::dialog_footer(ui, t("Cancel"), t("Apply merge"), crate::components::Confirm::Primary, !*conflict);
                if cancel.clicked() {
                    cancelled = true;
                }
                if apply.clicked() && !*conflict {
                    result = Some(AppDialogResult::MergeApply(*token));
                }
            }
            AppDialog::TableDesigner { state } => {
                state.resize(state.rows, state.cols);
                for (label, add, remove) in [("Rows", "Add row", "Remove row"), ("Columns", "Add column", "Remove column")] {
                    ui.horizontal(|ui| {
                        ui.label(format!("{}: {}", t(label), if label == "Rows" { state.rows } else { state.cols }));
                        let (rows, cols) = (state.rows, state.cols);
                        if crate::components::button_icon(ui, t(remove), crate::components::Kind::Ghost, crate::icons::MINUS).clicked() {
                            if label == "Rows" {
                                state.resize(rows.saturating_sub(1), cols);
                            } else {
                                state.resize(rows, cols.saturating_sub(1));
                            }
                        }
                        if crate::components::button_icon(ui, t(add), crate::components::Kind::Ghost, crate::icons::PLUS).clicked() {
                            if label == "Rows" {
                                state.resize(rows + 1, cols);
                            } else {
                                state.resize(rows, cols + 1);
                            }
                        }
                    });
                }
                crate::components::checkbox(ui, t("Header row"), &mut state.header);
                crate::components::checkbox(ui, t("Booktabs rules (requires booktabs)"), &mut state.booktabs);
                ui.label(t("Caption"));
                crate::components::field(ui, t("Caption"), &mut state.caption, crate::components::FieldOptions::default());
                ui.label(t("Label"));
                crate::components::field(ui, t("Label"), &mut state.label, crate::components::FieldOptions { mono: true, ..Default::default() });
                state.resize(state.rows, state.cols);
                egui::ScrollArea::vertical().id_salt("table-designer-cells").max_height(220.0).show(ui, |ui| {
                    egui::Grid::new("table-designer-grid").num_columns(state.cols).show(ui, |ui| {
                        for row in 0..state.rows {
                            for column in 0..state.cols {
                                let label = tf("Cell {row} {column}", &[("row", &(row + 1).to_string()), ("column", &(column + 1).to_string())]);
                                crate::components::field(
                                    ui,
                                    &label,
                                    &mut state.cells[row][column],
                                    crate::components::FieldOptions { chars: Some(10), ..Default::default() },
                                );
                            }
                            ui.end_row();
                        }
                    });
                });
                ui.label(t("Only new tables are built; existing source is not edited."));
                let (cancel, insert) = crate::components::dialog_footer(ui, t("Cancel"), t("Insert"), crate::components::Confirm::Primary, true);
                if cancel.clicked() {
                    cancelled = true;
                }
                if insert.clicked() {
                    result = Some(AppDialogResult::TableSnippet(state.source()));
                }
            }
            AppDialog::EquationDesigner { state, preview, preview_enabled } => {
                ui.label(t("Formula"));
                crate::components::field(
                    ui,
                    t("Formula"),
                    &mut state.formula,
                    crate::components::FieldOptions { mono: true, fill: true, ..Default::default() },
                );
                match preview {
                    Some(Ok(texture)) => {
                        let size = texture.size_vec2() / ui.ctx().pixels_per_point();
                        let scale = (ui.available_width() / size.x.max(1.0)).min(1.0);
                        let image = ui.add(egui::Image::new((texture.id(), egui::vec2(size.x * scale, size.y * scale))));
                        ui.ctx().accesskit_node_builder(image.id, |node| node.set_label(t("Equation preview")));
                    }
                    Some(Err(error)) => {
                        let response = ui.label(egui::RichText::new(error.as_str()).small().color(crate::theme::error(ui)));
                        ui.ctx().accesskit_node_builder(response.id, |node| node.set_live(egui::accesskit::Live::Polite));
                    }
                    None => {
                        let text =
                            if *preview_enabled { t("Preview appears after a moment.") } else { t("Approve compiling to see equation previews") };
                        ui.label(egui::RichText::new(text).small().weak());
                    }
                }
                crate::components::checkbox(ui, t("Numbered equation"), &mut state.numbered);
                if state.numbered {
                    ui.label(t("Label"));
                    crate::components::field(ui, t("Label"), &mut state.label, crate::components::FieldOptions { mono: true, ..Default::default() });
                }
                ui.label(t("Only a new equation is inserted; existing source is not edited."));
                let ready = !state.formula.trim().is_empty();
                let (cancel, insert) = crate::components::dialog_footer(ui, t("Cancel"), t("Insert"), crate::components::Confirm::Primary, ready);
                if cancel.clicked() {
                    cancelled = true;
                }
                if insert.clicked() {
                    result = Some(AppDialogResult::EquationSnippet(state.source()));
                }
            }
            AppDialog::FigureDesigner { state, root } => {
                ui.label(t("Image"));
                crate::components::field(
                    ui,
                    t("Image"),
                    &mut state.path,
                    crate::components::FieldOptions { mono: true, fill: true, ..Default::default() },
                );
                if crate::components::button(ui, t("Choose image…"), crate::components::Kind::Secondary).clicked()
                    && let Some(file) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "pdf", "svg", "eps"]).pick_file()
                {
                    state.path = file
                        .strip_prefix(root)
                        .map(|relative| relative.to_string_lossy().into_owned())
                        .unwrap_or_else(|_| file.display().to_string());
                }
                ui.label(t("Caption"));
                crate::components::field(ui, t("Caption"), &mut state.caption, crate::components::FieldOptions::default());
                ui.label(t("Label"));
                crate::components::field(ui, t("Label"), &mut state.label, crate::components::FieldOptions { mono: true, ..Default::default() });
                let entries = [
                    craft_ui::contract::Entry::new(0_u32, t("Full width").to_owned()),
                    craft_ui::contract::Entry::new(1_u32, t("Half width").to_owned()),
                    craft_ui::contract::Entry::new(2_u32, t("Natural size").to_owned()),
                ];
                let mut width = u32::from(state.width);
                crate::components::select(ui, t("Width"), &mut width, &entries);
                state.width = width.min(2) as u8;
                let path_ok = state.relative_path().is_some();
                if !state.path.trim().is_empty() && !path_ok {
                    let response = ui.label(egui::RichText::new(t("Choose an image inside the project folder.")).color(crate::theme::error(ui)));
                    ui.ctx().accesskit_node_builder(response.id, |node| node.set_live(egui::accesskit::Live::Polite));
                }
                ui.label(t("Only a new figure is inserted; existing source is not edited."));
                let (cancel, insert) = crate::components::dialog_footer(ui, t("Cancel"), t("Insert"), crate::components::Confirm::Primary, path_ok);
                if cancel.clicked() {
                    cancelled = true;
                }
                if insert.clicked() && path_ok {
                    result = Some(AppDialogResult::FigureSnippet(state.path.trim().to_owned(), state.source()));
                }
            }
            AppDialog::Preflight { issues } => {
                if issues.is_empty() {
                    ui.label(t("No unresolved citations, references or figures found."));
                } else {
                    egui::ScrollArea::vertical().id_salt("preflight-issues").max_height(320.0).show(ui, |ui| {
                        for issue in issues {
                            let label = match issue.file.as_ref() {
                                Some(file) => {
                                    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                                    format!("{} · {name}:{}", issue.message, issue.line)
                                }
                                None => issue.message.clone(),
                            };
                            let icon = if issue.file.is_some() { crate::icons::ERROR } else { crate::icons::INFO };
                            if crate::widgets::row(ui, crate::widgets::Row::new(&label).icon(icon)).response.clicked()
                                && let Some(file) = &issue.file
                            {
                                result = Some(AppDialogResult::PreflightOpen(file.clone(), issue.line));
                            }
                        }
                    });
                }
                ui.label(egui::RichText::new(t("Conservative source scan; it does not prove the PDF is submission-ready.")).small().weak());
                if crate::components::button(ui, t("Close"), crate::components::Kind::Secondary).clicked() {
                    cancelled = true;
                }
            }
            AppDialog::Git { available, repository, status, history, diff, message, focus } => {
                if !*available {
                    ui.label(t("Git is not installed. Install it and reopen this dialog."));
                } else if !*repository {
                    ui.label(t("This project is not a Git repository. Creating one is local and changes no files."));
                    ui.label(egui::RichText::new(t("Commits stay local; TypesetCraft does not push or store credentials.")).small().weak());
                    if crate::components::button(ui, t("Create repository"), crate::components::Kind::Secondary).clicked() {
                        result = Some(AppDialogResult::GitInit);
                    }
                } else {
                    crate::components::section_title(ui, t("Status"));
                    egui::ScrollArea::vertical().id_salt("git-status").max_height(240.0).show(ui, |ui| {
                        let text = if status.is_empty() { t("Working tree clean.") } else { status.as_str() };
                        ui.add(egui::Label::new(egui::RichText::new(text).monospace().small()).wrap());
                    });
                    if !diff.is_empty() {
                        crate::components::section_title(ui, t("Diff"));
                        egui::ScrollArea::vertical().id_salt("git-diff").max_height(200.0).show(ui, |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(diff.as_str()).monospace().small()).wrap());
                        });
                    }
                    crate::components::section_title(ui, t("Recent commits"));
                    egui::ScrollArea::vertical().id_salt("git-history").max_height(120.0).show(ui, |ui| {
                        let text = if history.is_empty() { t("No commits yet.") } else { history.as_str() };
                        ui.add(egui::Label::new(egui::RichText::new(text).monospace().small()).wrap());
                    });
                    ui.label(t("Commit message"));
                    crate::components::field(
                        ui,
                        t("Commit message"),
                        message,
                        crate::components::FieldOptions { focus: std::mem::take(focus), fill: true, ..Default::default() },
                    );
                    let ready = !message.trim().is_empty();
                    let (cancel, commit) = crate::components::dialog_footer(ui, t("Cancel"), t("Commit"), crate::components::Confirm::Primary, ready);
                    if cancel.clicked() {
                        cancelled = true;
                    }
                    if commit.clicked() {
                        result = Some(AppDialogResult::GitCommit(message.clone()));
                    }
                    ui.label(egui::RichText::new(t("Commits stay local; TypesetCraft does not push or store credentials.")).small().weak());
                }
                if crate::components::button(ui, t("Close"), crate::components::Kind::Secondary).clicked() {
                    cancelled = true;
                }
            }
            AppDialog::RenameCitation { from, to, focus } => {
                ui.label(tf("Rename {key} in open files only.", &[("key", from)]));
                ui.label(t("New citation key"));
                crate::components::field(
                    ui,
                    t("New citation key"),
                    to,
                    crate::components::FieldOptions { focus: std::mem::take(focus), mono: true, ..Default::default() },
                );
                let trimmed = to.trim();
                let valid = !trimmed.is_empty()
                    && trimmed != from
                    && !trimmed.chars().any(|ch| ch.is_whitespace() || matches!(ch, ',' | '{' | '}' | '%' | '#'));
                if !trimmed.is_empty() && !valid {
                    let response = ui.label(
                        egui::RichText::new(t("Use letters, digits, ':', '-', '_' or '.' only, and a new name.")).color(crate::theme::error(ui)),
                    );
                    ui.ctx().accesskit_node_builder(response.id, |node| node.set_live(egui::accesskit::Live::Polite));
                }
                ui.label(egui::RichText::new(t("Only open files change now; saving writes them.")).small().weak());
                let (cancel, rename) = crate::components::dialog_footer(ui, t("Cancel"), t("Rename"), crate::components::Confirm::Primary, valid);
                if cancel.clicked() {
                    cancelled = true;
                }
                if rename.clicked() && valid {
                    result = Some(AppDialogResult::RenameCitation(from.clone(), trimmed.to_owned()));
                }
            }
            AppDialog::ReplaceInProject { query, replacement, regex, focus } => {
                ui.label(t("Find"));
                crate::components::field(
                    ui,
                    t("Find"),
                    query,
                    crate::components::FieldOptions { focus: std::mem::take(focus), mono: true, fill: true, ..Default::default() },
                );
                ui.label(t("Replace with"));
                crate::components::field(
                    ui,
                    t("Replace with"),
                    replacement,
                    crate::components::FieldOptions { mono: true, fill: true, ..Default::default() },
                );
                crate::components::checkbox(ui, t("Use regular expression"), regex);
                if *regex {
                    ui.label(egui::RichText::new(t("$1 refers to captured groups.")).small().weak());
                }
                let ready = !query.trim().is_empty();
                ui.label(egui::RichText::new(t("Only open files change now; saving writes them.")).small().weak());
                let (cancel, replace) = crate::components::dialog_footer(ui, t("Cancel"), t("Replace"), crate::components::Confirm::Primary, ready);
                if cancel.clicked() {
                    cancelled = true;
                }
                if replace.clicked() && ready {
                    result = Some(AppDialogResult::ReplaceProject(query.clone(), replacement.clone(), *regex));
                }
            }
            AppDialog::Headings { file, headings, selected, title } => {
                ui.label(tf("Headings in {file}", &[("file", file)]));
                egui::ScrollArea::vertical().id_salt("heading-list").max_height(220.0).show(ui, |ui| {
                    for (index, heading) in headings.iter().enumerate() {
                        let label = format!("{}{}", "  ".repeat(usize::from(heading.level.saturating_sub(1))), heading.title);
                        let chosen = *selected == Some(index);
                        let row = crate::widgets::row(ui, crate::widgets::Row::new(&label).depth(usize::from(heading.level > 1)).selected(chosen));
                        let response = row.response.on_hover_text(tf("Line {line}", &[("line", &heading.line.to_string())]));
                        if response.clicked() {
                            *selected = Some(index);
                            title.clone_from(&heading.title);
                        }
                    }
                });
                if let Some(index) = *selected {
                    ui.label(t("Heading title"));
                    crate::components::field(
                        ui,
                        t("Heading title"),
                        title,
                        crate::components::FieldOptions { mono: true, fill: true, ..Default::default() },
                    );
                    let heading = &headings[index];
                    let ready = !title.trim().is_empty() && title != &heading.title;
                    let (cancel, rename) = crate::components::dialog_footer(ui, t("Cancel"), t("Rename"), crate::components::Confirm::Primary, ready);
                    if cancel.clicked() {
                        cancelled = true;
                    }
                    if rename.clicked() && ready {
                        result = Some(AppDialogResult::RenameHeading {
                            start: heading.start,
                            end: heading.end,
                            original: heading.title.clone(),
                            title: title.trim().to_owned(),
                        });
                    }
                } else {
                    ui.label(egui::RichText::new(t("Choose a heading to rename its title.")).small().weak());
                    if crate::components::button(ui, t("Close"), crate::components::Kind::Secondary).clicked() {
                        cancelled = true;
                    }
                }
            }
            AppDialog::TableCells { file, cells, selected, text } => {
                ui.label(tf("Table cells in {file}", &[("file", file)]));
                egui::ScrollArea::vertical().id_salt("table-cell-list").max_height(240.0).show(ui, |ui| {
                    for (index, cell) in cells.iter().enumerate() {
                        let label = tf(
                            "Table {table}, row {row}, column {column}: {text}",
                            &[
                                ("table", &cell.table.to_string()),
                                ("row", &cell.row.to_string()),
                                ("column", &cell.column.to_string()),
                                ("text", &cell.text),
                            ],
                        );
                        let chosen = *selected == Some(index);
                        if crate::widgets::row(ui, crate::widgets::Row::new(&label).selected(chosen)).response.clicked() {
                            *selected = Some(index);
                            text.clone_from(&cell.text);
                        }
                    }
                });
                if let Some(index) = *selected {
                    ui.label(t("Cell text"));
                    crate::components::field(
                        ui,
                        t("Cell text"),
                        text,
                        crate::components::FieldOptions { mono: true, fill: true, ..Default::default() },
                    );
                    let cell = &cells[index];
                    ui.horizontal(|ui| {
                        if crate::components::button(ui, t("Insert row below"), crate::components::Kind::Secondary).clicked() {
                            result = Some(AppDialogResult::InsertTableRow(cell.start));
                        }
                        if crate::components::button(ui, t("Delete row"), crate::components::Kind::Ghost).clicked() {
                            result = Some(AppDialogResult::DeleteTableRow(cell.start));
                        }
                        if crate::components::button(ui, t("Insert column right"), crate::components::Kind::Secondary).clicked() {
                            result = Some(AppDialogResult::InsertTableColumn(cell.start));
                        }
                        if crate::components::button(ui, t("Delete column"), crate::components::Kind::Ghost).clicked() {
                            result = Some(AppDialogResult::DeleteTableColumn(cell.start));
                        }
                    });
                    if result.is_none() {
                        let ready = text.trim() != cell.text && !text.trim().is_empty();
                        let (cancel, set) = crate::components::dialog_footer(ui, t("Cancel"), t("Apply"), crate::components::Confirm::Primary, ready);
                        if cancel.clicked() {
                            cancelled = true;
                        }
                        if set.clicked() && ready {
                            result = Some(AppDialogResult::SetTableCell {
                                start: cell.start,
                                end: cell.end,
                                original: cell.text.clone(),
                                text: text.trim().to_owned(),
                            });
                        }
                    }
                } else {
                    ui.label(egui::RichText::new(t("Choose a cell to edit its text.")).small().weak());
                    if crate::components::button(ui, t("Close"), crate::components::Kind::Secondary).clicked() {
                        cancelled = true;
                    }
                }
            }
            AppDialog::Snippets { list, name, body, selected, focus } => {
                egui::ScrollArea::vertical().id_salt("snippet-list").max_height(180.0).show(ui, |ui| {
                    for (index, snippet) in list.iter().enumerate() {
                        let chosen = *selected == Some(index);
                        if crate::widgets::row(ui, crate::widgets::Row::new(&snippet.name).selected(chosen)).response.clicked() {
                            *selected = Some(index);
                            name.clone_from(&snippet.name);
                            body.clone_from(&snippet.body);
                        }
                    }
                });
                ui.label(t("Name"));
                crate::components::field(
                    ui,
                    t("Name"),
                    name,
                    crate::components::FieldOptions { focus: std::mem::take(focus), fill: true, ..Default::default() },
                );
                ui.label(t("Snippet text"));
                crate::components::field(
                    ui,
                    t("Snippet text"),
                    body,
                    crate::components::FieldOptions { mono: true, fill: true, ..Default::default() },
                );
                ui.horizontal(|ui| {
                    let ready = !body.trim().is_empty();
                    if crate::components::button(ui, t("Save snippet"), crate::components::Kind::Secondary).clicked() && ready {
                        let snippet = crate::snippets_store::Snippet {
                            name: if name.trim().is_empty() { t("Snippet").to_owned() } else { name.trim().to_owned() },
                            body: body.trim().to_owned(),
                        };
                        match *selected {
                            Some(index) if index < list.len() => list[index] = snippet,
                            _ => list.push(snippet),
                        }
                        *selected = None;
                        name.clear();
                        body.clear();
                        *focus = true;
                    }
                    if crate::components::button(ui, t("Delete snippet"), crate::components::Kind::Ghost).clicked()
                        && let Some(index) = selected.take()
                        && index < list.len()
                    {
                        list.remove(index);
                        name.clear();
                        body.clear();
                    }
                });
                ui.label(egui::RichText::new(t("Use backslash n in the text for a new line.")).small().weak());
                let insert_ready = selected.is_some_and(|index| list.get(index).is_some());
                let (cancel, insert) =
                    crate::components::dialog_footer(ui, t("Close"), t("Insert"), crate::components::Confirm::Primary, insert_ready);
                if cancel.clicked() {
                    result = Some(AppDialogResult::Snippets(list.clone(), None));
                }
                if insert.clicked()
                    && let Some(snippet) = selected.and_then(|index| list.get(index))
                {
                    result = Some(AppDialogResult::Snippets(list.clone(), Some(snippet.body.clone())));
                }
            }
            AppDialog::TemplatePreview { texture } => {
                ui.label(t("First page of the compiled template."));
                let size = texture.size_vec2();
                let width = size.x.min(ui.available_width()).max(1.0);
                ui.image((texture.id(), egui::vec2(width, size.y * width / size.x.max(1.0))));
                if crate::components::button(ui, t("Close"), crate::components::Kind::Secondary).clicked() {
                    cancelled = true;
                }
            }
            AppDialog::SemanticInfo { text } => {
                egui::ScrollArea::vertical().id_salt("semantic-info").max_height(200.0).show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(text.as_str()).monospace()).wrap());
                });
                if crate::components::button(ui, t("Close"), crate::components::Kind::Secondary).clicked() {
                    cancelled = true;
                }
            }
            AppDialog::Comments { list, stale, selected, text, anchor, focus } => {
                egui::ScrollArea::vertical().id_salt("comment-list").max_height(200.0).show(ui, |ui| {
                    for (index, comment) in list.iter().enumerate() {
                        let mut label = comment.text.clone();
                        if comment.resolved {
                            label.push_str(&format!(" ({})", t("resolved")));
                        }
                        if stale.get(index).copied().unwrap_or(false) {
                            label.push_str(&format!(" ({})", t("moved")));
                        }
                        let chosen = *selected == Some(index);
                        let row = crate::widgets::row(ui, crate::widgets::Row::new(&label).selected(chosen));
                        let row = row.response.on_hover_text(format!("{} · {}", comment.file, comment.quote));
                        if row.clicked() {
                            *selected = Some(index);
                        }
                    }
                });
                if let Some(index) = *selected
                    && index < list.len()
                {
                    ui.horizontal(|ui| {
                        let toggle = if list[index].resolved { "Reopen" } else { "Resolve" };
                        if crate::components::button(ui, t(toggle), crate::components::Kind::Secondary).clicked() {
                            list[index].resolved = !list[index].resolved;
                        }
                        if crate::components::button(ui, t("Delete comment"), crate::components::Kind::Ghost).clicked() {
                            list.remove(index);
                            stale.remove(index);
                            *selected = None;
                        }
                        if crate::components::button(ui, t("Go to comment"), crate::components::Kind::Ghost).clicked()
                            && let Some(comment) = list.get(index)
                        {
                            result = Some(AppDialogResult::CommentJump(comment.file.clone(), comment.start));
                        }
                    });
                }
                if let Some((file, start, end, quote)) = anchor.clone() {
                    ui.label(tf("Comment on “{quote}” in {file}", &[("quote", &quote), ("file", &file)]));
                    ui.label(t("New comment"));
                    crate::components::field(
                        ui,
                        t("New comment"),
                        text,
                        crate::components::FieldOptions { focus: std::mem::take(focus), fill: true, ..Default::default() },
                    );
                    let ready = !text.trim().is_empty();
                    if crate::components::button(ui, t("Add comment"), crate::components::Kind::Primary).clicked() && ready {
                        list.push(crate::comments_store::Comment { file, start, end, quote, text: text.trim().to_owned(), resolved: false });
                        stale.push(false);
                        text.clear();
                        *anchor = None;
                    }
                } else {
                    ui.label(egui::RichText::new(t("Select text in the editor to add a comment.")).small().weak());
                }
                if crate::components::button(ui, t("Close"), crate::components::Kind::Secondary).clicked() {
                    result = Some(AppDialogResult::Comments(list.clone()));
                }
            }
            AppDialog::WordCount { stats } => {
                ui.label(egui::RichText::new(tf("In {file}; comments and commands are not counted.", &[("file", &stats.file)])).small().weak());
                ui.add_space(crate::theme::spacing::SM);
                egui::Grid::new("word-count-grid").num_columns(2).spacing([32.0, 6.0]).show(ui, |ui| {
                    for (label, value) in [
                        ("Total words", stats.words),
                        ("Headers", stats.headers),
                        ("Math inline", stats.math_inline),
                        ("Math display", stats.math_display),
                        ("Characters", stats.characters),
                        ("Characters (no spaces)", stats.characters_no_spaces),
                        ("Non-empty lines", stats.lines),
                    ] {
                        ui.label(t(label));
                        ui.label(egui::RichText::new(value.to_string()).strong());
                        ui.end_row();
                    }
                });
                ui.add_space(crate::theme::spacing::SM);
                if crate::components::button(ui, t("Close"), crate::components::Kind::Secondary).clicked() {
                    cancelled = true;
                }
            }
            AppDialog::About => {
                let fill = crate::theme::tokens(ui).dialog;
                crate::components::wordmark(ui, crate::theme::size::ABOUT_MARK, fill);
                ui.add_space(crate::theme::spacing::SM);
                ui.label(t("A local-first LaTeX authoring environment for researchers, students and engineers."));
                ui.add_space(crate::theme::spacing::SM);
                ui.label(t("Status: prototype. Not yet an official Craft app."));
                ui.label(t("Compilation uses the TeX distribution installed on this machine. Nothing from TeX Live, MiKTeX or MacTeX is bundled."));
                ui.label(t("PDF preview uses the shared craft-pdf / hayro stack."));
                ui.add_space(crate::theme::spacing::SM);
                ui.label(t("Not yet: collaboration, shared history, MCP and WASM."));
                ui.add_space(crate::theme::spacing::SM);
                ui.label(t("License: MIT OR Apache-2.0 (application code)."));
            }
            AppDialog::Shortcuts => {
                egui::Grid::new("shortcut-grid").num_columns(2).striped(true).show(ui, |ui| {
                    for (keys, action) in SHORTCUT_ROWS {
                        ui.label(egui::RichText::new(keys).monospace());
                        ui.label(t(action));
                        ui.end_row();
                    }
                });
            }
        }
        (result, cancelled)
    }
}

/// The sections of the Settings dialog, in the order of its left column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    #[default]
    Editor,
    Spelling,
    Compiler,
    Appearance,
    Ai,
}

impl SettingsTab {
    const ALL: [Self; 5] = [Self::Editor, Self::Spelling, Self::Compiler, Self::Appearance, Self::Ai];

    fn label(self) -> &'static str {
        match self {
            Self::Editor => "Editor",
            Self::Spelling => "Spelling and language",
            Self::Compiler => "Compiler",
            Self::Appearance => "Appearance",
            Self::Ai => "AI",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Editor => crate::icons::CODE,
            Self::Spelling => crate::icons::CHECK,
            Self::Compiler => crate::icons::BUILD,
            Self::Appearance => crate::icons::CONTRAST,
            Self::Ai => crate::icons::INFO,
        }
    }
}

/// A copy of the user's preferences that the Settings dialog edits; Save hands it back to the app.
#[derive(Clone)]
pub(crate) struct Preferences {
    pub tab: SettingsTab,
    pub autosave: bool,
    pub line_wrap: bool,
    pub equation_preview: bool,
    pub font_size: f32,
    pub auto_compile: bool,
    pub halt_on_error: bool,
    pub draft: bool,
    pub engine: Option<typesetcraft_project::Engine>,
    pub typst: bool,
    pub spell_language: Option<String>,
    pub spell_languages: Vec<String>,
    /// What "Default" means: aspell's own language, when it said.
    pub spell_default: Option<String>,
    /// What "Project default" means: the engine typesetcraft.toml names, else Latexmk.
    pub project_engine: typesetcraft_project::Engine,
    pub theme: crate::settings::ThemeChoice,
    pub language: String,
    pub languages: Vec<(String, String)>,
    pub ai: Option<AiSettings>,
}

/// One on/off preference: a switch with its title, and a muted description under the title.
fn toggle_row(ui: &mut Ui, value: &mut bool, title: &str, description: &str, enabled: bool) {
    // Laid out as every other settings row: title and description on the left, the switch at the
    // end edge of the control column (where the selects end), so all rows of a page share one rhythm and one edge.
    ui.add_enabled_ui(enabled, |ui| {
        field_row(ui, title, description, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                crate::components::switch_named(ui, title, value);
            });
        });
    });
}

/// A labelled row whose control the caller draws on the right.
fn field_row(ui: &mut Ui, title: &str, description: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 200.0).max(120.0));
            ui.label(egui::RichText::new(title).strong());
            ui.add(egui::Label::new(egui::RichText::new(description).small().weak()).wrap());
        });
        // The control column has one fixed width and a justified layout: a kit control sized
        // `FillWidth` takes the whole column only there (in a horizontal row it keeps its own
        // width), so selects and fields in a page share both edges.
        let width = ui.available_width();
        ui.allocate_ui_with_layout(egui::vec2(width, crate::theme::size::CONTROL), egui::Layout::top_down_justified(egui::Align::Min), |ui| {
            ui.set_width(width);
            control(ui);
        });
    });
    ui.add_space(crate::theme::spacing::SM);
}

fn settings_page(ui: &mut Ui, prefs: &mut Preferences) {
    use typesetcraft_project::Engine;
    match prefs.tab {
        SettingsTab::Editor => {
            toggle_row(ui, &mut prefs.autosave, t("Autosave"), t("Save edited files after a short pause"), true);
            toggle_row(ui, &mut prefs.line_wrap, t("Line wrapping"), t("Wrap long source lines to the editor width"), true);
            toggle_row(
                ui,
                &mut prefs.equation_preview,
                t("Equation preview"),
                t("Show the formula under the cursor, typeset by your TeX install once you approve compiling"),
                true,
            );
            field_row(ui, t("Editor font size"), t("Size of the source text, in points"), |ui| {
                // Whole points only, so a list reads "13 pt" where a slider showed "13.0 pt".
                let sizes: Vec<Entry<f32>> = (10..=22).map(|size| Entry::new(size as f32, format!("{size} pt"))).collect();
                prefs.font_size = prefs.font_size.round();
                crate::components::select_with(ui, t("Editor font size"), &mut prefs.font_size, &sizes, true);
            });
        }
        SettingsTab::Spelling => {
            field_row(ui, t("Spellcheck language"), t("Dictionary used by Check Spelling; it comes from the local aspell"), |ui| {
                let default = match &prefs.spell_default {
                    Some(language) => tf("Default ({language})", &[("language", language)]),
                    None => t("Default").to_owned(),
                };
                let mut languages = vec![Entry::new(None, default)];
                languages.extend(prefs.spell_languages.iter().map(|language| Entry::new(Some(language.clone()), language.clone())));
                crate::components::select_with(ui, t("Spellcheck language"), &mut prefs.spell_language, &languages, true);
            });
            if prefs.spell_languages.is_empty() {
                ui.label(egui::RichText::new(t("No aspell dictionaries were found on this computer.")).small().weak());
            }
        }
        SettingsTab::Compiler => {
            if prefs.typst {
                field_row(ui, t("Compiler"), t("Typst projects always compile with the typst command"), |ui| {
                    ui.label("Typst");
                });
            } else {
                field_row(ui, t("Compiler"), t("LaTeX engine for this window; Project default follows typesetcraft.toml"), |ui| {
                    let default = tf("Project default ({engine})", &[("engine", prefs.project_engine.label().trim_end_matches(" (recommended)"))]);
                    let mut engines = vec![Entry::new(None, default)];
                    engines.extend(
                        Engine::ALL.into_iter().filter(|engine| *engine != Engine::Typst).map(|engine| Entry::new(Some(engine), engine.label())),
                    );
                    crate::components::select_with(ui, t("Compiler"), &mut prefs.engine, &engines, true);
                });
            }
            toggle_row(ui, &mut prefs.auto_compile, t("Auto compile"), t("Compile after each save, including autosave"), true);
            let latex = !prefs.typst;
            let draft_ok = latex && prefs.engine.is_none_or(typesetcraft_build::BuildOptions::draft_supported);
            toggle_row(
                ui,
                &mut prefs.draft,
                t("Draft mode (skip images)"),
                t("Draw frames instead of images to compile faster; latexmk only"),
                draft_ok,
            );
            toggle_row(
                ui,
                &mut prefs.halt_on_error,
                t("Stop on first error"),
                t("Stop TeX at the first error instead of trying to finish the PDF"),
                latex,
            );
        }
        SettingsTab::Appearance => {
            field_row(ui, t("Theme"), t("Light, dark, or follow the system"), |ui| {
                use crate::settings::ThemeChoice;
                let label = |choice: ThemeChoice| match choice {
                    ThemeChoice::System => t("System"),
                    ThemeChoice::Light => t("Light"),
                    ThemeChoice::Dark => t("Dark"),
                };
                let themes: Vec<Entry<ThemeChoice>> = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark]
                    .into_iter()
                    .map(|choice| Entry::new(choice, label(choice)))
                    .collect();
                crate::components::select_with(ui, t("Theme"), &mut prefs.theme, &themes, true);
            });
            field_row(ui, t("Interface language"), t("Menus and messages; missing translations show in English"), |ui| {
                let languages: Vec<Entry<String>> = prefs.languages.iter().map(|(code, name)| Entry::new(code.clone(), name.clone())).collect();
                crate::components::select_with(ui, t("Interface language"), &mut prefs.language, &languages, true);
            });
        }
        SettingsTab::Ai => match &mut prefs.ai {
            Some(settings) => ai_fields(ui, settings),
            None => {
                ui.label(egui::RichText::new(t("AI settings are unavailable.")).weak());
            }
        },
    }
}

/// Provider, model, base URL and key status, as rows like the other Settings tabs.
fn ai_fields(ui: &mut Ui, settings: &mut AiSettings) {
    field_row(ui, t("Provider"), t("Requests go only to this provider, after a preview and your Send"), |ui| {
        let providers: Vec<Entry<String>> =
            settings.providers.iter().map(|provider| Entry::new(provider.id.clone(), provider.label.clone())).collect();
        if crate::components::select_with(ui, t("Provider"), &mut settings.provider, &providers, true)
            && let Some(provider) = settings.providers.iter().find(|provider| provider.id == settings.provider)
        {
            settings.model = provider.default_model.clone();
            settings.base_url = provider.default_base.clone();
        }
    });
    field_row(ui, t("Model"), t("The model name the provider expects"), |ui| {
        crate::components::field(
            ui,
            t("Model"),
            &mut settings.model,
            crate::components::FieldOptions { mono: true, fill: true, ..Default::default() },
        );
    });
    if settings.provider == "compatible" {
        field_row(ui, t("Base URL"), t("Ends in /v1, for example http://localhost:11434/v1; plain http only for localhost"), |ui| {
            crate::components::field(
                ui,
                t("Base URL"),
                &mut settings.base_url,
                crate::components::FieldOptions { mono: true, fill: true, ..Default::default() },
            );
        });
    }
    if let Some(provider) = settings.providers.iter().find(|provider| provider.id == settings.provider) {
        let env = provider.key_env.clone().unwrap_or_else(|| t("the provider's key").to_owned());
        let (status, ok) = if provider.key_set {
            (tf("Key available from {env}", &[("env", &env)]), true)
        } else if provider.requires_key {
            (tf("No key found. Set {env} in the environment before sending a request.", &[("env", &env)]), false)
        } else {
            (tf("No key required. Set {env} if this endpoint needs one.", &[("env", &env)]), true)
        };
        let tokens = crate::theme::tokens(ui);
        // The key's status is a sentence, not a control: it reads full width under the row, left
        // aligned, rather than squeezed into the control column.
        ui.label(egui::RichText::new(t("API key")).strong());
        ui.add(egui::Label::new(egui::RichText::new(t("Read from the environment; never stored or logged")).small().weak()).wrap());
        ui.add_space(crate::theme::spacing::XS);
        ui.add(egui::Label::new(egui::RichText::new(status).color(if ok { tokens.success } else { tokens.warning })).wrap());
    }
}

pub(crate) const TEMPLATES: [TemplateKind; 8] = [
    TemplateKind::Article,
    TemplateKind::Report,
    TemplateKind::Letter,
    TemplateKind::Book,
    TemplateKind::Beamer,
    TemplateKind::TypstNote,
    TemplateKind::TypstReport,
    TemplateKind::TypstLetter,
];

const SHORTCUT_ROWS: [(&str, &str); 20] = [
    ("Ctrl/⌘ S", "Save"),
    ("Ctrl/⌘ Shift S", "Save all"),
    ("Ctrl/⌘ Enter", "Compile"),
    ("Ctrl/⌘ B", "Bold"),
    ("Ctrl/⌘ I", "Italics"),
    ("Ctrl/⌘ O", "Open project"),
    ("Ctrl/⌘ F", "Find in file"),
    ("Ctrl/⌘ Shift F", "Find and replace"),
    ("Ctrl/⌘ Shift G", "Find in project"),
    ("F12", "Go to definition"),
    ("Ctrl/⌘ W", "Close tab"),
    ("Ctrl/⌘ Tab", "Next tab"),
    ("Ctrl/⌘ Shift Tab", "Previous tab"),
    ("Ctrl/⌘ 1–9", "Switch to tab"),
    ("Ctrl/⌘ + / −", "Zoom PDF"),
    ("Ctrl/⌘ 0", "Fit PDF width"),
    ("Tab / ↑ ↓ / Enter", "Insert a suggestion"),
    ("Ctrl/⌘ Shift L", "Show the build log"),
    ("Ctrl/⌘ Shift P", "Show the PDF preview"),
    ("Esc", "Dismiss a dialog or suggestion"),
];
