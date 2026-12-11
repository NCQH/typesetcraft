//! The TypesetCraft desktop shell.
//!
//! The UI is deliberately thin: it renders the session, sends commands for actions that change
//! state, and keeps only presentation state (panels, tabs, PDF zoom) here.

#![forbid(unsafe_code)]

mod ai_flow;
mod app_dialogs;
mod bibliography;
mod comments_store;
mod completion;
mod components;
mod dashboard;
mod designers;
mod dialogs;
mod diff;
mod editor;
mod fonts;
mod format;
mod gallery;
mod highlight;
mod history_view;
mod i18n;
mod icons;
mod lifecycle;
pub use icons::window_icon;
mod line_editor;
mod math_preview;
mod palette;
mod pdf;
mod pdf_pane;
mod pdf_text;
mod perf;
mod project_flow;
mod project_search;
mod search;
mod settings;
mod setup_view;
mod shell;
#[cfg(test)]
mod snapshots;
mod snippets_store;
#[cfg(test)]
mod tests;
mod text_index;
mod theme;
mod thumbnails;
mod tree;
mod visual;
mod visual_assets;
mod widgets;
mod workspace;

use std::{
    collections::{BTreeMap, HashMap},
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use craft_ui::contract::Entry;
use editor::format_menu;
use egui::{Align, Align2, FontId, Frame, Id, Layout, Margin, RichText, ScrollArea, TextEdit, TextStyle, Ui, pos2, vec2};
use pdf::PdfPane;
use tree::{TreePlaces, show_tree};
use typesetcraft_bib::IssueSeverity;
use typesetcraft_engine::{BuildStatus, Session};
use typesetcraft_log::Severity;
use typesetcraft_project::{Engine, FileKind, Project, ProjectStore};

const SAMPLE_TEMPLATE: &str = r#"\documentclass{article}
\usepackage{amsmath}

\title{Untitled}
\author{}
\date{}

\begin{document}
\maketitle

\section{Introduction}
Start writing here.

\end{document}
"#;

#[derive(Clone, serde::Deserialize)]
struct DiagnosticHelp {
    file: PathBuf,
    path: PathBuf,
    line: u32,
    #[serde(skip)]
    index: usize,
    #[serde(rename = "lineText")]
    line_text: String,
    explanation: String,
    suggestion: Option<DiagnosticFix>,
}

#[derive(Clone, serde::Deserialize)]
struct DiagnosticFix {
    start: usize,
    before: String,
    after: String,
}

#[derive(Clone)]
struct RewriteSession {
    path: PathBuf,
    start: usize,
    end: usize,
    original: String,
    action: String,
    provider: String,
    model: String,
    stage: RewriteStage,
}

#[derive(Clone)]
enum RewriteStage {
    Preview(String),
    Running,
    Result { text: String, violations: Vec<String> },
    Error(String),
}

const TYPST_TEMPLATE: &str = "= Untitled\n\nStart writing here.\n";
const LATEX_FIGURE: &str =
    "\\begin{figure}[htbp]\n  \\centering\n  \\includegraphics[width=\\linewidth]{}\n  \\caption{}\n  \\label{fig:}\n\\end{figure}\n";
const LATEX_TABLE: &str = "\\begin{table}[htbp]\n  \\centering\n  \\caption{}\n  \\label{tab:}\n  \\begin{tabular}{ll}\n    \\hline\n    A & B \\\\\n    \\hline\n  \\end{tabular}\n\\end{table}\n";
const LATEX_EQUATION: &str = "\\begin{equation}\n  \\label{eq:}\n\\end{equation}\n";
const TYPST_FIGURE: &str = "#figure(image(\"\"), caption: [])\n";
const TYPST_TABLE: &str = "#table(columns: 2, [A], [B])\n";
const TYPST_EQUATION: &str = "$ $\n";

const SYMBOLS: &[(&str, &str)] = &[
    ("α", "\\alpha"),
    ("β", "\\beta"),
    ("γ", "\\gamma"),
    ("δ", "\\delta"),
    ("∑", "\\sum"),
    ("∫", "\\int"),
    ("∞", "\\infty"),
    ("×", "\\times"),
    ("≤", "\\leq"),
    ("≥", "\\geq"),
    ("≠", "\\neq"),
    ("→", "\\rightarrow"),
    ("∂", "\\partial"),
    ("∇", "\\nabla"),
    ("√", "\\sqrt{}"),
    ("½", "\\frac{}{}"),
];
const REPORT_TEMPLATE: &str = r"\documentclass{report}
\title{Untitled report}
\author{}
\date{}
\begin{document}
\maketitle
\tableofcontents
\chapter{Introduction}
\input{sections/introduction}
\chapter{Method}
\input{sections/method}
\end{document}
";
/// Report files beyond the main document; the main `\input`s them.
const REPORT_FILES: &[(&str, &str)] =
    &[("sections/introduction.tex", "Start writing here.\n"), ("sections/method.tex", "Describe the method here.\n")];
const LETTER_TEMPLATE: &str = r"\documentclass{letter}
\signature{Your name}
\address{Your address}
\begin{document}
\begin{letter}{Recipient}
\opening{Dear Recipient,}
\closing{Sincerely,}
\end{letter}
\end{document}
";

const BEAMER_TEMPLATE: &str = r"\documentclass{beamer}
\title{Untitled}
\author{}
\date{}

\begin{document}
\frame{\titlepage}

\begin{frame}{First frame}
  Start writing here.
\end{frame}

\end{document}
";
const TYPST_REPORT_TEMPLATE: &str = r#"#set page(paper: "a4", margin: 2.5cm)
#set text(size: 11pt)
#set heading(numbering: "1.1")

= Report

== Introduction

Start writing here.
"#;

const BOOK_TEMPLATE: &str = r"\documentclass{book}
\title{Untitled}
\author{}
\date{}

\begin{document}
\frontmatter
\maketitle
\tableofcontents

\mainmatter
\chapter{Introduction}
\input{chapters/introduction}
\chapter{Method}
\input{chapters/method}

\end{document}
";
const BOOK_FILES: &[(&str, &str)] = &[("chapters/introduction.tex", "Start writing here.\n"), ("chapters/method.tex", "Describe the method.\n")];
const TYPST_LETTER_TEMPLATE: &str = r#"#set page(paper: "a4", margin: 2.5cm)
#set text(size: 11pt)

#align(right)[Your name \
Your address]

#v(2cm)

Dear Recipient,

Start writing here.

#v(1cm)
Sincerely, \
Your name
"#;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum TemplateKind {
    Article,
    Report,
    Letter,
    Book,
    Beamer,
    TypstNote,
    TypstReport,
    TypstLetter,
}

impl TemplateKind {
    fn label(self) -> &'static str {
        match self {
            Self::Article => "LaTeX article",
            Self::Report => "LaTeX report",
            Self::Letter => "LaTeX letter",
            Self::Book => "LaTeX book",
            Self::Beamer => "Beamer slides",
            Self::TypstNote => "Typst note",
            Self::TypstReport => "Typst report",
            Self::TypstLetter => "Typst letter",
        }
    }

    /// One line on the template card saying what the template is for.
    fn description(self) -> &'static str {
        match self {
            Self::Article => "Paper with sections, maths and references",
            Self::Report => "Longer document with chapters",
            Self::Letter => "Formal letter with address and signature",
            Self::Book => "Book with front matter and chapters",
            Self::Beamer => "Presentation slides",
            Self::TypstNote => "Short note with headings and maths",
            Self::TypstReport => "Report with title page and sections",
            Self::TypstLetter => "Letter with sender and recipient blocks",
        }
    }

    fn file(self) -> &'static str {
        if matches!(self, Self::TypstNote | Self::TypstReport | Self::TypstLetter) { "main.typ" } else { "main.tex" }
    }

    fn content(self) -> &'static str {
        match self {
            Self::Article => SAMPLE_TEMPLATE,
            Self::Report => REPORT_TEMPLATE,
            Self::Letter => LETTER_TEMPLATE,
            Self::Book => BOOK_TEMPLATE,
            Self::Beamer => BEAMER_TEMPLATE,
            Self::TypstNote => TYPST_TEMPLATE,
            Self::TypstReport => TYPST_REPORT_TEMPLATE,
            Self::TypstLetter => TYPST_LETTER_TEMPLATE,
        }
    }

    /// Extra project-relative files a template writes beside its main document.
    fn files(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Report => REPORT_FILES,
            Self::Book => BOOK_FILES,
            _ => &[],
        }
    }

    /// Where the template came from and the terms it is offered under. Every built-in template
    /// is written for this repository; no publisher or third-party asset is bundled.
    fn provenance(self) -> &'static str {
        crate::i18n::t("Original TypesetCraft template · MIT OR Apache-2.0")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileAction {
    New,
    Rename,
    Delete,
}

/// How the editor and the PDF share the window, as Overleaf's Layout menu offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum PaneLayout {
    #[default]
    Split,
    EditorOnly,
    PdfOnly,
}

impl PaneLayout {
    const ALL: [Self; 3] = [Self::Split, Self::EditorOnly, Self::PdfOnly];

    fn label(self) -> &'static str {
        match self {
            Self::Split => "Split view",
            Self::EditorOnly => "Editor only",
            Self::PdfOnly => "PDF only",
        }
    }
}

#[derive(Clone)]
struct FileActionState {
    action: FileAction,
    /// The project-relative file a rename or delete acts on; `None` means the active document.
    target: Option<String>,
    path: String,
    error: Option<String>,
    focus: bool,
}

