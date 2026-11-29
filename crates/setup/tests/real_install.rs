//! Real downloads from GitHub and CTAN, run by hand (they need the network and about 400 MB):
//!
//! ```sh
//! TYPESETCRAFT_SETUP_DIR=/some/empty/dir cargo test -p typesetcraft-setup --test real_install -- --ignored --nocapture
//! ```
//!
//! Installs TinyTeX-1 into `$TYPESETCRAFT_SETUP_DIR/.TinyTeX`, adds biber and biblatex with its
//! tlmgr, and builds a BibTeX and a BibLaTeX document with only those tools, whatever TeX the
//! machine already has.

// Helpers outside `#[test]` functions panic on purpose too.
#![allow(clippy::unwrap_used)]

use std::{fs, path::PathBuf, sync::atomic::AtomicBool};

use typesetcraft_build::{Tool, Toolchain};
use typesetcraft_project::Project;
use typesetcraft_setup::{Component, Machine, install, plan};

fn tool(bin: &std::path::Path, name: &str) -> Option<Tool> {
    let path = bin.join(name);
    path.is_file().then(|| Tool { path, version: String::new() })
}

fn build(toolchain: &Toolchain, root: &std::path::Path) {
    let project = Project::open(root).unwrap();
    let plan = typesetcraft_build::plan_trusted(&project, toolchain, None).unwrap();
    println!("$ {}", plan.command_line());
    let outcome = typesetcraft_build::run(&plan, std::sync::Arc::new(AtomicBool::new(false))).unwrap();
    assert!(outcome.success && outcome.pdf_ready, "{}\n{}\n{:?}", outcome.stdout, outcome.stderr, outcome.log);
}

#[test]
#[ignore = "downloads TinyTeX and biber"]
fn tinytex_and_biber_build_documents() {
    let Some(base) = std::env::var_os("TYPESETCRAFT_SETUP_DIR").map(PathBuf::from) else {
        eprintln!("set TYPESETCRAFT_SETUP_DIR to an empty folder");
        return;
    };
    let root = base.join(".TinyTeX");
    let mut machine = Machine { toolchain: Toolchain::default(), typst_dir: None, tinytex_dir: Some(root.clone()) };
    let report = |progress: typesetcraft_setup::Progress| {
        if progress.done == 0 || progress.done == progress.total {
            println!("{:?} {} / {}", progress.stage, progress.done, progress.total);
        }
    };
    let started = std::time::Instant::now();
    // Kept from an earlier run: only the biber step is repeated.
    if !root.is_dir() {
        let tinytex = plan(Component::TinyTex, &machine).unwrap();
        let installed = install(&tinytex, &AtomicBool::new(false), &mut |progress| report(progress)).unwrap();
        println!("TinyTeX in {:?}: {}", started.elapsed(), installed.version_line);
    }

    let bin = typesetcraft_build::tinytex_bin_dir(&root).unwrap();
    let mut toolchain = Toolchain {
        latexmk: tool(&bin, "latexmk"),
        pdflatex: tool(&bin, "pdflatex"),
        xelatex: tool(&bin, "xelatex"),
        lualatex: tool(&bin, "lualatex"),
        bibtex: tool(&bin, "bibtex"),
        biber: None,
        typst: None,
    };
    assert!(toolchain.latexmk.is_some() && toolchain.xelatex.is_some() && toolchain.lualatex.is_some() && toolchain.bibtex.is_some());

    let samples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample");
    let work = tempfile::tempdir().unwrap();
    for name in ["hello", "bibliography"] {
        let copy = work.path().join(name);
        copy_dir(&samples.join(name), &copy);
        build(&toolchain, &copy);
    }

    machine.toolchain = toolchain.clone();
    let started = std::time::Instant::now();
    let biber = plan(Component::Biber, &machine).unwrap();
    let installed = install(&biber, &AtomicBool::new(false), &mut |progress| report(progress)).unwrap();
    println!("biber in {:?}: {}", started.elapsed(), installed.version_line);
    toolchain.biber = tool(&bin, "biber");
    let biblatex = work.path().join("biblatex");
    fs::create_dir_all(&biblatex).unwrap();
    fs::write(
        biblatex.join("main.tex"),
        "\\documentclass{article}\n\\usepackage[backend=biber]{biblatex}\n\\addbibresource{refs.bib}\n\\begin{document}\nSee~\\cite{note}.\n\\printbibliography\n\\end{document}\n",
    )
    .unwrap();
    fs::write(biblatex.join("refs.bib"), "@misc{note, author = {Doe, Jane}, title = {A Note}, year = {2026}}\n").unwrap();
    build(&toolchain, &biblatex);
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else if path.extension().is_none_or(|extension| extension != "pdf") {
            fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}
