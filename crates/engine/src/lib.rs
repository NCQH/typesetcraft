//! The TypesetCraft session: projects, open documents, builds, diagnostics and SyncTeX.
//!
//! Every user-visible action that is not a plain text edit is exposed as a command with a stable
//! id and JSON parameters. The GUI and the CLI use the same engine.

#![forbid(unsafe_code)]

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use typesetcraft_bib::Bibliography;
use typesetcraft_build::{BuildError, BuildOutcome, BuildPlan, Toolchain};
use typesetcraft_log::{Diagnostic, Severity};
use typesetcraft_project::{Engine, FileKind, Project, ProjectError};
use typesetcraft_synctex::{ForwardPoint, InversePoint, SyncIndex};

mod ai;
pub mod archive;
mod assist;
mod bibimport;
mod completion;
mod doi;
mod git;
mod headings;
mod history;
mod nav;
mod outline;
mod preflight;
mod provider;
mod recovery;
mod rewrite;
mod search;
mod setup;
mod slides;
mod spell;
mod tables;
mod zipread;
mod zotero;
use recovery::{Draft, Recovery};
pub use search::{SearchHit, SearchReport};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("no project is open")]
    NoProject,
    #[error("save or discard your unsaved changes before opening another project")]
    UnsavedChanges,
    #[error("could not update recovery files: {0}")]
    Recovery(#[source] std::io::Error),
    #[error("{0} changed on disk; the draft was kept. Copy it elsewhere before discarding it.")]
    SourceChanged(PathBuf),
    #[error("restore or discard the saved recovery draft before editing this file")]
    PendingRecovery,
    #[error("build requires explicit confirmation that the project is trusted")]
    UntrustedProject,
    #[error("{0}")]
    Project(#[from] ProjectError),
    #[error("{0}")]
    Build(#[from] BuildError),
    #[error("{0}")]
    Io(String),
    #[error("unknown command `{0}`")]
    UnknownCommand(String),
    #[error("invalid parameters for `{cmd}`: {message}")]
    BadParams { cmd: String, message: String },
}

pub type Result<T> = std::result::Result<T, EngineError>;

#[derive(Debug)]
pub struct Document {
    pub path: PathBuf,
    pub relative: String,
    pub text: String,
    pub dirty: bool,
    original: String,
}

/// One buffer replacement, with the text it replaces, so it can be applied or reverted.
#[derive(Clone)]
pub struct BufferEdit {
    pub path: PathBuf,
    pub before: String,
    pub after: String,
}

/// A set of buffer edits applied atomically at one revision; reverting swaps before/after.
#[derive(Clone)]
pub struct Transaction {
    pub edits: Vec<BufferEdit>,
    pub revision: u64,
}

/// Which compiler a build asks for; `Retex` is opt-in and has no fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    External,
    Retex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildStatus {
    Idle,
    Running,
    Cancelling,
    Succeeded,
    Failed,
    Cancelled,
}

impl BuildStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Ready",
            Self::Running => "Compiling…",
            Self::Cancelling => "Stopping compiling…",
            Self::Succeeded => "Compiled",
            Self::Failed => "Compiling failed",
            Self::Cancelled => "Compiling stopped",
        }
    }

    pub fn is_running(self) -> bool {
        matches!(self, Self::Running | Self::Cancelling)
    }
}

#[derive(Debug)]
struct AiJob {
    rx: Receiver<std::result::Result<String, String>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for AiJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Debug)]
struct BuildJob {
    id: u64,
    rx: Receiver<BuildReport>,
    /// Short progress lines from the retex worker; the external build sends none.
    progress: Receiver<String>,
    cancel: Arc<AtomicBool>,
}

/// A build the scheduler can run: the external toolchain's plan or the retex worker's.
enum BuildRun {
    External(BuildPlan),
    Retex(RetexPlan),
}

struct RetexPlan {
    root: PathBuf,
    main: String,
    pdf_path: PathBuf,
    log_path: PathBuf,
    synctex_path: PathBuf,
    timeout: Option<Duration>,
}

#[derive(Clone, Debug)]
pub struct BuildReport {
    pub id: u64,
    pub success: bool,
    pub cancelled: bool,
    /// The backend's own time limit stopped the build (not a user cancel).
    pub timed_out: bool,
    pub duration: Duration,
    pub pdf: Option<PathBuf>,
    pub synctex: Option<SyncIndex>,
    /// The retex build's language-server record, when the backend provides one.
    pub symbols: Option<Value>,
    pub diagnostics: Vec<Diagnostic>,
    pub log: String,
    pub command: String,
    pub error: Option<String>,
}

/// The shortest time between two history snapshots that autosave takes. Explicit saves always
/// take one.
pub const AUTOSAVE_HISTORY_INTERVAL: Duration = Duration::from_secs(5 * 60);