#[derive(Clone, serde::Deserialize)]
struct AiProviderChoice {
    id: String,
    label: String,
    #[serde(rename = "defaultModel")]
    default_model: String,
    #[serde(rename = "defaultBase")]
    default_base: String,
    #[serde(rename = "keyEnv")]
    key_env: Option<String>,
    #[serde(rename = "keySet")]
    key_set: bool,
    #[serde(rename = "requiresKey")]
    requires_key: bool,
}

#[derive(Clone, serde::Deserialize)]
struct AiSettings {
    provider: String,
    model: String,
    #[serde(rename = "baseUrl")]
    base_url: String,
    providers: Vec<AiProviderChoice>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RewriteAction {
    Send,
    Cancel,
    Apply,
}

#[derive(Clone, Default)]
enum AiState {
    #[default]
    Idle,
    Preview {
        content: String,
        provider: String,
        model: String,
    },
    Running,
    Result(String),
    Error(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
/// What the left side panel shows; the rail switches between them, as Overleaf's does.
enum SideTab {
    Files,
    Search,
    Bibliography,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum RightTab {
    #[default]
    Preview,
    Log,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum LogFilter {
    #[default]
    All,
    Errors,
    Warnings,
    Info,
}

impl LogFilter {
    fn matches(self, severity: Severity) -> bool {
        matches!(
            (self, severity),
            (Self::All, _) | (Self::Errors, Severity::Error) | (Self::Warnings, Severity::Warning) | (Self::Info, Severity::Info)
        )
    }
}

struct Toast {
    message: String,
    error: bool,
    at: Instant,
}

#[derive(Clone)]
struct FileEntry {
    path: PathBuf,
    name: String,
}

#[derive(Default, Clone)]
struct FileTree {
    dirs: BTreeMap<String, FileTree>,
    files: Vec<FileEntry>,
}

impl FileTree {
    fn build(project: &Project) -> Self {
        let mut root = Self::default();
        let output_pdf = project.main().with_extension("pdf");
        for file in project.files() {
            if file.path == output_pdf {
                continue;
            }
            let mut node = &mut root;
            let parts: Vec<&str> = file.relative.split('/').collect();
            for part in &parts[..parts.len().saturating_sub(1)] {
                node = node.dirs.entry((*part).to_string()).or_default();
            }
            let name = parts.last().copied().unwrap_or(&file.relative).to_string();
            node.files.push(FileEntry { path: file.path.clone(), name });
        }
        root
    }
}

#[derive(Clone, serde::Deserialize)]
struct HistoryEntry {
    id: String,
    created: u64,
    files: usize,
    #[serde(default)]
    label: Option<String>,
}

#[derive(Clone, serde::Deserialize)]
struct DoiPreview {
    doi: String,
    url: String,
    key: String,
    title: String,
    entry: String,
}

#[derive(Clone)]
struct BibEditState {
    key: String,
    entry_type: String,
    title: String,
    author: String,
    year: String,
    venue: String,
    error: Option<String>,
    focus: bool,
}

#[derive(Clone, serde::Deserialize)]
struct SpellIssue {
    word: String,
    line: u32,
    column: u32,
    start: usize,
    end: usize,
    suggestions: Vec<String>,
}

#[derive(Clone, serde::Deserialize)]
struct OutlineEntry {
    file: PathBuf,
    relative: String,
    line: u32,
    level: u8,
    title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Dashboard,
    Editor,
    /// The component gallery (`--gallery`), a developer view.
    Gallery,
}

/// What the Compile button's menu can set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BuildPick {
    AutoCompile,
    Draft,
    HaltOnError,
    Engine(Option<Engine>),
    Settings,
}

/// The editor view, remembered between runs (`ui.json`, `"editor_view"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum EditorMode {
    #[default]
    Source,
    /// Overleaf's Visual: the source edited in place, lines away from the caret drawn formatted.
    Visual,
}

#[derive(Clone)]
enum Release {
    Open { root: PathBuf, main: Option<PathBuf> },
    NewProject(PathBuf, TemplateKind),
    CloseTab(usize),
    Dashboard,
    Quit,
}

/// Whether the previewed PDF still matches the sources that produced it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PdfFreshness {
    #[default]
    Unknown,
    UpToDate,
    Outdated,
    /// Found on disk without provenance from this session.
    Unverified,
}

#[derive(Clone)]
enum Confirmation {
    Release(Release),
    RecoverDrafts,
    RestoreHistory(String),
    BuildDirty,
    BuildTrust { save: bool },
    ExportStalePdf,
    RenameCitation { from: String, to: String, files: String, total: usize },
    ReplaceInProject { query: String, replacement: String, regex: bool, files: String, total: usize },
    PreviewTemplate(TemplateKind),
}

struct Pending {
    confirmation: Confirmation,
    previous_focus: Option<Id>,
    focus_cancel: bool,
}

pub struct TypesetCraftApp {
    session: Session,
    screen: Screen,
    dashboard: dashboard::DashboardState,
    store: Option<ProjectStore>,
    store_error: Option<String>,
    pending: Option<Pending>,
    restore_focus: Option<Id>,
    recovery_deadline: Option<Instant>,
    recovery_error: Option<String>,
    quit_approved: bool,
    build_trusted: bool,
    /// Opt-in: the next build uses the experimental retex backend instead of the external one.
    build_retex: bool,
    pdf: PdfPane,
    tree: Option<FileTree>,
    show_left: bool,
    editor_mode: EditorMode,
    perf: perf::PerfHud,
    palette: palette::Palette,
    gallery: gallery::Gallery,
    highlight_cache: highlight::Cache,
    /// Line starts of the open file, so a frame does not rescan it.
    text_index: text_index::TextIndex,
    /// The P2b spike editor, when started with `--line-editor`.
    line_editor: Option<line_editor::LineEditor>,
    /// The editor of Visual mode (always the line editor).
    visual_editor: line_editor::LineEditor,
    /// Pictures for Visual's folded formulas and figures.
    visual_assets: visual_assets::Assets,
    /// The document revision and the hash of the macros Visual's formulas were last keyed by.
    visual_math_key: Option<(u64, u64)>,
    preferred_engine: Option<Engine>,
    saved_settings: settings::UiSettings,
    side_tab: SideTab,
    right_tab: RightTab,
    log_filter: LogFilter,
    /// The raw log's search text.
    log_query: String,
    log_raw: bool,
    build_on_save: bool,
    line_wrap: bool,
    show_breadcrumbs: bool,
    equation_preview: bool,
    math_preview: math_preview::MathPreview,
    /// The Equation designer's own preview, kept apart from the cursor card's state.
    equation_designer_preview: math_preview::MathPreview,
    /// First-page textures for templates previewed in this session; the content is baked in.
    template_previews: HashMap<TemplateKind, egui::TextureHandle>,
    /// Comment anchors follow manual typing after it settles, not just structured transactions.
    comments_revision: u64,
    comments_due: Option<Instant>,
    /// The token under the mouse, after it rests there, and the citation/label text for it.
    hover_key: Option<(PathBuf, usize)>,
    hover_since: Option<Instant>,
    hover_semantic: Option<String>,
    pane_layout: PaneLayout,
    /// Full-window PDF presentation; Escape returns to the previous layout.
    presenting: bool,
    /// Presenter notes for the frame mapped to the visible PDF page, when available.
    slide_notes: Option<String>,
    presenting_return: Option<(PaneLayout, RightTab)>,
    editor_font_size: f32,
    halt_on_error: bool,
    draft_mode: bool,
    settings_dialog: Option<dialogs::Preferences>,
    settings_focus: bool,
    engine_choice: Option<Engine>,
    editor_goto: Option<(PathBuf, u32)>,
    cursor: (u32, u32),
    toast: Option<Toast>,
    about_open: bool,
    shortcuts_open: bool,
    /// Install compilers, while open (and while an install runs).
    setup: Option<setup_view::SetupState>,
    dialogs: craft_ui::dialog::DialogHost,
    loaded_pdf: Option<PathBuf>,
    pdf_freshness: PdfFreshness,
    pdf_session_built: bool,
    pdf_fingerprint: Option<String>,
    /// Sources as they were when the running build started; success compares against this.
    pdf_build_fingerprint: Option<String>,
    pdf_freshness_revision: u64,
    pdf_freshness_checked: Option<Instant>,
    pdf_freshness_due: Option<Instant>,
    bib_search: String,
    /// 0 key, 1 year (newest first), 2 title.
    bib_sort: u8,
    /// Citation counts per key in the open buffers, refreshed at most once a second.
    bib_usage: HashMap<String, u64>,
    bib_usage_revision: Option<u64>,
    bib_usage_at: Option<Instant>,
    cite_open: bool,
    cite_query: String,
    cursor_char: usize,
    editor_cursor: Option<(PathBuf, usize)>,
    suggestions: completion::Suggestions,
    search: search::Search,
    project_search: project_search::ProjectSearch,
    diagnostic_help: Option<DiagnosticHelp>,
    diagnostic_focus: bool,
    diagnostic_ai: AiState,
    selection: Option<(PathBuf, usize, usize)>,
    rewrite: Option<RewriteSession>,
    rewrite_focus: bool,
    ai_settings: Option<AiSettings>,
    autosave: bool,
    autosave_revision: u64,
    autosave_deadline: Option<Instant>,
    file_action: Option<FileActionState>,
    template_open: bool,
    template_focus: bool,
    new_project_draft: Option<project_flow::NewProject>,
    main_reset_pending: Option<PathBuf>,
    workspace_dir: Option<PathBuf>,
    workspace_tabs: std::collections::HashMap<PathBuf, workspace::Tab>,
    workspace_saved: Option<workspace::Snapshot>,
    workspace_checked: Option<Instant>,
    workspace_scroll_pending: Option<(PathBuf, [f32; 2])>,
    workspace_panels: [f32; 2],
    workspace_panels_pending: [bool; 2],
    workspace_defaults: Option<(PaneLayout, EditorMode, bool)>,
    workspace_recovery_active: Option<PathBuf>,
    /// A workspace snapshot was applied and its caret waits for the recovery prompt's answer.
    workspace_restore_pending: bool,
    /// Draft navigation survives Later while the disk workspace continues to checkpoint.
    recovery_tabs: std::collections::HashMap<PathBuf, workspace::Tab>,
    /// Restored drafts wait for an explicit Save; autosave must not publish them.
    recovery_autosave: std::collections::HashSet<PathBuf>,
    /// The last failed save and when it was reported, so a hidden toast is reported later.
    workspace_error: Option<(String, Instant)>,
    /// Background poll for source files changed outside the app; bounded, not per frame.
    external_check_due: Option<Instant>,
    /// Dirty files whose disk change was already announced, so one change is one toast.
    external_notified: std::collections::HashSet<PathBuf>,
    /// Recent input, so the one settle checkpoint is scheduled without an idle wake loop.
    workspace_active: Option<Instant>,
    /// An unreadable snapshot is preserved by not writing over it this session.
    workspace_write_blocked: bool,
    workspace_pdf_pending: Option<usize>,
    symbol_open: bool,
    symbol_focus: bool,
    word_count: u64,
    word_count_revision: Option<u64>,
    /// A revision waiting to be counted, and since when.
    word_count_pending: Option<(u64, std::time::Instant)>,
    /// The file the count belongs to; another file is counted at once.
    word_count_file: Option<PathBuf>,
    outline: Vec<OutlineEntry>,
    outline_revision: Option<u64>,
    outline_due: Option<Instant>,
    history_view: Option<history_view::HistoryView>,
    spell_open: bool,
    spell_focus: bool,
    spell_issues: Vec<SpellIssue>,
    spell_languages: Vec<String>,
    spell_default: Option<String>,
    spell_language: Option<String>,
    spell_path: Option<PathBuf>,
    spell_revision: Option<u64>,
    doi_open: bool,
    doi_focus: bool,
    doi_input: String,
    doi_url: Option<String>,
    doi_error: Option<String>,
    doi_preview: Option<DoiPreview>,
    zotero_open: bool,
    zotero_focus: bool,
    zotero_items: Vec<DoiPreview>,
    zotero_error: Option<String>,
    /// The Crossref request running on a worker thread, if any.
    doi_fetch: Option<bibliography::BibFetch>,
    /// The Zotero request running on a worker thread, if any.
    zotero_fetch: Option<bibliography::BibFetch>,
    bib_import_open: bool,
    bib_import_focus: bool,
    bib_import_items: Vec<DoiPreview>,
    bib_import_error: Option<String>,
    bib_edit: Option<BibEditState>,
    editor_id: Option<(PathBuf, Id)>,
}

/// Installs the craft-ui runtime, fonts, style tokens and window hooks once, before the first pass.
fn install_craft_runtime(ctx: &egui::Context) {
    let spec = craft_ui::runtime::InstallSpec::new(craft_host::target::ShellInfo::default(), Arc::new(craft_window::system::SystemWindows))
        .app_id("ai.storyteller.typesetcraft");
    if let Err(error) = craft_ui::install(ctx, spec) {
        eprintln!("craft-ui runtime was not installed: {error}");
    }
}

impl TypesetCraftApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let directory = library_directory();
        let loaded = directory.as_deref().map(settings::load).unwrap_or_default();
        install_craft_runtime(&cc.egui_ctx);
        i18n::use_system_language();
        if let Some(language) = &loaded.language {
            i18n::set_language(language);
        }
        cc.egui_ctx.set_theme(loaded.theme.preference());
        theme::install(&cc.egui_ctx);
        fonts::install(&cc.egui_ctx);
        let mut app = Self::empty();
        app.workspace_dir = directory.as_ref().map(|dir| dir.join("workspaces"));
        if let Some(dir) = &app.workspace_dir {
            workspace::prune(dir, 128);
        }
        app.show_left = loaded.show_left;
        app.build_on_save = loaded.build_on_save;
        app.line_wrap = loaded.line_wrap;
        app.pane_layout = loaded.pane_layout;
        app.editor_mode = loaded.editor_view;
        app.show_breadcrumbs = loaded.breadcrumbs;
        app.equation_preview = loaded.equation_preview;
        app.autosave = loaded.autosave;
        app.editor_font_size = loaded.editor_font_size.clamp(10.0, 22.0);
        app.halt_on_error = loaded.halt_on_error;
        app.draft_mode = loaded.draft_mode;
        app.preferred_engine = loaded.engine;
        app.saved_settings = loaded;
        if let Some(directory) = recovery_directory() {
            app.session = Session::with_recovery(directory);
        } else {
            app.recovery_error = Some("No user state directory is available. Unsaved changes cannot be backed up.".into());
        }
        match library_directory() {
            Some(base) => match ProjectStore::open(base) {
                Ok(store) => app.store = Some(store),
                Err(error) => app.store_error = Some(format!("Could not open the project library: {error}")),
            },
            None => app.store_error = Some("No user state directory is available. The project library cannot be opened.".into()),
        }
        app.session.set_build_options(app.build_options());
        app.screen = Screen::Dashboard;
        app.dashboard.enter();
        app.load_initial(&cc.egui_ctx);
        app
    }

