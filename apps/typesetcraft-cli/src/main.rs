#![forbid(unsafe_code)]

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use serde_json::json;
use typesetcraft_bib::{Bibliography, IssueSeverity};
use typesetcraft_build::Toolchain;
use typesetcraft_engine::build_diagnostics;
use typesetcraft_log::{Diagnostic, Severity};
use typesetcraft_project::{Engine, FileKind, Project};
use typesetcraft_setup::{Component, Machine, SetupError, Stage};

struct Args {
    command: String,
    path: PathBuf,
    main: Option<PathBuf>,
    engine: Option<Engine>,
    json: bool,
    trusted: bool,
    /// `--timeout`: stop the build after this long.
    timeout: Option<Duration>,
}

/// How a command ended, as an exit code.
enum Outcome {
    Success,
    Failure,
    /// Stopped by Ctrl+C or SIGTERM: 130, as a shell reports SIGINT.
    Interrupted,
    /// Stopped by `--timeout`: 124, as `timeout(1)`.
    TimedOut,
}

impl From<bool> for Outcome {
    fn from(success: bool) -> Self {
        if success { Self::Success } else { Self::Failure }
    }
}

fn main() -> ExitCode {
    // The retex worker starts this program again; this must be first.
    if let Some(code) = typesetcraft_tex::worker_entry() {
        return code;
    }
    match run() {
        Ok(Outcome::Success) => ExitCode::SUCCESS,
        Ok(Outcome::Failure) => ExitCode::FAILURE,
        Ok(Outcome::Interrupted) => ExitCode::from(130),
        Ok(Outcome::TimedOut) => ExitCode::from(124),
        Err(message) => {
            eprintln!("typesetcraft-cli: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<Outcome, String> {
    match std::env::args().nth(1).as_deref() {
        Some("version" | "--version" | "-V") => {
            println!("typesetcraft-cli {}", env!("CARGO_PKG_VERSION"));
            return Ok(Outcome::Success);
        }
        Some("help" | "--help" | "-h") => {
            print_help();
            return Ok(Outcome::Success);
        }
        Some("setup") => return setup(std::env::args().skip(2).collect()),
        _ => {}
    }
    let args = parse_args()?;
    match args.command.as_str() {
        "build" => build(args),
        "retex" => retex(args),
        "diagnose" => diagnose(args).map(Outcome::from),
        "bib" => bibliography(args).map(Outcome::from),
        "mcp" => mcp(args),
        other => Err(format!("unknown command `{other}`; try `typesetcraft-cli help`")),
    }
}

fn parse_args() -> Result<Args, String> {
    let mut values: Vec<String> = std::env::args().skip(1).collect();
    if values.is_empty() {
        return Err("missing command; try `typesetcraft-cli help`".into());
    }
    let command = if values[0].starts_with('-') { "build".to_string() } else { values.remove(0) };
    let mut path = None;
    let mut main = None;
    let mut engine = None;
    let mut json = false;
    let mut trusted = false;
    let mut timeout = None;
    let mut rest = values.into_iter();
    while let Some(value) = rest.next() {
        match value.as_str() {
            "--json" => json = true,
            "--trust-project" => trusted = true,
            "--main" => main = Some(PathBuf::from(rest.next().ok_or("--main needs a file")?)),
            "--timeout" => {
                let seconds = rest.next().ok_or("--timeout needs a number of seconds")?;
                let seconds: f64 = seconds
                    .parse()
                    .ok()
                    .filter(|seconds: &f64| seconds.is_finite() && *seconds > 0.0)
                    .ok_or_else(|| format!("--timeout needs a positive number of seconds, not `{seconds}`"))?;
                timeout = Some(Duration::from_secs_f64(seconds));
            }
            "--engine" => {
                let name = rest.next().ok_or("--engine needs a name")?;
                engine = Some(Engine::parse(&name).ok_or_else(|| format!("unknown engine `{name}`"))?);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            value if value.starts_with('-') => return Err(format!("unknown option `{value}`")),
            value => {
                if path.is_some() {
                    return Err("only one project path is supported".into());
                }
                path = Some(PathBuf::from(value));
            }
        }
    }
    let path = path.ok_or_else(|| "missing project path".to_string())?;
    Ok(Args { command, path, main, engine, json, trusted, timeout })
}

fn project_from(args: &Args) -> Result<Project, String> {
    if args.path.is_file() {
        if args.main.is_some() {
            return Err("pass a source file or use --main with a project folder, not both".into());
        }
        let parent = args.path.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let main = args.path.file_name().ok_or("missing source filename")?;
        Project::open_with_main(parent, Some(Path::new(main)))
    } else {
        Project::open_with_main(&args.path, args.main.as_deref())
    }
    .map_err(|error| error.to_string())
}

/// Read-only MCP server over stdio; no write, shell or network tool is exposed.
fn mcp(args: Args) -> Result<Outcome, String> {
    let project = project_from(&args)?;
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    typesetcraft_mcp::serve(&project, stdin.lock(), stdout.lock()).map_err(|error| format!("mcp: {error}"))?;
    Ok(Outcome::Success)
}

fn build(args: Args) -> Result<Outcome, String> {
    let project = project_from(&args)?;
    if !args.trusted {
        return Err("build requires --trust-project; only use it for projects you trust".into());
    }
    let toolchain = Toolchain::detect();
    let plan = typesetcraft_build::plan_trusted(&project, &toolchain, args.engine).map_err(|error| error.to_string())?;
    // The compiler runs in a process group of its own, so the terminal's Ctrl+C reaches only this
    // process: it sets `cancel`, and `run` stops the compiler's whole group. A second Ctrl+C
    // exits at once.
    let cancel = Arc::new(AtomicBool::new(false));
    let interrupted = Arc::new(AtomicBool::new(false));
    {
        let (cancel, interrupted) = (cancel.clone(), interrupted.clone());
        ctrlc::set_handler(move || {
            if interrupted.swap(true, Ordering::SeqCst) {
                std::process::exit(130);
            }
            cancel.store(true, Ordering::SeqCst);
        })
        .map_err(|error| format!("could not install the Ctrl+C handler: {error}"))?;
    }
    let timed_out = Arc::new(AtomicBool::new(false));
    if let Some(limit) = args.timeout {
        let (cancel, timed_out) = (cancel.clone(), timed_out.clone());
        std::thread::spawn(move || {
            std::thread::sleep(limit);
            timed_out.store(true, Ordering::SeqCst);
            cancel.store(true, Ordering::SeqCst);
        });
    }
    let outcome = typesetcraft_build::run(&plan, cancel).map_err(|error| error.to_string())?;
    // Only a stop that happened while the compiler ran counts; one that fired after it finished
    // leaves the result as it was.
    let stopped_by = |flag: &AtomicBool| outcome.cancelled && flag.load(Ordering::SeqCst);
    let (interrupted, timed_out) = (stopped_by(&interrupted), stopped_by(&timed_out));
    let log = outcome.log.unwrap_or_else(|| format!("{}\n{}", outcome.stdout, outcome.stderr));
    let mut diagnostics = build_diagnostics(project.is_typst(), project.root(), &log, outcome.bibliography_log.as_deref());
    let success = outcome.success && outcome.pdf_ready;
    if !success && diagnostics.iter().all(|diagnostic| diagnostic.severity != Severity::Error) {
        let message = if timed_out {
            "the build was stopped by --timeout"
        } else if interrupted {
            "the build was interrupted"
        } else if outcome.success {
            "the compiler exited successfully but did not produce a PDF"
        } else {
            "the build failed; see the log for details"
        };
        diagnostics.push(Diagnostic::error(message));
    }
    if args.json {
        println!(
            "{}",
            json!({
                "ok": success,
                "cancelled": outcome.cancelled,
                "timedOut": timed_out,
                "pdf": success.then(|| plan.pdf_path.display().to_string()),
                "log": plan.log_path.display().to_string(),
                "durationMs": outcome.duration.as_millis(),
                "command": plan.command_line(),
                "diagnostics": diagnostics,
            })
        );
    } else {
        println!("$ {}", plan.command_line());
        let verdict = if success {
            "Build succeeded"
        } else if timed_out {
            "Build timed out"
        } else if interrupted {
            "Build interrupted"
        } else {
            "Build failed"
        };
        println!("{verdict} in {:.1}s", outcome.duration.as_secs_f64());
        if success {
            println!("PDF: {}", plan.pdf_path.display());
        }
        print_diagnostics(&diagnostics);
    }
    Ok(if timed_out {
        Outcome::TimedOut
    } else if interrupted {
        Outcome::Interrupted
    } else {
        success.into()
    })
}

/// Compiles with the experimental in-process engine (retex). Not the default: it needs the
/// worker sandbox and the machine's TeX Live, and still asks for `--trust-project`.
fn retex(args: Args) -> Result<Outcome, String> {
    let project = project_from(&args)?;
    if !args.trusted {
        return Err("retex requires --trust-project; only use it for projects you trust".into());
    }
    if project.is_typst() {
        return Err("the retex backend compiles LaTeX only; use build for Typst".into());
    }
    let artifacts = typesetcraft_build::artifact_paths(&project).map_err(|error| error.to_string())?;
    let root = project.root().to_path_buf();
    let main = project.main().strip_prefix(&root).unwrap_or(project.main()).to_string_lossy().into_owned();
    let compiler = typesetcraft_tex::Compiler::spawn(&root)?;
    let confinement = compiler.confinement();
    let mut request = typesetcraft_tex::Request::new(&root, main);
    request.timeout = args.timeout;
    let started = std::time::Instant::now();
    let pending = compiler.start(request)?;
    let interrupted = Arc::new(AtomicBool::new(false));
    let canceller = pending.canceller();
    {
        let interrupted = interrupted.clone();
        ctrlc::set_handler(move || {
            if interrupted.swap(true, Ordering::SeqCst) {
                std::process::exit(130);
            }
            canceller.cancel();
        })
        .map_err(|error| format!("could not install the Ctrl+C handler: {error}"))?;
    }
    let outcome = pending.wait();
    let duration = started.elapsed();
    let interrupted = outcome.cancelled && interrupted.load(Ordering::SeqCst);
    let success = outcome.pdf.is_some() && !outcome.has_errors();
    if !outcome.log.is_empty() {
        std::fs::write(&artifacts.log_path, &outcome.log).map_err(|error| format!("{}: {error}", artifacts.log_path.display()))?;
    }
    // A PDF with errors stays unpublished, as the external build keeps its last good PDF.
    if success {
        let pdf = outcome.pdf.as_deref().unwrap_or_default();
        std::fs::write(&artifacts.pdf_path, pdf).map_err(|error| format!("{}: {error}", artifacts.pdf_path.display()))?;
        if let Some(synctex) = &outcome.synctex {
            // retex reads LuaTeX's uncompressed `.synctex`; the project's artifact is gzipped.
            let gz = gzip(synctex)?;
            std::fs::write(&artifacts.synctex_path, gz).map_err(|error| format!("{}: {error}", artifacts.synctex_path.display()))?;
        }
    }
    if args.json {
        println!(
            "{}",
            json!({
                "ok": success,
                "backend": "retex",
                "confinement": confinement,
                "cancelled": outcome.cancelled,
                "timedOut": outcome.timed_out,
                "pdf": success.then(|| artifacts.pdf_path.display().to_string()),
                "log": artifacts.log_path.display().to_string(),
                "durationMs": duration.as_millis(),
                "pages": outcome.pages,
                "diagnostics": outcome.diagnostics,
            })
        );
    } else {
        println!("retex worker (sandbox: {confinement})");
        let verdict = if success {
            "Build succeeded"
        } else if outcome.timed_out {
            "Build timed out"
        } else if interrupted {
            "Build interrupted"
        } else {
            "Build failed"
        };
        println!("{verdict} in {:.1}s", duration.as_secs_f64());
        if success {
            println!("PDF: {}", artifacts.pdf_path.display());
        } else if outcome.pdf.is_some() {
            println!("Errors; the previous PDF was kept.");
        }
        print_diagnostics(&outcome.diagnostics);
    }
    Ok(if outcome.timed_out {
        Outcome::TimedOut
    } else if interrupted {
        Outcome::Interrupted
    } else {
        success.into()
    })
}

fn gzip(data: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Write;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).map_err(|error| format!("could not compress SyncTeX: {error}"))?;
    encoder.finish().map_err(|error| format!("could not compress SyncTeX: {error}"))
}

fn diagnose(args: Args) -> Result<bool, String> {
    let project = project_from(&args)?;
    let artifacts = typesetcraft_build::artifact_paths(&project).map_err(|error| error.to_string())?;
    let log_path = artifacts.log_path;
    let text = std::fs::read_to_string(&log_path).map_err(|error| format!("{}: {error}", log_path.display()))?;
    let bibliography_log = std::fs::read_to_string(&artifacts.bibliography_log_path).ok();
    let diagnostics = build_diagnostics(project.is_typst(), project.root(), &text, bibliography_log.as_deref());
    if args.json {
        println!("{}", json!({ "log": log_path.display().to_string(), "diagnostics": diagnostics }));
    } else {
        println!("Log: {}", log_path.display());
        print_diagnostics(&diagnostics);
    }
    Ok(diagnostics.iter().all(|diagnostic| diagnostic.severity != Severity::Error))
}

fn bibliography(args: Args) -> Result<bool, String> {
    let project = project_from(&args)?;
    let paths: Vec<PathBuf> = project.files().iter().filter(|file| file.kind == FileKind::Bib).map(|file| file.path.clone()).collect();
    let bibliography = Bibliography::load(paths);
    if args.json {
        let entries: Vec<_> = bibliography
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
        println!(
            "{}",
            json!({
                "ok": bibliography.error_count() == 0,
                "files": bibliography.files.len(),
                "entries": entries,
                "issues": bibliography.issues,
            })
        );
        return Ok(bibliography.error_count() == 0);
    }
    println!("Bibliography: {} entries in {} file(s)", bibliography.entry_count(), bibliography.files.len());
    for (file, entry) in bibliography.entries() {
        println!("{}  {}  {}", entry.key, entry.entry_type, entry.summary());
        println!("    {}", file.path.display());
    }
    for issue in &bibliography.issues {
        let level = match issue.severity {
            IssueSeverity::Error => "Error",
            IssueSeverity::Warning => "Warning",
        };
        println!("{level}: {}:{}: {}", issue.file.display(), issue.line, issue.message);
    }
    Ok(bibliography.error_count() == 0)
}

fn print_diagnostics(diagnostics: &[Diagnostic]) {
    if diagnostics.is_empty() {
        println!("No diagnostics.");
        return;
    }
    for diagnostic in diagnostics {
        let file = diagnostic.file.as_deref().unwrap_or("build");
        let location = match (diagnostic.line, diagnostic.column) {
            (Some(line), Some(column)) => format!(":{line}:{column}"),
            (Some(line), None) => format!(":{line}"),
            _ => String::new(),
        };
        println!("{}: {file}{location}: {}", diagnostic.severity.label(), diagnostic.message);
        if let Some(detail) = &diagnostic.detail {
            println!("    {detail}");
        }
    }
}

/// `setup [COMPONENT] [--yes] [--json]`: with no component, lists what is installed and what can
/// be; with one, shows exactly what would be downloaded and installs it after a yes.
fn setup(values: Vec<String>) -> Result<Outcome, String> {
    let mut component = None;
    let mut yes = false;
    let mut json = false;
    for value in values {
        match value.as_str() {
            "--yes" | "-y" => yes = true,
            "--json" => json = true,
            "--help" | "-h" => {
                print_help();
                return Ok(Outcome::Success);
            }
            value if value.starts_with('-') => return Err(format!("unknown option `{value}`")),
            value => {
                if component.is_some() {
                    return Err("setup installs one component at a time".into());
                }
                let ids: Vec<&str> = Component::ALL.iter().map(|component| component.id()).collect();
                component = Some(Component::parse(value).ok_or_else(|| format!("unknown component `{value}`; choose one of: {}", ids.join(", ")))?);
            }
        }
    }
    let machine = Machine::detect();
    let Some(component) = component else {
        return setup_status(&machine, json);
    };
    let plan = typesetcraft_setup::plan(component, &machine).map_err(|error| error.to_string())?;
    if !json {
        print_plan(&plan);
    }
    if !yes {
        use std::io::{BufRead, IsTerminal, Write};
        if json || !std::io::stdin().is_terminal() {
            return Err("nothing was downloaded; pass --yes to install without a question".into());
        }
        print!("Download and install? [y/N] ");
        std::io::stdout().flush().map_err(|error| error.to_string())?;
        let mut answer = String::new();
        std::io::stdin().lock().read_line(&mut answer).map_err(|error| error.to_string())?;
        if !matches!(answer.trim(), "y" | "Y" | "yes" | "Yes") {
            println!("Nothing was downloaded.");
            return Ok(Outcome::Failure);
        }
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let interrupted = Arc::new(AtomicBool::new(false));
    {
        let (cancel, interrupted) = (cancel.clone(), interrupted.clone());
        ctrlc::set_handler(move || {
            if interrupted.swap(true, Ordering::SeqCst) {
                std::process::exit(130);
            }
            cancel.store(true, Ordering::SeqCst);
        })
        .map_err(|error| format!("could not install the Ctrl+C handler: {error}"))?;
    }
    let mut last: Option<(Stage, u64)> = None;
    let result = typesetcraft_setup::install(&plan, &cancel, &mut |progress| {
        if json {
            return;
        }
        // One line per stage, and a line per 10 % while downloading or unpacking.
        let step = (progress.done * 10).checked_div(progress.total).unwrap_or(0);
        if last != Some((progress.stage, step)) {
            last = Some((progress.stage, step));
            if progress.total > 0 {
                eprintln!("{}: {:.1} / {:.1} MB", progress.stage.label(), mb(progress.done), mb(progress.total));
            } else {
                eprintln!("{}…", progress.stage.label());
            }
        }
    });
    let (ok, message) = match &result {
        Ok(installed) => (true, format!("Installed {} in {}: {}", plan.component.label(), installed.destination.display(), installed.version_line)),
        Err(error) => (false, error.to_string()),
    };
    if json {
        println!("{}", json!({ "ok": ok, "plan": plan.to_json(), "message": message }));
    } else if ok {
        println!("{message}");
    } else {
        eprintln!("typesetcraft-cli: {message}");
    }
    Ok(match result {
        Ok(_) => Outcome::Success,
        Err(SetupError::Cancelled) => Outcome::Interrupted,
        Err(_) => Outcome::Failure,
    })
}

fn setup_status(machine: &Machine, json: bool) -> Result<Outcome, String> {
    let rows = typesetcraft_setup::status(machine);
    if json {
        let rows: Vec<_> = rows.iter().map(typesetcraft_setup::Status::to_json).collect();
        println!("{}", json!({ "components": rows }));
        return Ok(Outcome::Success);
    }
    for row in &rows {
        let name = row.component.role();
        match (&row.installed, &row.plan) {
            (Some(path), _) => println!("{name:<7} installed: {}", path.display()),
            (None, Ok(plan)) => {
                println!("{name:<7} missing; `typesetcraft-cli setup {}` installs {} {}", plan.component.id(), plan.component.label(), plan.version)
            }
            (None, Err(error)) => println!("{name:<7} missing; {error}"),
        }
    }
    println!();
    println!("Nothing is downloaded until you run `typesetcraft-cli setup <component>` and confirm.");
    Ok(Outcome::Success)
}

fn print_plan(plan: &typesetcraft_setup::Plan) {
    println!("{} {}", plan.component.label(), plan.version);
    println!("  From:        {}", plan.origin());
    if let Some(size) = plan.download_size() {
        println!("  Download:    {:.1} MB", mb(size));
    }
    println!("  Installed:   about {:.0} MB", mb(plan.installed_estimate()));
    match plan.sha256() {
        Some(sha256) => println!("  SHA-256:     {sha256} (checked before unpacking)"),
        None => println!("  Integrity:   tlmgr checks each package against TeX Live's signed package database"),
    }
    println!("  Into:        {}", plan.destination.display());
    println!("  Licence:     {}", plan.component.licence());
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000.0
}

fn print_help() {
    println!("TypesetCraft CLI {}", env!("CARGO_PKG_VERSION"));
    println!();
    println!("Usage:");
    println!("  typesetcraft-cli build <project-or-file> --trust-project [--main FILE] [--engine ENGINE] [--timeout SECONDS] [--json]");
    println!("  typesetcraft-cli retex <project-or-file> --trust-project [--main FILE] [--timeout SECONDS] [--json]   (experimental)");
    println!("  typesetcraft-cli diagnose <project-or-file> [--main FILE] [--json]");
    println!("  typesetcraft-cli bib <project-or-file> [--json]");
    println!("  typesetcraft-cli mcp <project-or-file>   (read-only MCP server over stdio)");
    println!("  typesetcraft-cli setup [typst|tinytex|biber] [--yes] [--json]");
    println!("  typesetcraft-cli version");
    println!();
    println!("Engines: latexmk, pdflatex, xelatex, lualatex (.tex); typst (.typ).");
    println!("The CLI uses external TeX and Typst compilers. Only build projects you trust.");
    println!("`retex` is experimental: it runs the in-process engine in a sandbox with downloads off,");
    println!("using the TeX Live already installed, and keeps the same --trust-project gate.");
    println!();
    println!("Ctrl+C stops a build and its compiler processes (exit code 130); --timeout stops it");
    println!("after SECONDS (exit code 124).");
    println!();
    println!("`setup` lists the compilers this machine has. With a component it shows what would be");
    println!("downloaded (from where, how big, its SHA-256 and where it goes) and installs it for this");
    println!("user after a yes; the download is checked before it is unpacked.");
}
