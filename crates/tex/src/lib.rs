//! The experimental retex backend: a worker process that compiles LaTeX without the external
//! toolchain. It is not a replacement for `crates/build` yet; the caller opts in, and a worker
//! that cannot start is an error, never a silent fallback.
//!
//! retex runs in its own process (the one that calls [`worker_entry`] first), confined with the
//! host's sandbox where the platform has one: Landlock on Linux. Downloads are always off, so
//! packages come only from the TeX Live installation already on the machine.

#![forbid(unsafe_code)]

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub use retex::worker_entry;

/// A compiler process with the project directories it may touch.
pub struct Compiler {
    worker: retex::Worker,
}

impl Compiler {
    /// Starts a worker from the current program, which must call [`worker_entry`] first.
    pub fn spawn(project: &Path) -> Result<Self, String> {
        let program = std::env::current_exe().map_err(|error| format!("could not find the current program: {error}"))?;
        Self::spawn_program(program, project)
    }

    /// Starts a worker from `program`, which must be a build of this crate.
    pub fn spawn_program(program: PathBuf, project: &Path) -> Result<Self, String> {
        let mut config = retex::WorkerConfig::new();
        config.program = Some(program);
        config.sandbox = Some(retex::Sandbox::new([project.to_path_buf()]));
        config.downloads = retex::Downloads::Never;
        retex::Worker::spawn(config).map(|worker| Self { worker }).map_err(|error| format!("the retex worker did not start: {error}"))
    }

    /// `full` when every sandbox rule is enforced, `files-only` when file rules are but the
    /// network is not fully restricted, `none` on a platform without a sandbox.
    pub fn confinement(&self) -> &'static str {
        match self.worker.confinement() {
            retex::Confinement::Full => "full",
            retex::Confinement::FilesOnly => "files-only",
            _ => "none",
        }
    }

    /// Starts a build; a build already running is cancelled first.
    pub fn start(&self, request: Request) -> Result<Pending, String> {
        let mut options = retex::Retex::new().synctex(request.synctex).shell_escape(request.shell_escape).symbols(request.symbols);
        if let Some(timeout) = request.timeout {
            options = options.timeout(timeout);
        }
        let build = retex::BuildRequest { dir: request.dir, main: request.main, options, overlay: request.overlay };
        self.worker.build(build).map(|handle| Pending { handle }).map_err(|error| error.to_string())
    }
}

/// One build of a project directory.
pub struct Request {
    /// The project directory, which the sandbox allows.
    pub dir: PathBuf,
    /// The main file, relative to `dir`.
    pub main: String,
    /// Unsaved buffers, by name relative to `dir`.
    pub overlay: Vec<(String, String)>,
    pub synctex: bool,
    /// Whether to return the language server's `symbols` record with the build.
    pub symbols: bool,
    /// Only ever on for a trusted project that opted in.
    pub shell_escape: bool,
    pub timeout: Option<Duration>,
}

impl Request {
    pub fn new(dir: impl Into<PathBuf>, main: impl Into<String>) -> Self {
        Self { dir: dir.into(), main: main.into(), overlay: Vec::new(), synctex: true, symbols: false, shell_escape: false, timeout: None }
    }
}

/// A build that has started; wait for it, or cancel it from another thread.
pub struct Pending {
    handle: retex::BuildHandle,
}

impl Pending {
    pub fn cancel(&self) {
        self.handle.cancel();
    }

    /// A handle for another thread (the CLI's Ctrl+C handler, an interface's Stop).
    pub fn canceller(&self) -> retex::BuildCanceller {
        self.handle.canceller()
    }

    pub fn wait(self) -> BuildOutcome {
        outcome(self.handle.wait())
    }

    /// Waits, reporting each progress record as one short line (`pass 2`, `running biber`).
    pub fn wait_with_progress(self, mut progress: impl FnMut(String)) -> BuildOutcome {
        outcome(self.handle.wait_with_progress(|event| {
            if let Some(line) = describe(&event) {
                progress(line);
            }
        }))
    }
}

fn describe(event: &retex::Progress) -> Option<String> {
    match event {
        retex::Progress::Pass { n, .. } => Some(format!("pass {n}")),
        retex::Progress::Pages { shipped, expected } => Some(match expected {
            Some(expected) => format!("{shipped}/{expected} pages"),
            None => format!("{shipped} pages"),
        }),
        retex::Progress::Step { what } => Some(what.clone()),
        retex::Progress::File { name } => Some(format!("reading {name}")),
        _ => None,
    }
}

/// The result of a build, whether it produced a PDF or not.
pub struct BuildOutcome {
    pub pdf: Option<Vec<u8>>,
    pub synctex: Option<Vec<u8>>,
    /// The language server's record (labels, citations, commands, places), when requested.
    pub symbols: Option<serde_json::Value>,
    pub diagnostics: Vec<typesetcraft_log::Diagnostic>,
    pub log: String,
    pub pages: u32,
    pub seconds: f64,
    pub cancelled: bool,
    pub timed_out: bool,
}