pub struct Session {
    project: Option<Project>,
    documents: Vec<Document>,
    recovery_dir: Option<PathBuf>,
    recovery: Option<Recovery>,
    recovery_dirty: bool,
    last_transaction: Option<Transaction>,
    search_job: Option<search::SearchJob>,
    ai_job: Option<AiJob>,
    rewrite_job: Option<AiJob>,
    setup_job: Option<setup::SetupJob>,
    /// A cancelled install whose worker has not finished cleaning up yet.
    setup_stopping: Option<setup::SetupJob>,
    ai: ai::Config,
    labels: Vec<String>,
    tex_definitions: Vec<String>,
    typst_definitions: Vec<String>,
    revision: u64,
    history_base: Option<PathBuf>,
    history: Option<history::History>,
    /// When the last history snapshot was taken, so autosave snapshots at most every
    /// [`AUTOSAVE_HISTORY_INTERVAL`].
    last_history_capture: Option<Instant>,
    active: Option<usize>,
    toolchain: Option<Toolchain>,
    engine: Option<Engine>,
    build_options: typesetcraft_build::BuildOptions,
    job: Option<BuildJob>,
    queued_build: Option<(u64, BuildRun)>,
    /// The retex worker, kept between builds so its preamble snapshot survives.
    retex: Option<Arc<Mutex<typesetcraft_tex::Compiler>>>,
    /// The last retex build's `symbols` record and the provider made from it.
    retex_symbols: Option<Value>,
    retex_provider: Option<provider::Provider>,
    retex_provider_path: Option<PathBuf>,
    retex_provider_symbols: u64,
    current_build: Option<u64>,
    status: BuildStatus,
    build_progress: Option<String>,
    last_build_timed_out: bool,
    last_duration: Duration,
    diagnostics: Vec<Diagnostic>,
    log_text: String,
    last_good_pdf: Option<PathBuf>,
    synctex: Option<SyncIndex>,
    bibliography: Bibliography,
    last_error: Option<String>,
    next_id: u64,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            project: None,
            documents: Vec::new(),
            recovery_dir: None,
            recovery: None,
            recovery_dirty: false,
            last_transaction: None,
            search_job: None,
            ai_job: None,
            rewrite_job: None,
            setup_job: None,
            setup_stopping: None,
            ai: ai::Config::default(),
            labels: Vec::new(),
            tex_definitions: Vec::new(),
            typst_definitions: Vec::new(),
            revision: 0,
            history_base: None,
            history: None,
            last_history_capture: None,
            active: None,
            toolchain: None,
            engine: None,
            build_options: typesetcraft_build::BuildOptions::default(),
            job: None,
            queued_build: None,
            retex: None,
            retex_symbols: None,
            retex_provider: None,
            retex_provider_path: None,
            retex_provider_symbols: 0,
            last_build_timed_out: false,
            current_build: None,
            status: BuildStatus::Idle,
            build_progress: None,
            last_duration: Duration::ZERO,
            diagnostics: Vec::new(),
            log_text: String::new(),
            last_good_pdf: None,
            synctex: None,
            bibliography: Bibliography::default(),
            last_error: None,
            next_id: 1,
        }
    }
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_recovery(directory: PathBuf) -> Self {
        let history_base = directory.parent().map(|parent| parent.join("history"));
        Self { recovery_dir: Some(directory), history_base, ..Self::default() }
    }

    pub fn pending_recovery_count(&self) -> usize {
        self.recovery.as_ref().map_or(0, |recovery| recovery.pending.len())
    }

    pub fn has_pending_draft(&self, path: &Path) -> bool {
        self.recovery.as_ref().is_some_and(|recovery| {
            path.strip_prefix(&recovery.root).ok().is_some_and(|path| recovery.pending.iter().any(|draft| draft.path == path))
        })
    }

    pub fn needs_recovery_checkpoint(&self) -> bool {
        self.recovery.is_some() && self.recovery_dirty
    }

    pub fn checkpoint_recovery(&mut self) -> Result<()> {
        if self.needs_recovery_checkpoint() {
            self.write_recovery(None, true)?;
            self.recovery_dirty = false;
        }
        Ok(())
    }

    fn write_recovery(&mut self, exclude: Option<usize>, keep_dirty: bool) -> Result<()> {
        let Some(store) = &mut self.recovery else { return Ok(()) };
        let root = store.root.clone();
        let drafts =
            self.documents.iter().enumerate().filter(|(index, doc)| keep_dirty && doc.dirty && Some(*index) != exclude).filter_map(|(_, doc)| {
                doc.path.strip_prefix(&root).ok().map(|path| Draft { path, original: doc.original.as_str(), text: doc.text.as_str() })
            });
        store.write(drafts).map_err(EngineError::Recovery)
    }

    fn restore_drafts(&mut self) -> Result<usize> {
        let Some(store) = &mut self.recovery else { return Ok(0) };
        let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
        let mut docs = Vec::new();
        for draft in &store.pending {
            let path = store.root.join(&draft.path);
            if self.documents.iter().any(|open| open.path == path && open.dirty) {
                return Err(EngineError::PendingRecovery);
            }
            let current = (path.canonicalize().ok().as_deref() == Some(path.as_path())).then(|| project.read_text(&path).ok()).flatten();
            if current.as_deref() != Some(draft.text.as_str()) {
                docs.push((
                    current.as_deref() != Some(draft.original.as_str()),
                    Document { relative: project.relative(&path), path, original: draft.original.clone(), text: draft.text.clone(), dirty: true },
                ));
            }
        }
        let conflicts = docs.iter().filter(|(conflict, _)| *conflict).count();
        let changed = !docs.is_empty();
        store.pending.clear();
        for (_, doc) in docs {
            if let Some(index) = self.documents.iter().position(|open| open.path == doc.path) {
                self.documents[index] = doc;
                self.active = Some(index);
            } else {
                self.documents.push(doc);
                self.active = Some(self.documents.len() - 1);
            }
        }
        if changed {
            self.revision += 1;
            // Restored text adds labels, commands and citations the indexes have not seen.
            self.refresh_labels();
            self.refresh_bibliography();
        }
        self.recovery_dirty = true;
        Ok(conflicts)
    }

    pub fn explain_diagnostic(&mut self, index: usize) -> Result<Value> {
        let diagnostic = self
            .diagnostics
            .get(index)
            .cloned()
            .ok_or_else(|| EngineError::BadParams { cmd: "diagnostic.explain".into(), message: "unknown diagnostic".into() })?;
        let root = self.project.as_ref().ok_or(EngineError::NoProject)?.root().to_path_buf();
        let path = diagnostic
            .absolute_file(&root)
            .ok_or_else(|| EngineError::BadParams { cmd: "diagnostic.explain".into(), message: "this problem has no source file".into() })?;
        let path = path.canonicalize().map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        if !self.project.as_ref().is_some_and(|project| project.contains(&path)) {
            return Err(EngineError::Io("the problem points outside this project".into()));
        }
        if !self.documents.iter().any(|document| document.path == path) {
            self.open_file(&path)?;
        }
        let document = self.documents.iter().find(|document| document.path == path).ok_or(EngineError::NoProject)?;
        let mut value = assist::explain(&diagnostic, &document.text);
        value["file"] = json!(document.relative);
        value["path"] = json!(document.path);
        Ok(value)
    }

    fn ai_source(&mut self, index: usize) -> Result<(Diagnostic, String, String)> {
        let diagnostic = self
            .diagnostics
            .get(index)
            .cloned()
            .ok_or_else(|| EngineError::BadParams { cmd: "diagnostic.ai".into(), message: "unknown diagnostic".into() })?;
        let root = self.project.as_ref().ok_or(EngineError::NoProject)?.root().to_path_buf();
        let path = diagnostic
            .absolute_file(&root)
            .ok_or_else(|| EngineError::BadParams { cmd: "diagnostic.ai".into(), message: "this problem has no source file".into() })?;
        let path = path.canonicalize().map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        if !self.project.as_ref().is_some_and(|project| project.contains(&path)) {
            return Err(EngineError::Io("the problem points outside this project".into()));
        }
        if !self.documents.iter().any(|document| document.path == path) {
            self.open_file(&path)?;
        }
        let document = self.documents.iter().find(|document| document.path == path).ok_or(EngineError::NoProject)?;
        let line = assist::source_line(&document.text, diagnostic.line.unwrap_or(1));
        Ok((diagnostic, document.relative.clone(), line))
    }

    fn rewrite_source(&self, start: usize, end: usize) -> Result<(PathBuf, FileKind, String)> {
        let document = self.active_document().ok_or(EngineError::NoProject)?;
        if self.has_pending_draft(&document.path) {
            return Err(EngineError::PendingRecovery);
        }
        let total = document.text.chars().count();
        if start >= end || end > total {
            return Err(EngineError::BadParams { cmd: "editor.rewrite".into(), message: "select a non-empty range in the active file".into() });
        }
        let text: String = document.text.chars().skip(start).take(end - start).collect();
        if text.chars().count() > rewrite::MAX_SELECTION {
            return Err(EngineError::BadParams {
                cmd: "editor.rewrite".into(),
                message: format!("select at most {} characters", rewrite::MAX_SELECTION),
            });
        }
        Ok((document.path.clone(), FileKind::from_path(&document.path), text))
    }

    fn rewrite_range(params: &Value, cmd: &str) -> Result<(usize, usize)> {
        let number = |name: &str| {
            params
                .get(name)
                .and_then(Value::as_u64)
                .and_then(|value| usize::try_from(value).ok())
                .ok_or_else(|| EngineError::BadParams { cmd: cmd.into(), message: format!("missing or invalid `{name}`") })
        };
        Ok((number("start")?, number("end")?))
    }

    fn rewrite_params(params: &Value, cmd: &str) -> Result<(usize, usize, String)> {
        let (start, end) = Self::rewrite_range(params, cmd)?;
        Ok((start, end, string_param(params, "action")?))
    }

    pub fn rewrite_preview(&self, start: usize, end: usize, action: &str) -> Result<Value> {
        let (_, kind, text) = self.rewrite_source(start, end)?;
        let content =
            rewrite::preview(kind, action, &text).map_err(|message| EngineError::BadParams { cmd: "editor.rewrite.preview".into(), message })?;
        Ok(json!({ "provider": self.ai.provider.label(), "model": self.ai.model, "content": content, "original": text, "action": action }))
    }

    pub fn start_rewrite(&mut self, start: usize, end: usize, action: &str) -> Result<()> {
        if self.ai.provider.requires_key() && self.ai.key().is_none() {
            return Err(EngineError::Io(format!("{} is not set; set it in the environment to use AI rewriting", self.ai.key_hint())));
        }
        let (_, kind, text) = self.rewrite_source(start, end)?;
        let payload =
            rewrite::preview(kind, action, &text).map_err(|message| EngineError::BadParams { cmd: "editor.rewrite.explain".into(), message })?;
        let config = self.ai.clone();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = cancel.clone();
        std::thread::Builder::new()
            .name("typesetcraft-rewrite".into())
            .spawn(move || {
                let _ = tx.send(ai::request(&config, ai::REWRITE_SYSTEM, &payload, &worker));
            })
            .map_err(|error| EngineError::Io(error.to_string()))?;
        self.rewrite_job = Some(AiJob { rx, cancel });
        Ok(())
    }

    pub fn rewrite_check(&self, start: usize, end: usize, original: &str, replacement: &str) -> Result<Value> {
        let (_, kind, text) = self.rewrite_source(start, end)?;
        if text != original {
            return Err(EngineError::BadParams { cmd: "editor.rewrite.check".into(), message: "the selection changed; select it again".into() });
        }
        let violations = rewrite::violations(original, replacement, kind)
            .map_err(|message| EngineError::BadParams { cmd: "editor.rewrite.check".into(), message })?;
        Ok(json!({ "violations": violations }))
    }

    pub fn rewrite_apply(&mut self, path: &str, start: usize, end: usize, original: &str, replacement: &str) -> Result<Value> {
        let check = self.rewrite_check(start, end, original, replacement)?;
        if check["violations"].as_array().is_some_and(|violations| !violations.is_empty()) {
            return Err(EngineError::BadParams { cmd: "editor.rewrite.apply".into(), message: "the rewrite changed protected content".into() });
        }
        self.replace_range(path, start, end, original, replacement)
    }

    fn replace_range(&mut self, path: &str, start: usize, end: usize, original: &str, replacement: &str) -> Result<Value> {
        let canonical = Path::new(path).canonicalize().map_err(|error| EngineError::Io(format!("{path}: {error}")))?;
        let document = self.active_document().ok_or(EngineError::NoProject)?;
        if document.path != canonical {
            return Err(EngineError::Io("the active file changed; select the text again".into()));
        }
        if self.has_pending_draft(&document.path) {
            return Err(EngineError::PendingRecovery);
        }
        let total = document.text.chars().count();
        if start >= end || end > total {
            return Err(EngineError::BadParams { cmd: "editor.replace_range".into(), message: "invalid selection range".into() });
        }
        let current: String = document.text.chars().skip(start).take(end - start).collect();
        if current != original {
            return Err(EngineError::BadParams { cmd: "editor.replace_range".into(), message: "the selection changed; select it again".into() });
        }
        if replacement.chars().count() > 12_000 {
            return Err(EngineError::BadParams { cmd: "editor.replace_range".into(), message: "the replacement is too large".into() });
        }
        search::size_check(&document.text, original, replacement, 1)?;
        let path = {
            let document = self.active_document_mut().ok_or(EngineError::NoProject)?;
            let (begin, finish) = (char_to_byte(&document.text, start), char_to_byte(&document.text, end));
            document.text.replace_range(begin..finish, replacement);
            document.dirty = true;
            document.path.clone()
        };
        self.recovery_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        Ok(json!({ "cursor": start + replacement.chars().count(), "path": path }))
    }

    pub fn ai_preview(&mut self, index: usize) -> Result<Value> {
        let (diagnostic, relative, line) = self.ai_source(index)?;
        Ok(json!({
            "provider": self.ai.provider.label(),
            "model": self.ai.model,
            "content": ai::preview(&diagnostic, &relative, &line),
        }))
    }

    pub fn ai_settings(&self) -> Value {
        let providers: Vec<Value> = ai::Provider::ALL
            .iter()
            .map(|provider| {
                let key_set = provider.key_envs().iter().any(|name| std::env::var(name).ok().is_some_and(|value| !value.trim().is_empty()));
                json!({
                    "id": provider.id(),
                    "label": provider.label(),
                    "defaultModel": provider.default_model(),
                    "defaultBase": provider.default_base(),
                    "keyEnv": provider.key_envs().first(),
                    "keySet": key_set,
                    "requiresKey": provider.requires_key(),
                })
            })
            .collect();
        json!({
            "provider": self.ai.provider.id(),
            "model": self.ai.model,
            "baseUrl": self.ai.base_url,
            "keySet": self.ai.key_set(),
            "keyHint": self.ai.key_hint(),
            "providers": providers,
        })
    }

    pub fn configure_ai(&mut self, provider: &str, model: &str, base_url: &str) -> Result<Value> {
        let provider =
            ai::Provider::parse(provider).ok_or_else(|| EngineError::BadParams { cmd: "ai.configure".into(), message: "unknown provider".into() })?;
        let model = if model.trim().is_empty() { provider.default_model().to_string() } else { model.trim().to_string() };
        let base_url = if provider == ai::Provider::Compatible && base_url.trim().is_empty() {
            provider.default_base().to_string()
        } else if provider == ai::Provider::Compatible {
            base_url.trim().to_string()
        } else {
            String::new()
        };
        let config = ai::Config { provider, model, base_url };
        config.validate().map_err(|message| EngineError::BadParams { cmd: "ai.configure".into(), message })?;
        self.ai = config;
        Ok(self.ai_settings())
    }

    pub fn start_ai_explain(&mut self, index: usize) -> Result<()> {
        if self.ai.provider.requires_key() && self.ai.key().is_none() {
            return Err(EngineError::Io(format!("{} is not set; set it in the environment to use AI explanations", self.ai.key_hint())));
        }
        let (diagnostic, relative, line) = self.ai_source(index)?;
        let payload = ai::preview(&diagnostic, &relative, &line);
        let config = self.ai.clone();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = cancel.clone();
        std::thread::Builder::new()
            .name("typesetcraft-ai".into())
            .spawn(move || {
                let _ = tx.send(ai::request(&config, ai::EXPLANATION_SYSTEM, &payload, &worker));
            })
            .map_err(|error| EngineError::Io(error.to_string()))?;
        self.ai_job = Some(AiJob { rx, cancel });
        Ok(())
    }

    pub fn project_outline(&mut self) -> Result<Value> {
        let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
        let mut entries = Vec::new();
        for file in project.files() {
            if !matches!(file.kind, FileKind::Tex | FileKind::Typst) {
                continue;
            }
            // Open buffers win over the file on disk, so the outline follows unsaved edits.
            let open = self.documents.iter().find(|document| document.path == file.path).map(|document| document.text.clone());
            let Some(text) = open.or_else(|| project.read_text(&file.path).ok()) else { continue };
            for heading in outline::scan(&text, file.kind) {
                entries.push(json!({
                    "file": file.path,
                    "relative": file.relative,
                    "line": heading.line,
                    "level": heading.level,
                    "title": heading.title,
                }));
                if entries.len() >= 500 {
                    break;
                }
            }
            if entries.len() >= 500 {
                break;
            }
        }
        Ok(json!({ "entries": entries }))
    }

    pub fn definition(&mut self, cursor: usize) -> Result<Value> {
        let document = self.active_document().ok_or(EngineError::NoProject)?;
        let kind = FileKind::from_path(&document.path);
        let Some(target) = nav::target(&document.text, cursor, kind) else {
            return Ok(json!({ "path": null }));
        };
        let citation = matches!(target.kind, nav::TargetKind::Citation | nav::TargetKind::CitationOrLabel);
        if citation && let Some((file, entry)) = self.bibliography.find(&target.key) {
            return Ok(json!({ "path": file.path, "line": entry.start_line, "column": 1, "key": target.key, "kind": "citation" }));
        }
        if target.kind == nav::TargetKind::File {
            let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
            let base = document.path.parent().unwrap_or(project.root()).to_path_buf();
            let mut candidates = vec![target.key.clone()];
            if Path::new(&target.key).extension().is_none() {
                candidates.push(format!("{}.tex", target.key));
                candidates.push(format!("{}.typ", target.key));
            }
            for key in candidates {
                let path = if Path::new(&key).is_absolute() { PathBuf::from(&key) } else { base.join(&key) };
                if let Ok(path) = path.canonicalize()
                    && project.contains(&path)
                    && path.is_file()
                {
                    return Ok(json!({ "path": path, "line": 1, "column": 1, "key": target.key, "kind": "file" }));
                }
            }
            return Ok(json!({ "path": null }));
        }
        let Some(project) = self.project.as_ref() else { return Ok(json!({ "path": null })) };
        let needle = if kind == FileKind::Typst { format!("<{}>", target.key) } else { format!("\\label{{{}}}", target.key) };
        for file in project.files() {
            if !matches!(file.kind, FileKind::Tex | FileKind::Typst) {
                continue;
            }
            let Ok(text) = project.read_text(&file.path) else { continue };
            if let Some(offset) = text.find(&needle) {
                let line = text[..offset].matches('\n').count() as u32 + 1;
                let column = text[..offset].rsplit('\n').next().map_or(1, |line| line.chars().count() as u32 + 1);
                return Ok(json!({ "path": file.path, "line": line, "column": column, "key": target.key, "kind": "label" }));
            }
        }
        Ok(json!({ "path": null }))
    }

    fn project_file(&self, relative: &str, new: bool) -> Result<PathBuf> {
        let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
        let relative = Path::new(relative);
        if relative.as_os_str().is_empty()
            || relative.is_absolute()
            || !relative.components().all(|component| matches!(component, std::path::Component::Normal(_)))
        {
            return Err(EngineError::BadParams { cmd: "project.file".into(), message: "expected a project-relative file path".into() });
        }
        let path = project.root().join(relative);
        if new {
            let parent = path.parent().ok_or_else(|| EngineError::Io("the file has no parent folder".into()))?;
            let mut existing = parent;
            while !existing.exists() {
                existing = existing.parent().ok_or_else(|| EngineError::Io("the file would be outside the project".into()))?;
            }
            let canonical = existing.canonicalize().map_err(|error| EngineError::Io(format!("{}: {error}", existing.display())))?;
            if !project.contains(&canonical) {
                return Err(EngineError::Io("the file would be outside the project".into()));
            }
            let suffix = parent.strip_prefix(existing).map_err(|error| EngineError::Io(error.to_string()))?;
            let destination_parent = canonical.join(suffix);
            let depth = destination_parent
                .strip_prefix(project.root())
                .map_err(|_| EngineError::Io("the file would be outside the project".into()))?
                .components()
                .count();
            if depth > 12 {
                return Err(EngineError::Io("the file would exceed the project scan depth limit".into()));
            }
            let path = destination_parent.join(relative.file_name().ok_or(EngineError::NoProject)?);
            if path.exists() {
                return Err(EngineError::Io(format!("{} already exists", path.display())));
            }
            Ok(path)
        } else {
            let path = path.canonicalize().map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
            if !project.contains(&path) || !path.is_file() {
                return Err(EngineError::Io("the file is outside the project or is not a regular file".into()));
            }
            Ok(path)
        }
    }

    pub fn create_file(&mut self, relative: &str, text: &str) -> Result<Value> {
        if self.project.as_ref().is_some_and(|project| project.files().len() >= 4000) {
            return Err(EngineError::Io("the project scan file limit has been reached".into()));
        }
        let path = self.project_file(relative, true)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| EngineError::Io(error.to_string()))?;
        }
        let mut file =
            tempfile::NamedTempFile::new_in(path.parent().ok_or(EngineError::NoProject)?).map_err(|error| EngineError::Io(error.to_string()))?;
        file.write_all(text.as_bytes()).map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        file.persist_noclobber(&path).map_err(|error| EngineError::Io(error.error.to_string()))?;
        let warning = self.finish_file_mutation(None, Some(&path));
        let relative = self.project.as_ref().map(|project| project.relative(&path)).unwrap_or_default();
        Ok(json!({ "path": path, "relative": relative, "warning": warning }))
    }

    pub fn import_file(&mut self, source: &Path, relative: Option<&str>) -> Result<Value> {
        let source = source.canonicalize().map_err(|error| EngineError::Io(format!("{}: {error}", source.display())))?;
        if !source.is_file() {
            return Err(EngineError::Io("the import source is not a regular file".into()));
        }
        let metadata = fs::metadata(&source).map_err(|error| EngineError::Io(format!("{}: {error}", source.display())))?;
        if metadata.len() > 64 * 1024 * 1024 {
            return Err(EngineError::Io("the import source is larger than 64 MiB".into()));
        }
        let relative = match relative {
            Some(relative) => relative.to_string(),
            None => source
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .ok_or_else(|| EngineError::Io("the import source has no file name".into()))?,
        };
        if self.project.as_ref().is_some_and(|project| project.files().len() >= 4000) {
            return Err(EngineError::Io("the project scan file limit has been reached".into()));
        }
        let target = self.project_file(&relative, true)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| EngineError::Io(error.to_string()))?;
        }
        let mut input = fs::File::open(&source).map_err(|error| EngineError::Io(format!("{}: {error}", source.display())))?;
        let mut output =
            tempfile::NamedTempFile::new_in(target.parent().ok_or(EngineError::NoProject)?).map_err(|error| EngineError::Io(error.to_string()))?;
        let bytes = std::io::copy(&mut std::io::Read::take(&mut input, 64 * 1024 * 1024 + 1), &mut output)
            .map_err(|error| EngineError::Io(error.to_string()))?;
        if bytes > 64 * 1024 * 1024 {
            return Err(EngineError::Io("the import source grew beyond 64 MiB".into()));
        }
        output.persist_noclobber(&target).map_err(|error| EngineError::Io(error.error.to_string()))?;
        let warning = self.finish_file_mutation(None, Some(&target));
        let relative = self.project.as_ref().map(|project| project.relative(&target)).unwrap_or_default();
        Ok(json!({ "path": target, "relative": relative, "bytes": bytes, "warning": warning }))
    }

    pub fn rename_file(&mut self, from: &str, to: &str) -> Result<Value> {
        let mut preflight = self.project.as_ref().ok_or(EngineError::NoProject)?.clone();
        preflight.refresh_files()?;
        let from_path = self.project_file(from, false)?;
        let to_path = self.project_file(to, true)?;
        if self
            .recovery
            .as_ref()
            .is_some_and(|store| store.pending.iter().any(|draft| rename_paths_conflict(&store.root.join(&draft.path), &to_path)))
        {
            return Err(EngineError::Io("restore or discard the destination recovery draft before renaming".into()));
        }
        if self.documents.iter().any(|document| rename_paths_conflict(&document.path, &to_path) && document.path != from_path) {
            return Err(EngineError::Io("close or save the destination document before renaming".into()));
        }
        if configured_main_matches(preflight.root(), &from_path)? {
            return Err(EngineError::Io("update the configured main in typesetcraft.toml before renaming this document".into()));
        }
        if let Some(parent) = to_path.parent() {
            fs::create_dir_all(parent).map_err(|error| EngineError::Io(error.to_string()))?;
        }
        if preflight.main() == from_path && !matches!(FileKind::from_path(&to_path), FileKind::Tex | FileKind::Typst) {
            return Err(EngineError::Io("the main document must have a TeX or Typst extension".into()));
        }
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        rustix::fs::renameat_with(rustix::fs::CWD, &from_path, rustix::fs::CWD, &to_path, rustix::fs::RenameFlags::NOREPLACE)
            .map_err(|error| EngineError::Io(error.to_string()))?;
        #[cfg(windows)]
        rename_noclobber_windows(&from_path, &to_path).map_err(|error| EngineError::Io(error.to_string()))?;
        #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple", windows)))]
        return Err(EngineError::Io("safe no-replace rename is unsupported on this platform".into()));
        let relative = self.project.as_ref().map(|project| project.relative(&to_path)).unwrap_or_default();
        for document in &mut self.documents {
            if document.path == from_path {
                document.path = to_path.clone();
                document.relative = relative.clone();
            }
        }
        if let Some(store) = self.recovery.as_mut() {
            for draft in &mut store.pending {
                if store.root.join(&draft.path) == from_path {
                    draft.path = to_path.strip_prefix(&store.root).map_err(|error| EngineError::Io(error.to_string()))?.to_path_buf();
                }
            }
        }
        self.recovery_dirty = true;
        let mut warning = self.finish_file_mutation(Some(&from_path), Some(&to_path));
        if let Err(error) = self.checkpoint_recovery() {
            warning = Some(match warning {
                Some(scan) => format!("{scan}; {error}"),
                None => error.to_string(),
            });
            self.last_error = warning.clone();
        }
        Ok(json!({ "path": to_path, "relative": relative, "warning": warning }))
    }

    pub fn delete_file(&mut self, relative: &str) -> Result<Value> {
        let mut preflight = self.project.as_ref().ok_or(EngineError::NoProject)?.clone();
        preflight.refresh_files()?;
        let path = self.project_file(relative, false)?;
        if self.project.as_ref().is_some_and(|project| project.main() == path) || configured_main_matches(preflight.root(), &path)? {
            return Err(EngineError::Io("choose another main file and update typesetcraft.toml before deleting this one".into()));
        }
        fs::remove_file(&path).map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        if let Some(index) = self.documents.iter().position(|document| document.path == path) {
            self.close_document_with_discard(index, true);
        }
        if let Some(store) = self.recovery.as_mut() {
            store.pending.retain(|draft| store.root.join(&draft.path) != path);
        }
        self.recovery_dirty = true;
        let mut warning = self.finish_file_mutation(Some(&path), None);
        if let Err(error) = self.checkpoint_recovery() {
            warning = Some(match warning {
                Some(scan) => format!("{scan}; {error}"),
                None => error.to_string(),
            });
            self.last_error = warning.clone();
        }
        Ok(json!({ "path": path, "warning": warning }))
    }

    fn finish_file_mutation(&mut self, old: Option<&Path>, new: Option<&Path>) -> Option<String> {
        let warning = self.project.as_mut().and_then(|project| {
            let renamed_main = new.is_some() && old.is_some_and(|old| project.main() == old);
            project.apply_file_mutation(old, new);
            let mut errors = Vec::new();
            if renamed_main && let Err(error) = project.reload_config() {
                errors.push(error.to_string());
            }
            if let Err(error) = project.refresh_files() {
                errors.push(error.to_string());
            }
            (!errors.is_empty()).then(|| errors.join("; "))
        });
        self.last_error = warning.clone();
        self.refresh_labels();
        if old.into_iter().chain(new).any(|path| FileKind::from_path(path) == FileKind::Bib) {
            self.refresh_bibliography();
        }
        self.revision = self.revision.wrapping_add(1);
        warning
    }

    fn refresh_labels(&mut self) {
        let mut labels = std::collections::BTreeSet::new();
        let mut tex_definitions = Vec::new();
        let mut typst_definitions = Vec::new();
        if let Some(project) = &self.project {
            for file in project.files() {
                if !matches!(file.kind, FileKind::Tex | FileKind::Typst) {
                    continue;
                }
                // An open buffer wins: a restored draft's labels are not on disk yet.
                let text = self
                    .documents
                    .iter()
                    .find(|document| document.path == file.path)
                    .map(|document| document.text.clone())
                    .or_else(|| project.read_text(&file.path).ok());
                if let Some(text) = text {
                    labels.extend(completion::labels(&text, file.kind));
                    match file.kind {
                        FileKind::Tex => tex_definitions.extend(completion::definitions(&text, file.kind)),
                        FileKind::Typst => typst_definitions.extend(completion::definitions(&text, file.kind)),
                        _ => {}
                    }
                }
            }
        }
        self.labels = labels.into_iter().collect();
        tex_definitions.sort();
        tex_definitions.dedup();
        typst_definitions.sort();
        typst_definitions.dedup();
        self.tex_definitions = tex_definitions;
        self.typst_definitions = typst_definitions;
    }

    fn definition_choices(&self, kind: FileKind) -> Vec<String> {
        let mut definitions = std::collections::BTreeSet::new();
        match kind {
            FileKind::Tex => definitions.extend(self.tex_definitions.iter().cloned()),
            FileKind::Typst => definitions.extend(self.typst_definitions.iter().cloned()),
            _ => return Vec::new(),
        }
        for document in &self.documents {
            let document_kind = FileKind::from_path(&document.path);
            if document_kind == kind {
                definitions.extend(completion::definitions(&document.text, kind));
            }
        }
        definitions.into_iter().collect()
    }

    fn file_choices(&self, keep: impl Fn(&typesetcraft_project::ProjectFile) -> bool) -> Vec<String> {
        let Some(project) = self.project.as_ref() else { return Vec::new() };
        project.files().iter().filter(|file| keep(file)).map(|file| file.relative.clone()).collect()
    }

    fn label_choices(&self) -> Vec<String> {
        let mut labels: std::collections::BTreeSet<String> = self.labels.iter().cloned().collect();
        for document in &self.documents {
            labels.extend(completion::labels(&document.text, FileKind::from_path(&document.path)));
        }
        labels.into_iter().collect()
    }

    fn spell_dictionary_path(&self) -> Option<PathBuf> {
        self.recovery_dir.as_ref().and_then(|directory| directory.parent()).map(|base| base.join("spell-ignore.txt"))
    }

    fn ignored_words(&self) -> std::collections::BTreeSet<String> {
        self.spell_dictionary_path()
            .and_then(|path| fs::read_to_string(path).ok())
            .into_iter()
            .flat_map(|text| text.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_lowercase).collect::<Vec<_>>())
            .collect()
    }

    pub fn update_bib_entry(&mut self, key: &str, updates: &serde_json::Map<String, Value>) -> Result<Value> {
        let (path, entry_type, fields, start_line, end_line) = {
            let (file, entry) = self.bibliography.find(key).ok_or_else(|| EngineError::Io(format!("citation key {key} was not found")))?;
            (
                file.path.clone(),
                entry.entry_type.clone(),
                entry.fields.iter().map(|field| (field.name.clone(), field.value.clone())).collect::<Vec<_>>(),
                entry.start_line as usize,
                entry.end_line as usize,
            )
        };
        let mut fields = fields;
        for (name, value) in updates {
            let Some(value) = value.as_str() else { continue };
            let name = match name.as_str() {
                "venue" => fields
                    .iter()
                    .find(|(field, _)| matches!(field.as_str(), "journal" | "journaltitle" | "booktitle" | "publisher" | "school" | "institution"))
                    .map(|(field, _)| field.clone())
                    .unwrap_or_else(|| if entry_type == "article" { "journal".into() } else { "booktitle".into() }),
                other => other.to_string(),
            };
            if let Some((_, current)) = fields.iter_mut().find(|(field, _)| field == &name) {
                *current = value.to_string();
            } else if !value.trim().is_empty() {
                fields.push((name, value.to_string()));
            }
        }
        let mut entry = format!("@{entry_type}{{{key},\n");
        for (name, value) in &fields {
            let value = value.replace('\n', " ").trim().to_string();
            entry.push_str(&format!("  {name} = {{{value}}},\n"));
        }
        entry.push_str("}\n");
        let text = fs::read_to_string(&path).map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        let mut lines: Vec<&str> = text.lines().collect();
        if start_line == 0 || end_line < start_line || end_line > lines.len() {
            return Err(EngineError::Io("the bibliography entry moved; refresh the bibliography".into()));
        }
        let insert_at = start_line - 1;
        lines.splice(insert_at..end_line, entry.lines());
        let parent = path.parent().ok_or_else(|| EngineError::Io("the bibliography has no parent folder".into()))?;
        let temp = tempfile::NamedTempFile::new_in(parent).map_err(|error| EngineError::Io(error.to_string()))?;
        let mut output = temp.as_file();
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                output.write_all(b"\n").map_err(|error| EngineError::Io(error.to_string()))?;
            }
            output.write_all(line.as_bytes()).map_err(|error| EngineError::Io(error.to_string()))?;
        }
        output.write_all(b"\n").map_err(|error| EngineError::Io(error.to_string()))?;
        temp.persist(&path).map_err(|error| EngineError::Io(error.to_string()))?;
        self.refresh_bibliography();
        Ok(json!({ "path": path, "key": key }))
    }

    pub fn import_bib_file(&self, path: &str) -> Result<Value> {
        let existing: Vec<String> = self.bibliography.citation_keys().into_iter().map(str::to_string).collect();
        let entries = bibimport::import_file(Path::new(path), &existing).map_err(EngineError::Io)?;
        Ok(json!({ "items": entries }))
    }

    pub fn doi_preview(&self, doi: &str) -> Result<Value> {
        let doi = doi::normalize(doi).map_err(EngineError::Io)?;
        Ok(json!({ "doi": doi, "url": doi::url(&doi) }))
    }

    pub fn doi_fetch(&self, doi: &str) -> Result<Value> {
        self.doi_fetch_job(doi)()
    }

    /// The Crossref lookup of [`Session::doi_fetch`] as a job for a worker thread, since the
    /// request can take seconds. The project's citation keys are read now, so the job owns all it
    /// needs.
    pub fn doi_fetch_job(&self, doi: &str) -> impl FnOnce() -> Result<Value> + Send + 'static {
        let doi = doi.to_string();
        let existing: Vec<String> = self.bibliography.citation_keys().into_iter().map(str::to_string).collect();
        move || {
            let entry = doi::fetch(&doi).map_err(EngineError::Io)?;
            let entry = doi::entry_with_unique_key(entry, &existing);
            serde_json::to_value(entry).map_err(|error| EngineError::Io(error.to_string()))
        }
    }

    /// The Zotero listing of `bib.zotero.list` as a job for a worker thread.
    pub fn zotero_fetch_job(&self) -> impl FnOnce() -> Result<Value> + Send + 'static {
        let existing: Vec<String> = self.bibliography.citation_keys().into_iter().map(str::to_string).collect();
        move || {
            let items = zotero::fetch(&existing).map_err(EngineError::Io)?;
            Ok(json!({ "items": items }))
        }
    }

    pub fn add_bib_entry(&mut self, entry: &str, key: &str) -> Result<Value> {
        if key.is_empty() || !key.chars().all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | ':')) {
            return Err(EngineError::BadParams { cmd: "bib.add_entry".into(), message: "invalid citation key".into() });
        }
        if self.bibliography.citation_keys().contains(&key) {
            return Err(EngineError::Io(format!("citation key {key} already exists")));
        }
        let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
        let relative =
            project.files().iter().find(|file| file.kind == FileKind::Bib).map_or_else(|| "references.bib".to_string(), |file| file.relative.clone());
        if !project.files().iter().any(|file| file.relative == relative) {
            self.create_file(&relative, "")?;
        }
        let path = self.project_file(&relative, false)?;
        let mut file = fs::OpenOptions::new().append(true).open(&path).map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        write!(file, "\n{}\n", entry.trim_end()).map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        self.refresh_bibliography();
        Ok(json!({ "path": path, "relative": relative, "key": key }))
    }

    pub fn spell_check(&self, language: Option<&str>) -> Result<Value> {
        let document = self.active_document().ok_or(EngineError::NoProject)?;
        if self.has_pending_draft(&document.path) {
            return Err(EngineError::PendingRecovery);
        }
        let ignored = self.ignored_words();
        let issues: Vec<spell::Issue> = spell::check(&document.text, FileKind::from_path(&document.path), language)
            .map_err(EngineError::Io)?
            .into_iter()
            .filter(|issue| !ignored.contains(&issue.word.to_lowercase()))
            .collect();
        Ok(json!({ "issues": issues, "count": issues.len() }))
    }

    pub fn spell_ignore(&self, word: &str) -> Result<Value> {
        let word = word.trim();
        if word.is_empty() || word.len() > 64 || word.chars().any(char::is_whitespace) {
            return Err(EngineError::BadParams { cmd: "spell.ignore".into(), message: "expected a single word".into() });
        }
        let path = self.spell_dictionary_path().ok_or_else(|| EngineError::Io("the spelling dictionary needs a user state directory".into()))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| EngineError::Io(format!("{}: {error}", parent.display())))?;
        }
        let mut options = fs::OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        writeln!(file, "{}", word.to_lowercase()).map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        Ok(json!({ "word": word, "saved": true }))
    }

    /// The retex provider for the active document, rebuilt when the path or the build's symbols
    /// change and synced with the current buffer text.
    fn ensure_retex_provider(&mut self) -> Option<&mut provider::Provider> {
        let (path, text) = {
            let document = self.active_document()?;
            (document.path.clone(), document.text.clone())
        };
        let symbols = self.retex_symbols.clone()?;
        let hash = provider::hash(serde_json::to_string(&symbols).ok()?.as_bytes());
        if self.retex_provider.is_none() || self.retex_provider_path.as_ref() != Some(&path) || self.retex_provider_symbols != hash {
            self.retex_provider = Some(provider::Provider::new(&path, &text, &symbols));
            self.retex_provider_path = Some(path);
            self.retex_provider_symbols = hash;
        }
        let provider = self.retex_provider.as_mut()?;
        provider.update_text(&text);
        Some(provider)
    }

    /// Hover from the last retex build, for what the local index does not know.
    fn provider_hover(&mut self, offset: usize) -> Option<String> {
        let text = self.active_document()?.text.clone();
        self.ensure_retex_provider()?.hover(&text, offset)
    }

    fn provider_completions(&mut self, offset: usize) -> Vec<String> {
        let Some(text) = self.active_document().map(|document| document.text.clone()) else { return Vec::new() };
        self.ensure_retex_provider().map(|provider| provider.completions(&text, offset)).unwrap_or_default()
    }

    pub fn completions(&self, cursor: usize) -> Vec<String> {
        let Some(doc) = self.active_document() else { return Vec::new() };
        if self.has_pending_draft(&doc.path) {
            return Vec::new();
        }
        let kind = FileKind::from_path(&doc.path);
        if let Some(reference) = completion::reference(&doc.text, cursor, kind) {
            let bibliography = self.live_bibliography();
            let mut values = match reference.kind {
                completion::ReferenceKind::Citation => bibliography.citation_keys().into_iter().map(str::to_string).collect::<Vec<_>>(),
                completion::ReferenceKind::Label => self.label_choices(),
                completion::ReferenceKind::TypstAt => {
                    let mut values: Vec<String> = bibliography.citation_keys().into_iter().map(str::to_string).collect();
                    values.extend(self.label_choices());
                    values
                }
                completion::ReferenceKind::Input => self.file_choices(|file| matches!(file.kind, FileKind::Tex)),
                completion::ReferenceKind::Image => self.file_choices(|file| matches!(file.kind, FileKind::Image)),
                completion::ReferenceKind::Bibliography => self.file_choices(|file| matches!(file.kind, FileKind::Bib)),
                completion::ReferenceKind::TypstInclude => self.file_choices(|file| matches!(file.kind, FileKind::Typst)),
            };
            values.sort();
            values.dedup();
            values.retain(|value| value.starts_with(reference.prefix) && value != reference.prefix);
            values.truncate(6);
            return values;
        }
        completion::at(&doc.text, cursor, kind).map_or_else(Vec::new, |token| {
            let mut names: Vec<String> = token.suggestions().map(str::to_string).collect();
            for name in self.definition_choices(kind) {
                if name.starts_with(token.prefix) && name != token.prefix && !names.contains(&name) {
                    names.push(name);
                }
            }
            names.truncate(6);
            names
        })
    }

    fn complete(&mut self, cursor: usize, name: &str) -> Result<usize> {
        let doc = self.active_document().ok_or(EngineError::NoProject)?;
        if self.has_pending_draft(&doc.path) {
            return Err(EngineError::PendingRecovery);
        }
        let invalid = || EngineError::BadParams { cmd: "editor.complete".into(), message: "suggestion no longer matches the cursor".into() };
        if !self.completions(cursor).iter().any(|suggestion| suggestion == name) {
            return Err(invalid());
        }
        let kind = FileKind::from_path(&doc.path);
        let (range, prefix_len) = if let Some(reference) = completion::reference(&doc.text, cursor, kind) {
            (reference.range, reference.prefix.chars().count())
        } else if let Some(token) = completion::at(&doc.text, cursor, kind) {
            (token.range, token.prefix.chars().count())
        } else {
            return Err(invalid());
        };
        let doc = self.active_document_mut().ok_or(EngineError::NoProject)?;
        let new_cursor = cursor - prefix_len + name.chars().count();
        doc.text.replace_range(range, name);
        doc.dirty = true;
        self.recovery_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        Ok(new_cursor)
    }

    /// Re-scan the project's files while keeping open buffers, after outside changes.
    pub fn refresh_project(&mut self) -> Result<()> {
        let Some(project) = self.project.as_mut() else { return Err(EngineError::NoProject) };
        project.refresh_files()?;
        project.reload_config()?;
        self.refresh_labels();
        self.refresh_bibliography();
        Ok(())
    }

    pub fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }

    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    pub fn active_index(&self) -> Option<usize> {
        self.active
    }

    pub fn document(&self, index: usize) -> Option<&Document> {
        self.documents.get(index)
    }

    pub fn document_mut(&mut self, index: usize) -> Option<&mut Document> {
        self.documents.get_mut(index)
    }

    pub fn active_document(&self) -> Option<&Document> {
        self.active.and_then(|index| self.documents.get(index))
    }

    pub fn active_document_mut(&mut self) -> Option<&mut Document> {
        self.active.and_then(|index| self.documents.get_mut(index))
    }

    pub fn set_active(&mut self, index: usize) -> bool {
        if index < self.documents.len() {
            self.active = Some(index);
            true
        } else {
            false
        }
    }

    pub fn close_document(&mut self, index: usize) -> bool {
        self.close_document_with_discard(index, false)
    }

    fn close_document_with_discard(&mut self, index: usize, discard: bool) -> bool {
        let Some(document) = self.documents.get(index) else { return false };
        if document.dirty && !discard {
            return false;
        }
        self.documents.remove(index);
        self.active = match self.active {
            Some(active) if active == index => {
                if self.documents.is_empty() {
                    None
                } else {
                    Some(active.min(self.documents.len() - 1))
                }
            }
            Some(active) if active > index => Some(active - 1),
            other => other,
        };
        true
    }

    pub fn open_project(&mut self, root: impl AsRef<Path>) -> Result<()> {
        self.open_project_with_main(root.as_ref(), None, false)
    }

    fn open_project_with_main(&mut self, root: &Path, main: Option<&Path>, discard: bool) -> Result<()> {
        if !discard && self.documents.iter().any(|document| document.dirty) {
            return Err(EngineError::UnsavedChanges);
        }
        let project = Project::open_with_main(root, main)?;
        let path = project.main().to_path_buf();
        let text = project.read_text(&path)?;
        let relative = project.relative(&path);
        let same_root = self.recovery.as_ref().is_some_and(|store| store.root == project.root());
        let recovery = if same_root {
            None
        } else {
            self.recovery_dir.as_deref().map(|base| Recovery::open(base, project.root())).transpose().map_err(EngineError::Recovery)?
        };
        self.write_recovery(None, false)?;
        if !same_root {
            self.recovery = recovery;
        }
        self.recovery_dirty = false;
        self.search_job = None;
        self.ai_job = None;
        self.rewrite_job = None;
        self.cancel_build();
        self.current_build = None;
        self.history = self.history_base.as_deref().and_then(|base| history::History::open(base, project.root()).ok());
        // A new project's first autosave takes a snapshot, whatever the last project did.
        self.last_history_capture = None;
        self.project = Some(project);
        self.documents = vec![Document { path, relative, original: text.clone(), text, dirty: false }];
        self.active = Some(0);
        self.toolchain = None;
        self.engine = None;
        // The worker's sandbox names the old project, so it cannot build the new one.
        self.retex = None;
        self.retex_symbols = None;
        self.retex_provider = None;
        self.retex_provider_path = None;
        self.status = BuildStatus::Idle;
        self.last_duration = Duration::ZERO;
        self.diagnostics.clear();
        self.log_text.clear();
        self.last_good_pdf = None;
        self.synctex = None;
        self.bibliography = Bibliography::default();
        self.last_error = None;
        self.refresh_bibliography();
        self.refresh_labels();
        // Do not adopt an existing PDF on open: it may be stale or from a failed build. The
        // preview starts empty and is filled by a successful build in this session.
        Ok(())
    }

    pub fn open_file(&mut self, path: impl AsRef<Path>) -> Result<usize> {
        let path = path.as_ref();
        let canonical = path.canonicalize().map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        if let Some(index) = self.documents.iter().position(|document| document.path == canonical) {
            self.active = Some(index);
            return Ok(index);
        }
        let Some(project) = self.project.as_ref() else { return Err(EngineError::NoProject) };
        if self.recovery.is_some() && !project.contains(&canonical) {
            return Err(EngineError::Io("open the file's project before editing a source outside the current project".into()));
        }
        let text = project.read_text(&canonical)?;
        let relative = project.relative(&canonical);
        self.documents.push(Document { path: canonical, relative, original: text.clone(), text, dirty: false });
        let index = self.documents.len() - 1;
        self.active = Some(index);
        Ok(index)
    }

    /// Apply whole-buffer replacements atomically: every `before` must still match. The set is
    /// kept as the last transaction so [`Session::undo_last_transaction`] can revert it.
    pub fn apply_transaction(&mut self, edits: Vec<BufferEdit>) -> Result<usize> {
        if edits.is_empty() {
            return Err(EngineError::Io("the transaction is empty".into()));
        }
        for edit in &edits {
            let current = self
                .documents
                .iter()
                .find(|document| document.path == edit.path)
                .ok_or_else(|| EngineError::Io(format!("{} is not open", edit.path.display())))?;
            if current.text != edit.before {
                return Err(EngineError::SourceChanged(edit.path.clone()));
            }
        }
        for edit in &edits {
            if let Some(document) = self.documents.iter_mut().find(|document| document.path == edit.path) {
                document.text.clone_from(&edit.after);
                document.dirty = true;
            }
        }
        self.revision = self.revision.wrapping_add(1);
        self.recovery_dirty = true;
        let count = edits.len();
        self.last_transaction = Some(Transaction { edits, revision: self.revision });
        self.refresh_labels();
        self.refresh_bibliography();
        Ok(count)
    }

    /// Revert the last transaction when no later edit has happened; buffers stay dirty.
    pub fn undo_last_transaction(&mut self) -> Result<usize> {
        {
            let Some(transaction) = &self.last_transaction else { return Err(EngineError::Io("no transaction to undo".into())) };
            if transaction.revision != self.revision {
                return Err(EngineError::Io("the buffer changed after this transaction".into()));
            }
            for edit in &transaction.edits {
                let Some(document) = self.documents.iter().find(|document| document.path == edit.path) else {
                    return Err(EngineError::Io(format!("{} is no longer open", edit.path.display())));
                };
                if document.text != edit.after {
                    return Err(EngineError::SourceChanged(edit.path.clone()));
                }
            }
        }
        let Some(transaction) = self.last_transaction.take() else { return Err(EngineError::Io("no transaction to undo".into())) };
        for edit in &transaction.edits {
            if let Some(document) = self.documents.iter_mut().find(|document| document.path == edit.path) {
                document.text.clone_from(&edit.before);
                document.dirty = true;
            }
        }
        self.revision = self.revision.wrapping_add(1);
        self.recovery_dirty = true;
        let count = transaction.edits.len();
        self.refresh_labels();
        self.refresh_bibliography();
        Ok(count)
    }

    /// Reload a clean document after an external edit. Dirty buffers are never discarded.
    /// Returns whether content changed; deletion/read failure preserves the existing buffer.
    pub fn reload_clean_document(&mut self, index: usize) -> Result<bool> {
        let document = self.documents.get(index).ok_or(EngineError::NoProject)?;
        if document.dirty {
            return Err(EngineError::SourceChanged(document.path.clone()));
        }
        if document.path.canonicalize().ok().as_deref() != Some(document.path.as_path()) {
            return Err(EngineError::SourceChanged(document.path.clone()));
        }
        let text = self.project.as_ref().ok_or(EngineError::NoProject)?.read_text(&document.path)?;
        if text == document.text {
            return Ok(false);
        }
        let document = &mut self.documents[index];
        document.original.clone_from(&text);
        document.text = text;
        self.revision = self.revision.wrapping_add(1);
        self.refresh_labels();
        self.refresh_bibliography();
        Ok(true)
    }

    /// Dirty conflict, take theirs: replace the buffer with disk content the user saw.
    /// `theirs` is the snapshot from `file.compare_disk`; a newer disk edit invalidates it.
    pub fn take_disk(&mut self, index: usize, theirs: &str) -> Result<bool> {
        let document = self.documents.get(index).ok_or(EngineError::NoProject)?;
        if !document.dirty {
            return Ok(false);
        }
        if document.path.canonicalize().ok().as_deref() != Some(document.path.as_path()) {
            return Err(EngineError::SourceChanged(document.path.clone()));
        }
        let disk = self.project.as_ref().ok_or(EngineError::NoProject)?.read_text(&document.path)?;
        if disk != theirs {
            return Err(EngineError::SourceChanged(document.path.clone()));
        }
        let document = &mut self.documents[index];
        document.original.clone_from(&disk);
        document.text = disk;
        document.dirty = false;
        self.revision = self.revision.wrapping_add(1);
        self.recovery_dirty = true;
        self.refresh_labels();
        self.refresh_bibliography();
        Ok(true)
    }

    /// Dirty conflict, keep mine: write the buffer over the disk only after the user chose it,
    /// and only while disk still matches the snapshot they chose against.
    pub fn keep_mine(&mut self, index: usize, theirs: &str) -> Result<bool> {
        let document = self.documents.get(index).ok_or(EngineError::NoProject)?;
        if !document.dirty {
            return Ok(false);
        }
        if document.path.canonicalize().ok().as_deref() != Some(document.path.as_path()) {
            return Err(EngineError::SourceChanged(document.path.clone()));
        }
        let disk = self.project.as_ref().ok_or(EngineError::NoProject)?.read_text(&document.path)?;
        if disk != theirs {
            return Err(EngineError::SourceChanged(document.path.clone()));
        }
        self.write_dirty_document(index)?;
        self.capture_history();
        Ok(true)
    }

    /// Dirty conflict, save copy: write the buffer beside the file without touching either side.
    /// The `.conflict` suffix keeps the copy out of project scans and builds.
    pub fn save_conflict_copy(&self, index: usize) -> Result<PathBuf> {
        use std::io::Write as _;
        let document = self.documents.get(index).ok_or(EngineError::NoProject)?;
        let name = document.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let path = document.path.with_file_name(format!("{name}.conflict"));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        file.write_all(document.text.as_bytes()).map_err(|error| EngineError::Io(format!("{}: {error}", path.display())))?;
        Ok(path)
    }

    pub fn save_active(&mut self) -> Result<()> {
        let index = self.active.ok_or(EngineError::NoProject)?;
        self.save_document(index)
    }

    /// Saves one document and takes a history snapshot (an explicit save, as Ctrl+S).
    pub fn save_document(&mut self, index: usize) -> Result<()> {
        if self.write_dirty_document(index)? {
            self.capture_history();
        }
        self.checkpoint_recovery()
    }

    /// Writes document `index` if it has unsaved changes. Returns whether it did; the history
    /// snapshot is the caller's.
    fn write_dirty_document(&mut self, index: usize) -> Result<bool> {
        let refresh_bib =
            self.documents.get(index).is_some_and(|document| document.path.extension().and_then(|extension| extension.to_str()) == Some("bib"));
        let document = self.documents.get_mut(index).ok_or(EngineError::NoProject)?;
        if !document.dirty {
            return Ok(false);
        }
        if document.path.canonicalize().ok().as_deref() != Some(document.path.as_path()) {
            return Err(EngineError::SourceChanged(document.path.clone()));
        }
        let current = self.project.as_ref().ok_or(EngineError::NoProject)?.read_text(&document.path)?;
        if current != document.original && current != document.text {
            return Err(EngineError::SourceChanged(document.path.clone()));
        }
        write_document(document).map_err(|error| EngineError::Io(format!("{}: {error}", document.path.display())))?;
        document.dirty = false;
        document.original.clone_from(&document.text);
        self.recovery_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        if refresh_bib {
            self.refresh_bibliography();
        } else {
            self.refresh_labels();
        }
        Ok(true)
    }

    fn capture_history(&mut self) {
        let (Some(history), Some(project)) = (self.history.as_ref(), self.project.as_ref()) else { return };
        self.last_history_capture = Some(Instant::now());
        if let Err(error) = history.capture(project) {
            self.last_error = Some(format!("history: {error}"));
        }
    }

    /// Conservative submission scan: unresolved citations/references and missing figures.
    /// Open buffers win over disk; commented text is skipped. This is not a compliance check.
    pub fn preflight(&mut self) -> Result<Value> {
        self.refresh_labels();
        let Some(project) = &self.project else { return Err(EngineError::NoProject) };
        let root = project.root().to_path_buf();
        let mut sources: Vec<(String, String)> = self
            .documents
            .iter()
            .filter(|document| matches!(FileKind::from_path(&document.path), FileKind::Tex | FileKind::Typst))
            .map(|document| (document.relative.clone(), document.text.clone()))
            .collect();
        for file in project.files().iter().filter(|file| matches!(file.kind, FileKind::Tex | FileKind::Typst)) {
            if !self.documents.iter().any(|document| document.path == file.path)
                && let Ok(text) = project.read_text(&file.path)
            {
                sources.push((file.relative.clone(), text));
            }
        }
        let bibliography = self.live_bibliography();
        let bibliography_keys: std::collections::HashSet<String> = bibliography.citation_keys().into_iter().map(str::to_string).collect();
        let labels: std::collections::HashSet<String> = self.label_choices().into_iter().collect();
        let mut issues = Vec::new();
        for (relative, text) in &sources {
            for finding in preflight::findings(text) {
                match finding {
                    preflight::Finding::Citation { line, key } if !bibliography_keys.contains(&key) => {
                        issues.push(json!({ "kind": "citation", "file": relative, "line": line, "key": key }));
                    }
                    preflight::Finding::Reference { line, key } if !labels.contains(&key) => {
                        issues.push(json!({ "kind": "reference", "file": relative, "line": line, "key": key }));
                    }
                    preflight::Finding::Image { line, path } if !root.join(&path).is_file() => {
                        issues.push(json!({ "kind": "image", "file": relative, "line": line, "key": path }));
                    }
                    _ => {}
                }
            }
            for (line, word) in preflight::doubled_words(text) {
                issues.push(json!({ "kind": "writing", "file": relative, "line": line, "key": word }));
            }
        }
        // Typesetting warnings from the last build already carry a file and line; they are the
        // only overfull/underfull evidence the project has without a real validator.
        for diagnostic in self.diagnostics() {
            if diagnostic.severity == Severity::Warning
                && (diagnostic.message.starts_with("Overfull ") || diagnostic.message.starts_with("Underfull "))
            {
                issues.push(json!({
                    "kind": "typeset",
                    "file": diagnostic.file,
                    "line": diagnostic.line.unwrap_or(0),
                    "key": diagnostic.message,
                }));
            }
        }
        Ok(json!({ "issues": issues }))
    }

    /// Writes the project's source files (not build artifacts) to a ZIP at `dest`.
    pub fn export_zip(&self, dest: &Path) -> Result<Value> {
        let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
        let stem = project.main().file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let dest_canonical =
            dest.parent().and_then(|parent| parent.canonicalize().ok()).map(|parent| parent.join(dest.file_name().unwrap_or_default()));
        let files: Vec<(String, PathBuf)> = project
            .files()
            .iter()
            .filter(|file| !archive::is_build_artifact(&file.relative, &stem))
            // Never archive the archive itself when it is saved inside the project.
            .filter(|file| dest_canonical.as_ref() != Some(&file.path))
            .map(|file| (file.relative.clone(), file.path.clone()))
            .collect();
        let count = archive::write_zip(dest, project.root(), &files).map_err(|error| EngineError::Io(format!("{}: {error}", dest.display())))?;
        Ok(json!({ "path": dest, "files": count }))
    }

    pub fn history_entries(&self) -> Result<Value> {
        let history = self.history.as_ref().ok_or_else(|| EngineError::Io("history is unavailable for this project".into()))?;
        let entries = history.entries().map_err(|error| EngineError::Io(error.to_string()))?;
        Ok(json!({ "entries": entries }))
    }

    pub fn capture_history_now(&self) -> Result<Value> {
        let (history, project) = match (self.history.as_ref(), self.project.as_ref()) {
            (Some(history), Some(project)) => (history, project),
            _ => return Err(EngineError::Io("history is unavailable for this project".into())),
        };
        let entry = history.capture(project).map_err(|error| EngineError::Io(error.to_string()))?;
        Ok(json!({ "entry": entry }))
    }

    pub fn restore_history(&mut self, id: &str) -> Result<Value> {
        // Invalidate before any fallible step: a partial restore must not keep a current preview.
        self.last_good_pdf = None;
        self.synctex = None;
        let (history, project) = match (self.history.as_ref(), self.project.as_ref()) {
            (Some(history), Some(project)) => (history, project),
            _ => return Err(EngineError::Io("history is unavailable for this project".into())),
        };
        let unsaved: Vec<(PathBuf, String)> =
            self.documents.iter().filter(|document| document.dirty).map(|document| (document.path.clone(), document.text.clone())).collect();
        let restored = history.restore(id, project, &unsaved).map_err(|error| EngineError::Io(error.to_string()))?;
        for (path, text) in &restored {
            if let Some(document) = self.documents.iter_mut().find(|document| document.path == *path) {
                document.text = text.clone();
                document.original = text.clone();
                document.dirty = false;
            }
        }
        if let Some(project) = self.project.as_mut() {
            project.refresh_files()?;
        }
        self.refresh_labels();
        self.refresh_bibliography();
        self.revision = self.revision.wrapping_add(1);
        Ok(json!({ "restored": restored.len() }))
    }

    /// Saves every edited document and takes one history snapshot for them all.
    pub fn save_all(&mut self) -> Result<usize> {
        let (saved, result) = self.write_all_dirty();
        if saved > 0 {
            self.capture_history();
        }
        result.map(|()| saved)
    }

    /// Writes every edited document, stopping at the first that fails, and checkpoints recovery.
    /// Returns how many were written even when one failed, so the caller still snapshots those
    /// before it reports the error.
    fn write_all_dirty(&mut self) -> (usize, Result<()>) {
        self.write_dirty_except(&[])
    }

    fn write_dirty_except(&mut self, excluded: &[PathBuf]) -> (usize, Result<()>) {
        let mut saved = 0;
        let mut result = Ok(());
        for index in 0..self.documents.len() {
            if excluded.contains(&self.documents[index].path) {
                continue;
            }
            match self.write_dirty_document(index) {
                Ok(written) => saved += usize::from(written),
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
        }
        if saved > 0
            && let Err(error) = self.checkpoint_recovery()
            && result.is_ok()
        {
            result = Err(error);
        }
        (saved, result)
    }

    pub fn mark_dirty(&mut self, index: usize) {
        if let Some(document) = self.documents.get_mut(index) {
            document.dirty = true;
            self.recovery_dirty = true;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Saves every edited document, as [`Session::save_all`], but snapshots the history only when
    /// [`AUTOSAVE_HISTORY_INTERVAL`] has passed since the last snapshot. Autosave runs after every
    /// pause in typing; a snapshot each time read the whole project and wrote it out on the UI
    /// thread, and pushed the older snapshots out of the history within minutes.
    pub fn autosave(&mut self) -> Result<usize> {
        self.autosave_except(&[])
    }

    /// Autosave ordinary edits without publishing recovered buffers before explicit Save.
    pub fn autosave_except(&mut self, excluded: &[PathBuf]) -> Result<usize> {
        let (saved, result) = self.write_dirty_except(excluded);
        let due = self.last_history_capture.is_none_or(|last| last.elapsed() >= AUTOSAVE_HISTORY_INTERVAL);
        if saved > 0 && due {
            self.capture_history();
        }
        result.map(|()| saved)
    }

    /// Re-read every `.bib` file in the project.
    pub fn refresh_bibliography(&mut self) {
        let paths: Vec<PathBuf> = self
            .project
            .as_ref()
            .map(|project| project.files().iter().filter(|file| file.kind == FileKind::Bib).map(|file| file.path.clone()).collect())
            .unwrap_or_default();
        // Open `.bib` buffers (including unsaved and restored drafts) win over disk.
        let buffers: std::collections::HashMap<PathBuf, String> = self
            .documents
            .iter()
            .filter(|document| document.path.extension().and_then(|extension| extension.to_str()) == Some("bib"))
            .map(|document| (document.path.clone(), document.text.clone()))
            .collect();
        self.bibliography = Bibliography::load_with_buffers(paths, &buffers);
    }

    pub fn bibliography(&self) -> &Bibliography {
        &self.bibliography
    }

    /// The cached bibliography, or a fresh one when an open `.bib` buffer has unsaved edits.
    /// Cached bibliography, or disk plus open `.bib` buffers when one has unsaved edits.
    pub fn live_bibliography(&self) -> std::borrow::Cow<'_, Bibliography> {
        let dirty: Vec<(PathBuf, String)> = self
            .documents
            .iter()
            .filter(|document| document.dirty && document.path.extension().and_then(|extension| extension.to_str()) == Some("bib"))
            .map(|document| (document.path.clone(), document.text.clone()))
            .collect();
        if dirty.is_empty() {
            return std::borrow::Cow::Borrowed(&self.bibliography);
        }
        let paths: Vec<PathBuf> = self
            .project
            .as_ref()
            .map(|project| project.files().iter().filter(|file| file.kind == FileKind::Bib).map(|file| file.path.clone()).collect())
            .unwrap_or_default();
        let buffers: std::collections::HashMap<PathBuf, String> = dirty.into_iter().collect();
        std::borrow::Cow::Owned(Bibliography::load_with_buffers(paths, &buffers))
    }

    pub fn toolchain(&mut self) -> &Toolchain {
        self.toolchain.get_or_insert_with(Toolchain::detect)
    }

    pub fn toolchain_summary(&mut self) -> String {
        self.toolchain().summary()
    }

    pub fn engine(&self) -> Option<Engine> {
        self.engine.or_else(|| self.project.as_ref().and_then(|project| project.config().engine()))
    }

    /// The user's per-build options (stop on first error, draft mode) for later builds.
    pub fn set_build_options(&mut self, options: typesetcraft_build::BuildOptions) {
        self.build_options = options;
    }

    pub fn set_engine(&mut self, engine: Option<Engine>) {
        self.engine = engine;
    }

    pub fn last_duration(&self) -> Duration {
        self.last_duration
    }

    pub fn build_timed_out(&self) -> bool {
        self.last_build_timed_out
    }

    /// The last progress line of the running build, when the backend reports any.
    pub fn build_progress(&self) -> Option<&str> {
        self.build_progress.as_deref()
    }

    /// The retex worker's confinement, once it has started.
    pub fn retex_confinement(&self) -> Option<&'static str> {
        self.retex.as_ref()?.lock().ok().map(|worker| worker.confinement())
    }

    pub fn status(&self) -> BuildStatus {
        self.status
    }

    pub fn has_build_worker(&self) -> bool {
        self.job.is_some()
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn log_text(&self) -> &str {
        &self.log_text
    }

    pub fn last_good_pdf(&self) -> Option<&Path> {
        self.last_good_pdf.as_deref()
    }

    pub fn synctex(&self) -> Option<&SyncIndex> {
        self.synctex.as_ref()
    }

    pub fn recovery_warning_path(&self) -> Option<&Path> {
        self.recovery.as_ref()?.warning.as_deref()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn build_command(&self) -> Option<String> {
        self.project.as_ref().map(|project| {
            let toolchain = self.toolchain.as_ref();
            let engine = self.engine.or_else(|| project.config().engine());
            let chosen =
                if project.is_typst() { Engine::Typst } else { toolchain.and_then(|t| t.choose(engine)).or(engine).unwrap_or(Engine::Latexmk) };
            format!("{} {}", chosen.id(), project.main_relative())
        })
    }

    pub fn start_build(&mut self, trusted: bool) -> Result<u64> {
        self.start_build_with(trusted, Backend::External)
    }

    /// Starts a build with the chosen backend. `Retex` starts its worker here, so a machine
    /// without the sandbox or TeX Live fails instead of silently using the external toolchain.
    pub fn start_build_with(&mut self, trusted: bool, backend: Backend) -> Result<u64> {
        self.start_build_with_timeout(trusted, backend, None)
    }

    /// `timeout` is the retex backend's own time limit; the external toolchain keeps the CLI's
    /// process-level timeout.
    pub fn start_build_with_timeout(&mut self, trusted: bool, backend: Backend, timeout: Option<Duration>) -> Result<u64> {
        if !self.setup_stopped() {
            return Err(EngineError::Io("wait until the cancelled compiler install finishes stopping".into()));
        }
        if self.project.is_none() {
            return Err(EngineError::NoProject);
        }
        if !trusted {
            return Err(EngineError::UntrustedProject);
        }
        if self.setup_job.is_some() {
            return Err(EngineError::Io("wait until the compiler install finishes, or cancel it".into()));
        }
        match backend {
            Backend::External => {
                let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
                let toolchain = self.toolchain.get_or_insert_with(Toolchain::detect);
                let plan = typesetcraft_build::plan_trusted_with(project, toolchain, self.engine, self.build_options)?;
                self.start_build_run(BuildRun::External(plan))
            }
            Backend::Retex => {
                let (root, main, artifacts) = {
                    let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
                    if project.is_typst() {
                        return Err(EngineError::Io("the retex backend compiles LaTeX only".into()));
                    }
                    let root = project.root().to_path_buf();
                    let main = project.main().strip_prefix(&root).unwrap_or(project.main()).to_string_lossy().into_owned();
                    let artifacts = typesetcraft_build::artifact_paths(project).map_err(|error| EngineError::Io(error.to_string()))?;
                    (root, main, artifacts)
                };
                if self.retex.is_none() {
                    let compiler = typesetcraft_tex::Compiler::spawn(&root).map_err(EngineError::Io)?;
                    self.retex = Some(Arc::new(Mutex::new(compiler)));
                }
                self.start_build_run(BuildRun::Retex(RetexPlan {
                    root,
                    main,
                    pdf_path: artifacts.pdf_path,
                    log_path: artifacts.log_path,
                    synctex_path: artifacts.synctex_path,
                    timeout,
                }))
            }
        }
    }

    #[cfg(test)]
    fn start_build_with_plan(&mut self, plan: BuildPlan) -> Result<u64> {
        self.start_build_run(BuildRun::External(plan))
    }

    fn start_build_run(&mut self, run: BuildRun) -> Result<u64> {
        let id = self.next_id;
        self.next_id += 1;
        self.build_progress = None;
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
            self.queued_build = Some((id, run));
            self.status = BuildStatus::Cancelling;
        } else {
            self.spawn_build(id, run)?;
        }
        self.current_build = Some(id);
        self.last_error = None;
        Ok(id)
    }

    fn spawn_build(&mut self, id: u64, run: BuildRun) -> Result<()> {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (progress, progress_rx) = mpsc::channel();
        let worker_cancel = cancel.clone();
        let retex = self.retex.clone();
        std::thread::Builder::new()
            .name("typesetcraft-build".into())
            .spawn(move || {
                let _ = tx.send(run_build(id, run, worker_cancel, retex, progress));
            })
            .map_err(|error| EngineError::Io(error.to_string()))?;
        self.job = Some(BuildJob { id, rx, progress: progress_rx, cancel });
        self.status = BuildStatus::Running;
        Ok(())
    }

    /// Drain the worker channel. Returns true when the visible state changed.
    pub fn poll_build(&mut self) -> bool {
        let Some(job) = self.job.take() else { return false };
        let mut changed = false;
        while let Ok(line) = job.progress.try_recv() {
            self.build_progress = Some(line);
            changed = true;
        }
        let result = match job.rx.try_recv() {
            Err(TryRecvError::Empty) => {
                self.job = Some(job);
                return changed;
            }
            result => result,
        };
        if let Some((id, plan)) = self.queued_build.take() {
            if let Err(error) = self.spawn_build(id, plan) {
                self.current_build = None;
                self.status = BuildStatus::Failed;
                self.last_error = Some(error.to_string());
            }
            return true;
        }
        if self.current_build != Some(job.id) {
            if self.status == BuildStatus::Cancelling {
                self.status = BuildStatus::Cancelled;
                return true;
            }
            return changed;
        }
        self.current_build = None;
        if job.cancel.load(Ordering::Relaxed) {
            self.status = BuildStatus::Cancelled;
            return true;
        }
        match result {
            Ok(report) => self.apply_report(report),
            Err(_) => {
                self.status = BuildStatus::Failed;
                self.last_error = Some("the build worker stopped unexpectedly".into());
            }
        }
        true
    }

    pub fn cancel_build(&mut self) -> bool {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
            self.queued_build = None;
            self.status = BuildStatus::Cancelling;
            true
        } else {
            false
        }
    }

    fn apply_report(&mut self, report: BuildReport) {
        self.last_duration = report.duration;
        self.last_build_timed_out = report.timed_out;
        self.log_text = report.log;
        self.diagnostics = report.diagnostics;
        self.last_error = report.error;
        if report.cancelled {
            self.status = BuildStatus::Cancelled;
            return;
        }
        if report.success {
            self.last_good_pdf = report.pdf;
            self.status = BuildStatus::Succeeded;
            self.synctex = report.synctex;
            if let Some(symbols) = report.symbols {
                self.retex_symbols = Some(symbols);
                self.retex_provider = None;
            }
        } else {
            self.status = BuildStatus::Failed;
        }
    }

    pub fn sync_forward(&self, file: &Path, line: u32) -> Option<ForwardPoint> {
        self.synctex.as_ref()?.forward(file, line)
    }

    pub fn sync_inverse(&self, page: u32, x: f32, y: f32) -> Option<InversePoint> {
        self.synctex.as_ref()?.inverse(page, x, y)
    }

    pub fn execute(&mut self, id: &str, params: &Value) -> Result<Value> {
        match id {
            "project.open" => {
                let path = string_param(params, "path")?;
                let main = params.get("main").map(|_| string_param(params, "main")).transpose()?;
                let discard = params.get("discard").and_then(Value::as_bool) == Some(true);
                self.open_project_with_main(Path::new(&path), main.as_deref().map(Path::new), discard)?;
                let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
                Ok(json!({
                    "root": project.root(),
                    "main": project.main_relative(),
                    "files": project.files().len(),
                    "warnings": project.warnings(),
                }))
            }
            "project.info" => {
                let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
                Ok(json!({
                    "root": project.root(),
                    "main": project.main_relative(),
                    "files": project.files().len(),
                    "warnings": project.warnings(),
                    "tools": self.toolchain.as_ref().map(Toolchain::summary),
                }))
            }
            "file.open" => {
                let path = string_param(params, "path")?;
                let index = self.open_file(path)?;
                let document = self.documents.get(index).ok_or(EngineError::NoProject)?;
                Ok(json!({ "path": document.path, "relative": document.relative }))
            }
            // Views are clean right after a project opens; clearing them in one step avoids one
            // recovery-snapshot rewrite per tab. Drafts already on disk are left untouched.
            "file.close_all" => {
                let discard = params.get("discard").and_then(Value::as_bool) == Some(true);
                if !discard && self.documents.iter().any(|document| document.dirty) {
                    return Err(EngineError::UnsavedChanges);
                }
                // Like `file.close`: keep dirty buffers as drafts unless the caller discards them.
                self.write_recovery(None, !discard)?;
                self.documents.clear();
                self.active = None;
                Ok(json!({ "closed": true }))
            }
            "file.close" => {
                let index = params
                    .get("index")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| EngineError::BadParams { cmd: id.into(), message: "missing or invalid tab index".into() })?;
                let discard = params.get("discard").and_then(Value::as_bool) == Some(true);
                if !discard && self.document(index).is_some_and(|document| document.dirty) {
                    return Err(EngineError::UnsavedChanges);
                }
                self.write_recovery(Some(index), true)?;
                Ok(json!({ "closed": self.close_document_with_discard(index, discard) }))
            }
            "file.compare_disk" => {
                let document = self.active_document().ok_or(EngineError::NoProject)?;
                if document.path.canonicalize().ok().as_deref() != Some(document.path.as_path()) {
                    return Err(EngineError::SourceChanged(document.path.clone()));
                }
                let disk = self.project.as_ref().ok_or(EngineError::NoProject)?.read_text(&document.path)?;
                Ok(json!({
                    "path": document.path, "revision": self.revision,
                    "base": document.original, "ours": document.text, "theirs": disk,
                    "dirty": document.dirty,
                }))
            }
            "file.take_disk" | "file.keep_mine" => {
                let theirs = string_param(params, "theirs")?;
                let index = self.active.ok_or(EngineError::NoProject)?;
                let changed = if id == "file.take_disk" { self.take_disk(index, &theirs)? } else { self.keep_mine(index, &theirs)? };
                Ok(json!({ "changed": changed, "revision": self.revision }))
            }
            "file.save_conflict_copy" => {
                let index = self.active.ok_or(EngineError::NoProject)?;
                Ok(json!({ "path": self.save_conflict_copy(index)? }))
            }
            "file.merge_preview" | "file.merge_apply" => {
                let (path, base, ours) = {
                    let document = self.active_document().ok_or(EngineError::NoProject)?;
                    (document.path.clone(), document.original.clone(), document.text.clone())
                };
                let disk = self.project.as_ref().ok_or(EngineError::NoProject)?.read_text(&path)?;
                let token = merge_token(&base, &ours, &disk);
                let merged = diffy::merge(&base, &ours, &disk);
                if id == "file.merge_preview" {
                    return Ok(json!({
                        "base": base, "ours": ours, "theirs": disk,
                        "merged": merged.as_ref().unwrap_or_else(|conflict| conflict),
                        "conflict": merged.is_err(), "token": token, "revision": self.revision,
                    }));
                }
                let expected = params
                    .get("token")
                    .and_then(Value::as_u64)
                    .ok_or(EngineError::BadParams { cmd: id.into(), message: "missing merge token".into() })?;
                if expected != token {
                    return Err(EngineError::Io("the file or buffer changed since the merge preview".into()));
                }
                let Ok(after) = merged else {
                    return Err(EngineError::Io("the merge has conflicts; resolve them by hand or keep one version".into()));
                };
                if after == ours {
                    return Ok(json!({ "changed": false, "revision": self.revision }));
                }
                self.apply_transaction(vec![BufferEdit { path, before: ours, after }])?;
                Ok(json!({ "changed": true, "revision": self.revision }))
            }
            "file.external_status" => {
                let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
                let documents: Vec<Value> = self
                    .documents
                    .iter()
                    .enumerate()
                    .map(|(index, document)| {
                        let exists = document.path.is_file();
                        let disk = (exists && document.path.canonicalize().ok().as_deref() == Some(document.path.as_path()))
                            .then(|| project.read_text(&document.path).ok())
                            .flatten();
                        json!({
                            "index": index,
                            "path": document.path,
                            "dirty": document.dirty,
                            "deleted": !exists,
                            "unreadable": exists && disk.is_none(),
                            "changed": disk.as_deref().is_some_and(|text| text != document.text),
                        })
                    })
                    .collect();
                Ok(json!({ "documents": documents }))
            }
            "file.reload_clean" => {
                let index = params
                    .get("index")
                    .and_then(Value::as_u64)
                    .and_then(|index| usize::try_from(index).ok())
                    .or(self.active)
                    .ok_or(EngineError::NoProject)?;
                let changed = self.reload_clean_document(index)?;
                Ok(json!({ "changed": changed, "revision": self.revision }))
            }
            "file.save" => {
                self.save_active()?;
                Ok(json!({ "ok": true }))
            }
            "file.save_all" => {
                let saved = self.save_all()?;
                Ok(json!({ "saved": saved }))
            }
            "file.autosave" => Ok(json!({ "saved": self.autosave()? })),
            "file.autosave_except" => {
                let excluded: Vec<PathBuf> = params
                    .get("paths")
                    .and_then(Value::as_array)
                    .map(|paths| paths.iter().filter_map(Value::as_str).map(PathBuf::from).collect())
                    .unwrap_or_default();
                Ok(json!({ "saved": self.autosave_except(&excluded)? }))
            }
            "project.file.import" => {
                let source = string_param(params, "source")?;
                let relative = params.get("path").and_then(Value::as_str);
                self.import_file(Path::new(&source), relative)
            }
            "project.file.create" => {
                let path = string_param(params, "path")?;
                let text = params.get("text").and_then(Value::as_str).unwrap_or("");
                self.create_file(&path, text)
            }
            "project.file.rename" => {
                let from = string_param(params, "from")?;
                let to = string_param(params, "to")?;
                self.rename_file(&from, &to)
            }
            "project.file.delete" => {
                let path = string_param(params, "path")?;
                self.delete_file(&path)
            }
            "editor.replace_range" => {
                let path = string_param(params, "path")?;
                let start = params
                    .get("start")
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or_else(|| EngineError::BadParams { cmd: id.into(), message: "missing or invalid start offset".into() })?;
                let end = params
                    .get("end")
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or_else(|| EngineError::BadParams { cmd: id.into(), message: "missing or invalid end offset".into() })?;
                let original = string_param(params, "original")?;
                let replacement = string_param(params, "replacement")?;
                self.replace_range(&path, start, end, &original, &replacement)
            }
            "bib.doi.preview" => {
                let doi = string_param(params, "doi")?;
                self.doi_preview(&doi)
            }
            "bib.doi.fetch" => {
                let doi = string_param(params, "doi")?;
                self.doi_fetch(&doi)
            }
            "bib.update_entry" => {
                let key = string_param(params, "key")?;
                let fields = params
                    .get("fields")
                    .and_then(Value::as_object)
                    .ok_or_else(|| EngineError::BadParams { cmd: id.into(), message: "missing fields".into() })?;
                self.update_bib_entry(&key, fields)
            }
            "bib.import.file" => {
                let path = string_param(params, "path")?;
                self.import_bib_file(&path)
            }
            "bib.zotero.list" => self.zotero_fetch_job()(),
            "bib.add_entry" => {
                let entry = string_param(params, "entry")?;
                let key = string_param(params, "key")?;
                self.add_bib_entry(&entry, &key)
            }
            "spell.check" => {
                let language = params.get("language").and_then(Value::as_str);
                self.spell_check(language)
            }
            "spell.ignore" => {
                let word = string_param(params, "word")?;
                self.spell_ignore(&word)
            }
            "spell.languages" => {
                let languages = spell::languages().map_err(EngineError::Io)?;
                Ok(json!({ "languages": languages, "default": spell::default_language() }))
            }
            "history.list" => self.history_entries(),
            "history.capture" => self.capture_history_now(),
            "history.files" => {
                let id = string_param(params, "id")?;
                let history = self.history.as_ref().ok_or_else(|| EngineError::Io("history is unavailable for this project".into()))?;
                let files = history.files(&id).map_err(|error| EngineError::Io(error.to_string()))?;
                let files: Vec<Value> = files.into_iter().map(|(path, text)| json!({ "path": path, "text": text })).collect();
                Ok(json!({ "files": files }))
            }
            "history.label" => {
                let id = string_param(params, "id")?;
                let label = params.get("label").and_then(Value::as_str).unwrap_or("");
                let history = self.history.as_ref().ok_or_else(|| EngineError::Io("history is unavailable for this project".into()))?;
                history.set_label(&id, label).map_err(|error| EngineError::Io(error.to_string()))?;
                self.history_entries()
            }
            "history.restore" => {
                let id = string_param(params, "id")?;
                self.restore_history(&id)
            }
            "project.outline" => self.project_outline(),
            "project.import_zip" => {
                let zip = string_param(params, "zip")?;
                let dest = string_param(params, "dest")?;
                let zip = PathBuf::from(zip);
                let dest = PathBuf::from(dest);
                if dest.exists() {
                    return Err(EngineError::Io(format!("{} already exists; choose a new folder", dest.display())));
                }
                let metadata = std::fs::metadata(&zip).map_err(|error| EngineError::Io(format!("{}: {error}", zip.display())))?;
                if !metadata.is_file() || metadata.len() > 256 * 1024 * 1024 {
                    return Err(EngineError::Io("the archive must be a file no larger than 256 MiB".into()));
                }
                let entries = zipread::read(&std::fs::read(&zip).map_err(|error| EngineError::Io(format!("{}: {error}", zip.display())))?)
                    .map_err(EngineError::Io)?;
                if entries.is_empty() {
                    return Err(EngineError::Io("the archive has no files".into()));
                }
                let mut seen = std::collections::HashSet::new();
                let mut plan = Vec::new();
                for entry in entries {
                    let relative =
                        zipread::relative_path(&entry.name).ok_or_else(|| EngineError::Io(format!("unsafe archive path: {}", entry.name)))?;
                    if !seen.insert(relative.clone()) {
                        return Err(EngineError::Io(format!("duplicate archive path: {}", entry.name)));
                    }
                    plan.push((relative, entry.data));
                }
                let create = (|| -> std::io::Result<()> {
                    std::fs::create_dir_all(&dest)?;
                    for (relative, data) in &plan {
                        let target = dest.join(relative);
                        if let Some(parent) = target.parent() {
                            std::fs::create_dir_all(parent)?;
                        }
                        std::fs::write(&target, data)?;
                    }
                    Ok(())
                })();
                if let Err(error) = create {
                    let _ = std::fs::remove_dir_all(&dest);
                    return Err(EngineError::Io(format!("{}: {error}", dest.display())));
                }
                Ok(json!({ "files": plan.len(), "dest": dest }))
            }
            "tables.cells" => {
                let document = self.active_document().ok_or(EngineError::NoProject)?;
                let tables: Vec<Value> = tables::scan(&document.text)
                    .into_iter()
                    .enumerate()
                    .map(|(index, table)| {
                        let cells: Vec<Value> = table
                            .cells
                            .into_iter()
                            .map(|cell| json!({ "row": cell.row + 1, "column": cell.column + 1, "text": cell.text, "start": cell.start, "end": cell.end }))
                            .collect();
                        json!({ "index": index + 1, "start": table.start, "end": table.end, "cells": cells })
                    })
                    .collect();
                Ok(json!({ "tables": tables, "file": document.relative }))
            }
            "tables.set_cell" => {
                let start = params
                    .get("start")
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or(EngineError::BadParams { cmd: id.into(), message: "missing cell range".into() })?;
                let end = params
                    .get("end")
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or(EngineError::BadParams { cmd: id.into(), message: "missing cell range".into() })?;
                let original = string_param(params, "original")?;
                let text = string_param(params, "text")?;
                if text.contains(['\n', '\r']) || text.contains('&') {
                    return Err(EngineError::BadParams { cmd: id.into(), message: "a cell cannot contain a newline or an unescaped &".into() });
                }
                let mut depth = 0i32;
                for ch in text.chars() {
                    match ch {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    if depth < 0 {
                        break;
                    }
                }
                if depth != 0 {
                    return Err(EngineError::BadParams { cmd: id.into(), message: "the cell has unbalanced braces".into() });
                }
                let (path, before) = {
                    let document = self.active_document().ok_or(EngineError::NoProject)?;
                    (document.path.clone(), document.text.clone())
                };
                if before.get(start..end) != Some(original.as_str()) {
                    return Err(EngineError::SourceChanged(path));
                }
                let after = format!("{}{}{}", &before[..start], text.trim(), &before[end..]);
                self.apply_transaction(vec![BufferEdit { path, before, after }])?;
                Ok(json!({ "text": text.trim() }))
            }
            "tables.insert_row" | "tables.delete_row" | "tables.insert_column" | "tables.delete_column" => {
                let start = params
                    .get("start")
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or(EngineError::BadParams { cmd: id.into(), message: "missing cell offset".into() })?;
                let (path, before) = {
                    let document = self.active_document().ok_or(EngineError::NoProject)?;
                    (document.path.clone(), document.text.clone())
                };
                let scanned = tables::scan(&before);
                let (table, cell) = scanned
                    .iter()
                    .find_map(|table| table.cells.iter().find(|cell| cell.start == start).map(|cell| (table, cell)))
                    .ok_or(EngineError::BadParams { cmd: id.into(), message: "the cell is no longer in a table".into() })?;
                let after = match id {
                    "tables.insert_row" => tables::insert_row(&before, table, cell.row),
                    "tables.delete_row" => tables::delete_row(&before, table, cell.row),
                    "tables.insert_column" => tables::insert_column(&before, table, cell.column),
                    _ => tables::delete_column(&before, table, cell.column),
                }
                .ok_or(EngineError::BadParams {
                    cmd: id.into(),
                    message: "the table is not line-formatted, has only one row or column, or its column spec is too complex".into(),
                })?;
                self.apply_transaction(vec![BufferEdit { path, before, after }])?;
                Ok(json!({ "row": cell.row + 1, "column": cell.column + 1 }))
            }
            "slides.notes" => {
                let page = params.get("page").and_then(Value::as_u64).and_then(|value| u32::try_from(value).ok()).unwrap_or(1);
                let x = params.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let y = params.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let Some(point) = self.sync_inverse(page, x, y) else {
                    return Ok(json!({ "line": Value::Null, "notes": [] }));
                };
                let text = self
                    .documents
                    .iter()
                    .find(|document| document.path == point.file)
                    .map(|document| document.text.clone())
                    .or_else(|| self.project.as_ref().and_then(|project| project.read_text(&point.file).ok()));
                let notes = text.map(|text| slides::notes_in_frame(&text, point.line)).unwrap_or_default();
                let relative = self.project.as_ref().map(|project| project.relative(&point.file));
                Ok(json!({ "file": relative, "line": point.line, "notes": notes }))
            }
            "semantic.hover" | "semantic.definition" => {
                let offset = params
                    .get("offset")
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or(EngineError::BadParams { cmd: id.into(), message: "missing caret offset".into() })?;
                let result = {
                    let document = self.active_document().ok_or(EngineError::NoProject)?;
                    match nav::target(&document.text, offset, FileKind::from_path(&document.path)) {
                        Some(target) => match target.kind {
                            nav::TargetKind::Citation => self
                                .live_bibliography()
                                .find(&target.key)
                                .map(|(file, entry)| {
                                    json!({
                                        "kind": "citation",
                                        "key": target.key,
                                        "title": entry.title(),
                                        "author": entry.author(),
                                        "year": entry.year(),
                                        "file": file.path,
                                        "line": entry.start_line,
                                    })
                                })
                                .unwrap_or(Value::Null),
                            nav::TargetKind::Label => {
                                json!({ "kind": "reference", "key": target.key, "defined": self.label_choices().contains(&target.key) })
                            }
                            _ => Value::Null,
                        },
                        None => Value::Null,
                    }
                };
                // The build's macros and packages are only known to the retex provider.
                let result = if result.is_null() && id == "semantic.hover" {
                    self.provider_hover(offset).map(|markdown| json!({ "kind": "markdown", "markdown": markdown })).unwrap_or(Value::Null)
                } else {
                    result
                };
                Ok(json!({ "revision": self.revision, "result": result }))
            }
            "headings.list" => {
                let document = self.active_document().ok_or(EngineError::NoProject)?;
                let entries: Vec<Value> = headings::scan(&document.text)
                    .into_iter()
                    .map(|heading| json!({ "line": heading.line, "level": heading.level, "title": heading.title, "start": heading.start, "end": heading.end }))
                    .collect();
                Ok(json!({ "headings": entries, "file": document.relative }))
            }
            "headings.rename" => {
                let start = params
                    .get("start")
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or(EngineError::BadParams { cmd: id.into(), message: "missing heading range".into() })?;
                let end = params
                    .get("end")
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or(EngineError::BadParams { cmd: id.into(), message: "missing heading range".into() })?;
                let original = string_param(params, "original")?;
                let title = string_param(params, "title")?;
                let mut depth = 0i32;
                for ch in title.chars() {
                    match ch {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        '\n' | '\r' => {
                            return Err(EngineError::BadParams { cmd: id.into(), message: "a heading title is one line".into() });
                        }
                        _ => {}
                    }
                    if depth < 0 {
                        break;
                    }
                }
                if depth != 0 || title.trim().is_empty() {
                    return Err(EngineError::BadParams { cmd: id.into(), message: "the heading title has unbalanced braces or is empty".into() });
                }
                let (path, before) = {
                    let document = self.active_document().ok_or(EngineError::NoProject)?;
                    (document.path.clone(), document.text.clone())
                };
                if before.get(start..end) != Some(original.as_str()) {
                    return Err(EngineError::SourceChanged(path));
                }
                let after = format!("{}{}{}", &before[..start], title, &before[end..]);
                self.apply_transaction(vec![BufferEdit { path, before, after }])?;
                Ok(json!({ "title": title }))
            }
            "project.replace_preview" | "project.replace_apply" => {
                let query = string_param(params, "query")?;
                let replacement = params.get("replacement").and_then(Value::as_str).unwrap_or("");
                let use_regex = params.get("regex").and_then(Value::as_bool).unwrap_or(false);
                if query.is_empty() {
                    return Err(EngineError::BadParams { cmd: id.into(), message: "enter text to replace".into() });
                }
                // ponytail: fixed 10 MiB regex compile budget; expose a setting if patterns need more.
                let pattern = use_regex
                    .then(|| {
                        regex::RegexBuilder::new(&query)
                            .size_limit(10 * 1024 * 1024)
                            .build()
                            .map_err(|error| EngineError::BadParams { cmd: id.into(), message: format!("invalid regular expression: {error}") })
                    })
                    .transpose()?;
                let mut planned: Vec<(usize, String, usize)> = Vec::new();
                for (index, document) in self.documents.iter().enumerate() {
                    let (count, text) = match &pattern {
                        Some(pattern) => {
                            let count = pattern.find_iter(&document.text).count();
                            if count == 0 {
                                continue;
                            }
                            let text = pattern.replace_all(&document.text, replacement).into_owned();
                            search::result_size_check(text.len())?;
                            (count, text)
                        }
                        None => {
                            let count = document.text.matches(query.as_str()).count();
                            if count == 0 {
                                continue;
                            }
                            search::size_check(&document.text, query.as_str(), replacement, count)?;
                            (count, document.text.replace(query.as_str(), replacement))
                        }
                    };
                    planned.push((index, text, count));
                }
                if planned.is_empty() {
                    return Err(EngineError::Io(format!("{query} was not found in an open file")));
                }
                let total: usize = planned.iter().map(|(_, _, count)| count).sum();
                let files: Vec<Value> =
                    planned.iter().map(|(index, _, count)| json!({ "file": self.documents[*index].relative, "count": count })).collect();
                if id == "project.replace_apply" {
                    let edits: Vec<BufferEdit> = planned
                        .iter()
                        .map(|(index, text, _)| BufferEdit {
                            path: self.documents[*index].path.clone(),
                            before: self.documents[*index].text.clone(),
                            after: text.clone(),
                        })
                        .collect();
                    self.apply_transaction(edits)?;
                }
                Ok(json!({ "files": files, "total": total }))
            }
            "edit.undo_transaction" => Ok(json!({ "restored": self.undo_last_transaction()? })),
            "bib.rename.preview" | "bib.rename.apply" => {
                let from = string_param(params, "from")?;
                let to = string_param(params, "to")?;
                if from == to || to.is_empty() || to.chars().any(|ch| ch.is_whitespace() || matches!(ch, ',' | '{' | '}' | '%' | '#')) {
                    return Err(EngineError::BadParams { cmd: id.into(), message: "citation keys cannot contain spaces, commas or braces".into() });
                }
                if self.live_bibliography().citation_keys().iter().any(|key| *key == to) {
                    return Err(EngineError::Io(format!("citation key {to} already exists")));
                }
                let mut planned: Vec<(usize, String, usize)> = Vec::new();
                for (index, document) in self.documents.iter().enumerate() {
                    let (text, count) = preflight::rename_citations(&document.text, &from, &to);
                    if count > 0 {
                        planned.push((index, text, count));
                    }
                }
                if planned.is_empty() {
                    return Err(EngineError::Io(format!("{from} is not cited in an open file")));
                }
                let total: usize = planned.iter().map(|(_, _, count)| count).sum();
                let files: Vec<Value> =
                    planned.iter().map(|(index, _, count)| json!({ "file": self.documents[*index].relative, "count": count })).collect();
                if id == "bib.rename.apply" {
                    let edits: Vec<BufferEdit> = planned
                        .iter()
                        .map(|(index, text, _)| BufferEdit {
                            path: self.documents[*index].path.clone(),
                            before: self.documents[*index].text.clone(),
                            after: text.clone(),
                        })
                        .collect();
                    self.apply_transaction(edits)?;
                }
                Ok(json!({ "files": files, "total": total }))
            }
            "git.status" => {
                let root = self.project.as_ref().ok_or(EngineError::NoProject)?.root().to_path_buf();
                let available = git::available();
                let repository = available && git::is_repository(&root);
                let status = if repository { git::status(&root).unwrap_or_else(|error| error) } else { String::new() };
                let history = if repository { git::history(&root, 10).unwrap_or_default() } else { String::new() };
                let diff = if repository { git::diff(&root).unwrap_or_else(|error| error) } else { String::new() };
                Ok(json!({ "available": available, "repository": repository, "status": status, "history": history, "diff": diff }))
            }
            "git.init" => {
                if params.get("confirmed").and_then(Value::as_bool) != Some(true) {
                    return Err(EngineError::BadParams { cmd: id.into(), message: "creating a repository needs explicit confirmation".into() });
                }
                let root = self.project.as_ref().ok_or(EngineError::NoProject)?.root().to_path_buf();
                Ok(json!({ "message": git::init(&root).map_err(EngineError::Io)? }))
            }
            "git.commit" => {
                let message = string_param(params, "message")?;
                let root = self.project.as_ref().ok_or(EngineError::NoProject)?.root().to_path_buf();
                Ok(json!({ "message": git::commit(&root, &message).map_err(EngineError::Io)? }))
            }
            "project.preflight" => self.preflight(),
            "project.export_zip" => {
                let dest = string_param(params, "dest")?;
                self.export_zip(Path::new(&dest))
            }
            "document.stats" => {
                let document = self.active_document().ok_or(EngineError::NoProject)?;
                Ok(text_stats(&document.text, FileKind::from_path(&document.path)))
            }
            "build.run" => {
                let trusted = params.get("trusted").and_then(Value::as_bool) == Some(true);
                let backend = match params.get("backend").and_then(Value::as_str) {
                    Some("retex") => Backend::Retex,
                    _ => Backend::External,
                };
                let id = self.start_build_with(trusted, backend)?;
                Ok(json!({ "build": id }))
            }
            "build.cancel" => Ok(json!({ "cancelling": self.cancel_build() })),
            "bib.refresh" => {
                self.refresh_bibliography();
                let bibliography = self.bibliography();
                Ok(json!({
                    "files": bibliography.files.len(),
                    "entries": bibliography.entry_count(),
                    "errors": bibliography.error_count(),
                }))
            }
            "bib.entries" => {
                let entries: Vec<Value> = self
                    .bibliography()
                    .entries()
                    .map(|(file, entry)| {
                        json!({
                            "key": entry.key,
                            "type": entry.entry_type,
                            "title": entry.title(),
                            "author": entry.author(),
                            "year": entry.year(),
                            "file": file.path,
                            "line": entry.start_line,
                        })
                    })
                    .collect();
                Ok(json!({ "entries": entries }))
            }
            "bib.usage" => {
                let mut counts: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
                for document in &self.documents {
                    for finding in preflight::findings(&document.text) {
                        if let preflight::Finding::Citation { key, .. } = finding {
                            *counts.entry(key).or_default() += 1;
                        }
                    }
                }
                Ok(json!({ "counts": counts }))
            }
            "recovery.status" => Ok(json!({ "pending": self.pending_recovery_count() })),
            "recovery.restore" => {
                let before: Vec<PathBuf> = self.documents.iter().filter(|document| document.dirty).map(|document| document.path.clone()).collect();
                let conflicts = self.restore_drafts()?;
                let restored: Vec<String> = self
                    .documents
                    .iter()
                    .filter(|document| document.dirty && !before.contains(&document.path))
                    .map(|document| document.path.to_string_lossy().into_owned())
                    .collect();
                Ok(json!({ "conflicts": conflicts, "restored": restored }))
            }
            "recovery.discard" => {
                let store = self.recovery.as_mut().ok_or(EngineError::NoProject)?;
                let pending = std::mem::take(&mut store.pending);
                if let Err(error) = self.write_recovery(None, true) {
                    if let Some(store) = &mut self.recovery {
                        store.pending = pending;
                    }
                    return Err(error);
                }
                Ok(json!({ "discarded": pending.len() }))
            }
            "recovery.checkpoint" => {
                self.checkpoint_recovery()?;
                Ok(json!({}))
            }
            "recovery.finish" => {
                if params.get("discard").and_then(Value::as_bool) != Some(true) && self.documents.iter().any(|doc| doc.dirty) {
                    return Err(EngineError::UnsavedChanges);
                }
                self.write_recovery(None, false)?;
                self.recovery_dirty = false;
                Ok(json!({}))
            }
            "project.search" => {
                let project = self.project.as_ref().ok_or(EngineError::NoProject)?;
                let query = string_param(params, "query")?;
                if query.is_empty() || query.contains(['\n', '\r']) || query.len() > 4096 {
                    return Err(EngineError::BadParams {
                        cmd: id.into(),
                        message: "expected non-empty, single-line search text up to 4096 bytes".into(),
                    });
                }
                let buffers = self
                    .documents
                    .iter()
                    .filter(|doc| doc.dirty && project.contains(&doc.path) && search::is_source(&doc.path))
                    .map(|doc| (doc.path.clone(), doc.text.clone()))
                    .collect();
                self.search_job = None;
                self.search_job = Some(search::start(project.clone(), buffers, query).map_err(|error| EngineError::Io(error.to_string()))?);
                Ok(json!({ "running": true }))
            }
            "project.search.poll" => {
                let Some(job) = &self.search_job else { return Ok(json!({ "running": false })) };
                match job.report.try_recv() {
                    Ok(report) => {
                        self.search_job = None;
                        Ok(json!({ "running": false, "report": report }))
                    }
                    Err(TryRecvError::Empty) => Ok(json!({ "running": true })),
                    Err(TryRecvError::Disconnected) => {
                        self.search_job = None;
                        Err(EngineError::Io("the search worker stopped unexpectedly".into()))
                    }
                }
            }
            "project.search.cancel" => {
                self.search_job = None;
                Ok(json!({ "running": false }))
            }
            "project.search.open" => {
                let relative = PathBuf::from(string_param(params, "file")?);
                let location = |key| params.get(key).and_then(Value::as_u64).and_then(|value| u32::try_from(value).ok()).filter(|value| *value > 0);
                let invalid =
                    || EngineError::BadParams { cmd: id.into(), message: "expected a project-relative source file, line, and column".into() };
                let (line, column) = (location("line").ok_or_else(invalid)?, location("column").ok_or_else(invalid)?);
                if relative.as_os_str().is_empty()
                    || !relative.components().all(|part| matches!(part, std::path::Component::Normal(_)))
                    || !search::is_source(&relative)
                {
                    return Err(invalid());
                }
                let path = self.project.as_ref().ok_or(EngineError::NoProject)?.root().join(relative);
                if path.canonicalize().ok().as_deref() != Some(path.as_path()) {
                    return Err(EngineError::Io("the search result is no longer available at its original path".into()));
                }
                let index = self.open_file(&path)?;
                let doc = self.document(index).ok_or(EngineError::NoProject)?;
                let mut lines = doc.text.split_inclusive('\n');
                let start = lines.by_ref().take(line as usize - 1).map(|line| line.chars().count()).sum::<usize>();
                let offset = start + lines.next().map_or(0, |line| line.trim_end_matches(['\r', '\n']).chars().take(column as usize - 1).count());
                Ok(json!({ "path": path, "offset": offset }))
            }
            "editor.find" | "editor.replace" | "editor.replace_all" => {
                let invalid = |message: &str| EngineError::BadParams { cmd: id.into(), message: message.into() };
                let query = params
                    .get("query")
                    .and_then(Value::as_str)
                    .filter(|query| !query.is_empty())
                    .ok_or_else(|| invalid("find text cannot be empty"))?;
                let document = self.active_document().ok_or(EngineError::NoProject)?;
                let text = &document.text;
                if id == "editor.find" {
                    let cursor = match params.get("cursor") {
                        None => 0,
                        Some(value) => {
                            value.as_u64().and_then(|value| usize::try_from(value).ok()).ok_or_else(|| invalid("invalid character offset"))?
                        }
                    };
                    let backward = params.get("backward").and_then(Value::as_bool) == Some(true);
                    let range = search::find(text, query, char_to_byte(text, cursor), backward).map(|range| {
                        let start = text[..range.start].chars().count();
                        [start, start + query.chars().count()]
                    });
                    return Ok(json!({"range": range, "count": text.matches(query).count()}));
                }
                if self.has_pending_draft(&document.path) {
                    return Err(EngineError::PendingRecovery);
                }
                let replacement = params.get("replacement").and_then(Value::as_str).ok_or_else(|| invalid("missing replacement text"))?;
                let range = if id == "editor.replace" {
                    let start = params
                        .get("start")
                        .and_then(Value::as_u64)
                        .and_then(|value| usize::try_from(value).ok())
                        .ok_or_else(|| invalid("missing or invalid match offset"))?;
                    let byte = char_to_byte(text, start);
                    if !text[byte..].starts_with(query) || !text.match_indices(query).any(|(offset, _)| offset == byte) {
                        return Err(invalid("the selected match has changed"));
                    }
                    Some((start, byte..byte + query.len()))
                } else {
                    None
                };
                let count = if range.is_some() { 1 } else { text.matches(query).count() };
                search::size_check(text, query, replacement, count)?;
                if count > 0 && query != replacement {
                    let document = self.active_document_mut().ok_or(EngineError::NoProject)?;
                    if let Some((_, range)) = &range {
                        document.text.replace_range(range.clone(), replacement);
                    } else {
                        document.text = document.text.replace(query, replacement);
                    }
                    document.dirty = true;
                    self.recovery_dirty = true;
                    self.revision = self.revision.wrapping_add(1);
                }
                Ok(json!({ "count": count, "cursor": range.map(|(start, _)| start + replacement.chars().count()) }))
            }
            "ai.settings" => Ok(self.ai_settings()),
            "ai.configure" => {
                let provider = string_param(params, "provider")?;
                let model = params.get("model").and_then(Value::as_str).unwrap_or("");
                let base_url = params.get("baseUrl").and_then(Value::as_str).unwrap_or("");
                self.configure_ai(&provider, model, base_url)
            }
            "diagnostic.ai.preview" => {
                let index = params
                    .get("index")
                    .and_then(Value::as_u64)
                    .and_then(|index| usize::try_from(index).ok())
                    .ok_or_else(|| EngineError::BadParams { cmd: id.into(), message: "missing or invalid problem index".into() })?;
                self.ai_preview(index)
            }
            "diagnostic.ai.explain" => {
                let index = params
                    .get("index")
                    .and_then(Value::as_u64)
                    .and_then(|index| usize::try_from(index).ok())
                    .ok_or_else(|| EngineError::BadParams { cmd: id.into(), message: "missing or invalid problem index".into() })?;
                self.start_ai_explain(index)?;
                Ok(json!({ "running": true }))
            }
            "diagnostic.ai.poll" => {
                let Some(job) = self.ai_job.take() else { return Ok(json!({ "running": false })) };
                match job.rx.try_recv() {
                    Ok(Ok(text)) => Ok(json!({ "running": false, "text": text })),
                    Ok(Err(error)) => Ok(json!({ "running": false, "error": error })),
                    Err(TryRecvError::Empty) => {
                        self.ai_job = Some(job);
                        Ok(json!({ "running": true }))
                    }
                    Err(TryRecvError::Disconnected) => Ok(json!({ "running": false, "error": "the AI request stopped unexpectedly" })),
                }
            }
            "toolchain.setup.status" => Ok(setup::status_json()),
            "toolchain.setup.install" => self.start_setup(params),
            "toolchain.setup.poll" => Ok(self.poll_setup()),
            "toolchain.setup.cancel" => Ok(self.cancel_setup()),
            "diagnostic.ai.cancel" => {
                self.ai_job = None;
                Ok(json!({ "running": false }))
            }
            "editor.rewrite.preview" => {
                let (start, end, action) = Self::rewrite_params(params, id)?;
                self.rewrite_preview(start, end, &action)
            }
            "editor.rewrite.explain" => {
                let (start, end, action) = Self::rewrite_params(params, id)?;
                self.start_rewrite(start, end, &action)?;
                Ok(json!({ "running": true }))
            }
            "editor.rewrite.poll" => {
                let Some(job) = self.rewrite_job.take() else { return Ok(json!({ "running": false })) };
                match job.rx.try_recv() {
                    Ok(Ok(text)) => Ok(json!({ "running": false, "text": rewrite::clean(&text) })),
                    Ok(Err(error)) => Ok(json!({ "running": false, "error": error })),
                    Err(TryRecvError::Empty) => {
                        self.rewrite_job = Some(job);
                        Ok(json!({ "running": true }))
                    }
                    Err(TryRecvError::Disconnected) => Ok(json!({ "running": false, "error": "the rewrite request stopped unexpectedly" })),
                }
            }
            "editor.rewrite.cancel" => {
                self.rewrite_job = None;
                Ok(json!({ "running": false }))
            }
            "editor.rewrite.check" => {
                let (start, end) = Self::rewrite_range(params, id)?;
                let original = string_param(params, "original")?;
                let replacement = string_param(params, "replacement")?;
                self.rewrite_check(start, end, &original, &replacement)
            }
            "editor.rewrite.apply" => {
                let path = string_param(params, "path")?;
                let (start, end) = Self::rewrite_range(params, id)?;
                let original = string_param(params, "original")?;
                let replacement = string_param(params, "replacement")?;
                self.rewrite_apply(&path, start, end, &original, &replacement)
            }
            "editor.definition" => {
                let cursor = params
                    .get("cursor")
                    .and_then(Value::as_u64)
                    .and_then(|cursor| usize::try_from(cursor).ok())
                    .ok_or_else(|| EngineError::BadParams { cmd: id.into(), message: "missing or invalid character offset".into() })?;
                self.definition(cursor)
            }
            "diagnostic.explain" => {
                let index = params
                    .get("index")
                    .and_then(Value::as_u64)
                    .and_then(|index| usize::try_from(index).ok())
                    .ok_or_else(|| EngineError::BadParams { cmd: id.into(), message: "missing or invalid problem index".into() })?;
                self.explain_diagnostic(index)
            }
            "editor.completions" | "editor.complete" => {
                let cursor = params
                    .get("cursor")
                    .and_then(Value::as_u64)
                    .and_then(|cursor| usize::try_from(cursor).ok())
                    .ok_or_else(|| EngineError::BadParams { cmd: id.into(), message: "missing or invalid character offset".into() })?;
                if id == "editor.completions" {
                    let mut suggestions = self.completions(cursor);
                    for label in self.provider_completions(cursor) {
                        if !suggestions.contains(&label) {
                            suggestions.push(label);
                        }
                    }
                    suggestions.truncate(12);
                    Ok(json!({ "suggestions": suggestions }))
                } else {
                    let name = string_param(params, "name")?;
                    Ok(json!({ "cursor": self.complete(cursor, &name)? }))
                }
            }
            "file.insert" => {
                let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let text = string_param(params, "text")?;
                if self.active_document().is_some_and(|document| self.has_pending_draft(&document.path)) {
                    return Err(EngineError::PendingRecovery);
                }
                let (new_offset, path) = {
                    let document = self.active_document_mut().ok_or(EngineError::NoProject)?;
                    let char_count = document.text.chars().count();
                    let offset = offset.min(char_count);
                    let byte = char_to_byte(&document.text, offset);
                    document.text.insert_str(byte, &text);
                    document.dirty = true;
                    (offset + text.chars().count(), document.path.clone())
                };
                self.revision = self.revision.wrapping_add(1);
                self.recovery_dirty = true;
                Ok(json!({ "offset": new_offset, "path": path }))
            }
            "view.sync_forward" => {
                let file = string_param(params, "file")?;
                let line = params.get("line").and_then(Value::as_u64).unwrap_or(1) as u32;
                Ok(match self.sync_forward(Path::new(&file), line) {
                    Some(point) => json!({ "page": point.page, "x": point.x, "y": point.y }),
                    None => json!({ "page": null }),
                })
            }
            "view.sync_inverse" => {
                let page = params.get("page").and_then(Value::as_u64).unwrap_or(1) as u32;
                let x = params.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let y = params.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                Ok(match self.sync_inverse(page, x, y) {
                    Some(point) => json!({ "file": point.file, "line": point.line }),
                    None => json!({ "file": null }),
                })
            }
            other => Err(EngineError::UnknownCommand(other.to_string())),
        }
    }
}

