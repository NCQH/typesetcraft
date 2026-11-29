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
        _ => {}
    }
    let args = parse_args()?;
    match args.command.as_str() {
        "build" => build(args),
        "diagnose" => diagnose(args).map(Outcome::from),
        "bib" => bibliography(args).map(Outcome::from),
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

fn print_help() {
    println!("TypesetCraft CLI {}", env!("CARGO_PKG_VERSION"));
    println!();
    println!("Usage:");
    println!("  typesetcraft-cli build <project-or-file> --trust-project [--main FILE] [--engine ENGINE] [--timeout SECONDS] [--json]");
    println!("  typesetcraft-cli diagnose <project-or-file> [--main FILE] [--json]");
    println!("  typesetcraft-cli bib <project-or-file> [--json]");
    println!("  typesetcraft-cli version");
    println!();
    println!("Engines: latexmk, pdflatex, xelatex, lualatex (.tex); typst (.typ).");
    println!("The CLI uses external TeX and Typst compilers. Only build projects you trust.");
    println!();
    println!("Ctrl+C stops a build and its compiler processes (exit code 130); --timeout stops it");
    println!("after SECONDS (exit code 124).");
}