impl BuildOutcome {
    /// Errors are what stops a PDF being published; warnings and notes do not.
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|diagnostic| diagnostic.severity == typesetcraft_log::Severity::Error)
    }
}

fn outcome(outcome: retex::Outcome) -> BuildOutcome {
    let mut result = BuildOutcome {
        pdf: None,
        synctex: None,
        symbols: None,
        diagnostics: Vec::new(),
        log: String::new(),
        pages: 0,
        seconds: 0.0,
        cancelled: outcome.cancelled,
        timed_out: outcome.timed_out,
    };
    match outcome.result {
        Ok(document) => {
            result.pdf = Some(document.pdf().to_vec());
            result.synctex = document.synctex().map(<[u8]>::to_vec);
            result.symbols = document.symbols().cloned();
            result.diagnostics = diagnostics(document.diagnostics());
            result.log = document.log().to_owned();
            result.pages = document.pages();
            result.seconds = document.seconds();
        }
        Err(retex::Error::Failed { diagnostics: reported, log }) => {
            result.diagnostics = diagnostics(&reported);
            result.log = log;
        }
        Err(error) => result.diagnostics.push(typesetcraft_log::Diagnostic::error(error.to_string())),
    }
    result
}

/// retex diagnostics in the log crate's shape, so the CLI and engine show them like TeX's.
pub fn diagnostics(list: &[retex::Diagnostic]) -> Vec<typesetcraft_log::Diagnostic> {
    list.iter()
        .map(|diagnostic| {
            let mut detail: Vec<&str> = diagnostic.notes.iter().map(String::as_str).collect();
            detail.extend(diagnostic.help.iter().map(String::as_str));
            typesetcraft_log::Diagnostic {
                severity: match diagnostic.severity {
                    retex::Severity::Error => typesetcraft_log::Severity::Error,
                    retex::Severity::Warning => typesetcraft_log::Severity::Warning,
                    _ => typesetcraft_log::Severity::Info,
                },
                file: diagnostic.file.clone(),
                line: diagnostic.line,
                column: diagnostic.column,
                message: diagnostic.message.clone(),
                detail: (!detail.is_empty()).then(|| detail.join("\n")),
                context: diagnostic.source.clone(),
                source: origin(diagnostic.origin.as_deref()),
            }
        })
        .collect()
}

/// retex returns LuaTeX's uncompressed `.synctex`; project artifacts are gzipped.
pub fn gzip(data: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Write;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).map_err(|error| format!("could not compress SyncTeX: {error}"))?;
    encoder.finish().map_err(|error| format!("could not compress SyncTeX: {error}"))
}

fn origin(origin: Option<&str>) -> typesetcraft_log::Source {
    match origin {
        Some(origin) if origin.to_ascii_lowercase().contains("bibtex") => typesetcraft_log::Source::Bibtex,
        Some(origin) if origin.to_ascii_lowercase().contains("biber") => typesetcraft_log::Source::Biber,
        Some(_) => typesetcraft_log::Source::Package,
        None => typesetcraft_log::Source::Latex,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retex_diagnostic(severity: retex::Severity, origin: Option<&str>) -> retex::Diagnostic {
        retex::Diagnostic {
            severity,
            message: "Undefined control sequence".into(),
            origin: origin.map(str::to_owned),
            file: Some("main.tex".into()),
            line: Some(7),
            column: Some(3),
            source: Some("\\foo".into()),
            notes: vec!["the macro is not defined".into()],
            help: vec!["define it or remove it".into()],
            end_column: Some(7),
            fixes: Vec::new(),
        }
    }

    #[test]
    fn retex_diagnostics_keep_place_and_origin() {
        let mapped = diagnostics(&[
            retex_diagnostic(retex::Severity::Error, None),
            retex_diagnostic(retex::Severity::Warning, Some("Package hyperref")),
            retex_diagnostic(retex::Severity::Hint, Some("BibTeX")),
        ]);
        assert_eq!(mapped[0].severity, typesetcraft_log::Severity::Error);
        assert_eq!(mapped[0].source, typesetcraft_log::Source::Latex);
        assert_eq!(mapped[0].line, Some(7));
        assert_eq!(mapped[0].column, Some(3));
        assert_eq!(mapped[0].context.as_deref(), Some("\\foo"));
        assert_eq!(mapped[0].detail.as_deref(), Some("the macro is not defined\ndefine it or remove it"));
        assert_eq!(mapped[1].severity, typesetcraft_log::Severity::Warning);
        assert_eq!(mapped[1].source, typesetcraft_log::Source::Package);
        assert_eq!(mapped[2].severity, typesetcraft_log::Severity::Info);
        assert_eq!(mapped[2].source, typesetcraft_log::Source::Bibtex);
    }

    #[test]
    fn a_request_keeps_shell_escape_off_by_default() {
        let request = Request::new("/tmp/project", "main.tex");
        assert!(!request.shell_escape);
        assert!(request.synctex);
    }
}