fn configured_main_matches(root: &Path, path: &Path) -> Result<bool> {
    let config = typesetcraft_project::ProjectConfig::load(root)?;
    Ok(config.main.is_some_and(|main| root.join(main).canonicalize().is_ok_and(|configured| configured == path)))
}

fn rename_paths_conflict(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        return macos_paths_conflict(a, b).unwrap_or(true);
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        fn resolved_spelling(path: &Path) -> Option<PathBuf> {
            let mut existing = path;
            let mut suffix = Vec::new();
            loop {
                if let Ok(mut canonical) = existing.canonicalize() {
                    for part in suffix.iter().rev() {
                        canonical.push(part);
                    }
                    return Some(canonical);
                }
                suffix.push(existing.file_name()?.to_os_string());
                existing = existing.parent()?;
            }
        }
        // ponytail: conservatively ignore case even in case-sensitive Windows directories;
        // add directory case-mode lookup if that distinction is needed.
        if let (Some(a), Some(b)) = (resolved_spelling(a), resolved_spelling(b)) {
            let a: Vec<_> = a.as_os_str().encode_wide().collect();
            let b: Vec<_> = b.as_os_str().encode_wide().collect();
            return win_text_sys::compare_string_ordinal(&a, &b, win_text_sys::Case::Insensitive)
                .map_or(true, |order| order == std::cmp::Ordering::Equal);
        }
    }
    #[cfg(not(target_os = "macos"))]
    false
}