    fn empty() -> Self {
        // Idempotent; also covers headless tests that build the app without a creation context.
        icons::install();
        Self {
            session: Session::new(),
            screen: Screen::Editor,
            dashboard: dashboard::DashboardState::default(),
            store: None,
            store_error: None,
            pending: None,
            restore_focus: None,
            recovery_deadline: None,
            recovery_error: None,
            quit_approved: false,
            build_trusted: false,
            build_retex: false,
            pdf: PdfPane::new(),
            tree: None,
            show_left: true,
            editor_mode: EditorMode::Source,
            preferred_engine: None,
            saved_settings: settings::UiSettings::default(),
            side_tab: SideTab::Files,
            right_tab: RightTab::Preview,
            log_filter: LogFilter::All,
            log_query: String::new(),
            log_raw: false,
            build_on_save: false,
            line_wrap: true,
            show_breadcrumbs: true,
            equation_preview: true,
            math_preview: math_preview::MathPreview::default(),
            equation_designer_preview: math_preview::MathPreview::default(),
            template_previews: HashMap::new(),
            comments_revision: 0,
            comments_due: None,
            hover_key: None,
            hover_since: None,
            hover_semantic: None,
            pane_layout: PaneLayout::Split,
            presenting: false,
            slide_notes: None,
            presenting_return: None,
            editor_font_size: 13.0,
            halt_on_error: false,
            draft_mode: false,
            settings_dialog: None,
            settings_focus: false,
            engine_choice: None,
            editor_goto: None,
            cursor: (1, 1),
            toast: None,
            about_open: false,
            shortcuts_open: false,
            setup: None,
            dialogs: craft_ui::dialog::DialogHost::new(),
            loaded_pdf: None,
            pdf_freshness: PdfFreshness::Unknown,
            pdf_session_built: false,
            pdf_fingerprint: None,
            pdf_build_fingerprint: None,
            pdf_freshness_revision: 0,
            pdf_freshness_checked: None,
            pdf_freshness_due: None,
            bib_search: String::new(),
            bib_sort: 0,
            bib_usage: HashMap::new(),
            bib_usage_revision: None,
            bib_usage_at: None,
            cite_open: false,
            cite_query: String::new(),
            cursor_char: 0,
            editor_cursor: None,
            suggestions: completion::Suggestions::default(),
            search: search::Search::default(),
            project_search: project_search::ProjectSearch::default(),
            diagnostic_help: None,
            diagnostic_focus: false,
            diagnostic_ai: AiState::Idle,
            selection: None,
            rewrite: None,
            rewrite_focus: false,
            ai_settings: None,
            autosave: true,
            autosave_revision: 0,
            autosave_deadline: None,
            file_action: None,
            template_open: false,
            template_focus: false,
            new_project_draft: None,
            main_reset_pending: None,
            workspace_dir: None,
            workspace_tabs: Default::default(),
            workspace_saved: None,
            workspace_checked: None,
            workspace_scroll_pending: None,
            workspace_panels: workspace::default_panels(),
            workspace_panels_pending: [true; 2],
            workspace_defaults: None,
            workspace_recovery_active: None,
            workspace_restore_pending: false,
            recovery_tabs: Default::default(),
            recovery_autosave: Default::default(),
            workspace_error: None,
            external_check_due: None,
            external_notified: std::collections::HashSet::new(),
            workspace_active: None,
            workspace_write_blocked: false,
            workspace_pdf_pending: None,
            symbol_open: false,
            symbol_focus: false,
            word_count: 0,
            word_count_revision: None,
            word_count_pending: None,
            word_count_file: None,
            outline: Vec::new(),
            outline_revision: None,
            outline_due: None,
            history_view: None,
            spell_open: false,
            spell_focus: false,
            spell_issues: Vec::new(),
            spell_languages: Vec::new(),
            spell_default: None,
            spell_language: None,
            spell_path: None,
            spell_revision: None,
            doi_open: false,
            doi_focus: false,
            doi_input: String::new(),
            doi_url: None,
            doi_error: None,
            doi_preview: None,
            zotero_open: false,
            zotero_focus: false,
            zotero_items: Vec::new(),
            zotero_error: None,
            doi_fetch: None,
            zotero_fetch: None,
            bib_import_open: false,
            bib_import_focus: false,
            bib_import_items: Vec::new(),
            bib_import_error: None,
            bib_edit: None,
            editor_id: None,
            perf: perf::PerfHud::default(),
            palette: palette::Palette::default(),
            gallery: gallery::Gallery::default(),
            highlight_cache: highlight::Cache::default(),
            text_index: text_index::TextIndex::default(),
            line_editor: None,
            visual_editor: line_editor::LineEditor::default(),
            visual_assets: visual_assets::Assets::default(),
            visual_math_key: None,
        }
    }

