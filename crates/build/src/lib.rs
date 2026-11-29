//! External TeX and Typst toolchain detection and process execution.
//!
//! Compilers run from the project root with argument vectors and write build artifacts into a fresh
//! staging directory. Only this invocation's artifacts can be published.

#![forbid(unsafe_code)]

use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use typesetcraft_project::{Engine, Project};

// Typst 0.8.0 introduced --format; --diagnostic-format=short has been available since 0.5.0.
const MIN_TYPST_VERSION: (u32, u32, u32) = (0, 8, 0);
const VERSION_TIMEOUT: Duration = Duration::from_secs(2);
const CAPTURE_LIMIT: u64 = 8 * 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Clone, Debug)]
pub struct Tool {
    pub path: PathBuf,
    pub version: String,
}

impl Tool {
    fn detect(name: &str, version_args: &[&str]) -> Option<Self> {
        let path = find_program(name)?;
        let version = read_version(&path, version_args).unwrap_or_default();
        Some(Self { path, version })
    }

    pub fn label(&self) -> String {
        if self.version.is_empty() { self.path.display().to_string() } else { format!("{} ({})", self.path.display(), self.version) }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Toolchain {
    pub latexmk: Option<Tool>,
    pub pdflatex: Option<Tool>,
    pub xelatex: Option<Tool>,
    pub lualatex: Option<Tool>,
    pub bibtex: Option<Tool>,
    pub biber: Option<Tool>,
    pub typst: Option<Tool>,
}

impl Toolchain {
    pub fn detect() -> Self {
        Self {
            latexmk: Tool::detect("latexmk", &["-norc", "-v"]),
            pdflatex: Tool::detect("pdflatex", &["--version"]),
            xelatex: Tool::detect("xelatex", &["--version"]),
            lualatex: Tool::detect("lualatex", &["--version"]),
            bibtex: Tool::detect("bibtex", &["--version"]),
            biber: Tool::detect("biber", &["--version"]),
            typst: Tool::detect("typst", &["--version"]),
        }
    }

    pub fn is_empty(&self) -> bool {
        Engine::ALL.into_iter().all(|engine| self.tool(engine).is_none())
    }

    pub fn tool(&self, engine: Engine) -> Option<&Tool> {
        match engine {
            Engine::Latexmk => self.latexmk.as_ref(),
            Engine::PdfLatex => self.pdflatex.as_ref(),
            Engine::XeLatex => self.xelatex.as_ref(),
            Engine::LuaLatex => self.lualatex.as_ref(),
            Engine::Typst => self.typst.as_ref(),
        }
    }

    /// Pick the program that runs the requested engine. Only a missing latexmk (or no request)
    /// falls back to another TeX engine; a requested pdfLaTeX/XeLaTeX/LuaLaTeX is never swapped for
    /// a different one, since a `fontspec` document cannot build with pdfLaTeX and latexmk would
    /// call the missing program. When both latexmk and the requested engine are installed, latexmk
    /// drives that engine (`-pdf`, `-xelatex`, `-lualatex`) so cross-references, the table of
    /// contents and the bibliography get every pass they need.
    pub fn choose(&self, requested: Option<Engine>) -> Option<Engine> {
        if let Some(engine) = requested {
            if self.tool(engine).is_some() {
                let drivable = matches!(engine, Engine::PdfLatex | Engine::XeLatex | Engine::LuaLatex);
                return Some(if drivable && self.latexmk.is_some() { Engine::Latexmk } else { engine });
            }
            if engine != Engine::Latexmk {
                return None;
            }
        }
        [Engine::Latexmk, Engine::PdfLatex, Engine::XeLatex, Engine::LuaLatex].into_iter().find(|engine| self.tool(*engine).is_some())
    }

    pub fn summary(&self) -> String {
        let mut found = Vec::new();
        for engine in Engine::ALL {
            if let Some(tool) = self.tool(engine) {
                found.push(format!("{}: {}", engine.id(), tool.version));
            }
        }
        if self.biber.is_some() {
            found.push("biber".into());
        }
        if self.bibtex.is_some() {
            found.push("bibtex".into());
        }
        if found.is_empty() { "No TeX or Typst tools found".into() } else { found.join(" · ") }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error("no TeX engine found; install TeX Live, MiKTeX or MacTeX")]
    NoEngine,
    #[error("{0} was requested but is not installed; install it or choose another engine")]
    MissingEngine(&'static str),
    #[error("Typst is not installed; install Typst 0.8.0 or newer")]
    NoTypst,
    #[error("Typst 0.8.0 or newer is required; detected version: {0}")]
    UnsupportedTypst(String),
    #[error("the {engine} engine cannot compile {source_kind} documents")]
    EngineMismatch { engine: &'static str, source_kind: &'static str },
    #[error("shell-escape and extra-args require an explicitly trusted build")]
    RestrictedSettings,
    #[error("shell-escape does not apply to Typst documents")]
    TypstShellEscape,
    #[error("build path must be within the project root and cannot use symlinks or special files: {0}")]
    InvalidPath(PathBuf),
    #[error("main document path is not valid UTF-8: {0}")]
    NonUnicodeMain(PathBuf),
    #[error("could not start {program}: {source}")]
    Spawn {
        program: String,
        #[source]
        source: io::Error,
    },
    #[error("could not create output directory {path}: {source}")]
    OutputDir {
        path: String,
        #[source]
        source: io::Error,
    },
    /// The equation preview could not compile its formula; the text is TeX's first error.
    #[error("{0}")]
    MathPreview(String),
    #[error("could not capture the build output: {0}")]
    Io(#[from] io::Error),
    #[error("could not publish build artifact {path}: {source}")]
    Publish {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

#[derive(Clone, Debug)]
pub struct ArtifactPaths {
    pub pdf_path: PathBuf,
    pub log_path: PathBuf,
    pub bibliography_log_path: PathBuf,
    pub synctex_path: PathBuf,
}

/// Locate the published artifacts, without running tools or creating directories.
pub fn artifact_paths(project: &Project) -> Result<ArtifactPaths, BuildError> {
    let root = project.root();
    let dir = project.config().output_dir.as_deref().map_or_else(|| root.to_path_buf(), |dir| root.join(dir));
    let stem = project.main().file_stem().ok_or_else(|| BuildError::InvalidPath(project.main().to_path_buf()))?;
    let artifact = |suffix: &str| -> Result<PathBuf, BuildError> {
        let mut name = stem.to_os_string();
        name.push(suffix);
        let path = dir.join(name);
        check_path(root, &path, false)?;
        Ok(path)
    };
    Ok(ArtifactPaths {
        pdf_path: artifact(".pdf")?,
        log_path: artifact(".log")?,
        bibliography_log_path: artifact(".blg")?,
        synctex_path: artifact(".synctex.gz")?,
    })
}

#[derive(Clone, Debug)]
pub struct BuildPlan {
    pub engine: Engine,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub pdf_path: PathBuf,
    pub log_path: PathBuf,
    pub synctex_path: PathBuf,
    pub display: String,
    main: PathBuf,
    tex_source_dirs: Vec<PathBuf>,
    staging_arg: usize,
    /// Bibliography programs for a direct engine run; latexmk calls its own.
    bibtex: Option<PathBuf>,
    biber: Option<PathBuf>,
}

impl BuildPlan {
    pub fn command_line(&self) -> String {
        let mut parts = vec![quote(&self.program.display().to_string())];
        parts.extend(self.args.iter().map(|arg| quote(arg)));
        parts.join(" ")
    }
}

#[derive(Clone, Debug, Default)]
pub struct BuildOutcome {
    pub success: bool,
    pub cancelled: bool,
    pub exit_code: Option<i32>,
    /// A PDF produced by this successful invocation was published at the planned path.
    pub pdf_ready: bool,
    /// The published PDF has a matching SyncTeX index from this invocation.
    pub synctex_ready: bool,
    /// Current TeX log or current Typst diagnostics, never an earlier invocation's log.
    pub log: Option<String>,
    pub bibliography_log: Option<String>,
    pub stdout: String,
    pub stderr: String,
    pub duration: Duration,
}

/// Per-build choices the user makes in the app, as opposed to the project's `typesetcraft.toml`.
/// Both are ordinary engine flags, so they need no extra trust.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuildOptions {
    /// Stop TeX at the first error (`-halt-on-error`) instead of trying to finish the PDF.
    pub halt_on_error: bool,
    /// Draft mode: `graphicx` draws frames instead of images, for faster builds. latexmk only,
    /// through `-usepretex`; other engines and Typst ignore it (see [`BuildOptions::draft_supported`]).
    pub draft: bool,
}

impl BuildOptions {
    /// Whether draft mode has an effect with `engine`.
    pub fn draft_supported(engine: Engine) -> bool {
        engine == Engine::Latexmk
    }
}

/// Plan a build with shell escape and latexmk rc files disabled. This is not a sandbox.
pub fn plan(project: &Project, toolchain: &Toolchain, requested: Option<Engine>) -> Result<BuildPlan, BuildError> {
    build_plan(project, toolchain, requested, false, BuildOptions::default())
}

/// Plan a build after the user explicitly trusts this project and its local build configuration.
pub fn plan_trusted(project: &Project, toolchain: &Toolchain, requested: Option<Engine>) -> Result<BuildPlan, BuildError> {
    build_plan(project, toolchain, requested, true, BuildOptions::default())
}

/// [`plan_trusted`] with the user's per-build options.
pub fn plan_trusted_with(
    project: &Project,
    toolchain: &Toolchain,
    requested: Option<Engine>,
    options: BuildOptions,
) -> Result<BuildPlan, BuildError> {
    build_plan(project, toolchain, requested, true, options)
}

fn build_plan(
    project: &Project,
    toolchain: &Toolchain,
    requested: Option<Engine>,
    trusted: bool,
    options: BuildOptions,
) -> Result<BuildPlan, BuildError> {
    let config = project.config();
    if !trusted && (config.shell_escape || !config.extra_args.is_empty()) {
        return Err(BuildError::RestrictedSettings);
    }
    let typst = project.is_typst();
    let requested = requested.or_else(|| config.engine());
    if let Some(engine) = requested
        && (engine == Engine::Typst) != typst
    {
        return Err(BuildError::EngineMismatch { engine: engine.id(), source_kind: if typst { "Typst" } else { "TeX" } });
    }
    if typst && config.shell_escape {
        return Err(BuildError::TypstShellEscape);
    }
    let requested = if typst { Some(Engine::Typst) } else { requested };
    let missing = || match requested {
        _ if typst => BuildError::NoTypst,
        Some(engine) if engine != Engine::Latexmk => BuildError::MissingEngine(engine.label()),
        _ => BuildError::NoEngine,
    };
    let engine = toolchain.choose(requested).ok_or_else(missing)?;
    let tool = toolchain.tool(engine).ok_or_else(missing)?;
    if typst && !typst_version(&tool.version).is_some_and(|version| version >= MIN_TYPST_VERSION) {
        return Err(BuildError::UnsupportedTypst(if tool.version.is_empty() { "unknown".into() } else { tool.version.clone() }));
    }

    let cwd = project.root().to_path_buf();
    let main = project.main().to_path_buf();
    check_path(&cwd, &main, false)?;
    let main_arg = main.strip_prefix(&cwd).ok().and_then(Path::to_str).ok_or_else(|| BuildError::NonUnicodeMain(main.clone()))?;
    let main_arg = if main_arg.starts_with(['-', '&', '\\']) { format!("./{main_arg}") } else { main_arg.to_string() };
    let ArtifactPaths { pdf_path, log_path, synctex_path, .. } = artifact_paths(project)?;

    let mut args = Vec::new();
    if typst {
        args.push("compile".into());
        args.extend(config.extra_args.iter().cloned());
        args.extend(["--root".into(), ".".into(), "--format=pdf".into(), "--diagnostic-format=short".into()]);
    } else {
        if engine == Engine::Latexmk {
            if !trusted {
                args.push("-norc".into());
            }
            args.push(match requested {
                Some(Engine::XeLatex) => "-xelatex".into(),
                Some(Engine::LuaLatex) => "-lualatex".into(),
                _ => "-pdf".into(),
            });
        }
        if options.draft && BuildOptions::draft_supported(engine) {
            args.push("-usepretex=\\PassOptionsToPackage{draft}{graphicx}".into());
        }
        args.extend(["-interaction=nonstopmode".into(), "-file-line-error".into(), "-synctex=1".into()]);
        if options.halt_on_error {
            args.push("-halt-on-error".into());
        }
        args.push(if config.shell_escape { "-shell-escape".into() } else { "-no-shell-escape".into() });
        args.extend(config.extra_args.iter().cloned());
    }
    let mut staging_arg = args.len();
    if typst {
        staging_arg += 1;
    }
    args.push(main_arg);
    args.insert(
        staging_arg,
        match engine {
            Engine::Typst => format!("<build staging>/{}", pdf_path.file_name().unwrap_or_default().to_string_lossy()),
            Engine::Latexmk => "-outdir=<build staging>".into(),
            _ => "-output-directory=<build staging>".into(),
        },
    );
    let display = format!("{} {}", tool.path.display(), args.join(" "));
    // TeX writes an auxiliary file beside each \include path, not just at the staging root.
    let mut tex_source_dirs: Vec<PathBuf> =
        project.tex_files().filter_map(|file| file.path.parent()?.strip_prefix(&cwd).ok().map(Path::to_path_buf)).collect();
    tex_source_dirs.sort_unstable();
    tex_source_dirs.dedup();

    Ok(BuildPlan {
        engine,
        program: tool.path.clone(),
        args,
        cwd,
        pdf_path,
        log_path,
        synctex_path,
        display,
        main,
        tex_source_dirs,
        staging_arg,
        bibtex: toolchain.bibtex.as_ref().map(|tool| tool.path.clone()),
        biber: toolchain.biber.as_ref().map(|tool| tool.path.clone()),
    })
}

// ponytail: reject all symlink components rather than resolving aliases. These are point-in-time
// checks, not an OS sandbox; race-proof directory-relative I/O needs platform-specific APIs.
fn check_path(root: &Path, path: &Path, directory: bool) -> Result<(), BuildError> {
    let invalid = || BuildError::InvalidPath(path.to_path_buf());
    let relative = path.strip_prefix(root).map_err(|_| invalid())?;
    if root.canonicalize().ok().as_deref() != Some(root) || !root.is_dir() {
        return Err(invalid());
    }
    let mut components = relative.components().peekable();
    let mut prefix = root.to_path_buf();
    while let Some(component) = components.next() {
        match component {
            Component::Normal(name) => prefix.push(name),
            Component::CurDir => continue,
            _ => return Err(invalid()),
        }
        let must_be_dir = directory || components.peek().is_some();
        match fs::symlink_metadata(&prefix) {
            Ok(meta) if (must_be_dir && !meta.is_dir()) || (!must_be_dir && !meta.is_file()) => return Err(invalid()),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// Run a trusted plan, poll for cancellation, and publish only this invocation's artifacts.
/// Name prefix of the staging directory a build writes into before publishing.
const STAGE_PREFIX: &str = ".typesetcraft-build-";
/// Staging directories older than this were left by a build whose process was killed; no build
/// runs this long, so they are removed before the next one.
const STALE_STAGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Removes leftover staging directories in `dir` last modified more than `age` ago. Symlinks and
/// files are left alone, and errors are ignored: a stale stage is only clutter.
fn sweep_stale_stages(dir: &Path, age: Duration) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let is_stage = entry.file_name().to_str().is_some_and(|name| name.starts_with(STAGE_PREFIX));
        let Ok(meta) = entry.path().symlink_metadata() else { continue };
        let old = meta.modified().ok().and_then(|time| time.elapsed().ok()).is_some_and(|elapsed| elapsed > age);
        if is_stage && meta.is_dir() && old {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

pub fn run(plan: &BuildPlan, cancel: Arc<AtomicBool>) -> Result<BuildOutcome, BuildError> {
    let started = Instant::now();
    if cancel.load(Ordering::Relaxed) {
        return Ok(BuildOutcome { cancelled: true, ..BuildOutcome::default() });
    }
    let typst = plan.engine == Engine::Typst;
    let bibliography_log_path = plan.log_path.with_extension("blg");
    check_path(&plan.cwd, &plan.main, false)?;
    for path in [&plan.pdf_path, &plan.log_path, &plan.synctex_path, &bibliography_log_path] {
        check_path(&plan.cwd, path, false)?;
    }
    let output_dir = plan.pdf_path.parent().ok_or_else(|| BuildError::InvalidPath(plan.pdf_path.clone()))?;
    let output_error = |source| BuildError::OutputDir { path: output_dir.display().to_string(), source };
    fs::create_dir_all(output_dir).map_err(output_error)?;
    check_path(&plan.cwd, output_dir, true)?;
    // ponytail: build from scratch to avoid trusting latexmk's incremental no-op state. Add caching
    // only when dependency/command validation can prove that reused output matches this invocation.
    sweep_stale_stages(output_dir, STALE_STAGE);
    let stage = tempfile::Builder::new().prefix(STAGE_PREFIX).tempdir_in(output_dir).map_err(output_error)?;
    if !typst {
        for dir in &plan.tex_source_dirs {
            fs::create_dir_all(stage.path().join(dir)).map_err(output_error)?;
        }
    }
    let staged = |path: &Path| stage.path().join(path.file_name().unwrap_or_default());
    let pdf = staged(&plan.pdf_path);
    let log_file = staged(&plan.log_path);
    let blg = staged(&bibliography_log_path);
    let synctex = staged(&plan.synctex_path);
    let mut args: Vec<_> = plan.args.iter().map(OsString::from).collect();
    let stage_arg = args.get_mut(plan.staging_arg).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing staging argument"))?;
    *stage_arg = if typst {
        pdf.as_os_str().to_owned()
    } else {
        let mut arg = OsString::from(if plan.engine == Engine::Latexmk { "-outdir=" } else { "-output-directory=" });
        arg.push(stage.path());
        arg
    };

    let engine_pass = || {
        let mut command = Command::new(&plan.program);
        command.args(&args).current_dir(&plan.cwd);
        if typst {
            command.env("NO_COLOR", "1");
        } else {
            command
                .env("openout_any", "p")
                .env("TEXMFOUTPUT", stage.path())
                .env("max_print_line", "1000")
                .env("error_line", "254")
                .env("half_error_line", "238");
            // latexmk calls the engine and biber/BibTeX by name: find them in the same
            // distribution first, also when it is not on PATH (TinyTeX in ~/.TinyTeX, or a GUI
            // launch without /Library/TeX/texbin).
            if let Some(path) = plan.program.parent().and_then(path_with) {
                command.env("PATH", path);
            }
        }
        run_captured(&mut command, &plan.program, &cancel)
    };
    let (mut exit_code, mut stdout, mut stderr) = engine_pass()?;
    if matches!(plan.engine, Engine::PdfLatex | Engine::XeLatex | Engine::LuaLatex) {
        // Without latexmk, repeat what it would do: the bibliography after the first pass, then
        // passes until the auxiliary files stop changing and the log asks for no rerun.
        let stem = log_file.file_stem().unwrap_or_default().to_os_string();
        let mut previous: Option<Vec<(PathBuf, String)>> = None;
        let mut bibliography_ran = false;
        for _ in 1..MAX_TEX_PASSES {
            if exit_code != Some(0) || cancel.load(Ordering::Relaxed) {
                break;
            }
            let current = auxiliary_files(stage.path());
            let log = read_artifact(stage.path(), &log_file)?.unwrap_or_default();
            let mut again = log_asks_rerun(&log)
                || match &previous {
                    None => !trivial_auxiliary(&current),
                    Some(previous) => *previous != current,
                };
            if !bibliography_ran {
                bibliography_ran = true;
                again |= run_bibliography(plan, stage.path(), &stem, &cancel)?;
            }
            if !again || cancel.load(Ordering::Relaxed) {
                break;
            }
            previous = Some(current);
            (exit_code, stdout, stderr) = engine_pass()?;
        }
    }

    let log = if typst { Some(stderr.clone()) } else { read_artifact(stage.path(), &log_file)? };
    let bibliography_log = if typst { None } else { read_artifact(stage.path(), &blg)? };
    if typst {
        publish_text(&plan.cwd, &plan.log_path, &stderr)?;
    } else if log.is_some() {
        publish(&plan.cwd, &log_file, &plan.log_path)?;
    } else {
        publish_text(&plan.cwd, &plan.log_path, &format!("{stdout}\n{stderr}"))?;
    }
    if !typst {
        if bibliography_log.is_some() {
            publish(&plan.cwd, &blg, &bibliography_log_path)?;
        } else {
            // A later diagnose must not interpret the previous invocation's bibliography log.
            publish_text(&plan.cwd, &bibliography_log_path, "")?;
        }
    }

    let cancelled = cancel.load(Ordering::Relaxed);
    let success = !cancelled && exit_code == Some(0);
    let pdf_ready = success && artifact_metadata(stage.path(), &pdf)?.is_some_and(|meta| meta.len() > 0);
    let synctex_ready = pdf_ready && !typst && artifact_metadata(stage.path(), &synctex)?.is_some_and(|meta| meta.len() > 0);
    if synctex_ready {
        publish(&plan.cwd, &synctex, &plan.synctex_path)?;
    }
    if pdf_ready {
        publish(&plan.cwd, &pdf, &plan.pdf_path)?;
    }
    Ok(BuildOutcome { success, cancelled, exit_code, pdf_ready, synctex_ready, log, bibliography_log, stdout, stderr, duration: started.elapsed() })
}

/// Longest math source the equation preview compiles.
pub const MATH_PREVIEW_LIMIT: usize = 4000;
const MATH_PREVIEW_TIMEOUT: Duration = Duration::from_secs(10);

/// Compiles one formula to a cropped PDF for the editor's equation preview.
///
/// `body` is the formula with its delimiters (`$…$`, `\[…\]` or an environment); `macros` are the
/// project's own `\newcommand`-style lines. A direct engine runs once in a fresh temporary
/// directory with shell escape off and writes restricted to that directory. `None` means it was
/// cancelled or timed out.
pub fn render_math(toolchain: &Toolchain, body: &str, macros: &str, cancel: &AtomicBool) -> Result<Option<Vec<u8>>, BuildError> {
    if body.chars().count() > MATH_PREVIEW_LIMIT || macros.chars().count() > MATH_PREVIEW_LIMIT * 4 {
        return Err(BuildError::MathPreview("the formula is too long to preview".into()));
    }
    let tool = [&toolchain.pdflatex, &toolchain.lualatex, &toolchain.xelatex].into_iter().flatten().next().ok_or(BuildError::NoEngine)?;
    let dir = tempfile::Builder::new().prefix("typesetcraft-math-").tempdir()?;
    let source = format!(
        "\\documentclass[preview,border=2pt,varwidth=40em]{{standalone}}\n\\usepackage{{amsmath,amssymb,mathtools}}\n{macros}\n\\begin{{document}}\n{body}\n\\end{{document}}\n"
    );
    fs::write(dir.path().join("snippet.tex"), source)?;
    let mut output_dir = OsString::from("-output-directory=");
    output_dir.push(dir.path());
    let mut command = Command::new(&tool.path);
    command
        .args(["-interaction=nonstopmode", "-halt-on-error", "-no-shell-escape"])
        .arg(output_dir)
        .arg("snippet.tex")
        .current_dir(dir.path())
        .env("openout_any", "p")
        .env("TEXMFOUTPUT", dir.path());
    let (mut child, _stdout, _stderr) =
        spawn_captured(&mut command).map_err(|source| BuildError::Spawn { program: tool.path.display().to_string(), source })?;
    let started = Instant::now();
    let Some(status) = wait_for(&mut child, || cancel.load(Ordering::Relaxed) || started.elapsed() >= MATH_PREVIEW_TIMEOUT)? else {
        return Ok(None);
    };
    let pdf = dir.path().join("snippet.pdf");
    if !status.success() || !pdf.is_file() {
        let log = fs::read_to_string(dir.path().join("snippet.log")).unwrap_or_default();
        let message = log.lines().find(|line| line.starts_with('!')).unwrap_or("the formula did not compile").trim_start_matches("! ").to_owned();
        return Err(BuildError::MathPreview(message));
    }
    Ok(Some(fs::read(pdf)?))
}

fn artifact_metadata(stage: &Path, path: &Path) -> Result<Option<fs::Metadata>, BuildError> {
    check_path(stage, path, false)?;
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(meta)),
        Ok(_) => Err(BuildError::InvalidPath(path.to_path_buf())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn read_artifact(stage: &Path, path: &Path) -> Result<Option<String>, BuildError> {
    if artifact_metadata(stage, path)?.is_none() {
        return Ok(None);
    }
    Ok(Some(captured_text(&mut File::open(path)?)?))
}

fn publish(root: &Path, staged: &Path, dest: &Path) -> Result<(), BuildError> {
    check_path(root, dest, false)?;
    fs::rename(staged, dest).map_err(|source| BuildError::Publish { path: dest.to_path_buf(), source })
}

fn publish_text(root: &Path, dest: &Path, text: &str) -> Result<(), BuildError> {
    use io::Write;

    check_path(root, dest, false)?;
    let write = || -> io::Result<()> {
        let parent = dest.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing artifact directory"))?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(text.as_bytes())?;
        temp.persist(dest)?;
        Ok(())
    };
    write().map_err(|source| BuildError::Publish { path: dest.to_path_buf(), source })
}

/// Most engine runs a direct pdfLaTeX/XeLaTeX/LuaLaTeX build makes (latexmk's own default is 5).
const MAX_TEX_PASSES: usize = 5;
/// Files a TeX pass writes and the next pass reads back.
const AUXILIARY_EXTENSIONS: [&str; 9] = ["aux", "toc", "lof", "lot", "loa", "lol", "out", "nav", "snm"];

/// Runs `command` to completion (or cancellation) and returns its exit code and output.
fn run_captured(command: &mut Command, program: &Path, cancel: &AtomicBool) -> Result<(Option<i32>, String, String), BuildError> {
    let (mut child, mut stdout_file, mut stderr_file) =
        spawn_captured(command).map_err(|source| BuildError::Spawn { program: program.display().to_string(), source })?;
    let exit_code = wait_for(&mut child, || cancel.load(Ordering::Relaxed))?.and_then(|status| status.code());
    Ok((exit_code, captured_text(&mut stdout_file)?, captured_text(&mut stderr_file)?))
}

/// The auxiliary files in the staging directory (including `\include` subdirectories), sorted by
/// path. Symlinks are skipped.
fn auxiliary_files(stage: &Path) -> Vec<(PathBuf, String)> {
    fn walk(dir: &Path, depth: usize, found: &mut Vec<(PathBuf, String)>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = path.symlink_metadata() else { continue };
            if meta.is_dir() && depth < 8 {
                walk(&path, depth + 1, found);
            } else if meta.is_file()
                && path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| AUXILIARY_EXTENSIONS.contains(&extension))
                && let Ok(bytes) = fs::read(&path)
            {
                found.push((path, String::from_utf8_lossy(&bytes).into_owned()));
            }
        }
    }
    let mut found = Vec::new();
    walk(stage, 0, &mut found);
    found.sort();
    found
}

/// Whether a first pass wrote nothing a second pass would use: only `.aux` files holding the
/// lines every document writes, and empty lists.
fn trivial_auxiliary(files: &[(PathBuf, String)]) -> bool {
    files.iter().all(|(path, text)| {
        let aux = path.extension().is_some_and(|extension| extension == "aux");
        text.lines().map(str::trim).all(|line| {
            line.is_empty()
                || (aux
                    && (line == "\\relax"
                        || line.starts_with("\\gdef \\@abspage@last{")
                        || line.starts_with("\\providecommand")
                        || line.starts_with("\\babel@aux{")))
        })
    })
}

fn log_asks_rerun(log: &str) -> bool {
    let log = log.to_lowercase();
    ["rerun to get", "label(s) may have changed", "please rerun", "rerun latex"].iter().any(|phrase| log.contains(phrase))
}

/// Runs biber (for a `.bcf`) or BibTeX (for `\bibdata` in the main `.aux`) in the staging
/// directory, finding the project's `.bib` and `.bst` files from its root. Returns whether one ran;
/// its problems are read from the `.blg` like latexmk's.
fn run_bibliography(plan: &BuildPlan, stage: &Path, stem: &std::ffi::OsStr, cancel: &AtomicBool) -> Result<bool, BuildError> {
    let with_extension = |extension: &str| {
        let mut name = stem.to_os_string();
        name.push(extension);
        stage.join(name)
    };
    // A job name starting with `-` would read as an option.
    let mut job = OsString::from(if stem.to_string_lossy().starts_with('-') { "./" } else { "" });
    job.push(stem);
    let mut command = if let Some(biber) = &plan.biber
        && artifact_metadata(stage, &with_extension(".bcf"))?.is_some()
    {
        let mut command = Command::new(biber);
        command.arg("--input-directory").arg(stage).arg("--output-directory").arg(stage).arg(&job).current_dir(&plan.cwd);
        command
    } else if let Some(bibtex) = &plan.bibtex
        && read_artifact(stage, &with_extension(".aux"))?.is_some_and(|aux| aux.contains("\\bibdata{"))
    {
        let mut command = Command::new(bibtex);
        command.arg(&job).current_dir(stage).env("openout_any", "p").env("TEXMFOUTPUT", stage);
        // A trailing empty entry keeps kpathsea's default search path after the project root.
        if let Ok(path) = std::env::join_paths([plan.cwd.as_os_str(), std::ffi::OsStr::new("")]) {
            command.env("BIBINPUTS", &path).env("BSTINPUTS", &path);
        }
        command
    } else {
        return Ok(false);
    };
    let program = PathBuf::from(command.get_program());
    run_captured(&mut command, &program, cancel)?;
    Ok(true)
}

fn spawn_captured(command: &mut Command) -> io::Result<(Child, File, File)> {
    // Regular temporary files avoid joining pipe readers blocked by inherited child descriptors.
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    command.stdin(Stdio::null()).stdout(stdout.try_clone()?).stderr(stderr.try_clone()?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    Ok((command.spawn()?, stdout, stderr))
}

fn wait_for(child: &mut Child, stop: impl Fn() -> bool) -> io::Result<Option<std::process::ExitStatus>> {
    loop {
        if stop() {
            stop_child(child);
            return Ok(None);
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) => std::thread::sleep(POLL_INTERVAL),
            Err(error) => {
                stop_child(child);
                return Err(error);
            }
        }
    }
}

/// Stops `child` and, on Unix, the process group it leads (spawned with `process_group(0)`).
pub fn stop_child(child: &mut Child) {
    #[cfg(unix)]
    {
        // The child has its own process group. Use a system binary rather than the project's PATH.
        if let Some(kill) = ["/bin/kill", "/usr/bin/kill"].into_iter().find(|path| Path::new(path).is_file()) {
            let _ = Command::new(kill)
                .args(["-s", "KILL", "--", &format!("-{}", child.id())])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    // ponytail: on Windows the direct child is stopped; use a Job Object for process-tree cancellation.
    let _ = child.kill();
    let _ = child.wait();
}

fn quote(value: &str) -> String {
    if value.contains(' ') { format!("\"{value}\"") } else { value.to_string() }
}

fn find_program(name: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path).filter(|dir| dir.is_absolute()) {
            candidates.push(dir.join(name));
            #[cfg(windows)]
            candidates.push(dir.join(format!("{name}.exe")));
        }
    }
    #[cfg(unix)]
    {
        for dir in ["/Library/TeX/texbin", "/usr/local/bin", "/opt/homebrew/bin", "/usr/bin", "/bin"] {
            candidates.push(PathBuf::from(dir).join(name));
        }
    }
    candidates.extend(managed_dirs().into_iter().map(|dir| dir.join(program_file(name))));
    candidates.into_iter().find(|path| is_executable(path))
}

/// `PATH` with `dir` in front.
fn path_with(dir: &Path) -> Option<OsString> {
    let rest = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect::<Vec<_>>()).unwrap_or_default();
    std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(rest)).ok()
}

/// The file name of program `name` on this platform.
fn program_file(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

/// Directories searched after `PATH` and the system ones: a Typst that `typesetcraft-setup`
/// installed and TinyTeX's `bin/<platform>`. A tool on `PATH` always wins over these.
fn managed_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = managed_typst_dir().into_iter().collect();
    if let Some(root) = tinytex_dir()
        && let Some(bin) = tinytex_bin_dir(&root)
    {
        dirs.push(bin);
    }
    dirs
}

fn absolute_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute())
}

/// The per-user directory TypesetCraft installs downloaded tools into: `$XDG_DATA_HOME` (or
/// `~/.local/share`) on Linux, `~/Library/Application Support` on macOS and `%LOCALAPPDATA%` on
/// Windows, each followed by `typesetcraft/tools`.
pub fn managed_tools_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        absolute_env("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        absolute_env("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        absolute_env("XDG_DATA_HOME").or_else(|| absolute_env("HOME").map(|home| home.join(".local/share")))
    };
    base.map(|base| base.join("typesetcraft").join("tools"))
}

/// Where a downloaded Typst lives; the `typst` program sits directly inside it.
pub fn managed_typst_dir() -> Option<PathBuf> {
    managed_tools_dir().map(|dir| dir.join("typst"))
}

/// TinyTeX's per-user root: `~/.TinyTeX` on Linux and macOS (where TinyTeX's own installer puts
/// it on Linux), and `typesetcraft\tools\TinyTeX` under `%LOCALAPPDATA%` on Windows.
pub fn tinytex_dir() -> Option<PathBuf> {
    if cfg!(windows) { managed_tools_dir().map(|dir| dir.join("TinyTeX")) } else { absolute_env("HOME").map(|home| home.join(".TinyTeX")) }
}

/// TeX Live's name for this platform's binary directory, as TinyTeX uses it.
pub const TEX_LIVE_PLATFORM: Option<&str> = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("x86_64-linux")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("aarch64-linux")
} else if cfg!(target_os = "macos") {
    Some("universal-darwin")
} else if cfg!(windows) {
    Some("windows")
} else {
    None
};

/// `bin/<platform>` inside a TinyTeX root, where its programs are.
pub fn tinytex_bin_dir(root: &Path) -> Option<PathBuf> {
    TEX_LIVE_PLATFORM.map(|platform| root.join("bin").join(platform))
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else { return false };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn captured_text(file: &mut File) -> io::Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take(CAPTURE_LIMIT + 1).read_to_end(&mut bytes)?;
    let truncated = bytes.len() as u64 > CAPTURE_LIMIT;
    if truncated {
        bytes.pop();
    }
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if truncated {
        text.push_str("\n[output truncated]\n");
    }
    Ok(text)
}

fn read_version(path: &Path, args: &[&str]) -> Option<String> {
    let (mut child, mut stdout, mut stderr) = spawn_captured(Command::new(path).args(args)).ok()?;
    let started = Instant::now();
    if !wait_for(&mut child, || started.elapsed() >= VERSION_TIMEOUT).ok()??.success() {
        return None;
    }
    captured_text(&mut stdout)
        .ok()?
        .lines()
        .chain(captured_text(&mut stderr).ok()?.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

fn typst_version(line: &str) -> Option<(u32, u32, u32)> {
    let mut version = line.strip_prefix("typst ")?.split_whitespace().next()?.split(['-', '+']).next()?.split('.');
    let parsed = (version.next()?.parse().ok()?, version.next()?.parse().ok()?, version.next()?.parse().ok()?);
    version.next().is_none().then_some(parsed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn sweeps_only_old_staging_directories() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".typesetcraft-build-old")).unwrap();
        fs::write(dir.path().join(".typesetcraft-build-old/main.aux"), "x").unwrap();
        fs::write(dir.path().join(".typesetcraft-build-file"), "x").unwrap();
        fs::create_dir(dir.path().join("sections")).unwrap();
        // Everything counts as old with a zero age; only the staging directory goes.
        sweep_stale_stages(dir.path(), Duration::ZERO);
        assert!(!dir.path().join(".typesetcraft-build-old").exists());
        assert!(dir.path().join(".typesetcraft-build-file").exists());
        assert!(dir.path().join("sections").exists());
        // A fresh stage survives the real threshold.
        fs::create_dir(dir.path().join(".typesetcraft-build-new")).unwrap();
        sweep_stale_stages(dir.path(), STALE_STAGE);
        assert!(dir.path().join(".typesetcraft-build-new").exists());
    }

    use super::*;

    fn project() -> (tempfile::TempDir, Project) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.tex"), "\\documentclass{article}\n\\begin{document}Hi\\end{document}\n").unwrap();
        let project = Project::open(dir.path()).unwrap();
        (dir, project)
    }

    fn toolchain() -> Toolchain {
        Toolchain { latexmk: Some(Tool { path: PathBuf::from("latexmk"), version: "test".into() }), ..Default::default() }
    }

    #[test]
    fn plan_uses_latexmk_with_synctex() {
        let (_dir, project) = project();
        let plan = plan(&project, &toolchain(), None).unwrap();
        assert_eq!(plan.engine, Engine::Latexmk);
        assert!(plan.args.iter().any(|arg| arg == "-synctex=1"));
        assert!(plan.args.iter().any(|arg| arg == "-file-line-error"));
        assert!(plan.args.iter().any(|arg| arg == "main.tex"));
        assert!(plan.args.iter().any(|arg| arg == "-norc"));
        assert!(plan.args.iter().any(|arg| arg == "-no-shell-escape"));
        assert_eq!(plan.pdf_path.file_name().and_then(|n| n.to_str()), Some("main.pdf"));
    }

    #[test]
    fn falls_back_when_latexmk_is_missing() {
        let (_dir, project) = project();
        let toolchain = Toolchain { pdflatex: Some(Tool { path: PathBuf::from("pdflatex"), version: "test".into() }), ..Default::default() };
        let plan = plan(&project, &toolchain, Some(Engine::Latexmk)).unwrap();
        assert_eq!(plan.engine, Engine::PdfLatex);
    }

    #[test]
    fn a_requested_tex_engine_is_not_swapped_for_another() {
        let (_dir, project) = project();
        let toolchain = Toolchain { pdflatex: Some(Tool { path: PathBuf::from("pdflatex"), version: "test".into() }), ..toolchain() };
        assert!(matches!(plan(&project, &toolchain, Some(Engine::XeLatex)), Err(BuildError::MissingEngine("XeLaTeX"))));
        assert!(matches!(plan(&project, &toolchain, Some(Engine::LuaLatex)), Err(BuildError::MissingEngine("LuaLaTeX"))));
        let direct = Toolchain { latexmk: None, ..toolchain.clone() };
        assert_eq!(plan(&project, &direct, Some(Engine::PdfLatex)).unwrap().engine, Engine::PdfLatex);
    }

    #[test]
    fn latexmk_drives_a_requested_engine_when_both_are_installed() {
        let (_dir, project) = project();
        let tool = |name: &str| Some(Tool { path: PathBuf::from(name), version: "test".into() });
        let toolchain = Toolchain { pdflatex: tool("pdflatex"), xelatex: tool("xelatex"), lualatex: tool("lualatex"), ..toolchain() };
        for (engine, flag) in [(Engine::PdfLatex, "-pdf"), (Engine::XeLatex, "-xelatex"), (Engine::LuaLatex, "-lualatex")] {
            let plan = plan(&project, &toolchain, Some(engine)).unwrap();
            assert_eq!(plan.engine, Engine::Latexmk, "{engine:?}");
            assert!(plan.args.iter().any(|arg| arg == flag), "{engine:?}: {:?}", plan.args);
        }
    }

    /// A stand-in for pdfLaTeX: counts its runs in the project root, writes a label to the `.aux`
    /// (plus a `\bibcite` once a `.bbl` exists) and asks for a rerun on the first pass.
    #[cfg(unix)]
    fn fake_engine(dir: &Path, bibdata: bool) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("fake-pdflatex");
        let bib = if bibdata { "printf '\\\\bibdata{refs}\\n' >> \"$out/main.aux\"" } else { "" };
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nfor a; do case $a in -output-directory=*) out=${{a#-output-directory=}};; esac; done\n\
                 n=$(cat runs 2>/dev/null || echo 0); n=$((n+1)); echo $n > runs\n\
                 printf '\\\\relax\\n\\\\newlabel{{x}}{{{{1}}}}\\n' > \"$out/main.aux\"\n{bib}\n\
                 [ -f \"$out/main.bbl\" ] && printf '\\\\bibcite{{k}}{{1}}\\n' >> \"$out/main.aux\"\n\
                 if [ $n -eq 1 ]; then echo 'LaTeX Warning: Label(s) may have changed. Rerun to get cross-references right.' > \"$out/main.log\"; else echo ok > \"$out/main.log\"; fi\n\
                 printf '%%PDF-1.4' > \"$out/main.pdf\"\n"
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[cfg(unix)]
    #[test]
    fn a_direct_engine_reruns_until_references_settle() {
        let (dir, project) = project();
        let tools = tempfile::tempdir().unwrap();
        let direct = Toolchain { pdflatex: Some(Tool { path: fake_engine(tools.path(), false), version: "test".into() }), ..Default::default() };
        let plan = plan(&project, &direct, None).unwrap();
        assert_eq!(plan.engine, Engine::PdfLatex);
        let outcome = run(&plan, Arc::new(AtomicBool::new(false))).unwrap();
        assert!(outcome.success && outcome.pdf_ready);
        // Pass 1 asks for a rerun; pass 2 writes the same .aux, so the build stops there.
        assert_eq!(fs::read_to_string(dir.path().join("runs")).unwrap().trim(), "2");
    }

    #[cfg(unix)]
    #[test]
    fn a_direct_engine_runs_bibtex_and_then_settles() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, project) = project();
        let tools = tempfile::tempdir().unwrap();
        let bibtex = tools.path().join("fake-bibtex");
        // BibTeX runs in the staging directory, beside the .aux it reads.
        fs::write(&bibtex, "#!/bin/sh\n[ -f \"$1.aux\" ] && touch \"$1.bbl\"\n").unwrap();
        fs::set_permissions(&bibtex, fs::Permissions::from_mode(0o755)).unwrap();
        let direct = Toolchain {
            pdflatex: Some(Tool { path: fake_engine(tools.path(), true), version: "test".into() }),
            bibtex: Some(Tool { path: bibtex, version: "test".into() }),
            ..Default::default()
        };
        let plan = plan(&project, &direct, None).unwrap();
        let outcome = run(&plan, Arc::new(AtomicBool::new(false))).unwrap();
        assert!(outcome.success && outcome.pdf_ready);
        // Pass 1, BibTeX, pass 2 (adds \bibcite), pass 3 (unchanged).
        assert_eq!(fs::read_to_string(dir.path().join("runs")).unwrap().trim(), "3");
    }