#[cfg(target_os = "macos")]
fn macos_paths_conflict(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    fn resolve_parent(path: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
        let mut existing = path.parent().ok_or_else(|| std::io::Error::other("missing parent"))?;
        let mut suffix = Vec::new();
        while !existing.is_dir() {
            suffix.push(existing.file_name().ok_or_else(|| std::io::Error::other("missing ancestor"))?.to_os_string());
            existing = existing.parent().ok_or_else(|| std::io::Error::other("missing ancestor"))?;
        }
        let anchor = existing.canonicalize()?;
        let mut resolved = anchor.clone();
        for component in suffix.iter().rev() {
            resolved.push(component);
        }
        resolved.push(path.file_name().ok_or_else(|| std::io::Error::other("missing filename"))?);
        Ok((resolved, anchor))
    }
    let (a, a_anchor) = resolve_parent(a)?;
    let (b, b_anchor) = resolve_parent(b)?;
    if a == b {
        return Ok(true);
    }
    if fs::metadata(&a_anchor)?.dev() != fs::metadata(&b_anchor)?.dev() {
        return Ok(false);
    }
    // Ask the destination volume about missing suffixes, after resolving existing aliases.
    // A writable destination directory is enough; the common ancestor need not be writable.
    let mut ancestor = a.parent().ok_or_else(|| std::io::Error::other("missing parent"))?;
    while !b.starts_with(ancestor) {
        ancestor = ancestor.parent().ok_or_else(|| std::io::Error::other("no common ancestor"))?;
    }
    let first = a.strip_prefix(ancestor).map_err(std::io::Error::other)?;
    let second = b.strip_prefix(ancestor).map_err(std::io::Error::other)?;
    if first.components().chain(second.components()).any(|part| !matches!(part, std::path::Component::Normal(_))) {
        return Err(std::io::Error::other("invalid reservation path"));
    }
    macos_probe_names(&b_anchor, first, second).or_else(|_| macos_probe_names(&a_anchor, first, second))
}

