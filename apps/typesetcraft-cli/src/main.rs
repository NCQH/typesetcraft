#![forbid(unsafe_code)]

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Arc, atomic::AtomicBool},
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
}

fn main() -> ExitCode {
    match run() {
        Ok(success) => {
            if success {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(message) => {
            eprintln!("typesetcraft-cli: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<bool, String> {
    match std::env::args().nth(1).as_deref() {
        Some("version" | "--version" | "-V") => {
            println!("typesetcraft-cli {}", env!("CARGO_PKG_VERSION"));
            return Ok(true);
        }
        Some("help" | "--help" | "-h") => {
            print_help();
            return Ok(true);
        }
        _ => {}
    }
    let args = parse_args()?;
    match args.command.as_str() {
        "build" => build(args),
        "diagnose" => diagnose(args),
        "bib" => bibliography(args),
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
    let mut rest = values.into_iter();
    while let Some(value) = rest.next() {
        match value.as_str() {
            "--json" => json = true,
            "--trust-project" => trusted = true,
            "--main" => main = Some(PathBuf::from(rest.next().ok_or("--main needs a file")?)),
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
    Ok(Args { command, path, main, engine, json, trusted })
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

fn build(args: Args) -> Result<bool, String> {
    let project = project_from(&args)?;
    if !args.trusted {
        return Err("build requires --trust-project; only use it for projects you trust".into());
    }
    let toolchain = Toolchain::detect();
    let plan = typesetcraft_build::plan_trusted(&project, &toolchain, args.engine).map_err(|error| error.to_string())?;
    let outcome = typesetcraft_build::run(&plan, Arc::new(AtomicBool::new(false))).map_err(|error| error.to_string())?;
    let log = outcome.log.unwrap_or_else(|| format!("{}\n{}", outcome.stdout, outcome.stderr));
    let mut diagnostics = build_diagnostics(project.is_typst(), project.root(), &log, outcome.bibliography_log.as_deref());
    let success = outcome.success && outcome.pdf_ready;
    if !success && diagnostics.iter().all(|diagnostic| diagnostic.severity != Severity::Error) {
        let message =
            if outcome.success { "the compiler exited successfully but did not produce a PDF" } else { "the build failed; see the log for details" };
        diagnostics.push(Diagnostic::error(message));
    }
    if args.json {
        println!(
            "{}",
            json!({
                "ok": success,
                "cancelled": outcome.cancelled,
                "pdf": success.then(|| plan.pdf_path.display().to_string()),
                "log": plan.log_path.display().to_string(),
                "durationMs": outcome.duration.as_millis(),
                "command": plan.command_line(),
                "diagnostics": diagnostics,
            })
        );
    } else {
        println!("$ {}", plan.command_line());
        println!("{} in {:.1}s", if success { "Build succeeded" } else { "Build failed" }, outcome.duration.as_secs_f64());
        if success {
            println!("PDF: {}", plan.pdf_path.display());
        }
        print_diagnostics(&diagnostics);
    }
    Ok(success)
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
    println!("  typesetcraft-cli build <project-or-file> --trust-project [--main FILE] [--engine ENGINE] [--json]");
    println!("  typesetcraft-cli diagnose <project-or-file> [--main FILE] [--json]");
    println!("  typesetcraft-cli bib <project-or-file> [--json]");
    println!("  typesetcraft-cli version");
    println!();
    println!("Engines: latexmk, pdflatex, xelatex, lualatex (.tex); typst (.typ).");
    println!("The CLI uses external TeX and Typst compilers. Only build projects you trust.");
}