    /// Runs the real pdfLaTeX and BibTeX when installed (latexmk is left out on purpose); skipped
    /// otherwise.
    #[test]
    fn real_pdflatex_without_latexmk_resolves_references_and_citations() {
        let detected = Toolchain::detect();
        if detected.pdflatex.is_none() || detected.bibtex.is_none() {
            return;
        }
        let direct = Toolchain { latexmk: None, ..detected };
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("sections")).unwrap();
        fs::write(
            dir.path().join("main.tex"),
            "\\documentclass{article}\n\\begin{document}\n\\tableofcontents\n\\section{One}\\label{s:one}\nSee \\ref{s:two} and \\cite{k}.\n\\include{sections/two}\n\\bibliographystyle{plain}\n\\bibliography{refs}\n\\end{document}\n",
        )
        .unwrap();
        fs::write(dir.path().join("sections/two.tex"), "\\section{Two}\\label{s:two}\nBack to \\ref{s:one}.\n").unwrap();
        fs::write(dir.path().join("refs.bib"), "@book{k, title={A Book}, author={Ann Author}, year={2026}, publisher={P}}\n").unwrap();
        let project = Project::open(dir.path()).unwrap();
        let plan = plan(&project, &direct, Some(Engine::PdfLatex)).unwrap();
        let outcome = run(&plan, Arc::new(AtomicBool::new(false))).unwrap();
        assert!(outcome.success && outcome.pdf_ready, "{}", outcome.stdout);
        let log = outcome.log.unwrap_or_default();
        assert!(!log.contains("undefined"), "{log}");
        assert!(!log_asks_rerun(&log), "{log}");
    }

    /// Runs the real pdfLaTeX and biber (biblatex) when installed, without latexmk; skipped
    /// otherwise.
    #[test]
    fn real_pdflatex_without_latexmk_runs_biber() {
        let detected = Toolchain::detect();
        if detected.pdflatex.is_none() || detected.biber.is_none() {
            return;
        }
        let direct = Toolchain { latexmk: None, ..detected };
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.tex"),
            "\\documentclass{article}\n\\usepackage[backend=biber]{biblatex}\n\\addbibresource{refs.bib}\n\\begin{document}\nSee \\cite{k}.\n\\printbibliography\n\\end{document}\n",
        )
        .unwrap();
        fs::write(dir.path().join("refs.bib"), "@book{k, title={A Book}, author={Ann Author}, year={2026}, publisher={P}}\n").unwrap();
        let project = Project::open(dir.path()).unwrap();
        let plan = plan(&project, &direct, Some(Engine::PdfLatex)).unwrap();
        let outcome = run(&plan, Arc::new(AtomicBool::new(false))).unwrap();
        assert!(outcome.success && outcome.pdf_ready, "{}", outcome.stdout);
        let log = outcome.log.unwrap_or_default();
        assert!(!log.contains("undefined"), "{log}");
        assert!(!log.to_lowercase().contains("rerun"), "{log}");
        assert!(outcome.bibliography_log.is_some_and(|blg| blg.contains("biber")));
    }

    #[test]
    fn first_pass_aux_with_only_boilerplate_needs_no_rerun() {
        let aux = |text: &str| vec![(PathBuf::from("main.aux"), text.to_string())];
        assert!(trivial_auxiliary(&aux("\\relax \n\\gdef \\@abspage@last{1}\n")));
        assert!(!trivial_auxiliary(&aux("\\relax\n\\newlabel{x}{{1}{1}}\n")));
        assert!(!trivial_auxiliary(&[(PathBuf::from("main.toc"), "\\contentsline {section}{1}\n".into())]));
        assert!(log_asks_rerun("LaTeX Warning: Label(s) may have changed. Rerun to get cross-references right."));
        assert!(!log_asks_rerun("Output written on main.pdf"));
    }

    #[test]
    fn user_build_options_add_only_their_flags() {
        let (_dir, project) = project();
        let options = BuildOptions { halt_on_error: true, draft: true };
        let latexmk = plan_trusted_with(&project, &toolchain(), None, options).unwrap();
        assert!(latexmk.args.iter().any(|arg| arg == "-halt-on-error"));
        assert!(latexmk.args.iter().any(|arg| arg == "-usepretex=\\PassOptionsToPackage{draft}{graphicx}"));
        let direct = Toolchain { pdflatex: Some(Tool { path: PathBuf::from("pdflatex"), version: "test".into() }), ..Default::default() };
        let pdflatex = plan_trusted_with(&project, &direct, Some(Engine::PdfLatex), options).unwrap();
        assert!(pdflatex.args.iter().any(|arg| arg == "-halt-on-error"));
        assert!(!pdflatex.args.iter().any(|arg| arg.starts_with("-usepretex")));
        let plain = plan_trusted(&project, &toolchain(), None).unwrap();
        assert!(!plain.args.iter().any(|arg| arg == "-halt-on-error" || arg.starts_with("-usepretex")));
    }

    #[test]
    fn math_preview_needs_an_engine_and_a_short_formula() {
        let cancel = AtomicBool::new(false);
        assert!(matches!(render_math(&Toolchain::default(), "$x$", "", &cancel), Err(BuildError::NoEngine)));
        let long = format!("${}$", "x".repeat(MATH_PREVIEW_LIMIT + 1));
        assert!(matches!(render_math(&Toolchain::default(), &long, "", &cancel), Err(BuildError::MathPreview(_))));
    }

    /// Runs the real engine when one is installed; skipped otherwise.
    #[test]
    fn math_preview_compiles_with_a_local_engine() {
        let toolchain = Toolchain::detect();
        if toolchain.pdflatex.is_none() && toolchain.lualatex.is_none() && toolchain.xelatex.is_none() {
            return;
        }
        let cancel = AtomicBool::new(false);
        let pdf = render_math(&toolchain, "\\[ \\R^n = \\sum_{i=1}^n x_i \\]", "\\newcommand{\\R}{\\mathbb{R}}", &cancel).unwrap().unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        let error = render_math(&toolchain, "$\\undefinedmacro$", "", &cancel).unwrap_err();
        assert!(error.to_string().contains("Undefined control sequence"), "{error}");
    }

    #[test]
    fn reports_no_engine() {
        let (_dir, project) = project();
        let error = plan(&project, &Toolchain::default(), None).unwrap_err();
        assert!(matches!(error, BuildError::NoEngine));
    }

    #[test]
    fn typst_requires_its_own_supported_tool() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.typ"), "Hello").unwrap();
        let project = Project::open(dir.path()).unwrap();
        let mut tools = toolchain();
        assert!(matches!(plan(&project, &tools, None), Err(BuildError::NoTypst)));
        tools.typst = Some(Tool { path: PathBuf::from("typst"), version: "typst 0.4.0".into() });
        assert!(matches!(plan(&project, &tools, None), Err(BuildError::UnsupportedTypst(_))));
        tools.typst.as_mut().unwrap().version = "typst 0.14.2 (abc)".into();
        let compiled = plan(&project, &tools, None).unwrap();
        assert_eq!(compiled.engine, Engine::Typst);
        assert!(compiled.args.iter().any(|arg| arg == "--diagnostic-format=short"));
        assert!(!compiled.args.iter().any(|arg| arg.starts_with("-synctex")));
        assert!(matches!(plan(&project, &tools, Some(Engine::Latexmk)), Err(BuildError::EngineMismatch { .. })));
    }

    #[test]
    fn privileged_options_require_trusted_planning() {
        let (dir, _) = project();
        fs::write(dir.path().join("typesetcraft.toml"), "shell-escape = true\nextra-args = ['-halt-on-error']\n").unwrap();
        let project = Project::open(dir.path()).unwrap();
        assert!(matches!(plan(&project, &toolchain(), None), Err(BuildError::RestrictedSettings)));
        let trusted = plan_trusted(&project, &toolchain(), None).unwrap();
        assert!(trusted.args.iter().any(|arg| arg == "-shell-escape"));
        assert!(trusted.args.iter().any(|arg| arg == "-halt-on-error"));
        assert!(!trusted.args.iter().any(|arg| arg == "-norc"));
    }

    #[cfg(unix)]
    #[test]
    fn publication_rejects_symlink_artifacts() {
        let (dir, project) = project();
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("elsewhere.pdf");
        let plan = plan(&project, &toolchain(), None).unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("main.pdf")).unwrap();
        assert!(matches!(artifact_paths(&project), Err(BuildError::InvalidPath(_))));
        assert!(matches!(run(&plan, Arc::new(AtomicBool::new(false))), Err(BuildError::InvalidPath(_))));
        assert!(!target.exists());
    }

    #[cfg(unix)]
    #[test]
    fn no_output_cannot_reuse_a_previous_build() {
        let (_dir, project) = project();
        let mut plan = plan(&project, &toolchain(), None).unwrap();
        plan.program = PathBuf::from("/bin/true");
        fs::write(&plan.pdf_path, b"previous PDF").unwrap();
        fs::write(&plan.log_path, b"previous log").unwrap();
        fs::write(plan.log_path.with_extension("blg"), b"previous bibliography log").unwrap();
        let outcome = run(&plan, Arc::new(AtomicBool::new(false))).unwrap();
        assert!(outcome.success);
        assert!(!outcome.pdf_ready && !outcome.synctex_ready);
        assert!(outcome.log.is_none() && outcome.bibliography_log.is_none());
        assert_eq!(fs::read(&plan.pdf_path).unwrap(), b"previous PDF");
        assert!(!fs::read_to_string(&plan.log_path).unwrap().contains("previous log"));
        assert!(fs::read(plan.log_path.with_extension("blg")).unwrap().is_empty());
    }
}