#[cfg(target_os = "macos")]
fn macos_probe_names(anchor: &Path, first: &Path, second: &Path) -> std::io::Result<bool> {
    use rustix::fs::{AtFlags, Mode, OFlags, mkdirat, open, openat, statat, unlinkat};
    use std::{
        ffi::OsString,
        os::fd::OwnedFd,
        sync::atomic::{AtomicU64, Ordering},
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Probe {
        // Handles keep every cleanup relative to its original parent, even after a rename.
        created: Vec<(OwnedFd, OsString, AtFlags)>,
    }
    impl Drop for Probe {
        fn drop(&mut self) {
            for (parent, name, flags) in self.created.iter().rev() {
                let _ = unlinkat(parent, name, *flags);
            }
        }
    }
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let anchor = open(anchor, flags, Mode::empty())?;
    let name = loop {
        let name = OsString::from(format!(".tcp-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        match mkdirat(&anchor, &name, Mode::RWXU) {
            Ok(()) => break name,
            Err(rustix::io::Errno::EXIST) => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let mut probe = Probe { created: vec![(anchor.try_clone()?, name.clone(), AtFlags::REMOVEDIR)] };
    let root = openat(&anchor, &name, flags, Mode::empty())?;
    let parts: Vec<_> = first.components().collect();
    let mut dir = root.try_clone()?;
    for component in &parts[..parts.len() - 1] {
        let name = component.as_os_str();
        mkdirat(&dir, name, Mode::RWXU)?;
        probe.created.push((dir.try_clone()?, name.to_os_string(), AtFlags::REMOVEDIR));
        dir = openat(&dir, name, flags, Mode::empty())?;
    }
    let leaf = parts.last().ok_or_else(|| std::io::Error::other("missing probe name"))?.as_os_str();
    let file = openat(&dir, leaf, OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC, Mode::RUSR | Mode::WUSR)?;
    probe.created.push((dir.try_clone()?, leaf.to_os_string(), AtFlags::empty()));
    let expected = rustix::fs::fstat(&file)?;
    let parts: Vec<_> = second.components().collect();
    let mut dir = root;
    for component in &parts[..parts.len() - 1] {
        match openat(&dir, component.as_os_str(), flags, Mode::empty()) {
            Ok(next) => dir = next,
            Err(rustix::io::Errno::NOENT) => return Ok(false),
            Err(error) => return Err(error.into()),
        }
    }
    let leaf = parts.last().ok_or_else(|| std::io::Error::other("missing comparison name"))?.as_os_str();
    match statat(&dir, leaf, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(actual) => Ok(expected.st_dev == actual.st_dev && expected.st_ino == actual.st_ino),
        Err(rustix::io::Errno::NOENT) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[cfg(windows)]
fn rename_noclobber_windows(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    if [from, to].iter().any(|path| path.as_os_str().encode_wide().any(|unit| unit == 0)) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "path contains NUL"));
    }
    // Native UTF-16 paths, no lossy conversion, attribute changes, or replacement fallback.
    renamore::rename_exclusive(from, to)
}

fn write_document(document: &Document) -> std::io::Result<()> {
    let metadata = fs::symlink_metadata(&document.path)?;
    if !metadata.is_file() {
        return Err(std::io::Error::other("the source path is no longer a regular file"));
    }
    let parent = document.path.parent().ok_or_else(|| std::io::Error::other("the source file has no parent directory"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(document.text.as_bytes())?;
    temp.as_file().set_permissions(metadata.permissions())?;
    temp.as_file().sync_all()?;
    temp.persist(&document.path)?;
    Ok(())
}

fn text_stats(text: &str, kind: FileKind) -> Value {
    let mut words = 0usize;
    let mut characters = 0usize;
    let mut lines = 0usize;
    for line in text.lines() {
        let mut line = line;
        if kind == FileKind::Typst {
            if let Some(comment) = line.find("//") {
                line = &line[..comment];
            }
        } else if let Some(comment) = line.find('%') {
            line = &line[..comment];
        }
        characters += line.chars().filter(|ch| !ch.is_whitespace()).count();
        if !line.trim().is_empty() {
            lines += 1;
        }
        words += line
            .split_whitespace()
            .filter(|word| {
                let word = word.trim_matches(|ch: char| !ch.is_alphanumeric());
                !word.is_empty() && !word.starts_with('\\') && !word.starts_with('#')
            })
            .count();
    }
    let (headers, math_inline, math_display) = structure_counts(text, kind);
    json!({
        "words": words,
        "characters": text.chars().count(),
        "charactersNoSpaces": characters,
        "paragraphs": lines,
        "headers": headers,
        "mathInline": math_inline,
        "mathDisplay": math_display,
    })
}

/// Headings, inline math and display math in `text`, ignoring comments; Overleaf's word count
/// lists the same three.
fn structure_counts(text: &str, kind: FileKind) -> (usize, usize, usize) {
    let (mut headers, mut inline, mut display) = (0, 0, 0);
    for line in text.lines() {
        let line = if kind == FileKind::Typst { line.split("//").next().unwrap_or("") } else { strip_tex_comment(line) };
        let trimmed = line.trim_start();
        if kind == FileKind::Typst {
            if trimmed.starts_with('=') && trimmed.trim_start_matches('=').starts_with(' ') {
                headers += 1;
            }
            // Typst: `$x$` is inline, `$ x $` (spaces inside) is display.
            let mut rest = line;
            while let Some(open) = rest.find('$') {
                let after = &rest[open + 1..];
                let Some(close) = after.find('$') else { break };
                let body = &after[..close];
                if body.starts_with(' ') && body.ends_with(' ') && body.len() > 1 {
                    display += 1
                } else {
                    inline += 1
                }
                rest = &after[close + 1..];
            }
            continue;
        }
        for name in ["\\section", "\\subsection", "\\subsubsection", "\\chapter", "\\paragraph", "\\subparagraph"] {
            if trimmed.starts_with(&format!("{name}{{")) || trimmed.starts_with(&format!("{name}*{{")) {
                headers += 1;
            }
        }
        display += line.matches("\\[").count() + line.matches("\\begin{equation").count() + line.matches("\\begin{align").count();
        let mut dollars = 0;
        let mut escaped = false;
        for ch in line.chars() {
            if ch == '$' && !escaped {
                dollars += 1;
            }
            escaped = ch == '\\' && !escaped;
        }
        inline += dollars / 2;
    }
    (headers, inline, display)
}

fn strip_tex_comment(line: &str) -> &str {
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if ch == '%' && !escaped {
            return &line[..index];
        }
        escaped = ch == '\\' && !escaped;
    }
    line
}

fn char_to_byte(text: &str, char_index: usize) -> usize {
    text.char_indices().nth(char_index).map(|(byte, _)| byte).unwrap_or(text.len())
}

fn string_param(params: &Value, name: &str) -> Result<String> {
    params
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| EngineError::BadParams { cmd: "command".into(), message: format!("missing string parameter `{name}`") })
}

/// Identifies the three texts a merge preview was made from, so apply refuses stale input.
fn merge_token(base: &str, ours: &str, theirs: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    base.hash(&mut hasher);
    ours.hash(&mut hasher);
    theirs.hash(&mut hasher);
    hasher.finish()
}

fn run_build(
    id: u64,
    run: BuildRun,
    cancel: Arc<AtomicBool>,
    retex: Option<Arc<Mutex<typesetcraft_tex::Compiler>>>,
    progress: mpsc::Sender<String>,
) -> BuildReport {
    match run {
        BuildRun::External(plan) => {
            let command = plan.command_line();
            let started = Instant::now();
            let outcome = typesetcraft_build::run(&plan, cancel);
            let duration = started.elapsed();
            match outcome {
                Ok(outcome) => report_from_outcome(id, plan, outcome, command, duration),
                Err(error) => BuildReport {
                    id,
                    success: false,
                    cancelled: false,
                    timed_out: false,
                    duration,
                    pdf: None,
                    synctex: None,
                    symbols: None,
                    diagnostics: vec![Diagnostic::error(error.to_string())],
                    log: String::new(),
                    command,
                    error: Some(error.to_string()),
                },
            }
        }
        BuildRun::Retex(plan) => match retex {
            Some(compiler) => run_retex_build(id, plan, cancel, compiler, progress),
            None => failed_report(id, "retex", "the retex worker was not started", Duration::ZERO),
        },
    }
}

fn failed_report(id: u64, command: &str, message: &str, duration: Duration) -> BuildReport {
    BuildReport {
        id,
        success: false,
        cancelled: false,
        timed_out: false,
        duration,
        pdf: None,
        synctex: None,
        symbols: None,
        diagnostics: vec![Diagnostic::error(message)],
        log: String::new(),
        command: command.to_owned(),
        error: Some(message.to_owned()),
    }
}

fn run_retex_build(
    id: u64,
    plan: RetexPlan,
    cancel: Arc<AtomicBool>,
    compiler: Arc<Mutex<typesetcraft_tex::Compiler>>,
    progress: mpsc::Sender<String>,
) -> BuildReport {
    let command = format!("retex {}", plan.main);
    let started = Instant::now();
    let pending = {
        let worker = match compiler.lock() {
            Ok(worker) => worker,
            Err(_) => return failed_report(id, &command, "the retex worker was left locked", started.elapsed()),
        };
        let mut request = typesetcraft_tex::Request::new(&plan.root, plan.main.clone());
        request.synctex = true;
        request.symbols = true;
        request.timeout = plan.timeout;
        worker.start(request)
    };
    let pending = match pending {
        Ok(pending) => pending,
        Err(error) => return failed_report(id, &command, &error, started.elapsed()),
    };
    let canceller = pending.canceller();
    let finished = Arc::new(AtomicBool::new(false));
    let watcher = {
        let (cancel, finished) = (cancel.clone(), finished.clone());
        std::thread::spawn(move || {
            while !finished.load(Ordering::SeqCst) {
                if cancel.load(Ordering::SeqCst) {
                    canceller.cancel();
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        })
    };
    let outcome = pending.wait_with_progress(|line| {
        let _ = progress.send(line);
    });
    finished.store(true, Ordering::SeqCst);
    let _ = watcher.join();
    let duration = started.elapsed();

    let mut diagnostics = outcome.diagnostics;
    if !outcome.log.is_empty()
        && let Err(error) = fs::write(&plan.log_path, &outcome.log)
    {
        diagnostics.push(Diagnostic::error(format!("{}: {error}", plan.log_path.display())));
    }
    let mut success = !outcome.cancelled && outcome.pdf.is_some() && diagnostics.iter().all(|diagnostic| diagnostic.severity != Severity::Error);
    let mut synctex = None;
    if success && let Some(pdf) = &outcome.pdf {
        if let Err(error) = fs::write(&plan.pdf_path, pdf) {
            diagnostics.push(Diagnostic::error(format!("{}: {error}", plan.pdf_path.display())));
            success = false;
        } else if let Some(bytes) = &outcome.synctex {
            match typesetcraft_tex::gzip(bytes).and_then(|gz| fs::write(&plan.synctex_path, gz).map_err(|error| error.to_string())) {
                Ok(()) => synctex = load_synctex(&plan.synctex_path, &plan.root),
                Err(error) => {
                    diagnostics.push(Diagnostic::error(format!("{}: {error}", plan.synctex_path.display())));
                }
            }
        }
    }
    BuildReport {
        id,
        success,
        cancelled: outcome.cancelled,
        timed_out: outcome.timed_out,
        duration,
        pdf: success.then_some(plan.pdf_path),
        synctex,
        symbols: outcome.symbols,
        diagnostics,
        log: outcome.log,
        command,
        error: (!success && !outcome.cancelled).then(|| "the retex build failed; see the log for details".to_string()),
    }
}

fn report_from_outcome(id: u64, plan: BuildPlan, outcome: BuildOutcome, command: String, duration: Duration) -> BuildReport {
    let success = outcome.success && outcome.pdf_ready;
    let log = outcome.log.unwrap_or_else(|| format!("{}\n{}", outcome.stdout, outcome.stderr));
    let mut diagnostics = build_diagnostics(plan.engine == Engine::Typst, &plan.cwd, &log, outcome.bibliography_log.as_deref());
    let error = if success || outcome.cancelled {
        None
    } else if outcome.success {
        Some("the compiler exited successfully but did not produce a PDF".to_string())
    } else {
        Some("the build failed; see the log for details".to_string())
    };
    if let Some(error) = &error
        && diagnostics.iter().all(|diagnostic| diagnostic.severity != Severity::Error)
    {
        diagnostics.push(Diagnostic::error(error));
    }
    let synctex = if success && outcome.synctex_ready && plan.engine != Engine::Typst { load_synctex(&plan.synctex_path, &plan.cwd) } else { None };
    BuildReport {
        id,
        success,
        cancelled: outcome.cancelled,
        timed_out: false,
        duration,
        pdf: success.then_some(plan.pdf_path),
        synctex,
        symbols: None,
        diagnostics,
        log,
        command,
        error,
    }
}

pub fn build_diagnostics(typst: bool, root: &Path, log: &str, bibliography_log: Option<&str>) -> Vec<Diagnostic> {
    if typst {
        return typesetcraft_log::parse_typst(log, root);
    }
    let mut diagnostics = typesetcraft_log::parse(log, root);
    if let Some(text) = bibliography_log {
        diagnostics.extend(typesetcraft_log::parse_bibliography(text, typesetcraft_log::Source::Bibtex));
    }
    diagnostics.sort_by(|a, b| {
        (a.file.is_none(), a.file.as_deref().unwrap_or_default(), a.line.unwrap_or(0)).cmp(&(
            b.file.is_none(),
            b.file.as_deref().unwrap_or_default(),
            b.line.unwrap_or(0),
        ))
    });
    diagnostics
}

fn load_synctex(path: &Path, build_dir: &Path) -> Option<SyncIndex> {
    let bytes = fs::read(path).ok()?;
    let mut index = SyncIndex::parse(&bytes).ok()?;
    index.resolve_inputs(build_dir);
    Some(index)
}

/// Command metadata for menus, the command palette and documentation.
pub fn commands() -> &'static [(&'static str, &'static str)] {
    &[
        ("project.open", "Open Project"),
        ("project.info", "Project Info"),
        ("file.open", "Open File"),
        ("file.close", "Close File"),
        ("file.close_all", "Close All Files"),
        ("file.compare_disk", "Compare File with Disk"),
        ("file.external_status", "Check Files Changed Outside the App"),
        ("file.take_disk", "Take Disk Version"),
        ("file.keep_mine", "Keep My Version"),
        ("file.save_conflict_copy", "Save Conflict Copy"),
        ("file.merge_preview", "Preview Three-Way Merge"),
        ("file.merge_apply", "Apply Three-Way Merge"),
        ("file.reload_clean", "Reload Clean File"),
        ("file.save", "Save"),
        ("file.save_all", "Save All"),
        ("file.autosave", "Autosave"),
        ("project.file.create", "Create File"),
        ("project.file.import", "Import File"),
        ("project.file.rename", "Rename File"),
        ("project.file.delete", "Delete File"),
        ("history.list", "Project History"),
        ("history.capture", "Save a History Snapshot"),
        ("history.files", "Read a History Snapshot"),
        ("project.import_zip", "Import Project from ZIP"),
        ("tables.cells", "List Table Cells"),
        ("tables.set_cell", "Set Table Cell"),
        ("tables.insert_row", "Insert Table Row"),
        ("tables.delete_row", "Delete Table Row"),
        ("tables.insert_column", "Insert Table Column"),
        ("tables.delete_column", "Delete Table Column"),
        ("slides.notes", "Presenter Notes for Page"),
        ("semantic.hover", "Semantic Hover"),
        ("semantic.definition", "Semantic Definition"),
        ("headings.list", "List Section Headings"),
        ("headings.rename", "Rename Section Heading"),
        ("project.replace_preview", "Preview Replace in Open Files"),
        ("project.replace_apply", "Replace in Open Files"),
        ("edit.undo_transaction", "Undo Last Transaction"),
        ("bib.rename.preview", "Preview Citation Key Rename"),
        ("bib.rename.apply", "Rename Citation Key in Open Files"),
        ("git.status", "Git Status"),
        ("git.init", "Initialise Git Repository"),
        ("git.commit", "Git Commit"),
        ("project.preflight", "Submission Preflight"),
        ("project.export_zip", "Download Source (.zip)"),
        ("history.label", "Label a History Snapshot"),
        ("history.restore", "Restore History Snapshot"),
        ("document.stats", "Word Count"),
        ("project.outline", "Project Outline"),
        ("editor.definition", "Go to Definition"),
        ("editor.replace_range", "Replace Range"),
        ("spell.check", "Check Spelling"),
        ("spell.languages", "Spell Check Languages"),
        ("spell.ignore", "Add a Word to the Spelling Dictionary"),
        ("build.run", "Compile"),
        ("build.cancel", "Cancel Build"),
        ("toolchain.setup.status", "Compiler Status"),
        ("toolchain.setup.install", "Install a Compiler"),
        ("toolchain.setup.poll", "Read Compiler Install Progress"),
        ("toolchain.setup.cancel", "Cancel Compiler Install"),
        ("bib.refresh", "Refresh Bibliography"),
        ("bib.entries", "Bibliography Entries"),
        ("bib.usage", "Citation Usage"),
        ("bib.doi.preview", "Preview DOI Import"),
        ("bib.doi.fetch", "Fetch DOI Metadata"),
        ("bib.add_entry", "Add Bibliography Entry"),
        ("bib.zotero.list", "Import from Zotero"),
        ("bib.import.file", "Import a RIS or CSL-JSON Bibliography"),
        ("bib.update_entry", "Edit Bibliography Entry"),
        ("file.insert", "Insert Text"),
        ("diagnostic.explain", "Explain Problem"),
        ("ai.settings", "AI Connection Settings"),
        ("ai.configure", "Configure AI Connection"),
        ("editor.rewrite.preview", "Preview AI Rewrite Request"),
        ("editor.rewrite.explain", "Rewrite Selected Text"),
        ("editor.rewrite.poll", "Read AI Rewrite"),
        ("editor.rewrite.cancel", "Cancel AI Rewrite"),
        ("editor.rewrite.check", "Check Rewritten Text"),
        ("editor.rewrite.apply", "Apply Checked Rewrite"),
        ("diagnostic.ai.preview", "Preview AI Explanation Request"),
        ("diagnostic.ai.explain", "Ask AI to Explain a Problem"),
        ("diagnostic.ai.poll", "Read AI Explanation"),
        ("diagnostic.ai.cancel", "Cancel AI Explanation"),
        ("editor.completions", "Suggest Commands"),
        ("editor.complete", "Insert Suggested Command"),
        ("editor.find", "Find in Current File"),
        ("project.search", "Find in Project"),
        ("project.search.poll", "Read Project Search Results"),
        ("project.search.cancel", "Cancel Project Search"),
        ("project.search.open", "Open Project Search Result"),
        ("editor.replace", "Replace Match"),
        ("editor.replace_all", "Replace All Matches in Current File"),
        ("recovery.status", "Check for Recovery Drafts"),
        ("recovery.restore", "Restore Unsaved Changes"),
        ("recovery.discard", "Discard Recovery Drafts"),
        ("recovery.checkpoint", "Back Up Unsaved Changes"),
        ("recovery.finish", "Finish Recovery Session"),
        ("view.sync_forward", "Jump PDF to Cursor"),
        ("view.sync_inverse", "Jump to Source"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_switch_requires_discard_and_keeps_the_buffer_if_the_new_file_cannot_open() {
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        fs::write(old.path().join("main.tex"), "original").unwrap();
        fs::write(new.path().join("main.tex"), [0xff]).unwrap();
        let mut session = Session::new();
        session.open_project(old.path()).unwrap();
        session.execute("file.insert", &json!({ "text": "unsaved " })).unwrap();
        assert!(matches!(session.open_project(new.path()), Err(EngineError::UnsavedChanges)));
        assert!(session.execute("project.open", &json!({ "path": new.path(), "discard": true })).is_err());
        assert!(session.active_document().is_some_and(|document| document.dirty && document.text == "unsaved original"));
    }

    #[test]
    fn replacements_advance_revision_only_when_content_changes() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "old old").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        for command in ["editor.replace", "editor.replace_all"] {
            let revision = session.revision();
            session.execute(command, &json!({"query":"old", "replacement":"new", "start":0})).unwrap();
            assert_ne!(session.revision(), revision);
        }
        assert_eq!(session.active_document().unwrap().text, "new new");
        let revision = session.revision();
        session.execute("editor.replace_all", &json!({"query":"new", "replacement":"new"})).unwrap();
        assert_eq!(session.revision(), revision);
    }

    #[test]
    fn conflict_resolution_rejects_stale_snapshots_and_preserves_both_sides() {
        let root = tempfile::tempdir().unwrap();
        let main = root.path().join("main.tex");
        fs::write(&main, "original").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.execute("file.insert", &json!({"text":"unsaved "})).unwrap();
        fs::write(&main, "external").unwrap();
        // A newer external edit invalidates the snapshot the user saw.
        fs::write(&main, "newer external").unwrap();
        assert!(matches!(session.execute("file.take_disk", &json!({"theirs":"external"})), Err(EngineError::SourceChanged(_))));
        assert!(matches!(session.execute("file.keep_mine", &json!({"theirs":"external"})), Err(EngineError::SourceChanged(_))));
        assert_eq!(fs::read_to_string(&main).unwrap(), "newer external");
        assert_eq!(session.active_document().unwrap().text, "unsaved original");
        assert!(session.active_document().unwrap().dirty);
        fs::write(&main, "external").unwrap();
        assert_eq!(session.execute("file.take_disk", &json!({"theirs":"external"})).unwrap()["changed"], true);
        assert_eq!(session.active_document().unwrap().text, "external");
        assert!(!session.active_document().unwrap().dirty);
        assert_eq!(fs::read_to_string(&main).unwrap(), "external");
        session.execute("file.insert", &json!({"text":"mine "})).unwrap();
        assert_eq!(session.execute("file.keep_mine", &json!({"theirs":"external"})).unwrap()["changed"], true);
        assert_eq!(fs::read_to_string(&main).unwrap(), "mine external");
        assert!(!session.active_document().unwrap().dirty);
        session.execute("file.insert", &json!({"text":"copy "})).unwrap();
        let copy = session.execute("file.save_conflict_copy", &json!({})).unwrap()["path"].as_str().unwrap().to_owned();
        assert_eq!(fs::read_to_string(&copy).unwrap(), "copy mine external");
        assert_eq!(fs::read_to_string(&main).unwrap(), "mine external");
        assert!(session.execute("file.save_conflict_copy", &json!({})).is_err());
        assert!(session.active_document().unwrap().dirty);
    }

    #[test]
    fn three_way_merge_applies_clean_changes_and_refuses_conflicts_or_stale_tokens() {
        let root = tempfile::tempdir().unwrap();
        let main = root.path().join("main.tex");
        fs::write(&main, "1\n2\n3\n4\n5\n6\n7\n8\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.active_document_mut().unwrap().text = "1\nTWO\n3\n4\n5\n6\n7\n8\n".into();
        fs::write(&main, "1\n2\n3\n4\n5\n6\nSEVEN\n8\n").unwrap();
        let preview = session.execute("file.merge_preview", &json!({})).unwrap();
        assert_eq!(preview["conflict"], false);
        assert_eq!(preview["merged"], "1\nTWO\n3\n4\n5\n6\nSEVEN\n8\n");
        let token = preview["token"].as_u64().unwrap();
        session.active_document_mut().unwrap().text = "1\nTWO!\n3\n4\n5\n6\n7\n8\n".into();
        assert!(session.execute("file.merge_apply", &json!({ "token": token })).is_err());
        session.active_document_mut().unwrap().text = "1\nTWO\n3\n4\n5\n6\n7\n8\n".into();
        let token = session.execute("file.merge_preview", &json!({})).unwrap()["token"].as_u64().unwrap();
        assert_eq!(session.execute("file.merge_apply", &json!({ "token": token })).unwrap()["changed"], true);
        assert_eq!(session.active_document().unwrap().text, "1\nTWO\n3\n4\n5\n6\nSEVEN\n8\n");
        assert!(session.active_document().unwrap().dirty);
        assert_eq!(fs::read_to_string(&main).unwrap(), "1\n2\n3\n4\n5\n6\nSEVEN\n8\n");

        session.active_document_mut().unwrap().text = "1\n2\n3\nMINE\n5\n6\n7\n8\n".into();
        fs::write(&main, "1\n2\n3\nTHEIRS\n5\n6\n7\n8\n").unwrap();
        let preview = session.execute("file.merge_preview", &json!({})).unwrap();
        assert_eq!(preview["conflict"], true);
        assert!(preview["merged"].as_str().unwrap().contains("<<<<<<<"));
        let token = preview["token"].as_u64().unwrap();
        assert!(session.execute("file.merge_apply", &json!({ "token": token })).is_err());
        assert_eq!(session.active_document().unwrap().text, "1\n2\n3\nMINE\n5\n6\n7\n8\n");
    }

    #[test]
    fn clean_reload_tracks_external_content_without_discarding_dirty_or_deleted_buffers() {
        let root = tempfile::tempdir().unwrap();
        let main = root.path().join("main.tex");
        fs::write(&main, "original").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        assert_eq!(session.execute("file.reload_clean", &json!({})).unwrap()["changed"], false);
        let revision = session.revision();
        fs::write(&main, "external tiếng Việt").unwrap();
        assert!(session.reload_clean_document(0).unwrap());
        assert_eq!(session.active_document().unwrap().text, "external tiếng Việt");
        assert!(!session.active_document().unwrap().dirty);
        assert_ne!(session.revision(), revision);
        assert!(!session.reload_clean_document(0).unwrap());
        fs::remove_file(&main).unwrap();
        assert!(session.reload_clean_document(0).is_err());
        assert_eq!(session.active_document().unwrap().text, "external tiếng Việt");
        fs::write(&main, "external tiếng Việt").unwrap();
        session.execute("file.insert", &json!({"text":"unsaved "})).unwrap();
        fs::write(&main, "another external edit").unwrap();
        assert!(matches!(session.reload_clean_document(0), Err(EngineError::SourceChanged(_))));
        assert_eq!(session.active_document().unwrap().text, "unsaved external tiếng Việt");
        assert!(session.active_document().unwrap().dirty);
        assert_eq!(fs::read_to_string(main).unwrap(), "another external edit");
    }

    #[test]
    fn external_changes_and_deletion_never_overwrite_dirty_source_on_save() {
        let root = tempfile::tempdir().unwrap();
        let main = root.path().join("main.tex");
        fs::write(&main, "original").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.execute("file.insert", &json!({"text":"unsaved "})).unwrap();
        let revision = session.revision();
        fs::write(&main, "external").unwrap();
        let comparison = session.execute("file.compare_disk", &json!({})).unwrap();
        assert_eq!(comparison["base"], "original");
        assert_eq!(comparison["ours"], "unsaved original");
        assert_eq!(comparison["theirs"], "external");
        assert_eq!(session.revision(), revision);
        assert!(matches!(session.save_active(), Err(EngineError::SourceChanged(_))));
        assert_eq!(fs::read_to_string(&main).unwrap(), "external");
        assert_eq!(session.active_document().unwrap().text, "unsaved original");
        assert!(session.active_document().unwrap().dirty);
        assert_eq!(session.revision(), revision);
        fs::remove_file(&main).unwrap();
        assert!(session.save_all().is_err());
        assert!(!main.exists());
        assert_eq!(session.active_document().unwrap().text, "unsaved original");
        assert!(session.active_document().unwrap().dirty);
    }

    #[test]
    fn save_failure_keeps_the_unsaved_buffer() {
        let root = tempfile::tempdir().unwrap();
        let main = root.path().join("main.tex");
        fs::write(&main, "original").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.execute("file.insert", &json!({ "text": "edited " })).unwrap();
        let backup = main.with_extension("bak");
        fs::rename(&main, &backup).unwrap();
        fs::create_dir(&main).unwrap();
        assert!(session.save_active().is_err());
        assert!(session.active_document().is_some_and(|document| document.dirty && document.text == "edited original"));
        assert_eq!(fs::read_to_string(backup).unwrap(), "original");
    }

    #[test]
    fn switching_projects_invalidates_a_completed_report_from_the_old_session() {
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        for root in [old.path(), new.path()] {
            fs::write(root.join("main.tex"), "document").unwrap();
        }
        let mut session = Session::new();
        session.open_project(old.path()).unwrap();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        session.job = Some(BuildJob { id: 1, rx, progress: mpsc::channel().1, cancel: cancel.clone() });
        session.current_build = Some(1);
        session.open_project(new.path()).unwrap();
        assert!(cancel.load(Ordering::Relaxed));
        tx.send(BuildReport {
            id: 1,
            success: true,
            cancelled: false,
            timed_out: false,
            duration: Duration::ZERO,
            pdf: Some(old.path().join("main.pdf")),
            synctex: None,
            symbols: None,
            diagnostics: Vec::new(),
            log: "old project log".into(),
            command: String::new(),
            error: None,
        })
        .unwrap();
        assert!(!session.poll_build());
        assert!(!session.has_build_worker());
        assert_eq!(session.status(), BuildStatus::Idle);
        assert!(session.last_good_pdf().is_none());
        assert!(session.log_text().is_empty());
    }

    #[test]
    fn build_replacements_wait_and_only_the_latest_is_queued() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "document").unwrap();
        let project = Project::open(root.path()).unwrap();
        let toolchain =
            Toolchain { latexmk: Some(typesetcraft_build::Tool { path: "unused".into(), version: String::new() }), ..Toolchain::default() };
        let plan = typesetcraft_build::plan(&project, &toolchain, None).unwrap();
        let (_tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut session = Session { job: Some(BuildJob { id: 0, rx, progress: mpsc::channel().1, cancel: cancel.clone() }), ..Session::default() };
        let first = session.start_build_with_plan(plan.clone()).unwrap();
        let latest = session.start_build_with_plan(plan).unwrap();
        assert_ne!(first, latest);
        assert!(cancel.load(Ordering::Relaxed));
        assert!(!session.poll_build());
        assert!(session.job.as_ref().is_some_and(|job| job.id == 0));
        assert!(session.queued_build.as_ref().is_some_and(|(id, _)| *id == latest));
        session.cancel_build();
        assert!(session.queued_build.is_none());
    }

    #[test]
    fn crash_drafts_survive_reopen_and_do_not_overwrite_external_changes() {
        let root = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        let file = root.path().join("main.typ");
        let other = root.path().join("chapter.typ");
        fs::write(&file, "original").unwrap();
        fs::write(&other, "chapter").unwrap();
        let mut first = Session::with_recovery(storage.path().into());
        first.open_project(root.path()).unwrap();
        first.execute("file.insert", &json!({ "text": "unsaved " })).unwrap();
        first.open_file(&other).unwrap();
        first.execute("file.insert", &json!({ "text": "unsaved " })).unwrap();
        first.execute("recovery.checkpoint", &json!({})).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "original");
        assert!(Session::with_recovery(storage.path().into()).open_project(root.path()).is_err());
        drop(first); // No clean exit or checkpoint hook runs on drop.

        fs::write(&file, "external change").unwrap();
        let mut next = Session::with_recovery(storage.path().into());
        next.open_project(root.path()).unwrap();
        assert_eq!(next.pending_recovery_count(), 2);
        assert_eq!(next.active_document().unwrap().text, "external change");
        assert!(next.execute("file.insert", &json!({ "text": "do not replace pending text" })).is_err());
        next.execute("recovery.finish", &json!({})).unwrap(); // Later keeps drafts even on a normal quit.
        drop(next);
        let mut next = Session::with_recovery(storage.path().into());
        next.open_project(root.path()).unwrap();
        assert_eq!(next.execute("recovery.restore", &json!({})).unwrap()["conflicts"], 1);
        assert!(next.documents().iter().any(|doc| doc.dirty && doc.text == "unsaved original"));
        let main = next.open_file(&file).unwrap();
        assert!(matches!(next.save_active(), Err(EngineError::SourceChanged(_))));
        assert_eq!(fs::read_to_string(&file).unwrap(), "external change");
        next.execute("file.close", &json!({ "index": main, "discard": true })).unwrap();
        next.save_all().unwrap();
        assert_eq!(fs::read_to_string(&other).unwrap(), "unsaved chapter");
        drop(next);
        let mut reopened = Session::with_recovery(storage.path().into());
        reopened.open_project(root.path()).unwrap();
        assert_eq!(reopened.pending_recovery_count(), 0);
    }

    #[test]
    fn completion_replaces_only_the_current_prefix_and_rejects_stale_choices() {
        let project = tempfile::tempdir().unwrap();
        let tex = project.path().join("main.tex");
        let typ = project.path().join("main.typ");
        fs::write(&tex, "Tiếng Việt \\begin{ite} % \\sec\n\\\\tex\n\\textbf").unwrap();
        fs::write(&typ, "Tiếng Việt #hea\n// #hea").unwrap();
        let mut session = Session::new();
        session.open_project_with_main(project.path(), Some(&tex), false).unwrap();
        let cursor = "Tiếng Việt \\begin{ite".chars().count();
        assert_eq!(session.execute("editor.completions", &json!({ "cursor": cursor })).unwrap()["suggestions"], json!(["itemize"]));
        assert!(session.execute("editor.complete", &json!({ "cursor": cursor, "name": "item" })).is_err());
        let accepted = session.execute("editor.complete", &json!({ "cursor": cursor, "name": "itemize" })).unwrap();
        assert_eq!(accepted["cursor"], cursor + 4);
        let doc = session.active_document().unwrap();
        assert!(doc.dirty);
        assert_eq!(doc.text, "Tiếng Việt \\begin{itemize} % \\sec\n\\\\tex\n\\textbf");
        for (line, text) in doc.text.lines().enumerate() {
            let end = doc.text.lines().take(line).map(|line| line.chars().count() + 1).sum::<usize>() + text.chars().count();
            assert!(session.completions(end).is_empty());
        }
        session.open_file(typ).unwrap();
        let cursor = "Tiếng Việt #hea".chars().count();
        assert!(session.completions(cursor).iter().any(|suggestion| suggestion == "heading"));
        assert!(session.completions(cursor - 1).is_empty());
        assert!(session.completions(usize::MAX).is_empty());
        assert!(session.completions(session.active_document().unwrap().text.chars().count()).is_empty());
    }

    #[test]
    fn file_paths_complete_for_input_images_bibliography_and_typst_include() {
        let project = tempfile::tempdir().unwrap();
        let main = project.path().join("main.tex");
        fs::write(&main, "\\input{sec").unwrap();
        fs::create_dir(project.path().join("sections")).unwrap();
        fs::write(project.path().join("sections/intro.tex"), "intro\n").unwrap();
        fs::write(project.path().join("figure.png"), [0x89, b'P', b'N', b'G']).unwrap();
        fs::write(project.path().join("references.bib"), "@book{x, title={X}}\n").unwrap();
        fs::write(project.path().join("main.typ"), "#include \"ch").unwrap();
        fs::create_dir(project.path().join("chapters")).unwrap();
        fs::write(project.path().join("chapters/ch1.typ"), "= One\n").unwrap();
        let mut session = Session::new();
        session.open_project_with_main(project.path(), Some(&main), false).unwrap();
        let cursor = "\\input{sec".chars().count();
        assert!(session.completions(cursor).iter().any(|name| name == "sections/intro.tex"));
        session.execute("editor.complete", &json!({ "cursor": cursor, "name": "sections/intro.tex" })).unwrap();
        assert_eq!(session.active_document().unwrap().text, "\\input{sections/intro.tex");

        session.active_document_mut().unwrap().text = "\\includegraphics{fi".into();
        let cursor = session.active_document().unwrap().text.chars().count();
        assert!(session.completions(cursor).iter().any(|name| name == "figure.png"));
        session.active_document_mut().unwrap().text = "\\addbibresource{re".into();
        let cursor = session.active_document().unwrap().text.chars().count();
        assert!(session.completions(cursor).iter().any(|name| name == "references.bib"));

        let typ = project.path().join("main.typ");
        session.open_file(&typ).unwrap();
        let cursor = "#include \"ch".chars().count();
        assert!(session.completions(cursor).iter().any(|name| name == "chapters/ch1.typ"));
    }

    #[test]
    fn project_defined_commands_complete_in_latex_and_typst() {
        let project = tempfile::tempdir().unwrap();
        let main = project.path().join("main.tex");
        fs::write(&main, "\\my").unwrap();
        fs::write(project.path().join("macros.tex"), "\\newcommand{\\myvec}[1]{\\mathbf{#1}}\n").unwrap();
        fs::write(project.path().join("main.typ"), "#no").unwrap();
        fs::write(project.path().join("macros.typ"), "#let note(body) = body\n").unwrap();
        let mut session = Session::new();
        session.open_project_with_main(project.path(), Some(&main), false).unwrap();
        let suggestions = session.completions(3);
        assert!(suggestions.iter().any(|name| name == "myvec"), "{suggestions:?}");
        session.execute("editor.complete", &json!({ "cursor": 3, "name": "myvec" })).unwrap();
        assert_eq!(session.active_document().unwrap().text, "\\myvec");

        let typ = project.path().join("main.typ");
        session.open_file(&typ).unwrap();
        session.active_document_mut().unwrap().text = "#no".into();
        let suggestions = session.completions(3);
        assert!(suggestions.iter().any(|name| name == "note"), "{suggestions:?}");
    }

    #[test]
    fn spell_dictionary_persists_an_ignored_word() {
        if std::process::Command::new("aspell").arg("--version").output().is_err() {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        let recovery = storage.path().join("state/recovery");
        fs::write(root.path().join("main.tex"), "Hello wrld.\n").unwrap();
        let mut session = Session::with_recovery(recovery.clone());
        session.open_project(root.path()).unwrap();
        assert_eq!(session.execute("spell.check", &json!({})).unwrap()["count"], 1);
        session.execute("spell.ignore", &json!({ "word": "wrld" })).unwrap();
        assert!(fs::read_to_string(storage.path().join("state/spell-ignore.txt")).unwrap().contains("wrld"));
        assert_eq!(session.execute("spell.check", &json!({})).unwrap()["count"], 0);
        drop(session);
        let mut reopened = Session::with_recovery(recovery);
        reopened.open_project(root.path()).unwrap();
        assert_eq!(reopened.execute("spell.check", &json!({})).unwrap()["count"], 0);
    }

    #[test]
    fn structured_bibliography_edit_updates_the_entry_in_place() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "\\documentclass{article}\n").unwrap();
        fs::write(
            root.path().join("references.bib"),
            "@article{smith2024,\n  author = {Smith, Ada},\n  title = {Old title},\n  year = {2024},\n  journal = {Old journal}\n}\n",
        )
        .unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let fields = json!({ "title": "New title", "year": "2025", "venue": "New journal" });
        session.execute("bib.update_entry", &json!({ "key": "smith2024", "fields": fields })).unwrap();
        let text = fs::read_to_string(root.path().join("references.bib")).unwrap();
        assert!(text.contains("title = {New title}"));
        assert!(text.contains("journal = {New journal}"));
        assert_eq!(session.bibliography().find("smith2024").unwrap().1.title(), Some("New title"));
    }

    #[test]
    fn adding_a_bibliography_entry_appends_and_refreshes_the_project_bib() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "\\documentclass{article}\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let entry = "@article{smith2024,\n  author = {Smith, Ada},\n  title = {A Test},\n  year = {2024}\n}\n";
        let value = session.execute("bib.add_entry", &json!({ "entry": entry, "key": "smith2024" })).unwrap();
        assert_eq!(value["relative"], "references.bib");
        assert!(fs::read_to_string(root.path().join("references.bib")).unwrap().contains("smith2024"));
        assert!(session.bibliography().citation_keys().contains(&"smith2024"));
        assert!(session.execute("bib.add_entry", &json!({ "entry": entry, "key": "smith2024" })).is_err());
    }

    #[test]
    fn spell_languages_lists_the_installed_dictionaries() {
        if std::process::Command::new("aspell").arg("--version").output().is_err() {
            return;
        }
        let mut session = Session::new();
        let value = session.execute("spell.languages", &json!({})).unwrap();
        assert!(value["languages"].as_array().is_some_and(|languages| !languages.is_empty()));
        assert!(value["default"].is_string() || value["default"].is_null());
    }

    #[test]
    fn spell_check_reports_a_misspelled_word_when_aspell_is_available() {
        if std::process::Command::new("aspell").arg("--version").output().is_err() {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "Hello wrld.\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let result = session.execute("spell.check", &json!({})).unwrap();
        let issues = result["issues"].as_array().unwrap();
        let issue = issues.iter().find(|issue| issue["word"] == "wrld" && issue["start"] == 6 && issue["end"] == 10).unwrap().clone();
        let path = session.active_document().unwrap().path.clone();
        session
            .execute(
                "editor.replace_range",
                &json!({
                    "path": path,
                    "start": issue["start"],
                    "end": issue["end"],
                    "original": issue["word"],
                    "replacement": "world",
                }),
            )
            .unwrap();
        assert_eq!(session.active_document().unwrap().text, "Hello world.\n");
    }

    #[test]
    fn find_and_replace_use_literal_unicode_ranges_and_do_not_rescan_replacements() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("main.typ");
        let source = "🦀 [ế] [Ế] [ế]";
        fs::write(&path, source).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let find = |session: &mut Session, cursor, backward| {
            session.execute("editor.find", &json!({"query": "[ế]", "cursor": cursor, "backward": backward})).unwrap()
        };
        assert_eq!(find(&mut session, 0, false), json!({"range": [2, 5], "count": 2}));
        assert_eq!(find(&mut session, 0, true)["range"], json!([10, 13]));
        assert_eq!(find(&mut session, 13, false)["range"], json!([2, 5]));
        assert!(session.execute("editor.replace_all", &json!({"query": "", "replacement": "x"})).is_err());
        assert!(session.execute("editor.replace", &json!({"query": "[ế]", "start": 6, "replacement": "x"})).is_err());
        assert!(!session.active_document().unwrap().dirty);
        assert_eq!(session.execute("editor.replace", &json!({"query": "[ế]", "start": 2, "replacement": ""})).unwrap()["cursor"], 2);
        let result = session.execute("editor.replace_all", &json!({"query": "[ế]", "replacement": "[ế][ế]"})).unwrap();
        assert_eq!(result["count"], 1);
        let doc = session.active_document().unwrap();
        assert!(doc.dirty);
        assert_eq!(doc.text, "🦀  [Ế] [ế][ế]");
        assert_eq!(fs::read_to_string(path).unwrap(), source);
    }

    #[test]
    fn project_search_prefers_unsaved_text_and_reports_matches_in_new_source_files() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.typ"), "é match match").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        fs::write(root.path().join("new.typ"), "intro\r\n🦀 match").unwrap();
        fs::write(root.path().join("broken.typ"), [0xff]).unwrap();
        fs::write(root.path().join("build.log"), "match").unwrap();
        session.active_document_mut().unwrap().text = "Việt match".into();
        session.mark_dirty(0);
        session.execute("project.search", &json!({"query": "match"})).unwrap();
        let job = session.search_job.as_ref().unwrap();
        let report = job.report.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(report.hits.len(), 2);
        assert_eq!(report.skipped, 1);
        assert_eq!((&*report.hits[0].file, report.hits[0].column), (Path::new("main.typ"), 6));
        let other = &report.hits[1];
        let result = session.execute("project.search.open", &json!({"file": other.file, "line": other.line, "column": other.column})).unwrap();
        assert_eq!(result["offset"], "intro\r\n🦀 ".chars().count());
        assert_eq!(session.active_document().unwrap().path.file_name().unwrap(), "new.typ");
        assert!(session.execute("project.search.open", &json!({"file": "../outside.typ", "line": 1, "column": 1})).is_err());
        session.execute("project.search", &json!({"query": "match"})).unwrap();
        session.execute("project.open", &json!({"path": root.path(), "discard": true})).unwrap();
        assert_eq!(session.execute("project.search.poll", &json!({})).unwrap(), json!({"running": false}));
    }

    #[test]
    fn explaining_a_problem_offers_a_bounded_rename_and_uses_the_live_buffer() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "\\sectoin{Intro}\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let mut diagnostic = Diagnostic::error("Undefined control sequence.");
        diagnostic.file = Some("main.tex".into());
        diagnostic.line = Some(1);
        diagnostic.context = Some("\\sectoin{Intro}".into());
        diagnostic.source = typesetcraft_log::Source::Latex;
        session.diagnostics = vec![diagnostic];

        let help = session.execute("diagnostic.explain", &json!({ "index": 0 })).unwrap();
        assert_eq!(help["suggestion"]["before"], "sectoin");
        assert_eq!(help["suggestion"]["after"], "section");
        assert_eq!(help["suggestion"]["start"], 1);
        session.execute("editor.replace", &json!({ "query": "sectoin", "start": 1, "replacement": "section" })).unwrap();
        assert_eq!(session.active_document().unwrap().text, "\\section{Intro}\n");
        assert!(session.active_document().unwrap().dirty);

        let help = session.execute("diagnostic.explain", &json!({ "index": 0 })).unwrap();
        assert!(help["suggestion"].is_null());
    }

    #[test]
    fn ai_preview_shows_the_bounded_request_and_no_absolute_path() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "\\sectoin{Intro}\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let mut diagnostic = Diagnostic::error("Undefined control sequence.");
        diagnostic.file = Some("main.tex".into());
        diagnostic.line = Some(1);
        diagnostic.context = Some("\\sectoin{Intro}".into());
        session.diagnostics = vec![diagnostic];
        let preview = session.execute("diagnostic.ai.preview", &json!({ "index": 0 })).unwrap();
        assert_eq!(preview["model"], "claude-opus-5-5");
        let content = preview["content"].as_str().unwrap();
        assert!(content.contains("File: main.tex"));
        assert!(content.contains("sectoin"));
        assert!(!content.contains(root.path().to_str().unwrap()));
        assert!(!content.contains("settings"));
    }

    #[test]
    fn rewrite_checks_protected_tokens_and_applies_only_an_unchanged_selection() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("main.tex");
        let original = "We use 3.5 kg in \\cite{smith}.\n";
        fs::write(&path, original).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let end = original.chars().count();
        let preview = session.execute("editor.rewrite.preview", &json!({ "start": 0, "end": end, "action": "grammar" })).unwrap();
        assert_eq!(preview["original"], original);
        let content = preview["content"].as_str().unwrap();
        assert!(content.contains("3.5"));
        assert!(content.contains("\\cite{smith}"));
        let good = "At 3.5 kg, we cite \\cite{smith}.\n";
        let check = session
            .execute("editor.rewrite.check", &json!({ "start": 0, "end": end, "original": original, "replacement": good, "action": "grammar" }))
            .unwrap();
        assert!(check["violations"].as_array().unwrap().is_empty());
        let bad = "At 3 kg, we cite \\cite{smith}.\n";
        let check = session
            .execute("editor.rewrite.check", &json!({ "start": 0, "end": end, "original": original, "replacement": bad, "action": "grammar" }))
            .unwrap();
        assert!(!check["violations"].as_array().unwrap().is_empty());
        assert!(
            session
                .execute("editor.rewrite.apply", &json!({ "path": path, "start": 0, "end": end, "original": original, "replacement": bad }))
                .is_err()
        );
        let applied = session
            .execute("editor.rewrite.apply", &json!({ "path": path, "start": 0, "end": end, "original": original, "replacement": good }))
            .unwrap();
        assert_eq!(session.active_document().unwrap().text, good);
        assert_eq!(applied["cursor"], good.chars().count());
        assert!(session.active_document().unwrap().dirty);
        assert!(
            session
                .execute("editor.replace_range", &json!({ "path": path, "start": 0, "end": end, "original": original, "replacement": good }))
                .is_err()
        );
    }

    #[test]
    fn ai_settings_switch_providers_and_refuse_insecure_remote_http() {
        let mut session = Session::new();
        let settings = session.execute("ai.settings", &json!({})).unwrap();
        assert_eq!(settings["providers"].as_array().unwrap().len(), 4);
        assert_eq!(settings["provider"], "anthropic");
        let local = session
            .execute("ai.configure", &json!({ "provider": "compatible", "model": "llama3.2", "baseUrl": "http://localhost:11434/v1" }))
            .unwrap();
        assert_eq!(local["provider"], "compatible");
        assert_eq!(local["baseUrl"], "http://localhost:11434/v1");
        assert!(
            session.execute("ai.configure", &json!({ "provider": "compatible", "model": "llama3.2", "baseUrl": "http://example.com/v1" })).is_err()
        );
        let openai = session.execute("ai.configure", &json!({ "provider": "openai", "model": "", "baseUrl": "" })).unwrap();
        assert_eq!(openai["model"], "gpt-5.2");
    }

    #[test]
    fn scanners_never_return_out_of_bounds_ranges_on_random_documents() {
        const TOKENS: [&str; 16] = [
            "\\section{",
            "\\subsection*{A \\textbf{b}",
            "}",
            "text ",
            "$x & y$ ",
            "% comment\n",
            "\\begin{tabular}{ll}\n",
            "\\end{tabular}\n",
            "a & b \\\\ ",
            "\\toprule ",
            "\\cite{one, two} ",
            "\\ref{fig:x} ",
            "\\includegraphics[width=2cm]{a_b.png} ",
            "the the ",
            "\\begin{equation} ",
            "\\end{equation} ",
        ];
        let mut seed = 0x2545f4914f6cdd1d_u64;
        for _ in 0..200 {
            let mut text = String::new();
            for _ in 0..80 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                text.push_str(TOKENS[(seed as usize) % TOKENS.len()]);
            }
            let len = text.len();
            for heading in headings::scan(&text) {
                assert!(heading.start <= heading.end && heading.end <= len, "{heading:?}");
                assert!(text.is_char_boundary(heading.start) && text.is_char_boundary(heading.end));
            }
            for table in tables::scan(&text) {
                assert!(table.start <= table.end && table.end <= len);
                for cell in table.cells {
                    assert!(cell.start <= cell.end && cell.end <= len);
                    assert!(text.is_char_boundary(cell.start) && text.is_char_boundary(cell.end));
                }
            }
            let _ = preflight::findings(&text);
            let _ = preflight::doubled_words(&text);
        }
    }

    #[test]
    fn structured_edits_keep_scanned_ranges_valid_across_many_titles() {
        let root = tempfile::tempdir().unwrap();
        let mut source = String::from("\\documentclass{article}\n");
        for index in 0..20 {
            source.push_str(&format!("\\section{{Start {index}}}\nText {index}\n"));
        }
        std::fs::write(root.path().join("main.tex"), &source).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let mut seed = 0x9e3779b97f4a7c15_u64;
        for round in 0..60 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let headings = session.execute("headings.list", &json!({})).unwrap()["headings"].as_array().unwrap().clone();
            let heading = &headings[(seed as usize) % headings.len()];
            let title = format!("Round {round} \\textbf{{{}}}", seed % 97);
            let (start, end) = (heading["start"].as_u64().unwrap(), heading["end"].as_u64().unwrap());
            let original = heading["title"].as_str().unwrap().to_owned();
            session.execute("headings.rename", &json!({"start":start, "end":end, "original":original, "title":title})).unwrap();
            let text = session.active_document().unwrap().text.clone();
            // Every heading still points at its own title after the edit shifted later bytes.
            for entry in session.execute("headings.list", &json!({})).unwrap()["headings"].as_array().unwrap() {
                let (start, end) = (entry["start"].as_u64().unwrap() as usize, entry["end"].as_u64().unwrap() as usize);
                assert_eq!(text.get(start..end), Some(entry["title"].as_str().unwrap()), "round {round}");
            }
        }
        assert_eq!(session.active_document().unwrap().text.matches("\\section{").count(), 20);
    }

    #[test]
    fn zip_import_writes_a_fresh_project_and_refuses_an_existing_folder() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        std::fs::create_dir_all(source.join("sections")).unwrap();
        std::fs::write(source.join("main.tex"), "main\n").unwrap();
        std::fs::write(source.join("sections/one.tex"), "one\n").unwrap();
        let zip = root.path().join("paper.zip");
        crate::archive::write_zip(
            &zip,
            &source,
            &[("main.tex".into(), source.join("main.tex")), ("sections/one.tex".into(), source.join("sections/one.tex"))],
        )
        .unwrap();
        let dest = root.path().join("imported");
        let mut session = Session::new();
        let value = session.execute("project.import_zip", &json!({"zip": zip, "dest": dest})).unwrap();
        assert_eq!(value["files"], 2);
        assert_eq!(std::fs::read_to_string(dest.join("sections/one.tex")).unwrap(), "one\n");
        assert!(session.execute("project.import_zip", &json!({"zip": zip, "dest": dest})).is_err());
    }

    #[test]
    fn table_cell_edit_changes_only_that_cell() {
        let root = tempfile::tempdir().unwrap();
        let source = "\\begin{tabular}{ll}\n\\toprule\nName & A \\& B \\\\\n$x & y$ & 50\\% \\\\\n\\bottomrule\n\\end{tabular}\n";
        std::fs::write(root.path().join("main.tex"), source).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let tables = session.execute("tables.cells", &json!({})).unwrap()["tables"].as_array().unwrap().clone();
        let cells = tables[0]["cells"].as_array().unwrap().clone();
        assert_eq!(cells.len(), 4);
        let cell = cells.iter().find(|cell| cell["text"] == "Name").unwrap();
        let (start, end) = (cell["start"].as_u64().unwrap(), cell["end"].as_u64().unwrap());
        session.execute("tables.set_cell", &json!({"start":start, "end":end, "original":"Name", "text":"Title \\textbf{x}"})).unwrap();
        let edited = session.active_document().unwrap().text.clone();
        assert_eq!(edited, source.replacen("Name", "Title \\textbf{x}", 1));
        assert!(edited.contains("A \\& B") && edited.contains("$x & y$"));
        assert!(session.execute("tables.set_cell", &json!({"start":start, "end":end, "original":"Name", "text":"X"})).is_err());
        assert!(session.execute("tables.set_cell", &json!({"start":start, "end":end, "original":"Title \\textbf{x}", "text":"a & b"})).is_err());
        session.execute("edit.undo_transaction", &json!({})).unwrap();
        assert_eq!(session.active_document().unwrap().text, source);
    }

    #[test]
    fn table_rows_insert_and_delete_with_one_undo() {
        let root = tempfile::tempdir().unwrap();
        let source = "\\begin{tabular}{ll}\n\\toprule\nName & A \\\\\n$x & y$ & 50\\% \\\\\n\\bottomrule\n\\end{tabular}\n";
        std::fs::write(root.path().join("main.tex"), source).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let cells = session.execute("tables.cells", &json!({})).unwrap()["tables"][0]["cells"].as_array().unwrap().clone();
        let start = cells.iter().find(|cell| cell["text"] == "Name").unwrap()["start"].as_u64().unwrap();
        session.execute("tables.insert_row", &json!({ "start": start })).unwrap();
        assert_eq!(session.active_document().unwrap().text, source.replacen("Name & A \\\\\n", "Name & A \\\\\n &  \\\\\n", 1));
        session.execute("edit.undo_transaction", &json!({})).unwrap();
        assert_eq!(session.active_document().unwrap().text, source);
        session.execute("tables.delete_row", &json!({ "start": start })).unwrap();
        assert_eq!(session.active_document().unwrap().text, source.replacen("Name & A \\\\\n", "", 1));
        session.execute("edit.undo_transaction", &json!({})).unwrap();
        assert_eq!(session.active_document().unwrap().text, source);
    }

    #[test]
    fn table_columns_insert_and_delete_with_one_undo() {
        let root = tempfile::tempdir().unwrap();
        let source = "\\begin{tabular}{ll}\nA & B \\\\\nC & D \\\\\n\\end{tabular}\n";
        std::fs::write(root.path().join("main.tex"), source).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let cells = session.execute("tables.cells", &json!({})).unwrap()["tables"][0]["cells"].as_array().unwrap().clone();
        let a = cells.iter().find(|cell| cell["text"] == "A").unwrap()["start"].as_u64().unwrap();
        let b = cells.iter().find(|cell| cell["text"] == "B").unwrap()["start"].as_u64().unwrap();
        session.execute("tables.insert_column", &json!({ "start": a })).unwrap();
        assert_eq!(session.active_document().unwrap().text, "\\begin{tabular}{lll}\nA &  & B \\\\\nC &  & D \\\\\n\\end{tabular}\n");
        session.execute("edit.undo_transaction", &json!({})).unwrap();
        assert_eq!(session.active_document().unwrap().text, source);
        session.execute("tables.delete_column", &json!({ "start": b })).unwrap();
        assert_eq!(session.active_document().unwrap().text, "\\begin{tabular}{l}\nA \\\\\nC \\\\\n\\end{tabular}\n");
        session.execute("edit.undo_transaction", &json!({})).unwrap();
        assert_eq!(session.active_document().unwrap().text, source);
    }

    #[test]
    fn table_column_edit_refuses_complex_specs_and_the_last_column() {
        let root = tempfile::tempdir().unwrap();
        let source = "\\begin{tabular}{|l|l|}\nA & B \\\\\n\\end{tabular}\n";
        std::fs::write(root.path().join("main.tex"), source).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let cells = session.execute("tables.cells", &json!({})).unwrap()["tables"][0]["cells"].as_array().unwrap().clone();
        let a = cells.iter().find(|cell| cell["text"] == "A").unwrap()["start"].as_u64().unwrap();
        assert!(session.execute("tables.insert_column", &json!({ "start": a })).is_err());
        assert!(session.execute("tables.delete_column", &json!({ "start": a })).is_err());
        assert_eq!(session.active_document().unwrap().text, source);

        let single = "\\begin{tabular}{l}\nA \\\\\n\\end{tabular}\n";
        std::fs::write(root.path().join("main.tex"), single).unwrap();
        session.open_project(root.path()).unwrap();
        let cells = session.execute("tables.cells", &json!({})).unwrap()["tables"][0]["cells"].as_array().unwrap().clone();
        let a = cells[0]["start"].as_u64().unwrap();
        assert!(session.execute("tables.delete_column", &json!({ "start": a })).is_err());
    }

    #[test]
    fn heading_rename_changes_only_the_title_bytes() {
        let root = tempfile::tempdir().unwrap();
        let source = "\\documentclass{article}\n\\section{One}\nText % \\section{Hidden}\n\\subsection{Two \\textbf{bold}}\n";
        std::fs::write(root.path().join("main.tex"), source).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let list = session.execute("headings.list", &json!({})).unwrap();
        let headings = list["headings"].as_array().unwrap().clone();
        assert_eq!(headings.len(), 2);
        let (start, end) = (headings[0]["start"].as_u64().unwrap(), headings[0]["end"].as_u64().unwrap());
        session.execute("headings.rename", &json!({"start":start, "end":end, "original":"One", "title":"Uno \\& only"})).unwrap();
        let renamed = session.active_document().unwrap().text.clone();
        assert_eq!(renamed, source.replacen("\\section{One}", "\\section{Uno \\& only}", 1));
        assert!(renamed.contains("\\subsection{Two \\textbf{bold}}"));
        assert!(session.execute("headings.rename", &json!({"start":start, "end":end, "original":"One", "title":"Stale"})).is_err());
        assert!(session.execute("headings.rename", &json!({"start":start, "end":end, "original":"Uno \\& only", "title":"{"})).is_err());
        session.execute("edit.undo_transaction", &json!({})).unwrap();
        assert_eq!(session.active_document().unwrap().text, source);
    }

    #[test]
    fn project_replace_previews_and_applies_literal_text_in_open_buffers() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("main.tex"), "TODO one TODO two\n").unwrap();
        std::fs::write(root.path().join("section.tex"), "TODO three\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.open_file(root.path().join("section.tex")).unwrap();
        let preview = session.execute("project.replace_preview", &json!({"query":"TODO","replacement":"DONE"})).unwrap();
        assert_eq!(preview["total"], 3);
        assert_eq!(preview["files"].as_array().unwrap().len(), 2);
        assert!(session.active_document().unwrap().text.contains("TODO three"));
        session.execute("project.replace_apply", &json!({"query":"TODO","replacement":"DONE"})).unwrap();
        assert_eq!(session.active_document().unwrap().text, "DONE three\n");
        assert_eq!(std::fs::read_to_string(root.path().join("section.tex")).unwrap(), "TODO three\n");
        session.execute("edit.undo_transaction", &json!({})).unwrap();
        assert_eq!(session.active_document().unwrap().text, "TODO three\n");
    }

    #[test]
    fn project_replace_supports_regex_with_captured_groups() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("main.tex"), "sec 12 and sec 7\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let preview = session.execute("project.replace_preview", &json!({"query":"sec (\\d+)","replacement":"section $1","regex":true})).unwrap();
        assert_eq!(preview["total"], 2);
        assert!(session.active_document().unwrap().text.contains("sec 12"));
        session.execute("project.replace_apply", &json!({"query":"sec (\\d+)","replacement":"section $1","regex":true})).unwrap();
        assert_eq!(session.active_document().unwrap().text, "section 12 and section 7\n");
        assert!(session.execute("project.replace_preview", &json!({"query":"(","replacement":"x","regex":true})).is_err());
        session.execute("edit.undo_transaction", &json!({})).unwrap();
        assert_eq!(session.active_document().unwrap().text, "sec 12 and sec 7\n");
    }

    #[test]
    fn bib_usage_counts_citations_in_open_buffers() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("main.tex"),
            "\\documentclass{article}\n\\begin{document}\n\\cite{a, b} and \\citep[p.~1]{a}\n% \\cite{ignored}\n\\end{document}\n",
        )
        .unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let counts = session.execute("bib.usage", &json!({})).unwrap()["counts"].clone();
        assert_eq!(counts["a"], 2);
        assert_eq!(counts["b"], 1);
        assert!(counts.get("ignored").is_none());
    }

    #[test]
    fn citation_key_rename_previews_then_applies_to_open_files_only() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("main.tex"), "\\documentclass{article}\\begin{document}\\cite{old}\\end{document}\n").unwrap();
        std::fs::write(root.path().join("extra.tex"), "\\cite{old}\n").unwrap();
        std::fs::write(root.path().join("refs.bib"), "@article{old,\n title = {Old}\n}\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let preview = session.execute("bib.rename.preview", &json!({"from":"old","to":"newkey"})).unwrap();
        assert_eq!(preview["total"], 1);
        assert_eq!(preview["files"][0]["file"], "main.tex");
        assert!(session.active_document().unwrap().text.contains("\\cite{old}"));
        assert!(session.execute("bib.rename.apply", &json!({"from":"old","to":"newkey"})).is_ok());
        assert!(session.active_document().unwrap().text.contains("\\cite{newkey}"));
        assert!(session.active_document().unwrap().dirty);
        assert!(std::fs::read_to_string(root.path().join("main.tex")).unwrap().contains("\\cite{old}"));
        assert!(std::fs::read_to_string(root.path().join("extra.tex")).unwrap().contains("\\cite{old}"));
        assert!(session.execute("bib.rename.apply", &json!({"from":"old","to":"newkey"})).is_err());
        assert!(session.execute("bib.rename.preview", &json!({"from":"newkey","to":"old"})).is_err());
        // One step of undo puts the previous key back; a later edit makes that undo stale.
        assert_eq!(session.execute("edit.undo_transaction", &json!({})).unwrap()["restored"], 1);
        assert!(session.active_document().unwrap().text.contains("\\cite{old}"));
        assert!(session.execute("edit.undo_transaction", &json!({})).is_err());
        assert!(session.execute("bib.rename.apply", &json!({"from":"old","to":"newkey"})).is_ok());
        session.execute("file.insert", &json!({"text":"later "})).unwrap();
        assert!(session.execute("edit.undo_transaction", &json!({})).is_err());
    }

    #[test]
    fn semantic_hover_reads_live_citation_and_label_indexes() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("main.tex"), "\\cite{known} \\ref{fig:x} \\ref{fig:missing} text\n").unwrap();
        std::fs::write(root.path().join("refs.bib"), "@article{known,\n  title = {Known paper},\n  author = {Doe, J.},\n  year = {2024}\n}\n")
            .unwrap();
        std::fs::write(root.path().join("other.tex"), "\\label{fig:x}\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let text = session.active_document().unwrap().text.clone();
        let cite = text.find("known").unwrap();
        let hover = session.execute("semantic.hover", &json!({"offset": cite})).unwrap();
        assert_eq!(hover["revision"], session.revision());
        assert_eq!(hover["result"]["title"], "Known paper");
        assert_eq!(hover["result"]["author"], "Doe, J.");
        assert_eq!(hover["result"]["year"], "2024");
        let label = text.find("fig:x").unwrap();
        let reference = session.execute("semantic.definition", &json!({"offset": label})).unwrap();
        assert_eq!(reference["result"]["defined"], true);
        let missing = text.find("fig:missing").unwrap();
        let reference = session.execute("semantic.hover", &json!({"offset": missing})).unwrap();
        assert_eq!(reference["result"]["defined"], false);
        assert!(session.execute("semantic.hover", &json!({"offset": text.len()})).unwrap()["result"].is_null());
    }

    #[test]
    fn retex_symbols_feed_completion_and_hover_fallbacks() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "\\zzz\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.retex_symbols = Some(json!({
            "files": [],
            "commands": [{ "name": "zzz", "kind": "macro", "arguments": "m", "meaning": "a build-only macro", "file": null, "line": null }],
            "environments": [], "labels": [], "citations": [], "bibliography": [], "places": [],
        }));
        let suggestions = session.execute("editor.completions", &json!({ "cursor": 3 })).unwrap()["suggestions"].clone();
        assert!(suggestions.as_array().unwrap().iter().any(|value| value == "zzz"), "{suggestions}");
        let hover = session.execute("semantic.hover", &json!({ "offset": 1 })).unwrap();
        assert_eq!(hover["result"]["kind"], "markdown");
        assert!(hover["result"]["markdown"].as_str().unwrap().contains("zzz"), "{hover}");
    }

    #[test]
    fn retex_rejects_typst_projects_instead_of_falling_back() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.typ"), "#set text(size: 11pt)\nHello\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let error = session.start_build_with(true, Backend::Retex).unwrap_err();
        assert!(matches!(&error, EngineError::Io(message) if message.contains("LaTeX only")), "{error}");
    }

    #[test]
    fn preflight_reports_unresolved_names_and_missing_figures_only_once() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("main.tex"),
            "\\documentclass{article}\n\\begin{document}\n\\cite{known,missing}\n\\ref{fig:known}\\ref{fig:missing}\n% \\cite{commented}\n\\includegraphics[width=3cm]{figs/none.png}\nThe the result.\n\\end{document}\n",
        )
        .unwrap();
        std::fs::write(root.path().join("refs.bib"), "@article{known,\n title = {Known}\n}\n").unwrap();
        std::fs::write(root.path().join("sections.tex"), "\\label{fig:known}\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let issues = session.execute("project.preflight", &json!({})).unwrap()["issues"].as_array().unwrap().clone();
        let kinds: Vec<(&str, &str)> = issues.iter().map(|issue| (issue["kind"].as_str().unwrap(), issue["key"].as_str().unwrap())).collect();
        assert_eq!(kinds, vec![("citation", "missing"), ("reference", "fig:missing"), ("image", "figs/none.png"), ("writing", "the")]);
        assert!(issues.iter().all(|issue| matches!(issue["line"].as_u64(), Some(3 | 4 | 6 | 7))));
    }

    #[test]
    fn unsaved_bibliography_buffer_feeds_citation_completion() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\cite{new}\n\\end{document}\n").unwrap();
        let bib = root.path().join("references.bib");
        fs::write(&bib, "@article{old,\n  title = {Old}\n}\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.open_file(&bib).unwrap();
        session.execute("file.insert", &json!({"text":"@article{newkey,\n  title = {New}\n}\n"})).unwrap();
        assert!(session.active_document().unwrap().dirty);
        assert!(!fs::read_to_string(&bib).unwrap().contains("newkey"));
        session.open_file(root.path().join("main.tex")).unwrap();
        let text = session.active_document().unwrap().text.clone();
        let cursor = text.find("\\cite{new").unwrap() + "\\cite{new".chars().count();
        assert!(session.completions(cursor).iter().any(|value| value == "newkey"));
        assert!(session.live_bibliography().entries().any(|(_, entry)| entry.key == "newkey"));
    }

    #[test]
    fn citation_and_label_completion_use_project_data() {
        let root = tempfile::tempdir().unwrap();
        let main = root.path().join("main.tex");
        fs::write(&main, "\\documentclass{article}\n\\begin{document}\n\\cite{smi}\n\\ref{fig}\n\\end{document}\n").unwrap();
        fs::write(root.path().join("references.bib"), "@article{smith2020,\n  title = {A paper},\n  author = {Smith, A.},\n  year = {2020}\n}\n")
            .unwrap();
        fs::create_dir(root.path().join("sections")).unwrap();
        fs::write(root.path().join("sections/other.tex"), "\\section{One}\n\\label{fig:one}\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let text = session.active_document().unwrap().text.clone();
        let cite = text.find("\\cite{smi}").unwrap() + "\\cite{smi".chars().count();
        assert!(session.completions(cite).iter().any(|value| value == "smith2020"));
        session.execute("editor.complete", &json!({ "cursor": cite, "name": "smith2020" })).unwrap();
        assert!(session.active_document().unwrap().text.contains("\\cite{smith2020}"));
        let text = session.active_document().unwrap().text.clone();
        let reference = text.find("\\ref{fig").unwrap() + "\\ref{fig".chars().count();
        assert!(session.completions(reference).iter().any(|value| value == "fig:one"));
        session.execute("editor.complete", &json!({ "cursor": reference, "name": "fig:one" })).unwrap();
        assert!(session.active_document().unwrap().text.contains("\\ref{fig:one}"));

        let typst = tempfile::tempdir().unwrap();
        fs::write(typst.path().join("main.typ"), "@smi\n").unwrap();
        fs::write(typst.path().join("references.bib"), "@article{smith2020, title = {A paper}, year = {2020}}\n").unwrap();
        let mut session = Session::new();
        session.open_project(typst.path()).unwrap();
        let cursor = "@smi".chars().count();
        assert!(session.completions(cursor).iter().any(|value| value == "smith2020"));
        session.execute("editor.complete", &json!({ "cursor": cursor, "name": "smith2020" })).unwrap();
        assert_eq!(session.active_document().unwrap().text, "@smith2020\n");
    }

    #[test]
    fn definitions_and_stats_work_across_files() {
        let root = tempfile::tempdir().unwrap();
        let main = root.path().join("main.tex");
        let source =
            "\\documentclass{article}\n\\begin{document}\n\\cite{smith2020}\n\\ref{fig:one}\n\\input{sections/other}\n\\end{document}\nTwo words.\n";
        fs::write(&main, source).unwrap();
        fs::create_dir(root.path().join("sections")).unwrap();
        fs::write(root.path().join("sections/other.tex"), "\\section{One}\n\\label{fig:one}\n").unwrap();
        fs::write(root.path().join("references.bib"), "@article{smith2020, title = {A paper}, year = {2020}}\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let text = session.active_document().unwrap().text.clone();
        let cite = text.find("smith2020").unwrap() + 2;
        let found = session.execute("editor.definition", &json!({ "cursor": cite })).unwrap();
        assert!(found["path"].as_str().unwrap().ends_with("references.bib"));
        assert_eq!(found["line"], 1);
        let reference = text.find("fig:one").unwrap() + 1;
        let found = session.execute("editor.definition", &json!({ "cursor": reference })).unwrap();
        assert!(Path::new(found["path"].as_str().unwrap()).ends_with(Path::new("sections").join("other.tex")));
        assert_eq!(found["line"], 2);
        let input = text.find("sections/other").unwrap() + 2;
        let found = session.execute("editor.definition", &json!({ "cursor": input })).unwrap();
        assert!(Path::new(found["path"].as_str().unwrap()).ends_with(Path::new("sections").join("other.tex")));
        let stats = session.execute("document.stats", &json!({})).unwrap();
        assert!(stats["words"].as_u64().unwrap() >= 2);
        assert!(stats["charactersNoSpaces"].as_u64().unwrap() > 0);
    }

    #[test]
    fn autosave_writes_dirty_buffers_and_marks_them_saved() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "start\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.execute("file.insert", &json!({ "text": "new " })).unwrap();
        assert!(session.active_document().unwrap().dirty);
        assert_eq!(session.autosave().unwrap(), 1);
        assert!(!session.active_document().unwrap().dirty);
        assert_eq!(fs::read_to_string(root.path().join("main.tex")).unwrap(), "new start\n");
    }

    #[test]
    fn committed_mutations_keep_known_state_when_concurrent_scan_fails() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let revision = session.revision();
        let deep = root.path().join("d/".repeat(13));
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("external.txt"), "").unwrap();
        let path = root.path().canonicalize().unwrap().join("created.tex");
        // Simulate another writer replacing the committed path before refresh.
        fs::write(&path, "replacement owned by another writer").unwrap();
        assert!(session.finish_file_mutation(None, Some(&path)).is_some());
        assert_eq!(fs::read_to_string(&path).unwrap(), "replacement owned by another writer");
        assert!(session.project().unwrap().files().iter().any(|file| file.path == path));
        assert!(session.revision() > revision);
        let renamed = path.with_file_name("renamed.tex");
        fs::rename(&path, &renamed).unwrap();
        assert!(session.finish_file_mutation(Some(&path), Some(&renamed)).is_some());
        assert!(session.project().unwrap().files().iter().any(|file| file.path == renamed));
        fs::remove_file(&renamed).unwrap();
        assert!(session.finish_file_mutation(Some(&renamed), None).is_some());
        assert!(session.project().unwrap().files().iter().all(|file| file.path != renamed));
    }

    #[test]
    fn invalid_main_extension_and_destination_conflict_do_not_move_source() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        fs::write(root.path().join("existing.tex"), "keep").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        assert!(session.rename_file("main.tex", "main.txt").is_err());
        assert!(session.rename_file("main.tex", "existing.tex").is_err());
        assert_eq!(fs::read_to_string(root.path().join("main.tex")).unwrap(), "main");
        assert_eq!(fs::read_to_string(root.path().join("existing.tex")).unwrap(), "keep");
        assert!(!root.path().join("main.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn rename_via_internal_alias_keeps_canonical_document_identity() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        fs::write(root.path().join("section.tex"), "section").unwrap();
        fs::create_dir(root.path().join("real")).unwrap();
        std::os::unix::fs::symlink(root.path().join("real"), root.path().join("alias")).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.open_file(root.path().join("section.tex")).unwrap();
        session.rename_file("section.tex", "alias/section.tex").unwrap();
        session.open_file(root.path().join("real/section.tex")).unwrap();
        assert_eq!(session.documents().len(), 2);
        assert_eq!(session.active_document().unwrap().path, root.path().join("real/section.tex").canonicalize().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn alias_to_depth_limit_cannot_create_or_import_deeper_sources() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        let deep = root.path().join("d/".repeat(12));
        fs::create_dir_all(&deep).unwrap();
        std::os::unix::fs::symlink(&deep, root.path().join("alias")).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        assert!(session.create_file("alias/child/new.tex", "new").is_err());
        assert!(session.import_file(&root.path().join("main.tex"), Some("alias/child/import.tex")).is_err());
        assert!(!deep.join("child").exists());
        assert!(Project::open(root.path()).is_ok());
    }

    #[test]
    fn renaming_dirty_document_checkpoints_draft_under_new_path() {
        let root = tempfile::tempdir().unwrap();
        let recovery = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        fs::write(root.path().join("section.tex"), "disk").unwrap();
        let mut session = Session::with_recovery(recovery.path().to_path_buf());
        session.open_project(root.path()).unwrap();
        session.open_file(root.path().join("section.tex")).unwrap();
        session.execute("file.insert", &json!({"text": "unsaved"})).unwrap();
        session.checkpoint_recovery().unwrap();
        session.rename_file("section.tex", "renamed.tex").unwrap();
        drop(session);
        let mut reopened = Session::with_recovery(recovery.path().to_path_buf());
        reopened.open_project(root.path()).unwrap();
        assert!(reopened.has_pending_draft(&root.path().join("renamed.tex").canonicalize().unwrap()));
        assert!(!reopened.has_pending_draft(&root.path().join("section.tex")));
    }

    #[test]
    fn bib_file_mutations_refresh_loaded_keys_and_paths() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.create_file("refs.bib", "@misc{fresh, title={New}}\n").unwrap();
        assert_eq!(session.bibliography.entry_count(), 1);
        session.rename_file("refs.bib", "renamed.bib").unwrap();
        assert!(session.bibliography.files.iter().all(|file| file.path.ends_with("renamed.bib")));
        session.delete_file("renamed.bib").unwrap();
        assert_eq!(session.bibliography.entry_count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn windows_noclobber_rename_preserves_both_files_on_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from.tex");
        let to = dir.path().join("to.tex");
        fs::write(&from, "source").unwrap();
        fs::write(&to, "destination").unwrap();
        let mut permissions = fs::metadata(&from).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&from, permissions).unwrap();
        use std::os::windows::fs::MetadataExt;
        let attributes = fs::metadata(&from).unwrap().file_attributes();
        assert!(rename_noclobber_windows(&from, &to).is_err());
        assert_eq!(fs::metadata(&from).unwrap().file_attributes(), attributes);
        assert_eq!(fs::read_to_string(&from).unwrap(), "source");
        assert_eq!(fs::read_to_string(&to).unwrap(), "destination");
        fs::remove_file(&to).unwrap();
        rename_noclobber_windows(&from, &to).unwrap();
        assert!(!from.exists());
        assert_eq!(fs::read_to_string(&to).unwrap(), "source");
        assert_eq!(fs::metadata(&to).unwrap().file_attributes(), attributes);
        let mut permissions = fs::metadata(&to).unwrap().permissions();
        permissions.set_readonly(false);
        fs::set_permissions(&to, permissions).unwrap();
    }

    #[test]
    fn pending_destination_draft_blocks_rename_and_delete_clears_checkpoint() {
        let root = tempfile::tempdir().unwrap();
        let recovery = tempfile::tempdir().unwrap();
        for name in ["main.tex", "a.tex", "b.tex"] {
            fs::write(root.path().join(name), "disk").unwrap();
        }
        {
            let mut session = Session::with_recovery(recovery.path().to_path_buf());
            session.open_project(root.path()).unwrap();
            for name in ["a.tex", "b.tex"] {
                session.open_file(root.path().join(name)).unwrap();
                session.execute("file.insert", &json!({"text": "draft"})).unwrap();
            }
            session.checkpoint_recovery().unwrap();
        }
        fs::remove_file(root.path().join("b.tex")).unwrap();
        let mut session = Session::with_recovery(recovery.path().to_path_buf());
        session.open_project(root.path()).unwrap();
        assert_eq!(session.pending_recovery_count(), 2);
        assert!(session.rename_file("a.tex", "b.tex").is_err());
        assert!(root.path().join("a.tex").exists());
        assert!(!root.path().join("b.tex").exists());
        session.delete_file("a.tex").unwrap();
        drop(session);
        let mut reopened = Session::with_recovery(recovery.path().to_path_buf());
        reopened.open_project(root.path()).unwrap();
        assert_eq!(reopened.pending_recovery_count(), 1);
        assert!(!reopened.has_pending_draft(&root.path().join("a.tex")));
    }

    #[test]
    fn deleting_dirty_document_removes_persisted_recovery_draft() {
        let root = tempfile::tempdir().unwrap();
        let recovery = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        fs::write(root.path().join("section.tex"), "disk").unwrap();
        let mut session = Session::with_recovery(recovery.path().to_path_buf());
        session.open_project(root.path()).unwrap();
        session.open_file(root.path().join("section.tex")).unwrap();
        session.execute("file.insert", &json!({"text": "draft"})).unwrap();
        session.checkpoint_recovery().unwrap();
        session.delete_file("section.tex").unwrap();
        drop(session);
        let mut reopened = Session::with_recovery(recovery.path().to_path_buf());
        reopened.open_project(root.path()).unwrap();
        assert_eq!(reopened.pending_recovery_count(), 0);
    }

    #[test]
    fn rename_rejects_restored_missing_destination_document_before_mutation() {
        let root = tempfile::tempdir().unwrap();
        let recovery = tempfile::tempdir().unwrap();
        for name in ["main.tex", "a.tex", "b.tex"] {
            fs::write(root.path().join(name), "disk").unwrap();
        }
        {
            let mut session = Session::with_recovery(recovery.path().to_path_buf());
            session.open_project(root.path()).unwrap();
            session.open_file(root.path().join("b.tex")).unwrap();
            session.execute("file.insert", &json!({"text": "draft"})).unwrap();
            session.checkpoint_recovery().unwrap();
        }
        fs::remove_file(root.path().join("b.tex")).unwrap();
        let mut session = Session::with_recovery(recovery.path().to_path_buf());
        session.open_project(root.path()).unwrap();
        session.restore_drafts().unwrap();
        assert_eq!(session.pending_recovery_count(), 0);
        let revision = session.revision();
        assert!(session.rename_file("a.tex", "b.tex").is_err());
        assert!(root.path().join("a.tex").exists());
        assert!(!root.path().join("b.tex").exists());
        assert_eq!(session.revision(), revision);
        assert!(session.documents().iter().any(|doc| doc.path.ends_with("b.tex") && doc.dirty));
    }

    #[test]
    fn configured_main_cannot_be_renamed_without_updating_config() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        let config = "main = 'main.tex'\n";
        fs::write(root.path().join("typesetcraft.toml"), config).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        assert!(session.rename_file("main.tex", "paper.tex").unwrap_err().to_string().contains("typesetcraft.toml"));
        assert_eq!(fs::read_to_string(root.path().join("typesetcraft.toml")).unwrap(), config);
        assert!(root.path().join("main.tex").exists());
        assert!(!root.path().join("paper.tex").exists());
        assert!(Project::open(root.path()).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn windows_rename_accepts_native_unpaired_surrogate_paths() {
        use std::{ffi::OsString, os::windows::ffi::OsStringExt};
        let root = tempfile::tempdir().unwrap();
        let native = root.path().join(OsString::from_wide(&[b'd' as u16, 0xD800]));
        fs::create_dir(&native).unwrap();
        let source = native.join("section.tex");
        let target = native.join("renamed.tex");
        assert!(source.to_str().is_none());
        fs::write(&source, "source").unwrap();
        rename_noclobber_windows(&source, &target).unwrap();
        assert!(!source.exists());
        assert_eq!(fs::read_to_string(target).unwrap(), "source");
    }

    #[test]
    fn configured_main_is_protected_when_session_uses_alternate_main() {
        let root = tempfile::tempdir().unwrap();
        for name in ["main.tex", "alternate.tex"] {
            fs::write(root.path().join(name), "source").unwrap();
        }
        let config = "main = 'main.tex'\n";
        fs::write(root.path().join("typesetcraft.toml"), config).unwrap();
        let mut session = Session::new();
        session.open_project_with_main(root.path(), Some(Path::new("alternate.tex")), false).unwrap();
        assert_eq!(session.project().unwrap().main_relative(), "alternate.tex");
        let revision = session.revision();
        assert!(session.rename_file("main.tex", "paper.tex").unwrap_err().to_string().contains("typesetcraft.toml"));
        assert!(root.path().join("main.tex").exists());
        assert!(!root.path().join("paper.tex").exists());
        assert_eq!(session.revision(), revision);
        assert_eq!(fs::read_to_string(root.path().join("typesetcraft.toml")).unwrap(), config);
        assert!(Project::open(root.path()).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn windows_missing_recovery_paths_reserve_case_variants() {
        let root = tempfile::tempdir().unwrap();
        let lower = root.path().join("b.tex");
        let upper = root.path().join("B.tex");
        assert!(rename_paths_conflict(&lower, &upper));
        assert!(!rename_paths_conflict(&lower, &root.path().join("different.tex")));
        fs::write(root.path().join("main.tex"), "main").unwrap();
        fs::write(root.path().join("a.tex"), "source").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.documents.push(Document { path: lower, relative: "b.tex".into(), original: "".into(), text: "restored".into(), dirty: true });
        assert!(session.rename_file("a.tex", "B.tex").is_err());
        assert_eq!(fs::read_to_string(root.path().join("a.tex")).unwrap(), "source");
        assert!(!upper.exists());
    }

    #[test]
    fn live_config_change_releases_old_path_and_protects_new_main_from_rename_and_delete() {
        let root = tempfile::tempdir().unwrap();
        for name in ["main.tex", "alternate.tex", "session.tex"] {
            fs::write(root.path().join(name), "source").unwrap();
        }
        let config = root.path().join("typesetcraft.toml");
        fs::write(&config, "main = 'main.tex'\n").unwrap();
        let mut session = Session::new();
        session.open_project_with_main(root.path(), Some(Path::new("session.tex")), false).unwrap();
        fs::write(&config, "main = 'alternate.tex'\n").unwrap();
        assert!(session.rename_file("alternate.tex", "moved.tex").is_err());
        assert!(session.delete_file("alternate.tex").is_err());
        assert!(root.path().join("alternate.tex").exists());
        session.rename_file("main.tex", "paper.tex").unwrap();
        assert!(root.path().join("paper.tex").exists());
        assert_eq!(Project::open(root.path()).unwrap().main_relative(), "alternate.tex");
    }

    #[test]
    fn configured_main_delete_is_blocked_with_explicit_alternate_session() {
        let root = tempfile::tempdir().unwrap();
        for name in ["main.tex", "alternate.tex"] {
            fs::write(root.path().join(name), "source").unwrap();
        }
        fs::write(root.path().join("typesetcraft.toml"), "main = 'main.tex'\n").unwrap();
        let mut session = Session::new();
        session.open_project_with_main(root.path(), Some(Path::new("alternate.tex")), false).unwrap();
        assert!(session.delete_file("main.tex").is_err());
        assert!(root.path().join("main.tex").exists());
        assert!(Project::open(root.path()).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn windows_conflicts_do_not_reserve_unrelated_unicode_or_new_directories() {
        let root = tempfile::tempdir().unwrap();
        assert!(!rename_paths_conflict(&root.path().join("main.tex"), &root.path().join("résumé.tex")));
        assert!(!rename_paths_conflict(&root.path().join("main.tex"), &root.path().join("new/main.tex")));
        assert!(rename_paths_conflict(&root.path().join("résumé.tex"), &root.path().join("RÉSUMÉ.tex")));
        for name in ["main.tex", "section.tex"] {
            fs::write(root.path().join(name), "source").unwrap();
        }
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.rename_file("section.tex", "résumé.tex").unwrap();
        session.rename_file("résumé.tex", "new/main.tex").unwrap();
        assert!(root.path().join("new/main.tex").exists());
        assert!(root.path().join("main.tex").exists());
    }

    #[test]
    fn main_rename_reloads_live_build_configuration_after_commit() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        fs::write(root.path().join("typesetcraft.toml"), "engine = 'xelatex'\n").unwrap();
        session.rename_file("main.tex", "paper.tex").unwrap();
        let project = session.project().unwrap();
        assert_eq!(project.main_relative(), "paper.tex");
        assert_eq!(project.config().engine(), Some(typesetcraft_project::Engine::XeLatex));
    }

    #[test]
    fn failed_config_reload_keeps_committed_main_path_and_returns_warning() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let old = root.path().canonicalize().unwrap().join("main.tex");
        let new = old.with_file_name("paper.tex");
        fs::rename(&old, &new).unwrap();
        fs::write(root.path().join("typesetcraft.toml"), "[broken").unwrap();
        let revision = session.revision();
        assert!(session.finish_file_mutation(Some(&old), Some(&new)).is_some());
        assert_eq!(session.project().unwrap().main(), new);
        assert!(new.exists());
        assert!(session.revision() > revision);
    }

    #[cfg(windows)]
    #[test]
    fn windows_ordinal_comparison_does_not_expand_sharp_s() {
        let root = tempfile::tempdir().unwrap();
        assert!(!rename_paths_conflict(&root.path().join("straße.tex"), &root.path().join("strasse.tex")));
        assert!(rename_paths_conflict(&root.path().join("résumé.tex"), &root.path().join("RÉSUMÉ.tex")));
        fs::write(root.path().join("main.tex"), "main").unwrap();
        fs::write(root.path().join("a.tex"), "source").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.documents.push(Document {
            path: root.path().join("straße.tex"),
            relative: "straße.tex".into(),
            original: "".into(),
            text: "draft".into(),
            dirty: true,
        });
        session.rename_file("a.tex", "strasse.tex").unwrap();
        assert!(root.path().join("strasse.tex").exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_missing_reservations_follow_volume_case_rules() {
        let root = tempfile::tempdir().unwrap();
        let lower = root.path().join("b.tex");
        let upper = root.path().join("B.tex");
        fs::write(&lower, "probe").unwrap();
        let case_insensitive = upper.exists();
        fs::remove_file(&lower).unwrap();
        assert_eq!(macos_paths_conflict(&lower, &upper).unwrap(), case_insensitive);
        assert!(!macos_paths_conflict(&lower, &root.path().join("other.tex")).unwrap());
        assert!(!macos_paths_conflict(&lower, &root.path().join("new/b.tex")).unwrap());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
        for pending in [true, false] {
            fs::write(root.path().join("main.tex"), "main").unwrap();
            fs::write(root.path().join("a.tex"), "source").unwrap();
            let recovery = tempfile::tempdir().unwrap();
            let mut session = Session::with_recovery(recovery.path().to_path_buf());
            session.open_project(root.path()).unwrap();
            let canonical_root = session.project().unwrap().root().to_path_buf();
            if pending {
                session.recovery.as_mut().unwrap().pending.push(Draft { path: "b.tex".into(), original: "".into(), text: "draft".into() });
            } else {
                session.documents.push(Document {
                    path: canonical_root.join("b.tex"),
                    relative: "b.tex".into(),
                    original: "".into(),
                    text: "draft".into(),
                    dirty: true,
                });
            }
            let result = session.rename_file("a.tex", "B.tex");
            assert_eq!(result.is_err(), case_insensitive);
            if case_insensitive {
                assert_eq!(fs::read_to_string(root.path().join("a.tex")).unwrap(), "source");
                assert!(!upper.exists());
            } else {
                fs::remove_file(&upper).unwrap();
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_reservation_probe_uses_writable_destination_below_readonly_root() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let chapters = root.path().join("chapters");
        fs::create_dir(&chapters).unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        fs::write(chapters.join("section.tex"), "section").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let permissions = fs::metadata(root.path()).unwrap().permissions();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let comparison = macos_paths_conflict(&root.path().join("main.tex"), &chapters.join("renamed.tex"));
        let rename = session.rename_file("chapters/section.tex", "chapters/renamed.tex");
        fs::set_permissions(root.path(), permissions).unwrap();
        assert!(!comparison.unwrap());
        rename.unwrap();
        assert!(chapters.join("renamed.tex").is_file());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_pending_draft_parent_alias_reserves_canonical_destination() {
        let root = tempfile::tempdir().unwrap();
        let recovery = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("real")).unwrap();
        fs::write(root.path().join("main.tex"), "main").unwrap();
        fs::write(root.path().join("a.tex"), "source").unwrap();
        std::os::unix::fs::symlink(root.path().join("real"), root.path().join("old")).unwrap();
        assert!(macos_paths_conflict(&root.path().join("old/b.tex"), &root.path().join("real/b.tex")).unwrap());
        let mut session = Session::with_recovery(recovery.path().to_path_buf());
        session.open_project(root.path()).unwrap();
        session.recovery.as_mut().unwrap().pending.push(Draft { path: "old/b.tex".into(), original: "".into(), text: "draft".into() });
        assert!(session.rename_file("a.tex", "real/b.tex").is_err());
        assert_eq!(fs::read_to_string(root.path().join("a.tex")).unwrap(), "source");
        assert!(!root.path().join("real/b.tex").exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_probe_near_path_limit_uses_only_component_relative_operations() {
        use std::os::unix::ffi::OsStrExt;
        let root = tempfile::tempdir().unwrap();
        let mut anchor = root.path().canonicalize().unwrap();
        let mut index = 0;
        while anchor.as_os_str().as_bytes().len() < 840 {
            anchor.push(format!("{index:04}{}", "d".repeat(45)));
            fs::create_dir(&anchor).unwrap();
            index += 1;
        }
        let destination = anchor.join("x".repeat(100));
        fs::create_dir(&destination).unwrap();
        let source = anchor.join("main.tex");
        fs::write(&source, "main").unwrap();
        let target = destination.join("renamed.tex");
        assert!(target.as_os_str().as_bytes().len() < 1024);
        // Replaying the suffix under the probe using absolute paths exceeded PATH_MAX.
        assert!(!macos_paths_conflict(&source, &target).unwrap());
        let lower = destination.join("reserved.tex");
        fs::write(&lower, "case probe").unwrap();
        let upper = destination.join("RESERVED.tex");
        let insensitive = upper.exists();
        fs::remove_file(&lower).unwrap();
        assert_eq!(macos_paths_conflict(&lower, &upper).unwrap(), insensitive);
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&anchor).unwrap().count(), 2);
    }

    #[test]
    fn project_file_operations_stay_inside_the_project() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "start\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let created = session.execute("project.file.create", &json!({ "path": "sections/new.tex", "text": "new" })).unwrap();
        let path = PathBuf::from(created["path"].as_str().unwrap());
        assert!(path.is_file());
        assert!(session.project().unwrap().files().iter().any(|file| file.relative == "sections/new.tex"));
        session.open_file(&path).unwrap();
        session.execute("project.file.rename", &json!({ "from": "sections/new.tex", "to": "sections/renamed.tex" })).unwrap();
        assert!(!path.exists());
        assert!(root.path().join("sections/renamed.tex").is_file());
        assert_eq!(session.active_document().unwrap().relative, "sections/renamed.tex");
        session.execute("project.file.delete", &json!({ "path": "sections/renamed.tex" })).unwrap();
        assert!(!root.path().join("sections/renamed.tex").exists());
        assert!(session.documents().iter().all(|document| document.relative != "sections/renamed.tex"));
        assert!(session.execute("project.file.create", &json!({ "path": "../escape.tex", "text": "x" })).is_err());
    }

    #[test]
    fn importing_files_copies_bytes_and_refuses_escapes_and_overwrites() {
        let root = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "start\n").unwrap();
        let source = external.path().join("figure.png");
        fs::write(&source, [0x89, b'P', b'N', b'G']).unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let value = session.execute("project.file.import", &json!({ "source": source })).unwrap();
        assert_eq!(value["relative"], "figure.png");
        assert_eq!(fs::read(root.path().join("figure.png")).unwrap(), [0x89, b'P', b'N', b'G']);
        let value = session.execute("project.file.import", &json!({ "source": source, "path": "assets/copied.png" })).unwrap();
        assert_eq!(value["relative"], "assets/copied.png");
        assert!(root.path().join("assets/copied.png").is_file());
        assert!(session.execute("project.file.import", &json!({ "source": source })).is_err());
        assert!(session.execute("project.file.import", &json!({ "source": source, "path": "../escape.png" })).is_err());
        assert!(!root.path().parent().unwrap().join("escape.png").exists());
    }

    #[test]
    fn project_outline_follows_unsaved_edits() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "\\section{Saved}\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        session.execute("file.insert", &json!({ "offset": 0, "text": "\\section{Unsaved}\n" })).unwrap();
        let outline = session.execute("project.outline", &json!({})).unwrap();
        let titles: Vec<&str> = outline["entries"].as_array().unwrap().iter().filter_map(|entry| entry["title"].as_str()).collect();
        assert_eq!(titles, ["Unsaved", "Saved"]);
        assert_eq!(fs::read_to_string(root.path().join("main.tex")).unwrap(), "\\section{Saved}\n");
    }

    #[test]
    fn project_outline_reads_every_source_file() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("main.tex"),
            "\\documentclass{article}\n\\begin{document}\n\\section{Intro}\n\\input{sections/other}\n\\end{document}\n",
        )
        .unwrap();
        fs::create_dir(root.path().join("sections")).unwrap();
        fs::write(root.path().join("sections/other.tex"), "\\subsection{Details}\n").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let outline = session.execute("project.outline", &json!({})).unwrap();
        let entries = outline["entries"].as_array().unwrap();
        assert!(entries.iter().any(|entry| entry["title"] == "Intro"));
        assert!(entries.iter().any(|entry| entry["title"] == "Details" && entry["relative"] == "sections/other.tex"));
    }

    #[test]
    fn history_snapshots_saved_versions_and_restores_one() {
        let root = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "one\n").unwrap();
        let mut session = Session::with_recovery(storage.path().to_path_buf());
        session.open_project(root.path()).unwrap();
        session.execute("file.insert", &json!({ "text": "first " })).unwrap();
        session.save_active().unwrap();
        let entries = session.execute("history.list", &json!({})).unwrap();
        let first = entries["entries"][0]["id"].as_str().unwrap().to_string();
        session.execute("file.insert", &json!({ "text": "second " })).unwrap();
        session.save_active().unwrap();
        assert_eq!(session.execute("history.list", &json!({})).unwrap()["entries"].as_array().unwrap().len(), 2);
        session.execute("history.restore", &json!({ "id": first })).unwrap();
        assert_eq!(session.active_document().unwrap().text, "first one\n");
        assert!(!session.active_document().unwrap().dirty);
        assert_eq!(fs::read_to_string(root.path().join("main.tex")).unwrap(), "first one\n");
    }

    #[test]
    fn autosave_snapshots_history_at_most_every_interval_but_explicit_saves_always_do() {
        let root = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "one\n").unwrap();
        fs::write(root.path().join("other.tex"), "two\n").unwrap();
        let mut session = Session::with_recovery(storage.path().to_path_buf());
        session.open_project(root.path()).unwrap();
        let count = |session: &mut Session| session.execute("history.list", &json!({})).unwrap()["entries"].as_array().unwrap().len();
        // The first autosave in a project takes one.
        session.execute("file.insert", &json!({ "text": "a " })).unwrap();
        session.autosave().unwrap();
        assert_eq!(count(&mut session), 1);
        // Pauses in typing within the interval save the file but take no more.
        for text in ["b ", "c ", "d "] {
            session.execute("file.insert", &json!({ "text": text })).unwrap();
            assert_eq!(session.autosave().unwrap(), 1);
        }
        assert_eq!(count(&mut session), 1);
        assert_eq!(fs::read_to_string(root.path().join("main.tex")).unwrap(), "d c b a one\n");
        // Once the interval has passed, the next autosave takes one.
        session.last_history_capture = Some(Instant::now() - AUTOSAVE_HISTORY_INTERVAL);
        session.execute("file.insert", &json!({ "text": "e " })).unwrap();
        session.autosave().unwrap();
        assert_eq!(count(&mut session), 2);
        // An explicit save always takes one, even right after.
        session.execute("file.insert", &json!({ "text": "f " })).unwrap();
        session.save_active().unwrap();
        assert_eq!(count(&mut session), 3);
        // Save All with two edited files takes one snapshot, not one per file.
        session.execute("file.insert", &json!({ "text": "g " })).unwrap();
        session.open_file(root.path().join("other.tex")).unwrap();
        session.execute("file.insert", &json!({ "text": "h " })).unwrap();
        assert_eq!(session.save_all().unwrap(), 2);
        assert_eq!(count(&mut session), 4);
    }

    #[test]
    fn save_all_snapshots_the_files_it_saved_before_one_fails() {
        let root = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "one\n").unwrap();
        fs::write(root.path().join("other.tex"), "two\n").unwrap();
        let mut session = Session::with_recovery(storage.path().to_path_buf());
        session.open_project(root.path()).unwrap();
        session.execute("file.insert", &json!({ "text": "a " })).unwrap();
        session.open_file(root.path().join("other.tex")).unwrap();
        session.execute("file.insert", &json!({ "text": "b " })).unwrap();
        // The second file changes on disk behind the editor, so saving it is refused.
        fs::write(root.path().join("other.tex"), "changed elsewhere\n").unwrap();
        assert!(matches!(session.save_all(), Err(EngineError::SourceChanged(_))));
        // The first file was saved, and the history has a snapshot with it.
        assert_eq!(fs::read_to_string(root.path().join("main.tex")).unwrap(), "a one\n");
        let entries = session.execute("history.list", &json!({})).unwrap();
        let id = entries["entries"][0]["id"].as_str().unwrap().to_string();
        let files = session.execute("history.files", &json!({ "id": id })).unwrap();
        let main = files["files"].as_array().unwrap().iter().find(|file| file["path"] == "main.tex").unwrap();
        assert_eq!(main["text"], "a one\n");
        // The refused file keeps its edit, unsaved.
        assert!(session.documents().iter().any(|document| document.dirty && document.text == "b two\n"));
    }

    #[test]
    fn history_restore_first_keeps_unsaved_edits_as_a_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "one\n").unwrap();
        let mut session = Session::with_recovery(storage.path().to_path_buf());
        session.open_project(root.path()).unwrap();
        session.execute("file.insert", &json!({ "text": "saved " })).unwrap();
        session.save_active().unwrap();
        let saved = session.execute("history.list", &json!({})).unwrap()["entries"][0]["id"].as_str().unwrap().to_string();
        session.execute("file.insert", &json!({ "text": "unsaved " })).unwrap();
        assert!(session.active_document().unwrap().dirty);
        session.execute("history.restore", &json!({ "id": saved })).unwrap();
        assert_eq!(session.active_document().unwrap().text, "saved one\n");
        // The edit that was only in the editor is now the newest snapshot, so it can be restored.
        let newest = session.execute("history.list", &json!({})).unwrap()["entries"][0]["id"].as_str().unwrap().to_string();
        assert_ne!(newest, saved);
        let files = session.execute("history.files", &json!({ "id": newest })).unwrap();
        assert_eq!(files["files"][0]["text"], "unsaved saved one\n");
    }

    #[cfg(unix)]
    #[test]
    fn history_restore_does_not_write_through_a_symlinked_folder() {
        let root = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("sections")).unwrap();
        fs::write(root.path().join("main.tex"), "\\input{sections/a}\n").unwrap();
        fs::write(root.path().join("sections/a.tex"), "a\n").unwrap();
        let mut session = Session::with_recovery(storage.path().to_path_buf());
        session.open_project(root.path()).unwrap();
        let id = session.execute("history.capture", &json!({})).unwrap()["entry"]["id"].as_str().unwrap().to_string();
        // The folder is swapped for a symlink to somewhere outside the project.
        fs::remove_dir_all(root.path().join("sections")).unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("sections")).unwrap();
        let error = session.execute("history.restore", &json!({ "id": id })).unwrap_err();
        assert!(error.to_string().contains("symlink"), "{error}");
        assert!(!outside.path().join("a.tex").exists());
    }

    #[test]
    fn stats_count_headers_and_math_like_overleaf() {
        let tex = "\\section{A}\nText $x$ and $y$, 50\\% off. % $z$ ignored\n\\[ e \\]\n\\begin{equation}\nz\n\\end{equation}\n\\subsection*{B}\n";
        let stats = text_stats(tex, FileKind::Tex);
        assert_eq!((stats["headers"].as_u64(), stats["mathInline"].as_u64(), stats["mathDisplay"].as_u64()), (Some(2), Some(2), Some(2)));
        let typst = "= Title\nInline $x$ and display $ x + y $.\n== Part // = not a heading\n";
        let stats = text_stats(typst, FileKind::Typst);
        assert_eq!((stats["headers"].as_u64(), stats["mathInline"].as_u64(), stats["mathDisplay"].as_u64()), (Some(2), Some(1), Some(1)));
    }

    #[test]
    fn source_zip_leaves_out_build_artifacts() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "\\documentclass{article}\n").unwrap();
        fs::write(root.path().join("main.log"), "log").unwrap();
        fs::write(root.path().join("main.pdf"), "%PDF").unwrap();
        fs::write(root.path().join("refs.bib"), "@misc{a,}").unwrap();
        let mut session = Session::new();
        session.open_project(root.path()).unwrap();
        let dest = root.path().join("source.zip");
        let value = session.execute("project.export_zip", &json!({ "dest": dest })).unwrap();
        assert_eq!(value["files"], 2);
        let bytes = fs::read(&dest).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("main.tex") && text.contains("refs.bib"));
        assert!(!text.contains("main.log") && !text.contains("main.pdf"));
    }

    #[test]
    fn history_snapshots_can_be_read_and_labelled() {
        let root = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.tex"), "one\n").unwrap();
        let mut session = Session::with_recovery(storage.path().to_path_buf());
        session.open_project(root.path()).unwrap();
        session.execute("file.insert", &json!({ "text": "first " })).unwrap();
        session.save_active().unwrap();
        let id = session.execute("history.list", &json!({})).unwrap()["entries"][0]["id"].as_str().unwrap().to_string();
        let files = session.execute("history.files", &json!({ "id": id })).unwrap();
        assert_eq!(files["files"][0]["path"], "main.tex");
        assert_eq!(files["files"][0]["text"], "first one\n");
        let listed = session.execute("history.label", &json!({ "id": id, "label": "  Draft for review\n" })).unwrap();
        assert_eq!(listed["entries"][0]["label"], "Draft for review");
        let cleared = session.execute("history.label", &json!({ "id": id, "label": "" })).unwrap();
        assert!(cleared["entries"][0]["label"].is_null());
        assert!(session.execute("history.files", &json!({ "id": "../escape" })).is_err());
        assert!(session.execute("history.label", &json!({ "id": "1-missing", "label": "x" })).is_err());
    }

    #[test]
    fn commands_are_unique() {
        let mut ids = std::collections::HashSet::new();
        for (id, _) in commands() {
            assert!(ids.insert(*id), "duplicate command id {id}");
        }
    }

    #[test]
    fn string_param_reports_the_name() {
        let error = string_param(&json!({}), "path").unwrap_err();
        assert!(error.to_string().contains("path"));
    }
}