    fn load_initial(&mut self, ctx: &egui::Context) {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let build_on_start = args.iter().any(|arg| arg == "--build");
        let show_bibliography = args.iter().any(|arg| arg == "--bibliography");
        if show_bibliography {
            self.side_tab = SideTab::Bibliography;
        }
        if args.iter().any(|arg| arg == "--search") {
            self.side_tab = SideTab::Search;
        }
        // `--line-editor` swaps `TextEdit` for the P2b spike editor (or TYPESETCRAFT_LINE_EDITOR=1).
        if args.iter().any(|arg| arg == "--line-editor") || std::env::var_os("TYPESETCRAFT_LINE_EDITOR").is_some() {
            self.line_editor = Some(line_editor::LineEditor::default());
        }
        // `--gallery` shows every kit component, for design review and screenshots.
        if args.iter().any(|arg| arg == "--gallery") {
            self.screen = Screen::Gallery;
            return;
        }
        // `--settings[=tab]` opens the Settings dialog at start, for screenshots and UI checks.
        if let Some(arg) = args.iter().find(|arg| arg.starts_with("--settings")) {
            let tab = match arg.strip_prefix("--settings=") {
                Some("spelling") => dialogs::SettingsTab::Spelling,
                Some("compiler") => dialogs::SettingsTab::Compiler,
                Some("appearance") => dialogs::SettingsTab::Appearance,
                Some("ai") => dialogs::SettingsTab::Ai,
                _ => dialogs::SettingsTab::Editor,
            };
            self.open_settings(ctx, tab);
        }
        // `--about` opens the About dialog at start, for screenshots of the logo.
        if args.iter().any(|arg| arg == "--about") {
            self.about_open = true;
        }
        if args.iter().any(|arg| arg == "--sample") {
            if let Some(path) = sample_dir() {
                self.request_release(ctx, Release::Open { root: path, main: None });
                if build_on_start && self.session.project().is_some() && self.session.pending_recovery_count() == 0 {
                    self.build(ctx);
                }
                // `--palette` opens the command palette at start, for screenshots.
                if args.iter().any(|arg| arg == "--palette") {
                    self.palette.open();
                }
                // `--history` opens the History view at start, for screenshots and UI checks.
                if args.iter().any(|arg| arg == "--history") && self.session.project().is_some() {
                    self.open_history();
                }
                // `--visual` starts in Visual mode, for screenshots (`--reading` is the old name).
                if args.iter().any(|arg| arg == "--visual" || arg == "--reading") {
                    self.editor_mode = EditorMode::Visual;
                }
            } else {
                self.notify_error(i18n::t("Sample project not found"));
            }
            return;
        }
        if let Some(path) = args.iter().find(|arg| !arg.starts_with('-')) {
            self.open_path(ctx, PathBuf::from(path));
            if build_on_start && self.session.project().is_some() && self.session.pending_recovery_count() == 0 {
                self.build(ctx);
            }
            if args.iter().any(|arg| arg == "--visual") {
                self.editor_mode = EditorMode::Visual;
            }
        }
    }

    fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        if path.is_file() && self.session.project().is_some_and(|project| path.canonicalize().is_ok_and(|path| project.contains(&path))) {
            self.open_file(path);
        } else if path.is_dir() {
            self.request_release(ctx, Release::Open { root: path, main: None });
        } else if matches!(FileKind::from_path(&path), FileKind::Tex | FileKind::Typst) {
            let root = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
            let main = path.file_name().map(PathBuf::from);
            self.request_release(ctx, Release::Open { root, main });
        } else {
            self.open_file(path);
        }
    }

    fn checkpoint_workspace(&mut self, force: bool) {
        // The editor still shows disk text until the recovery prompt is answered; capturing it
        // would overwrite the snapshot's caret and scroll.
        if self.workspace_restore_pending || self.workspace_write_blocked {
            return;
        }
        if !force && self.workspace_checked.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
            return;
        }
        self.workspace_checked = Some(Instant::now());
        let (Some(dir), Some(project)) = (self.workspace_dir.as_ref(), self.session.project()) else { return };
        let active = self.session.active_document();
        // Closed tabs can still have pending drafts; keep their saved positions too.
        let mut drafts: Vec<workspace::Tab> = self
            .recovery_tabs
            .iter()
            .filter(|(path, _)| self.session.has_pending_draft(path))
            .filter_map(|(path, tab)| {
                let mut tab = tab.clone();
                tab.path = PathBuf::from(self.session.project()?.relative(path));
                Some(tab)
            })
            .collect();
        drafts.sort_by(|a, b| a.path.cmp(&b.path));
        drafts.truncate(64);
        let snapshot = workspace::Snapshot {
            version: 2,
            identity: workspace::identity_of(project.root()),
            root: project.root().to_path_buf(),
            main: PathBuf::from(project.main_relative()),
            tabs: self
                .session
                .documents()
                .iter()
                .enumerate()
                .filter(|(index, doc)| {
                    *index < if self.session.active_index().is_some_and(|active| active >= 64) { 63 } else { 64 }
                        || active.is_some_and(|active| doc.path == active.path)
                })
                .take(64)
                .map(|(_, doc)| {
                    let mut tab = self.workspace_tabs.get(&doc.path).cloned().unwrap_or_default();
                    tab.path = PathBuf::from(&doc.relative);
                    if active.is_some_and(|active| doc.path == active.path) {
                        tab.caret = self.cursor_char;
                    }
                    tab
                })
                .collect(),
            drafts,
            active: active.map(|active| PathBuf::from(&active.relative)).unwrap_or_default(),
            layout: self.pane_layout,
            view: self.editor_mode,
            show_left: self.show_left,
            panels: self.workspace_panels,
            pdf: {
                let mut view = self.pdf.workspace_view();
                view.0 = self.workspace_pdf_pending.unwrap_or(view.0);
                view
            },
        };
        if self.workspace_saved.as_ref() == Some(&snapshot) {
            return;
        }
        match workspace::save(dir, &snapshot) {
            Ok(()) => {
                self.workspace_saved = Some(snapshot);
                self.workspace_error = None;
            }
            Err(error) => {
                // A read-only or full state folder keeps failing; retry silently instead of
                // re-arming the same toast every checkpoint.
                let message = error.to_string();
                let recent = self.workspace_error.as_ref().is_some_and(|(seen, at)| seen == &message && at.elapsed() < Duration::from_secs(60));
                if !recent {
                    self.notify_error(i18n::tf("Could not save workspace: {error}", &[("error", &message)]));
                    self.workspace_error = Some((message, Instant::now()));
                }
            }
        }
    }

    fn restore_workspace(&mut self) {
        self.workspace_tabs.clear();
        self.recovery_tabs.clear();
        self.recovery_autosave.clear();
        self.workspace_saved = None;
        self.workspace_scroll_pending = None;
        self.workspace_pdf_pending = None;
        self.workspace_recovery_active = None;
        self.workspace_restore_pending = false;
        self.workspace_write_blocked = false;
        self.workspace_checked = None;
        self.pdf.restore_workspace_view((1, 1.0, true));
        let defaults =
            *self.workspace_defaults.get_or_insert((self.saved_settings.pane_layout, self.saved_settings.editor_view, self.saved_settings.show_left));
        self.pane_layout = defaults.0;
        self.editor_mode = defaults.1;
        self.show_left = defaults.2;
        self.workspace_panels = workspace::default_panels();
        self.workspace_panels_pending = [true; 2];
        let (Some(dir), Some(project)) = (self.workspace_dir.as_ref(), self.session.project()) else { return };
        let root = project.root().to_path_buf();
        let main = PathBuf::from(project.main_relative());
        let snapshot = match workspace::load_checked(dir, &root, &main) {
            workspace::Loaded::Missing => return,
            workspace::Loaded::Unreadable => {
                // Keep the good bytes: no checkpoint may replace them until the next open retries.
                self.workspace_write_blocked = true;
                self.notify_error(i18n::t("The saved workspace could not be read; the old file was kept."));
                return;
            }
            workspace::Loaded::Invalid => {
                self.notify_error(i18n::t("The saved workspace could not be read; the old file was kept."));
                return;
            }
            workspace::Loaded::Snapshot(snapshot) => snapshot,
        };
        if let Err(error) = self.session.execute("file.close_all", &serde_json::json!({ "discard": true })) {
            // Keep the freshly opened main rather than mixing it with the saved tabs.
            self.notify_error(error.to_string());
            return;
        }
        let mut skipped = 0;
        for tab in &snapshot.tabs {
            let path = root.join(&tab.path);
            let Ok(path) = path.canonicalize() else {
                skipped += 1;
                continue;
            };
            if path.starts_with(&root) && path.is_file() && self.session.open_file(&path).is_ok() {
                self.workspace_tabs.insert(path, tab.clone());
            } else {
                skipped += 1;
            }
        }
        if skipped > 0 {
            self.notify(i18n::tf("Skipped {count} saved tab(s) that could not be opened", &[("count", &skipped.to_string())]));
        }
        if !snapshot.tabs.is_empty() && self.session.documents().is_empty() {
            // Every saved tab is gone; keep the project usable instead of the welcome screen.
            let _ = self.session.open_file(root.join(&main));
        }
        let target = root.join(&snapshot.active).canonicalize().ok();
        // Documents use canonical paths; keep the saved active comparable to them.
        self.workspace_recovery_active = Some(target.clone().unwrap_or_else(|| root.join(&snapshot.active)));
        // The prompt's answer decides whether the saved caret applies to a draft or to disk text.
        self.workspace_restore_pending = self.session.pending_recovery_count() > 0;
        for tab in &snapshot.tabs {
            self.workspace_tabs.entry(root.join(&tab.path)).or_insert_with(|| tab.clone());
        }
        // Older snapshots kept draft positions in `tabs`; newer ones keep them apart so Later
        // can checkpoint the disk view without losing the draft's caret.
        let drafts = if snapshot.drafts.is_empty() { &snapshot.tabs } else { &snapshot.drafts };
        for tab in drafts {
            if let Ok(path) = root.join(&tab.path).canonicalize()
                && self.session.has_pending_draft(&path)
            {
                self.recovery_tabs.insert(path, tab.clone());
            }
        }
        if let Some(index) = self.session.documents().iter().position(|doc| Some(&doc.path) == target.as_ref()) {
            self.set_active_document(index);
        } else {
            // The saved active tab could not reopen; keep the current tab's saved caret/scroll.
            self.activate_document();
        }
        self.workspace_panels = snapshot.panels;
        self.workspace_panels_pending = [true; 2];
        self.pane_layout = snapshot.layout;
        self.editor_mode = snapshot.view;
        self.show_left = snapshot.show_left;
        self.workspace_pdf_pending = Some(snapshot.pdf.0);
        self.pdf.restore_workspace_view(snapshot.pdf);
    }

    fn open_main_selector(&mut self) {
        let Some(project) = self.session.project() else { return };
        let current = project.main_relative().to_owned();
        let configured = project.config().main.as_deref().is_some_and(|main| project.main_relative() == main);
        let root = project.root().to_path_buf();
        let remembered = self
            .store
            .as_ref()
            .and_then(|store| store.list().iter().find(|record| record.root == root))
            .and_then(|record| record.main.as_ref())
            // A stale override is ignored on open, so the label must ignore it too.
            .filter(|main| {
                root.join(main).canonicalize().ok().is_some_and(|path| {
                    path.is_file() && path.starts_with(&root) && matches!(FileKind::from_path(&path), FileKind::Tex | FileKind::Typst)
                })
            });
        let source = if remembered.is_some() {
            i18n::t("Explicit or remembered override")
        } else if configured {
            i18n::t("Project configuration")
        } else {
            i18n::t("Automatic detection")
        };
        let candidates = match typesetcraft_project::source_files(&root) {
            Ok(files) => files.into_iter().map(|file| PathBuf::from(file.relative)).collect(),
            Err(error) => {
                self.notify_error(error.to_string());
                return;
            }
        };
        self.dialogs.open(dialogs::AppDialog::MainSelector {
            root,
            candidates,
            current,
            source: source.to_owned(),
            query: String::new(),
            focus: true,
        });
    }

    fn refresh_project_scan(&mut self) {
        let error = self.session.refresh_project().err();
        // The rescan can succeed even when the config reload fails; the tree must still follow it.
        self.tree = self.session.project().map(FileTree::build);
        if let Some(root) = self.session.project().map(|project| project.root().to_path_buf())
            && let Some(store) = self.store.as_mut()
        {
            let _ = store.upsert(&root, None).map(|record| record.id.clone()).and_then(|_| store.save());
        }
        if let Some(error) = error {
            self.notify_error(error.to_string());
        }
    }

    fn return_to_editor(&mut self) {
        let Some(main) = self.session.project().map(|project| project.main().to_path_buf()) else { return };
        self.refresh_project_scan();
        if self.session.documents().is_empty() {
            match self.session.open_file(&main) {
                Ok(_) => self.activate_document(),
                Err(error) => self.notify_error(error.to_string()),
            }
        }
        self.screen = Screen::Editor;
    }

    fn resume_project(&mut self, root: &Path, main: Option<&Path>) -> bool {
        let Some(active) = self.session.project() else { return false };
        let Ok(root) = root.canonicalize() else { return false };
        if root != active.root() {
            return false;
        }
        let remembered = self
            .store
            .as_ref()
            .and_then(|store| store.list().iter().find(|record| record.root == root))
            .and_then(|record| record.main.as_deref())
            .filter(|main| Project::open_with_main(&root, Some(main)).is_ok());
        let chosen = main.or(remembered);
        let target = match Project::open_with_main(&root, chosen) {
            Ok(project) => project,
            // A source added outside made detection ambiguous; the open project keeps its main.
            Err(typesetcraft_project::ProjectError::AmbiguousMain(_)) if chosen.is_none() => {
                let Ok(project) = Project::open_with_main(&root, Some(active.main())) else { return false };
                project
            }
            Err(_) => return false,
        };
        if target.main() != active.main() {
            return false;
        }
        if self.session.documents().is_empty() && main.is_none() && self.main_reset_pending.is_none() {
            // With every tab closed resume would land on the welcome screen; open the main tab.
            // An explicit main or a reset still takes the normal path below.
            if self.session.open_file(target.main()).is_err() {
                return false;
            }
            self.refresh_project_scan();
            self.activate_document();
            self.screen = Screen::Editor;
            return true;
        }
        if let Some(main) = main.and_then(|main| root.join(main).canonicalize().ok()) {
            // File → Open on the main document must still bring its tab forward.
            match self.session.documents().iter().position(|document| document.path == main) {
                Some(index) => self.set_active_document(index),
                None => {
                    if self.session.open_file(&main).is_ok() {
                        self.activate_document();
                    }
                }
            }
        }
        if self.main_reset_pending.as_ref() == Some(&root) {
            if let Some(store) = self.store.as_mut() {
                let id = store.list().iter().find(|record| record.root == root).map(|record| record.id.clone());
                if let Some(id) = id
                    && let Err(error) = store.clear_main(&id).and_then(|_| store.save())
                {
                    self.notify_error(error.to_string());
                }
            }
            self.main_reset_pending = None;
        } else if main.is_some()
            && let Some(store) = self.store.as_mut()
        {
            let selected = PathBuf::from(target.main_relative());
            let result = store.upsert(&root, None).map(|record| record.id.clone()).and_then(|id| {
                store.set_main(&id, selected)?;
                store.save()
            });
            if let Err(error) = result {
                self.notify_error(i18n::tf("Could not update the project library: {error}", &[("error", &error.to_string())]));
            }
        }
        // Same-root resume still refreshes files and config changed outside the app.
        self.refresh_project_scan();
        self.screen = Screen::Editor;
        true
    }

    fn open_project(&mut self, path: PathBuf, main: Option<PathBuf>, discard: bool) -> bool {
        let explicit_main = main.clone();
        let main = main.or_else(|| {
            let root = path.canonicalize().ok()?;
            let remembered = self.store.as_ref()?.list().iter().find(|record| record.root == root)?.main.clone()?;
            // Stale overrides must not prevent normal project detection/configuration.
            let resolved = root.join(&remembered).canonicalize().ok()?;
            (resolved.is_file() && resolved.starts_with(&root) && matches!(FileKind::from_path(&resolved), FileKind::Tex | FileKind::Typst))
                .then_some(remembered)
        });
        let Some(path) = path.to_str() else {
            self.main_reset_pending = None;
            self.notify_error(i18n::t("Project path is not valid UTF-8"));
            return false;
        };
        let main = match main.as_deref() {
            Some(main) => match main.to_str() {
                Some(main) => Some(main),
                None => {
                    self.main_reset_pending = None;
                    self.notify_error(i18n::t("Main file path is not valid UTF-8"));
                    return false;
                }
            },
            None => None,
        };
        let mut params = serde_json::json!({ "path": path, "discard": discard });
        if let Some(main) = main {
            params["main"] = serde_json::json!(main);
        }
        self.checkpoint_workspace(true);
        match self.session.execute("project.open", &params) {
            Ok(_) => {
                self.recovery_deadline = None;
                if recovery_directory().is_some() {
                    self.recovery_error = None;
                }
                self.build_trusted = false;
                self.engine_choice = self.preferred_engine;
                self.session.set_engine(self.preferred_engine);
                self.tree = self.session.project().map(FileTree::build);
                self.cursor = (1, 1);
                self.cursor_char = 0;
                self.editor_goto = None;
                self.editor_cursor = None;
                self.suggestions = completion::Suggestions::default();
                self.search = search::Search::default();
                self.project_search = project_search::ProjectSearch::default();
                self.diagnostic_help = None;
                self.diagnostic_ai = AiState::Idle;
                self.selection = None;
                self.rewrite = None;
                self.ai_settings = None;
                self.autosave_revision = self.session.revision();
                self.autosave_deadline = None;
                self.file_action = None;
                self.template_open = false;
                self.symbol_open = false;
                self.word_count_revision = None;
                self.outline.clear();
                self.outline_revision = None;
                self.history_view = None;
                self.editor_id = None;
                self.cite_open = false;
                if self.is_typst() && self.side_tab == SideTab::Bibliography {
                    self.side_tab = SideTab::Files;
                }
                self.pdf.clear();
                self.loaded_pdf = None;
                self.pdf_build_fingerprint = None;
                self.load_pdf();
                if let Some(project) = self.session.project() {
                    let warnings = project.warnings().len();
                    self.notify(i18n::tf("Opened {file}", &[("file", &project.main_relative().to_string())]));
                    if warnings > 0 {
                        self.notify_error(i18n::tf("{count} project warning(s); see the project panel", &[("count", &warnings.to_string())]));
                    }
                }
                self.screen = Screen::Editor;
                let mut library_error = None;
                if let Some(store) = self.store.as_mut()
                    && let Some(root) = self.session.project().map(|project| project.root().to_path_buf())
                {
                    let selected_main =
                        explicit_main.as_ref().and_then(|_| self.session.project().map(|project| PathBuf::from(project.main_relative())));
                    let result = store.upsert(&root, None).map(|record| record.id.clone()).and_then(|id| {
                        if self.main_reset_pending.as_ref() == Some(&root) {
                            store.clear_main(&id)?;
                        } else if let Some(main) = selected_main {
                            store.set_main(&id, main)?;
                        }
                        store.save()
                    });
                    if let Err(error) = result {
                        library_error = Some(error.to_string());
                    }
                }
                self.main_reset_pending = None;
                self.workspace_pdf_pending = None;
                self.restore_workspace();
                if let Some(error) = library_error {
                    self.notify_error(i18n::tf("Could not update the project library: {error}", &[("error", &error.to_string())]));
                }
                if let Some(path) = self.session.recovery_warning_path().map(|path| path.display().to_string()) {
                    self.notify_error(i18n::tf("Invalid recovery snapshot preserved at {path}. Opened files from disk.", &[("path", &path)]));
                }
                true
            }
            Err(error) => {
                self.main_reset_pending = None;
                self.notify_error(error.to_string());
                false
            }
        }
    }

    fn open_file(&mut self, path: PathBuf) {
        let params = serde_json::json!({ "path": path.to_string_lossy() });
        match self.session.execute("file.open", &params) {
            Ok(_) => {
                self.screen = Screen::Editor;
                self.activate_document();
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    fn finish_workspace_recovery(&mut self) {
        self.workspace_restore_pending = false;
        if self.session.pending_recovery_count() == 0 {
            self.workspace_tabs.extend(self.recovery_tabs.drain());
        }
        if let Some(path) = self.workspace_recovery_active.take()
            && let Some(index) = self.session.documents().iter().position(|doc| doc.path == path)
        {
            self.set_active_document(index);
        } else {
            self.activate_document();
        }
    }

    fn activate_document(&mut self) {
        self.cursor = (1, 1);
        self.cursor_char = 0;
        self.editor_cursor = None;
        self.editor_goto = None;
        if let Some(document) = self.session.active_document() {
            self.text_index.update(&document.text);
            if let Some(tab) = self.workspace_tabs.get(&document.path) {
                let caret = tab.caret.min(document.text.chars().count());
                self.editor_cursor = Some((document.path.clone(), caret));
                self.cursor_char = caret;
                self.workspace_scroll_pending = Some((document.path.clone(), tab.scroll));
            }
        }
    }

    fn set_active_document(&mut self, index: usize) {
        self.session.set_active(index);
        self.activate_document();
    }

    fn open_file_at(&mut self, path: &Path, line: u32) {
        let params = serde_json::json!({ "path": path.to_string_lossy() });
        match self.session.execute("file.open", &params) {
            Ok(_) => {
                if let Some(index) = self.session.active_index() {
                    self.activate_document();
                    if let Some(document) = self.session.documents().get(index) {
                        self.editor_cursor = None;
                        self.workspace_scroll_pending = None;
                        self.editor_goto = Some((document.path.clone(), line));
                    }
                }
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    fn show_project_dialog(&mut self, ctx: &egui::Context) {
        if let Some(root) = rfd::FileDialog::new().set_title("Open a LaTeX or Typst project").pick_folder() {
            self.request_release(ctx, Release::Open { root, main: None });
        }
    }

    fn show_file_dialog(&mut self, ctx: &egui::Context) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Open a source file")
            .add_filter("LaTeX and Typst sources", &["tex", "ltx", "typ", "bib", "cls", "sty", "txt"])
            .pick_file()
        {
            self.open_path(ctx, path);
        }
    }

    fn show_import_dialog(&mut self, _ctx: &egui::Context) {
        let Some(source) = rfd::FileDialog::new().set_title("Import a file into the project").pick_file() else { return };
        match self.session.execute("project.file.import", &serde_json::json!({ "source": source })) {
            Ok(value) => {
                self.tree = self.session.project().map(FileTree::build);
                let relative = value["relative"].as_str().unwrap_or_default().to_string();
                self.notify(i18n::tf("Imported {file}", &[("file", &relative.to_string())]));
                self.show_file_mutation_warning(&value);
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    fn show_new_project_dialog(&mut self, _ctx: &egui::Context, template: TemplateKind) {
        if !self.host_has_dialog(dialogs::NEW_PROJECT) {
            // The entry point's template wins over a cancelled draft's; its name and location stay.
            let state = self.new_project_draft.as_ref().map_or_else(
                || project_flow::NewProject::new(template),
                |draft| {
                    let mut state = draft.clone();
                    state.template = template;
                    state
                },
            );
            self.dialogs.open(dialogs::AppDialog::NewProject { state });
        }
    }

    fn show_sample(&mut self, ctx: &egui::Context) {
        match sample_dir() {
            Some(root) => self.request_release(ctx, Release::Open { root, main: None }),
            None => self.notify_error(i18n::t("Sample project not found")),
        }
    }

    fn enter_dashboard(&mut self) {
        self.checkpoint_workspace(true);
        self.screen = Screen::Dashboard;
        self.dashboard.enter();
    }

    fn show_dashboard_screen(&mut self, ui: &mut Ui) {
        // As in the editor: a confirmation disables the screen behind it, not its own buttons.
        let blocked = self.lifecycle_blocked();
        let active_root = self.session.project().map(|project| project.root().to_path_buf());
        let (dashboard, store, store_error) = (&mut self.dashboard, &mut self.store, self.store_error.as_deref());
        let action = ui
            .scope(|ui| {
                if blocked {
                    ui.disable();
                }
                dashboard.show(ui, store, store_error, active_root.as_deref())
            })
            .inner;
        if let Some(action) = action {
            match action {
                dashboard::DashboardAction::Open { root } => self.request_release(ui.ctx(), Release::Open { root, main: None }),
                dashboard::DashboardAction::NewProject => self.show_new_project_dialog(ui.ctx(), TemplateKind::Article),
                dashboard::DashboardAction::NewFromTemplate => {
                    self.template_open = true;
                    self.template_focus = true;
                }
                dashboard::DashboardAction::NewFromTemplateKind(template) => self.show_new_project_dialog(ui.ctx(), template),
                dashboard::DashboardAction::ImportProject => self.show_project_dialog(ui.ctx()),
                dashboard::DashboardAction::OpenSample => self.show_sample(ui.ctx()),
                dashboard::DashboardAction::Resume => self.return_to_editor(),
                dashboard::DashboardAction::About => self.about_open = true,
                dashboard::DashboardAction::Shortcuts => self.shortcuts_open = true,
                dashboard::DashboardAction::InstallCompilers => self.open_setup(None),
            }
        }
        self.show_toast(ui.ctx());
        self.show_setup(ui.ctx());
        self.show_confirmation(ui.ctx());
        self.show_dialogs(ui);
    }

    fn any_dirty(&self) -> bool {
        self.session.documents().iter().any(|document| document.dirty)
    }

    fn is_typst(&self) -> bool {
        self.session.project().is_some_and(Project::is_typst)
    }

    fn autosave_tick(&mut self, ctx: &egui::Context) {
        if !self.autosave {
            self.autosave_deadline = None;
            return;
        }
        let now = Instant::now();
        let revision = self.session.revision();
        if revision != self.autosave_revision {
            self.autosave_revision = revision;
            self.autosave_deadline = Some(now + Duration::from_millis(1500));
        }
        let Some(deadline) = self.autosave_deadline else { return };
        if now < deadline {
            ctx.request_repaint_after(deadline - now);
            return;
        }
        self.autosave_deadline = None;
        if self.session.documents().iter().any(|document| document.dirty) {
            // A restored draft waits for explicit Save; ordinary dirty buffers still autosave.
            let dirty: Vec<PathBuf> =
                self.session.documents().iter().filter(|document| document.dirty).map(|document| document.path.clone()).collect();
            self.recovery_autosave.retain(|path| dirty.contains(path));
            let excluded: Vec<String> = self.recovery_autosave.iter().map(|path| path.to_string_lossy().into_owned()).collect();
            let command = if excluded.is_empty() { "file.autosave" } else { "file.autosave_except" };
            match self.session.execute(command, &serde_json::json!({ "paths": excluded })) {
                // Auto compile builds after every save, autosave included, as Overleaf compiles
                // after a pause in typing.
                Ok(value) if value["saved"].as_u64().unwrap_or(0) > 0 => {
                    // Only once the project is trusted: otherwise every autosave would ask again.
                    if self.build_on_save && self.build_trusted {
                        self.build(ctx);
                    }
                }
                Ok(_) => {}
                Err(error) => self.notify_error(i18n::tf("Autosave failed: {error}", &[("error", &error.to_string())])),
            }
        }
    }

    fn checkpoint_recovery(&mut self, ctx: &egui::Context) {
        if !self.session.needs_recovery_checkpoint() {
            self.recovery_deadline = None;
            return;
        }
        let now = Instant::now();
        let deadline = *self.recovery_deadline.get_or_insert(now + Duration::from_secs(1));
        if now < deadline {
            ctx.request_repaint_after(deadline - now);
            return;
        }
        match self.session.checkpoint_recovery() {
            Ok(()) => {
                self.recovery_deadline = None;
                self.recovery_error = None;
            }
            Err(error) => {
                if self.recovery_error.is_none() {
                    self.notify_error(error.to_string());
                }
                self.recovery_error = Some(error.to_string());
                self.recovery_deadline = Some(now + Duration::from_secs(2));
                ctx.request_repaint_after(Duration::from_secs(2));
            }
        }
    }

    fn save(&mut self, ctx: &egui::Context, all: bool) {
        let changed = if all { self.any_dirty() } else { self.session.active_document().is_some_and(|document| document.dirty) };
        if changed && self.write_files(all) && self.build_on_save {
            self.build(ctx);
        }
    }

    fn write_files(&mut self, all: bool) -> bool {
        let (command, message) = if all { ("file.save_all", i18n::t("Saved all files")) } else { ("file.save", i18n::t("Saved")) };
        match self.session.execute(command, &serde_json::json!({})) {
            Ok(_) => {
                // A restored draft is published by this explicit save; later edits autosave.
                let dirty: std::collections::HashSet<PathBuf> =
                    self.session.documents().iter().filter(|document| document.dirty).map(|document| document.path.clone()).collect();
                self.recovery_autosave.retain(|path| dirty.contains(path));
                self.notify(message);
                true
            }
            Err(error) => {
                self.notify_error(error.to_string());
                false
            }
        }
    }

    fn build(&mut self, ctx: &egui::Context) {
        if self.lifecycle_blocked() || self.session.project().is_none() {
            return;
        }
        if self.any_dirty() {
            self.confirm(ctx, Confirmation::BuildDirty);
        } else {
            self.request_build(ctx, false);
        }
    }

    fn request_build(&mut self, ctx: &egui::Context, save: bool) {
        if !self.build_trusted {
            self.confirm(ctx, Confirmation::BuildTrust { save });
        } else if !save || self.write_files(true) {
            self.run_build();
        }
    }

    fn run_build(&mut self) {
        // Capture before the compiler starts: a save during the build must leave the PDF Outdated.
        let fingerprint = self.session.project().map(pdf_pane::pdf_fingerprint);
        let backend = if self.build_retex { "retex" } else { "external" };
        match self.session.execute("build.run", &serde_json::json!({ "trusted": self.build_trusted, "backend": backend })) {
            Ok(_) => {
                self.pdf_build_fingerprint = fingerprint;
                self.notify(self.session.status().label());
            }
            Err(error) => {
                // A missing compiler opens Install compilers on what this project needs.
                let missing = match &error {
                    typesetcraft_engine::EngineError::Build(typesetcraft_build::BuildError::NoTypst) => Some("typst"),
                    typesetcraft_engine::EngineError::Build(typesetcraft_build::BuildError::NoEngine) => Some("tinytex"),
                    _ => None,
                };
                let message = match &error {
                    typesetcraft_engine::EngineError::Io(message) if message == "wait until the cancelled compiler install finishes stopping" => {
                        i18n::t("Wait until the cancelled compiler install finishes stopping.").to_string()
                    }
                    _ => error.to_string(),
                };
                self.notify_error(message);
                if let Some(component) = missing {
                    self.open_setup(Some(component));
                }
            }
        }
    }

    fn cancel_build(&mut self) {
        match self.session.execute("build.cancel", &serde_json::json!({})) {
            Ok(result) if result["cancelling"] == true => self.notify(i18n::t("Stopping compiling…")),
            Err(error) => self.notify_error(error.to_string()),
            _ => {}
        }
    }

    fn select_relative_tab(&mut self, delta: isize) {
        let count = self.session.documents().len();
        if count == 0 {
            return;
        }
        let index = self.session.active_index().unwrap_or(0) as isize;
        let next = (index + delta).rem_euclid(count as isize) as usize;
        self.set_active_document(next);
    }

    fn select_numbered_tab(&mut self, ctx: &egui::Context) -> bool {
        const KEYS: [egui::Key; 9] = [
            egui::Key::Num1,
            egui::Key::Num2,
            egui::Key::Num3,
            egui::Key::Num4,
            egui::Key::Num5,
            egui::Key::Num6,
            egui::Key::Num7,
            egui::Key::Num8,
            egui::Key::Num9,
        ];
        let Some(index) = KEYS.iter().position(|key| ctx.input(|input| input.key_pressed(*key))) else { return false };
        if index < self.session.documents().len() {
            self.set_active_document(index);
        }
        true
    }

    fn close_active_tab(&mut self, ctx: &egui::Context) {
        if let Some(index) = self.session.active_index() {
            self.request_release(ctx, Release::CloseTab(index));
        }
    }

    fn poll_build(&mut self, ctx: &egui::Context) {
        if self.session.poll_build() {
            match self.session.status() {
                BuildStatus::Succeeded => {
                    self.load_pdf();
                    self.notify(i18n::t("Compiled"));
                }
                BuildStatus::Failed => {
                    self.pdf_build_fingerprint = None;
                    self.notify_error(i18n::t("Compiling failed; see Problems"));
                }
                BuildStatus::Cancelled => {
                    self.pdf_build_fingerprint = None;
                    self.notify(i18n::t("Compiling stopped"));
                }
                _ => {}
            }
        }
        if self.session.has_build_worker() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn notify(&mut self, message: impl Into<String>) {
        self.toast = Some(Toast { message: message.into(), error: false, at: Instant::now() });
    }

    fn notify_error(&mut self, message: impl Into<String>) {
        self.toast = Some(Toast { message: message.into(), error: true, at: Instant::now() });
    }

    fn sync_settings(&mut self, ctx: &egui::Context) {
        let defaults = if self.workspace_dir.is_some() && self.session.project().is_some() {
            self.workspace_defaults.unwrap_or((self.saved_settings.pane_layout, self.saved_settings.editor_view, self.saved_settings.show_left))
        } else {
            (self.pane_layout, self.editor_mode, self.show_left)
        };
        let current = settings::UiSettings {
            theme: settings::ThemeChoice::from_preference(ctx.options(|options| options.theme_preference)),
            language: i18n::chosen_language().map(str::to_owned),
            show_left: defaults.2,
            build_on_save: self.build_on_save,
            engine: self.preferred_engine,
            line_wrap: self.line_wrap,
            pane_layout: defaults.0,
            editor_view: defaults.1,
            breadcrumbs: self.show_breadcrumbs,
            equation_preview: self.equation_preview,
            autosave: self.autosave,
            editor_font_size: self.editor_font_size,
            halt_on_error: self.halt_on_error,
            draft_mode: self.draft_mode,
        };
        if current == self.saved_settings {
            return;
        }
        if let Some(directory) = library_directory() {
            settings::save(&directory, &current);
        }
        self.saved_settings = current;
    }

    /// Rows of the build split's menu; returns whether a row ran an action that should close it.
    /// The Compile button's menu: build options as checkable entries, then the LaTeX engine.
    fn build_entries(&self) -> Vec<Entry<BuildPick>> {
        let has_project = self.session.project().is_some();
        let mut entries = vec![Entry::new(BuildPick::AutoCompile, i18n::t("Auto compile")).checked(self.build_on_save)];
        if self.is_typst() {
            if has_project {
                entries.push(Entry::separator());
                entries.push(Entry::heading(i18n::t("Compiler: Typst")));
            }
        } else {
            let engine = self.engine_choice.unwrap_or(Engine::Latexmk);
            entries.push(
                Entry::new(BuildPick::Draft, i18n::t("Draft mode (skip images)"))
                    .checked(self.draft_mode)
                    .enabled(typesetcraft_build::BuildOptions::draft_supported(engine)),
            );
            entries.push(Entry::new(BuildPick::HaltOnError, i18n::t("Stop on first error")).checked(self.halt_on_error));
            if has_project {
                entries.push(Entry::separator());
                entries.push(Entry::heading(i18n::t("LaTeX Engine")));
                entries.push(Entry::new(BuildPick::Engine(None), i18n::t("Project default")).checked(self.engine_choice.is_none()));
                for engine in Engine::ALL.into_iter().filter(|engine| *engine != Engine::Typst) {
                    entries.push(Entry::new(BuildPick::Engine(Some(engine)), engine.label()).checked(self.engine_choice == Some(engine)));
                }
            }
        }
        entries.push(Entry::separator());
        entries.push(Entry::new(BuildPick::Settings, i18n::t("Settings…")));
        entries
    }

    fn apply_build_pick(&mut self, ctx: &egui::Context, pick: BuildPick) {
        match pick {
            BuildPick::AutoCompile => self.build_on_save = !self.build_on_save,
            BuildPick::Draft => {
                self.draft_mode = !self.draft_mode;
                self.session.set_build_options(self.build_options());
            }
            BuildPick::HaltOnError => {
                self.halt_on_error = !self.halt_on_error;
                self.session.set_build_options(self.build_options());
            }
            BuildPick::Engine(engine) => {
                self.engine_choice = engine;
                self.preferred_engine = engine;
                self.session.set_engine(engine);
            }
            BuildPick::Settings => self.open_settings(ctx, dialogs::SettingsTab::Compiler),
        }
    }

    fn download_source(&mut self) {
        let Some(project) = self.session.project() else { return };
        let name = project.root().file_name().map_or_else(|| "project".to_owned(), |name| name.to_string_lossy().into_owned());
        let Some(dest) = rfd::FileDialog::new()
            .set_title(i18n::t("Download source (.zip)…"))
            .set_file_name(format!("{name}.zip"))
            .add_filter("ZIP", &["zip"])
            .save_file()
        else {
            return;
        };
        match self.session.execute("project.export_zip", &serde_json::json!({ "dest": dest })) {
            Ok(value) => {
                let count = value["files"].as_u64().unwrap_or(0).to_string();
                self.notify(i18n::tf("Saved {count} files to {path}", &[("count", &count), ("path", &dest.display().to_string())]));
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    /// The open project's record in the project library, by its id.
    fn project_record_id(&self) -> Option<String> {
        let root = self.session.project()?.root().to_path_buf();
        typesetcraft_project::project_id(root).ok()
    }

    /// The title the project library gives the open project, which Rename project changes.
    fn project_title(&self) -> Option<String> {
        let id = self.project_record_id()?;
        self.store.as_ref()?.get(&id).map(|record| record.title.clone())
    }

    fn build_options(&self) -> typesetcraft_build::BuildOptions {
        typesetcraft_build::BuildOptions { halt_on_error: self.halt_on_error, draft: self.draft_mode }
    }

    fn open_project_search(&mut self) {
        self.show_left = true;
        self.side_tab = SideTab::Search;
        self.project_search.focus();
    }

    /// A rail tab: selecting it shows that panel; selecting the shown one hides the panel.
    fn select_side_tab(&mut self, tab: SideTab) {
        if self.show_left && self.side_tab == tab {
            self.show_left = false;
        } else {
            self.show_left = true;
            self.side_tab = tab;
        }
    }

    /// Opens the full-window History view.
    fn open_history(&mut self) {
        match self.session.execute("history.list", &serde_json::json!({})) {
            Ok(value) => {
                let entries: Vec<HistoryEntry> = serde_json::from_value(value["entries"].clone()).unwrap_or_default();
                self.history_view = Some(history_view::HistoryView::new(entries));
                // An editor message such as "Opened main.tex" does not belong over History.
                self.toast = None;
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    /// Draws the History view in place of the editor; dialogs and toasts still run on top.
    fn show_history_screen(&mut self, ui: &mut Ui) {
        let Some(mut view) = self.history_view.take() else { return };
        let blocked = self.pending.is_some();
        let modal = self.pending.is_some() || !self.dialogs.open_dialogs().is_empty();
        let session = &mut self.session;
        let action = ui
            .scope(|ui| {
                if blocked {
                    ui.disable();
                }
                view.show(ui, session, modal)
            })
            .inner;
        match action {
            Some(history_view::HistoryAction::Back) => {}
            Some(history_view::HistoryAction::Restore(id)) => {
                self.history_view = Some(view);
                self.confirm(ui.ctx(), Confirmation::RestoreHistory(id));
            }
            None => self.history_view = Some(view),
        }
        self.show_toast(ui.ctx());
        self.show_confirmation(ui.ctx());
        self.show_dialogs(ui);
        self.sync_settings(ui.ctx());
    }
}

impl eframe::App for TypesetCraftApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, _raw_input: &mut egui::RawInput) {
        craft_ui::shell::embed::before_input(ctx, |_output| {
            let mode = if ctx.global_style().visuals.dark_mode { craft_theme::Mode::Dark } else { craft_theme::Mode::Light };
            craft_ui::runtime::frame::FrameInput::new(crate::theme::root_env(mode))
        });
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_build(ctx);
        self.poll_external_changes(ctx);
        self.checkpoint_recovery(ctx);
        if ctx.input(|input| input.viewport().close_requested()) {
            self.request_release(ctx, Release::Quit);
            if !self.quit_approved || self.session.has_build_worker() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                if self.pending.is_some() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
                }
            }
        }
        self.finish_quit(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let start = Instant::now();
        self.frame(ui, frame);
        self.perf.show(ui.ctx());
        self.perf.record(start);
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max { text.to_string() } else { format!("{}…", text.chars().take(max).collect::<String>()) }
}

fn char_to_byte(text: &str, index: usize) -> usize {
    text.char_indices().nth(index).map_or(text.len(), |(offset, _)| offset)
}

fn char_offset_for_line(text: &str, line: u32) -> usize {
    let mut chars = 0;
    for (index, current) in text.split_inclusive('\n').enumerate() {
        if index + 1 >= line as usize {
            break;
        }
        chars += current.chars().count();
    }
    chars
}

fn line_col(text: &str, char_index: usize) -> (u32, u32) {
    let mut line = 1;
    let mut column = 1;
    for (index, ch) in text.chars().enumerate() {
        if index >= char_index {
            break;
        }
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

fn relative_time(created: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(created, |duration| duration.as_secs());
    let elapsed = now.saturating_sub(created);
    match elapsed {
        0..=45 => "just now".into(),
        46..=90 => "1 min ago".into(),
        91..=3599 => format!("{} min ago", elapsed / 60),
        3600..=7199 => "1 h ago".into(),
        _ => format!("{} h ago", elapsed / 3600),
    }
}

fn new_file_text(path: &str) -> &'static str {
    if path.ends_with(".tex") || path.ends_with(".ltx") {
        "\\documentclass{article}\n\\begin{document}\n\n\\end{document}\n"
    } else if path.ends_with(".typ") {
        "= New document\n\n"
    } else {
        ""
    }
}

fn recovery_directory() -> Option<PathBuf> {
    // Tests run the whole app; they keep their settings and drafts in a directory of their own
    // instead of the user's (a light-theme snapshot used to switch the user's saved theme).
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("typesetcraft-tests-{}", std::process::id())).join("typesetcraft/recovery"));
    }
    let absolute = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let base = if cfg!(windows) {
        absolute("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        absolute("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        absolute("XDG_STATE_HOME").or_else(|| absolute("HOME").map(|home| home.join(".local/state")))
    };
    base.map(|base| base.join("typesetcraft/recovery"))
}

fn library_directory() -> Option<PathBuf> {
    recovery_directory().and_then(|directory| directory.parent().map(Path::to_path_buf))
}

/// The sample is written as a writable per-user copy, so packages need no sample resource and the
/// checkout's own `sample/hello` is never edited.
fn sample_dir() -> Option<PathBuf> {
    const FILES: [(&str, &str); 3] = [
        ("main.tex", include_str!("../../../sample/hello/main.tex")),
        ("sections/method.tex", include_str!("../../../sample/hello/sections/method.tex")),
        ("typesetcraft.toml", include_str!("../../../sample/hello/typesetcraft.toml")),
    ];
    // The content hash names the folder, so a corrected sample reaches installs that seeded an
    // older one, while a copy the user edited is left alone.
    let mut hash = 0xcbf29ce484222325_u64;
    for (name, content) in FILES {
        for byte in name.bytes().chain(content.bytes()) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    let seed = |root: PathBuf| -> Option<PathBuf> {
        // The project's folder stays "hello"; only its parent names the content version.
        let base = root.join("samples").join(format!("{hash:016x}")).join("hello");
        let marker = base.join(".seeded");
        // Once seeded, the folder belongs to the user: deleting a file must stay deleted.
        if marker.is_file() {
            return Some(base);
        }
        for (name, content) in FILES {
            let path = base.join(name);
            if !path.is_file() {
                std::fs::create_dir_all(path.parent()?).ok()?;
                // Atomic no-clobber: two windows (or parallel tests) can seed the same copy.
                let mut staged = tempfile::NamedTempFile::new_in(path.parent()?).ok()?;
                std::io::Write::write_all(&mut staged, content.as_bytes()).ok()?;
                staged.as_file().sync_all().ok()?;
                match staged.persist_noclobber(&path) {
                    Ok(_) => {}
                    Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(_) => return None,
                }
            }
        }
        std::fs::write(&marker, b"1").ok()?;
        Some(base)
    };
    // A read-only state directory still gets a sample, in a private random temp folder no other
    // user can pre-create; it is recreated if temp cleanup removes it.
    static FALLBACK: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    library_directory().and_then(seed).or_else(|| {
        let mut slot = FALLBACK.lock().ok()?;
        if let Some(base) = slot.as_ref()
            && base.join(".seeded").is_file()
        {
            return Some(base.clone());
        }
        let root = tempfile::Builder::new().prefix("typesetcraft-sample-").tempdir().ok()?.keep();
        let base = seed(root)?;
        *slot = Some(base.clone());
        Some(base)
    })
}
