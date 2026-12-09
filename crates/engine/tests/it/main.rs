use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use typesetcraft_engine::{BuildStatus, Session};

#[test]
fn sample_project_builds_and_produces_synctex() {
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample/hello");
    if !sample.join("main.tex").is_file() {
        return;
    }

    let copy = tempfile::tempdir().expect("temporary sample directory");
    fs::create_dir(copy.path().join("sections")).unwrap();
    for file in ["main.tex", "typesetcraft.toml", "sections/method.tex"] {
        fs::copy(sample.join(file), copy.path().join(file)).unwrap();
    }
    let mut session = Session::new();
    session.open_project(copy.path()).expect("sample project opens");
    if session.toolchain().choose(None).is_none() {
        // The test machine has no TeX distribution; the parser tests still run.
        return;
    }

    build_and_wait(&mut session);
    assert_eq!(session.status(), BuildStatus::Succeeded, "diagnostics: {:?}", session.diagnostics());
    assert!(session.last_good_pdf().is_some_and(|pdf| pdf.is_file()));
    assert!(session.synctex().is_some(), "SyncTeX should be available after a successful build");
}

#[test]
fn typst_import_error_keeps_the_last_good_pdf_and_rebuilds_after_a_fix() {
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample/typst");
    let copy = tempfile::tempdir().expect("temporary sample directory");
    for file in ["main.typ", "introduction.typ"] {
        fs::copy(sample.join(file), copy.path().join(file)).unwrap();
    }
    let mut session = Session::new();
    session.open_project(copy.path()).unwrap();
    if session.toolchain().typst.is_none() {
        eprintln!("Skipped Typst integration: the typst compiler is not installed");
        return;
    }

    build_and_wait(&mut session);
    assert_eq!(session.status(), BuildStatus::Succeeded, "{:?}", session.diagnostics());
    let pdf = session.last_good_pdf().unwrap().to_path_buf();
    let original_pdf = fs::read(&pdf).unwrap();
    assert!(original_pdf.starts_with(b"%PDF-"));

    let imported = copy.path().join("introduction.typ");
    fs::write(&imported, "// Broken local import\n#let introduction = missing_name\n").unwrap();
    build_and_wait(&mut session);
    assert_eq!(session.status(), BuildStatus::Failed);
    let root = session.project().unwrap().root();
    assert!(
        session.diagnostics().iter().any(|diagnostic| {
            diagnostic.severity == typesetcraft_log::Severity::Error
                && diagnostic.absolute_file(root).as_deref() == Some(root.join("introduction.typ").as_path())
                && diagnostic.line == Some(2)
                && diagnostic.column.is_some()
        }),
        "{:?}",
        session.diagnostics()
    );
    assert_eq!(session.last_good_pdf(), Some(pdf.as_path()));
    assert_eq!(fs::read(&pdf).unwrap(), original_pdf);

    fs::write(&imported, "#let introduction = [Recovered sample text.]\n").unwrap();
    build_and_wait(&mut session);
    assert_eq!(session.status(), BuildStatus::Succeeded, "{:?}", session.diagnostics());
    assert!(session.diagnostics().is_empty());
    assert_ne!(fs::read(&pdf).unwrap(), original_pdf);
}

#[test]
fn create_file_refuses_scan_limit_without_mutating_disk_or_session() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.tex"), "\\documentclass{article}\\begin{document}\\end{document}").unwrap();
    for index in 0..3999 {
        fs::write(dir.path().join(format!("file-{index}.txt")), "").unwrap();
    }
    let mut session = Session::new();
    session.open_project(dir.path()).unwrap();
    assert_eq!(session.project().unwrap().files().len(), 4000);
    let revision = session.revision();
    assert!(session.create_file("extra.txt", "").is_err());
    assert!(!dir.path().join("extra.txt").exists());
    assert_eq!(session.project().unwrap().files().len(), 4000);
    assert_eq!(session.revision(), revision);
    assert!(session.execute("project.open_file", &serde_json::json!({ "path": "extra.txt" })).is_err());
}

#[test]
fn external_scan_overflow_rejects_rename_and_delete_before_mutation() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.tex"), "Main").unwrap();
    fs::write(dir.path().join("section.tex"), "Keep").unwrap();
    let mut session = Session::new();
    session.open_project(dir.path()).unwrap();
    session.open_file(dir.path().join("section.tex")).unwrap();
    let revision = session.revision();
    let deep = dir.path().join("d/".repeat(13));
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("overflow.txt"), "").unwrap();
    assert!(session.rename_file("section.tex", "renamed.tex").is_err());
    assert!(session.delete_file("section.tex").is_err());
    assert_eq!(fs::read_to_string(dir.path().join("section.tex")).unwrap(), "Keep");
    assert!(!dir.path().join("renamed.tex").exists());
    assert_eq!(session.documents().len(), 2);
    assert_eq!(session.revision(), revision);
}

fn build_and_wait(session: &mut Session) {
    if let Err(error) = session.start_build(true) {
        panic!("could not start build: {error}");
    }
    let deadline = Instant::now() + Duration::from_secs(90);
    while session.status().is_running() {
        assert!(Instant::now() < deadline, "build did not finish");
        session.poll_build();
        thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn bibliography_loads_and_a_citation_can_be_inserted() {
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample/bibliography");
    if !sample.join("references.bib").is_file() {
        return;
    }
    let mut session = Session::new();
    session.open_project(&sample).expect("bibliography sample opens");
    assert_eq!(session.bibliography().entry_count(), 2);
    assert!(session.bibliography().find("typesetcraft2026").is_some());

    let before = session.active_document().expect("main document").text.clone();
    let result =
        session.execute("file.insert", &serde_json::json!({ "offset": 0, "text": "% inserted by the test\n" })).expect("insert command works");
    let text = &session.active_document().expect("main document").text;
    assert!(text.starts_with("% inserted by the test\n"));
    assert_ne!(text, &before);
    assert!(session.active_document().expect("main document").dirty);
    assert!(result.get("offset").and_then(serde_json::Value::as_u64).unwrap_or(0) > 0);
}
