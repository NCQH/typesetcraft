use super::*;
use crate::tree::TreeAction;
use eframe::App as _;

/// A context with the craft-ui runtime and AccessKit, as the desktop host provides them.
fn host_context() -> egui::Context {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    craft_ui::shell::embed::before_input(&ctx, |_| craft_ui::runtime::frame::FrameInput::new(crate::theme::root_env(craft_theme::Mode::Light)));
    ctx
}

#[test]
fn every_template_has_a_main_file_and_content() {
    for kind in [
        TemplateKind::Article,
        TemplateKind::Report,
        TemplateKind::Letter,
        TemplateKind::Book,
        TemplateKind::Beamer,
        TemplateKind::TypstNote,
        TemplateKind::TypstReport,
        TemplateKind::TypstLetter,
    ] {
        assert!(kind.content().len() > 20, "{:?}", kind.label());
        assert_eq!(
            kind.file(),
            if matches!(kind, TemplateKind::TypstNote | TemplateKind::TypstReport | TemplateKind::TypstLetter) { "main.typ" } else { "main.tex" }
        );
    }
    assert!(TemplateKind::Beamer.content().contains("beamer"));
    assert!(TemplateKind::TypstReport.content().contains("#set page"));
    assert!(TemplateKind::Report.content().starts_with("\\documentclass{report}"));
    assert!(TemplateKind::Letter.content().starts_with("\\documentclass{letter}"));
    assert!(!TemplateKind::Report.content().contains("\\\\documentclass"));
}

#[test]
fn opening_current_project_section_keeps_root_main_and_existing_tabs() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("sections")).unwrap();
    std::fs::write(dir.path().join("main.tex"), "Main").unwrap();
    let section = dir.path().join("sections/method.tex");
    std::fs::write(&section, "Method").unwrap();
    let mut app = TypesetCraftApp::empty();
    assert!(app.open_project(dir.path().to_path_buf(), Some("main.tex".into()), false));
    let main = app.session.project().unwrap().main().to_path_buf();
    app.open_path(&host_context(), section);
    assert_eq!(app.session.project().unwrap().main(), main);
    assert_eq!(app.session.documents().len(), 2);
}

#[test]
fn library_remembers_selected_main_without_persisting_trust() {
    let dir = tempfile::tempdir().unwrap();
    let library = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.tex"), "Main").unwrap();
    std::fs::write(dir.path().join("paper.tex"), "Paper").unwrap();
    let mut app = TypesetCraftApp::empty();
    app.store = Some(typesetcraft_project::ProjectStore::open(library.path()).unwrap());
    assert!(app.open_project(dir.path().to_path_buf(), Some("paper.tex".into()), false));
    drop(app);
    let mut app = TypesetCraftApp::empty();
    app.store = Some(typesetcraft_project::ProjectStore::open(library.path()).unwrap());
    assert!(app.open_project(dir.path().to_path_buf(), None, false));
    assert_eq!(app.session.project().unwrap().main_relative(), "paper.tex");
    assert!(!app.build_trusted);
}

#[test]
fn new_project_conflicts_and_invalid_config_leave_files_untouched() {
    let ctx = host_context();
    let mut app = TypesetCraftApp::empty();
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    std::fs::write(&main, "sentinel").unwrap();
    app.finish_release(&ctx, Release::NewProject(dir.path().to_path_buf(), TemplateKind::Beamer), false);
    assert!(app.toast.as_ref().unwrap().error);
    assert!(app.session.project().is_none());
    assert_eq!(std::fs::read_to_string(&main).unwrap(), "sentinel");
    std::fs::remove_file(&main).unwrap();
    std::fs::write(dir.path().join("typesetcraft.toml"), "[invalid").unwrap();
    app.finish_release(&ctx, Release::NewProject(dir.path().to_path_buf(), TemplateKind::Article), false);
    assert!(!main.exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn new_project_publishes_selected_template_and_dashboard_keeps_dirty_session() {
    let ctx = host_context();
    let dir = tempfile::tempdir().unwrap();
    let mut app = TypesetCraftApp::empty();
    app.finish_release(&ctx, Release::NewProject(dir.path().to_path_buf(), TemplateKind::Beamer), false);
    assert_eq!(std::fs::read_to_string(dir.path().join("main.tex")).unwrap(), TemplateKind::Beamer.content());
    let doc = app.session.document_mut(0).unwrap();
    doc.text.push_str("dirty");
    doc.dirty = true;
    app.request_release(&ctx, Release::Dashboard);
    assert_eq!(app.screen, Screen::Dashboard);
    assert!(app.session.document(0).unwrap().dirty);
    assert!(app.session.document(0).unwrap().text.ends_with("dirty"));
}

#[test]
fn automatic_main_does_not_override_changed_config_and_stale_override_falls_back() {
    let dir = tempfile::tempdir().unwrap();
    let library = tempfile::tempdir().unwrap();
    for name in ["main.tex", "paper.tex"] {
        std::fs::write(dir.path().join(name), "source").unwrap();
    }
    let config = dir.path().join("typesetcraft.toml");
    std::fs::write(&config, "main = 'main.tex'\n").unwrap();
    let mut app = TypesetCraftApp::empty();
    app.store = Some(typesetcraft_project::ProjectStore::open(library.path()).unwrap());
    assert!(app.open_project(dir.path().to_path_buf(), None, false));
    assert!(app.store.as_ref().unwrap().list()[0].main.is_none());
    std::fs::write(&config, "main = 'paper.tex'\n").unwrap();
    assert!(app.open_project(dir.path().to_path_buf(), None, false));
    assert_eq!(app.session.project().unwrap().main_relative(), "paper.tex");
    let id = app.store.as_ref().unwrap().list()[0].id.clone();
    app.store.as_mut().unwrap().set_main(&id, "missing.tex".into()).unwrap();
    assert!(app.open_project(dir.path().to_path_buf(), None, false));
    assert_eq!(app.session.project().unwrap().main_relative(), "paper.tex");
}

#[test]
fn renamed_explicit_main_is_persisted_in_library() {
    let dir = tempfile::tempdir().unwrap();
    let library = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.tex"), "source").unwrap();
    let mut app = TypesetCraftApp::empty();
    app.store = Some(typesetcraft_project::ProjectStore::open(library.path()).unwrap());
    assert!(app.open_project(dir.path().to_path_buf(), Some("main.tex".into()), false));
    app.apply_file_action(FileActionState {
        action: FileAction::Rename,
        path: "paper.tex".into(),
        target: Some("main.tex".into()),
        error: None,
        focus: false,
    });
    assert_eq!(app.store.as_ref().unwrap().list()[0].main.as_deref(), Some(Path::new("paper.tex")));
    assert!(app.open_project(dir.path().to_path_buf(), None, false));
    assert_eq!(app.session.project().unwrap().main_relative(), "paper.tex");
}

#[test]
fn failed_new_project_open_preserves_publication_and_reports_location() {
    let dir = tempfile::tempdir().unwrap();
    let old = tempfile::tempdir().unwrap();
    std::fs::write(old.path().join("main.tex"), "old").unwrap();
    let mut app = TypesetCraftApp::empty();
    assert!(app.open_project(old.path().to_path_buf(), None, false));
    let document = app.session.document_mut(0).unwrap();
    document.text.push_str(" unsaved");
    document.dirty = true;
    app.finish_release(&host_context(), Release::NewProject(dir.path().to_path_buf(), TemplateKind::Article), false);
    assert_eq!(std::fs::read_to_string(dir.path().join("main.tex")).unwrap(), TemplateKind::Article.content());
    assert!(app.toast.as_ref().unwrap().error);
    assert!(app.toast.as_ref().unwrap().message.contains(&dir.path().join("main.tex").display().to_string()));
    assert_eq!(app.session.document(0).unwrap().text, "old unsaved");
    assert!(app.session.document(0).unwrap().dirty);
}

#[test]
fn new_project_at_scan_limit_does_not_publish_main() {
    let dir = tempfile::tempdir().unwrap();
    for index in 0..4000 {
        std::fs::write(dir.path().join(format!("file{index}.txt")), "").unwrap();
    }
    let mut app = TypesetCraftApp::empty();
    app.finish_release(&host_context(), Release::NewProject(dir.path().to_path_buf(), TemplateKind::Article), false);
    assert!(!dir.path().join("main.tex").exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 4000);
    assert!(app.toast.as_ref().unwrap().error);
}

#[test]
fn import_success_warning_is_shown_instead_of_plain_success() {
    let mut app = TypesetCraftApp::empty();
    app.notify("Imported file");
    app.show_file_mutation_warning(&serde_json::json!({"warning": "scan limit reached\nsecond warning"}));
    let toast = app.toast.as_ref().unwrap();
    assert!(toast.error);
    assert!(toast.message.contains("scan limit reached"));
    assert!(toast.message.contains("second warning"));
}

#[test]
fn import_batch_distinguishes_total_failure_from_partial_success() {
    let mut app = TypesetCraftApp::empty();
    app.finish_import_batch(&[], &["already exists".into()]);
    assert_eq!(app.toast.as_ref().unwrap().message, "already exists");
    app.finish_import_batch(&["copied.tex".into()], &["second import failed".into()]);
    let toast = app.toast.as_ref().unwrap();
    assert!(toast.error);
    assert!(toast.message.contains("copied.tex"));
    assert!(toast.message.contains("second import failed"));
    app.show_file_mutation_warning(&serde_json::json!({"warning": "recovery checkpoint failed"}));
    assert!(!app.toast.as_ref().unwrap().message.contains("project scan failed"));
    assert!(app.toast.as_ref().unwrap().message.contains("recovery checkpoint failed"));
}

#[test]
fn open_project_switches_to_the_editor_screen() {
    let mut app = TypesetCraftApp::empty();
    app.screen = Screen::Dashboard;
    assert!(app.open_project(sample_dir().unwrap(), None, false));
    assert_eq!(app.screen, Screen::Editor);
}

#[test]
fn corrupt_recovery_is_reported_when_desktop_opens_disk_sources() {
    let project = tempfile::tempdir().unwrap();
    let recovery = tempfile::tempdir().unwrap();
    let main = project.path().join("main.tex");
    std::fs::write(&main, "\\documentclass{article}\n\\begin{document}Disk source\\end{document}\n").unwrap();
    {
        let mut session = Session::with_recovery(recovery.path().to_path_buf());
        session.open_project(project.path()).unwrap();
    }
    let folder = std::fs::read_dir(recovery.path()).unwrap().map(|entry| entry.unwrap().path()).find(|path| path.is_dir()).unwrap();
    std::fs::write(folder.join("drafts.json"), b"{broken draft").unwrap();
    let mut app = TypesetCraftApp::empty();
    app.session = Session::with_recovery(recovery.path().to_path_buf());
    assert!(app.open_project(project.path().to_path_buf(), None, false));
    assert_eq!(app.screen, Screen::Editor);
    let toast = app.toast.as_ref().expect("recovery warning must be visible");
    assert!(toast.error);
    assert!(toast.message.contains("drafts-invalid-"));
    assert!(toast.message.contains(&folder.display().to_string()));
    assert!(app.session.document(0).unwrap().text.contains("Disk source"));
    assert_eq!(std::fs::read_to_string(main).unwrap(), "\\documentclass{article}\n\\begin{document}Disk source\\end{document}\n");
}

/// The editor shell, editor-only so the PDF's background render cannot make it flaky.
fn editor_snapshot(theme: egui::Theme, name: &str) {
    editor_snapshot_with(theme, name, false);
}

/// The P2b spike editor must draw the same picture as `TextEdit`.
#[test]
fn snapshot_line_editor_matches_text_edit() {
    editor_snapshot_with(egui::Theme::Dark, "editor-dark", true);
    editor_snapshot_with(egui::Theme::Light, "editor-light", true);
}

fn editor_snapshot_with(theme: egui::Theme, name: &str, line_editor: bool) {
    if let Some(image) = editor_image(theme, line_editor, false) {
        crate::snapshots::compare(name, &image);
    }
}

/// Both editors underline a misspelled word the same way.
#[test]
fn line_editor_underlines_spelling_like_text_edit() {
    let (Some(classic), Some(spike), Some(plain)) =
        (editor_image(egui::Theme::Dark, false, true), editor_image(egui::Theme::Dark, true, true), editor_image(egui::Theme::Dark, true, false))
    else {
        return;
    };
    let changed = |a: &image::RgbaImage, b: &image::RgbaImage| {
        a.pixels().zip(b.pixels()).filter(|(x, y)| x.0.iter().zip(y.0.iter()).any(|(p, q)| p.abs_diff(*q) > 40)).count()
    };
    assert!(changed(&spike, &plain) > 20, "the underline is drawn");
    assert!(changed(&classic, &spike) <= 20, "{} pixels differ from TextEdit", changed(&classic, &spike));
}

/// The editor screen of the sample project; with `spelling`, "Sample" in the title is marked.
fn editor_image(theme: egui::Theme, line_editor: bool, spelling: bool) -> Option<image::RgbaImage> {
    let _gpu = crate::snapshots::gpu_lock();
    let mut app = TypesetCraftApp::empty();
    if line_editor {
        app.line_editor = Some(line_editor::LineEditor::default());
    }
    app.autosave = false;
    app.open_project(sample_dir().unwrap(), None, false);
    app.screen = Screen::Editor;
    app.pane_layout = PaneLayout::EditorOnly;
    app.toast = None;
    // The outline normally loads after a 300 ms pause; load it now so the picture never
    // depends on how fast the machine runs the frames.
    let outline = app.session.execute("project.outline", &serde_json::json!({})).unwrap();
    app.outline = serde_json::from_value(outline["entries"].clone()).unwrap_or_default();
    app.outline_revision = Some(app.session.revision());
    if spelling {
        let document = app.session.active_document().unwrap();
        let start = document.text[..document.text.find("Sample}").unwrap()].chars().count();
        app.spell_path = Some(document.path.clone());
        app.spell_issues =
            vec![SpellIssue { word: "Sample".into(), line: 6, column: 0, start, end: start + "Sample".len(), suggestions: Vec::new() }];
        app.spell_revision = Some(app.session.revision());
    }
    let mut frame = eframe::Frame::_new_kittest();
    let mut harness = egui_kittest::Harness::builder()
        .with_context(crate::snapshots::context())
        .with_size(egui::vec2(1280.0, 720.0))
        .with_theme(theme)
        .wgpu()
        .build_ui(|ui| app.ui(ui, &mut frame));
    for _ in 0..6 {
        crate::fonts::craft_input(&harness.ctx);
        harness.step();
    }
    crate::snapshots::render(&mut harness)
}

/// The sample's PDF in the split layout, zoomed in `steps` times (×1.2 each), as a 1280×720
/// harness; `None` without the sample's built PDF.
fn zoomed_pdf_app(steps: usize) -> Option<(tempfile::TempDir, TypesetCraftApp)> {
    let sample = sample_dir().filter(|sample| sample.join("main.pdf").is_file())?;
    let copy = sample_copy();
    std::fs::copy(sample.join("main.pdf"), copy.path().join("main.pdf")).unwrap();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    app.pane_layout = PaneLayout::Split;
    app.toast = None;
    app.load_pdf();
    for _ in 0..steps {
        app.pdf.zoom_in();
    }
    Some((copy, app))
}

fn wheel(delta: egui::Vec2) -> egui::Event {
    egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta,
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    }
}

/// A PDF zoomed past its pane's width scrolls sideways inside the PDF card. It must not paint over
/// the gap at the window's right edge (egui clips a vertical-only scroll area only vertically), and
/// its left edge must be reachable, not cut off by centring the page in a narrower pane.
/// Needs the sample's built PDF; skipped without one or without a renderer.
#[test]
fn pdf_zoomed_in_stays_inside_its_card() {
    let _gpu = crate::snapshots::gpu_lock();
    // About 190 %: wider than the pane, within the test renderer's 2048 px texture limit.
    let Some((_copy, mut app)) = zoomed_pdf_app(4) else { return };
    let mut frame = eframe::Frame::_new_kittest();
    let mut harness = egui_kittest::Harness::builder()
        .with_context(crate::snapshots::context())
        .with_size(egui::vec2(1280.0, 720.0))
        .with_theme(egui::Theme::Dark)
        .wgpu()
        .build_ui(|ui| app.ui(ui, &mut frame));
    for _ in 0..6 {
        crate::fonts::craft_input(&harness.ctx);
        harness.step();
    }
    let Some(image) = crate::snapshots::render(&mut harness) else { return };
    let (width, height) = image.dimensions();
    let rgb = |image: &image::RgbaImage, x: u32, y: u32| -> [u8; 3] {
        let [r, g, b, _] = image.get_pixel(x, y).0;
        [r, g, b]
    };
    // The window's own edge is black past the frame; the frame's colour is the gap left of the rail.
    let left_gap = (0..width).find(|&x| rgb(&image, x, 400) != [0, 0, 0]).expect("window content");
    let frame_colour = rgb(&image, left_gap, 400);
    let right_end = (0..width).rev().find(|&x| rgb(&image, x, 400) != [0, 0, 0]).expect("window content");
    // The gap right of the PDF card shows the frame on every row between the bars, never the page.
    let spilled: Vec<u32> = (60..height - 40).filter(|&y| (right_end - 3..=right_end).any(|x| rgb(&image, x, y) != frame_colour)).collect();
    assert!(spilled.is_empty(), "the zoomed page paints over the gap right of the PDF card on rows {:?}…", &spilled[..spilled.len().min(5)]);
    // Scrolled all the way left, the canvas shows before the page's left edge, just inside the card.
    let gap_start = (width / 2..right_end).find(|&x| rgb(&image, x, 400) == frame_colour).expect("gap between the editor and PDF cards");
    let card_left = (gap_start..right_end).find(|&x| rgb(&image, x, 400) != frame_colour).expect("PDF card");
    for _ in 0..4 {
        harness.event(egui::Event::PointerMoved(egui::pos2((card_left + 200) as f32, 400.0)));
        harness.event(wheel(egui::vec2(4000.0, 0.0)));
        crate::fonts::craft_input(&harness.ctx);
        harness.step();
    }
    let Some(left) = crate::snapshots::render(&mut harness) else { return };
    let white = rgb(&left, card_left + 2, 400).iter().all(|&channel| channel > 0xC0);
    assert!(!white, "the zoomed page's left edge cannot be scrolled into view");
}

/// At 400 % a page is larger than the test renderer's 2048 px texture limit; it renders capped at
/// that size instead of panicking in `load_texture`. Needs the sample's built PDF and a renderer.
#[test]
fn pdf_at_400_percent_respects_the_texture_size_limit() {
    let _gpu = crate::snapshots::gpu_lock();
    let Some((_copy, mut app)) = zoomed_pdf_app(12) else { return };
    let mut frame = eframe::Frame::_new_kittest();
    let mut harness = egui_kittest::Harness::builder()
        .with_context(crate::snapshots::context())
        .with_size(egui::vec2(1280.0, 720.0))
        .with_theme(egui::Theme::Dark)
        .wgpu()
        .build_ui(|ui| app.ui(ui, &mut frame));
    // Long enough for the worker to render the visible pages and the app to upload them.
    for _ in 0..20 {
        crate::fonts::craft_input(&harness.ctx);
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    assert!(crate::snapshots::render(&mut harness).is_some() || std::env::var_os("REQUIRE_SNAPSHOTS").is_none());
}

/// Prints what whole app frames cost in a 5,000-line document: idle, typing and scrolling.
/// `cargo test --release -p typesetcraft-ui-egui editor_frame_timing -- --ignored --nocapture`
#[test]
#[ignore = "timing report, not a check"]
fn editor_frame_timing() {
    for line_editor in [false, true] {
        editor_frame_timing_with(line_editor);
    }
}

fn editor_frame_timing_with(line_editor: bool) {
    let ctx = crate::fonts::test_context();
    crate::theme::install(&ctx);
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    app.pane_layout = PaneLayout::EditorOnly;
    app.toast = None;
    if line_editor {
        app.line_editor = Some(line_editor::LineEditor::default());
    }
    let dense = "\\section{Result} Equation~\\eqref{eq:energy} follows $E = mc^2$ % note\n";
    let prose = "This paragraph cites \\cite{knuth84} and keeps writing ordinary prose here.\n";
    let text: String = (0..5000).map(|line| if line % 5 == 0 { dense } else { prose }).collect();
    let doc = app.session.active_document_mut().unwrap();
    doc.text = text;
    app.editor_cursor = Some((doc.path.clone(), 2500 * 70));
    let mut frame = eframe::Frame::_new_kittest();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let mut run = |app: &mut TypesetCraftApp, events: Vec<egui::Event>| {
        crate::fonts::craft_input(&ctx);
        let start = std::time::Instant::now();
        let mut output = ctx.run_ui(egui::RawInput { events, screen_rect: Some(screen), ..Default::default() }, |ui| app.ui(ui, &mut frame));
        let took = start.elapsed();
        output.textures_delta.clear();
        took
    };
    for _ in 0..5 {
        run(&mut app, vec![]);
    }
    // Median and 95th percentile of 100 frames each.
    let spread = |mut samples: Vec<std::time::Duration>| {
        samples.sort();
        (samples[samples.len() / 2], samples[samples.len() * 95 / 100])
    };
    let idle = spread((0..100).map(|_| run(&mut app, vec![])).collect());
    let before = app.session.active_document().unwrap().text.len();
    let typing = spread((0..100).map(|_| run(&mut app, vec![egui::Event::Text("x".into())])).collect());
    assert_eq!(app.session.active_document().unwrap().text.len(), before + 100, "every keystroke reached the text");
    let wrap = app.line_wrap;
    let scroll = spread(
        (0..100)
            .map(|_| {
                let wheel = egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, -3.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                };
                run(&mut app, vec![egui::Event::PointerMoved(egui::pos2(700.0, 400.0)), wheel])
            })
            .collect(),
    );
    let editor = if line_editor { "line editor" } else { "TextEdit" };
    println!("5000-line editor frame, {editor}, wrap {wrap} (median, p95 of 100): idle {idle:?}, typing {typing:?}, scrolling {scroll:?}");
}

#[test]
fn snapshot_editor_dark() {
    editor_snapshot(egui::Theme::Dark, "editor-dark");
}

#[test]
fn snapshot_editor_light() {
    editor_snapshot(egui::Theme::Light, "editor-light");
}

#[test]
fn ctrl_k_opens_the_palette_without_editing_the_focused_editor() {
    let ctx = crate::fonts::test_context();
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    let doc = app.session.active_document_mut().unwrap();
    doc.text = "keep this line".into();
    app.editor_cursor = Some((doc.path.clone(), 0));
    let mut frame = eframe::Frame::_new_kittest();
    let mut step = |app: &mut TypesetCraftApp, events: Vec<egui::Event>, modifiers| {
        let mut events = events;
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        crate::fonts::craft_input(&ctx);
        let mut output = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| app.ui(ui, &mut frame));
        output.textures_delta.clear();
    };
    let command = egui::Modifiers { command: true, ctrl: !cfg!(target_os = "macos"), ..Default::default() };
    let press = |key| vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: command }];
    step(&mut app, vec![], egui::Modifiers::NONE);
    assert!(ctx.memory(|memory| memory.focused()).is_some(), "the editor has the focus");
    step(&mut app, press(egui::Key::K), command);
    assert!(app.palette.is_open());
    assert_eq!(app.session.active_document().unwrap().text, "keep this line");
}

/// A confirmation disables the window behind it, not its own buttons.
#[test]
fn a_confirmation_keeps_its_own_buttons_enabled() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    app.confirm(&ctx, Confirmation::BuildTrust { save: false });
    let mut frame = eframe::Frame::_new_kittest();
    let mut tree = None;
    for _ in 0..3 {
        crate::fonts::craft_input(&ctx);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| app.ui(ui, &mut frame));
        output.textures_delta.clear();
        tree = output.platform_output.accesskit_update;
    }
    let tree = tree.unwrap();
    let named = |label: &str| {
        tree.nodes.iter().find(|(_, node)| node.label() == Some(label)).map(|(_, node)| node.clone()).unwrap_or_else(|| panic!("no {label:?}"))
    };
    assert!(!named("Trust and compile").is_disabled(), "the dialog's action is enabled");
    assert!(!named("Cancel").is_disabled());
    assert!(named("File tree").is_disabled(), "the window behind the dialog is disabled");
}

#[test]
fn find_selects_a_match_and_replace_all_can_be_undone_in_one_step() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    let doc = app.session.active_document_mut().unwrap();
    doc.text = "ế red red".into();
    app.editor_cursor = Some((doc.path.clone(), 0));
    let mut frame = eframe::Frame::_new_kittest();
    let mut step = |app: &mut TypesetCraftApp, mut events: Vec<egui::Event>, modifiers| {
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        crate::fonts::craft_input(&ctx);
        let mut output = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| app.ui(ui, &mut frame));
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    };
    let key = |key, modifiers| vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }];
    let plain = egui::Modifiers::NONE;
    let command = egui::Modifiers { command: true, ..plain };
    let replace = egui::Modifiers { shift: true, ..command };
    step(&mut app, vec![], plain);
    let editor = ctx.memory(|memory| memory.focused()).unwrap();
    let tree = step(&mut app, key(egui::Key::F, replace), replace);
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::TextInput));
    step(&mut app, vec![egui::Event::Text("red".into())], plain);
    let tree = step(&mut app, key(egui::Key::Enter, plain), plain);
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(editor));
    assert!(tree.nodes.iter().any(|(_, node)| node.live() == Some(egui::accesskit::Live::Polite)
        && node.label().or(node.value()).is_some_and(|text| text.contains("2 matches"))));
    let selection = egui::text_edit::TextEditState::load(&ctx, editor).unwrap().cursor.char_range().unwrap();
    assert_eq!(usize::from(selection.secondary.index)..usize::from(selection.primary.index), 2..5);
    let button = tree
        .nodes
        .iter()
        .find_map(|(id, node)| (node.role() == egui::Role::Button && node.label() == Some("Replace all in file")).then_some(*id))
        .unwrap();
    let click = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Click,
        target_node: button,
        target_tree: egui::accesskit::TreeId::ROOT,
        data: None,
    });
    step(&mut app, vec![click], plain);
    assert_eq!(app.session.active_document().unwrap().text, "ế  ");
    step(&mut app, key(egui::Key::Z, command), command);
    assert_eq!(app.session.active_document().unwrap().text, "ế red red");
    step(&mut app, key(egui::Key::Escape, plain), plain);
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(editor));
}

#[test]
fn suggestions_move_real_focus_and_return_it_on_accept_or_escape() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    let main = app.session.active_document().unwrap().path.clone();
    app.session.active_document_mut().unwrap().text.clear();
    app.editor_cursor = Some((main, 0));
    let mut frame = eframe::Frame::_new_kittest();
    let mut step = |app: &mut TypesetCraftApp, events| {
        let mut output = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| app.ui(ui, &mut frame));
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    };
    let key = |key| vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }];
    step(&mut app, vec![]);
    let editor_focus = ctx.memory(|memory| memory.focused());
    step(&mut app, vec![egui::Event::Text("\\tex".into())]);
    step(&mut app, vec![]);
    let tree = step(&mut app, key(egui::Key::ArrowDown));
    assert!(tree.nodes.iter().any(|(id, node)| *id == tree.focus && node.role() == egui::Role::Button && node.label() == Some("textbf")));
    step(&mut app, key(egui::Key::Escape));
    assert_eq!(ctx.memory(|memory| memory.focused()), editor_focus);
    assert_eq!(app.session.active_document().unwrap().text, "\\tex");
    assert!(!app.suggestions.visible());
    step(&mut app, vec![egui::Event::Text("t".into())]);
    step(&mut app, vec![]);
    step(&mut app, key(egui::Key::Tab));
    assert_eq!(ctx.memory(|memory| memory.focused()), editor_focus);
    assert_eq!(app.session.active_document().unwrap().text, "\\textbf");
    let modifiers = egui::Modifiers { command: true, ..egui::Modifiers::NONE };
    step(&mut app, vec![egui::Event::Key { key: egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers }]);
    assert_eq!(app.session.active_document().unwrap().text, "\\text");
}

#[test]
fn tree_menu_acts_on_the_clicked_file_not_the_active_one() {
    let ctx = crate::fonts::test_context();
    let mut app = TypesetCraftApp::empty();
    app.apply_tree_action(&ctx, TreeAction::Rename("sections/method.tex".into()));
    let state = app.file_action.as_ref().unwrap();
    assert_eq!(state.target.as_deref(), Some("sections/method.tex"));
    assert_eq!(state.path, "sections/method.tex");
    app.apply_tree_action(&ctx, TreeAction::NewFileIn("sections".into()));
    assert_eq!(app.file_action.as_ref().unwrap().path, "sections/new.tex");
    assert!(app.file_action.as_ref().unwrap().target.is_none());
}

#[test]
fn format_commands_edit_the_selection_in_the_buffer() {
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    let path = app.session.active_document().unwrap().path.clone();
    app.selection = Some((path.clone(), 0, 14));
    app.apply_format(format::FormatAction::Bold);
    assert!(app.session.active_document().unwrap().text.starts_with("\\textbf{\\documentclass}["));
    assert_eq!(app.editor_cursor.as_ref().map(|(_, cursor)| *cursor), Some(23));
    assert!(app.selection.is_none());
    app.cursor_char = 0;
    app.apply_format(format::FormatAction::ToggleComment);
    assert!(app.session.active_document().unwrap().text.starts_with("% \\textbf{"));
    assert!(!app.session.active_document().unwrap().path.as_os_str().is_empty());
}

#[test]
fn outline_and_breadcrumbs_follow_the_cursor() {
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    let value = app.session.execute("project.outline", &serde_json::json!({})).unwrap();
    app.outline = serde_json::from_value(value["entries"].clone()).unwrap();
    app.cursor = (1, 1);
    assert_eq!(app.current_outline(), None);
    app.cursor = (18, 1);
    assert_eq!(app.current_outline().map(|index| app.outline[index].title.as_str()), Some("Method"));
    app.cursor = (14, 1);
    assert_eq!(app.current_outline().map(|index| app.outline[index].title.as_str()), Some("Welcome"));
}

#[test]
fn word_count_dialog_lists_overleaf_figures() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    app.open_word_count();
    let mut frame = eframe::Frame::_new_kittest();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
    let mut step = |app: &mut TypesetCraftApp| {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.ui(ui, &mut frame));
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    };
    step(&mut app);
    let tree = step(&mut app);
    let labels: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Dialog && node.label() == Some("Word count")));
    for expected in ["Total words", "Headers", "Math inline", "Math display"] {
        assert!(labels.iter().any(|label| label.contains(expected)), "{expected} missing");
    }
}

/// Runs app frames on a 1200x800 screen and returns each frame's AccessKit tree.
struct Frames {
    ctx: egui::Context,
    frame: eframe::Frame,
}

impl Frames {
    fn new(ctx: &egui::Context) -> Self {
        Self { ctx: ctx.clone(), frame: eframe::Frame::_new_kittest() }
    }

    fn step(&mut self, app: &mut TypesetCraftApp, events: Vec<egui::Event>) -> egui::accesskit::TreeUpdate {
        self.step_with(app, events, egui::Modifiers::NONE)
    }

    /// A frame with `modifiers` held, as the platform reports them alongside key events.
    fn step_with(&mut self, app: &mut TypesetCraftApp, mut events: Vec<egui::Event>, modifiers: egui::Modifiers) -> egui::accesskit::TreeUpdate {
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let frame = &mut self.frame;
        crate::fonts::craft_input(&self.ctx);
        let mut output = self.ctx.run_ui(egui::RawInput { events, screen_rect: Some(screen), ..Default::default() }, |ui| app.ui(ui, frame));
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    }
}

/// The controls drawn here (the Compile bar, the Code | Visual switch) answer AccessKit clicks
/// as kit buttons do.
#[test]
fn painted_toolbar_controls_answer_accesskit_clicks() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.pane_layout = PaneLayout::Split;
    let mut frames = Frames::new(&ctx);
    frames.step(&mut app, vec![]);
    let tree = frames.step(&mut app, vec![]);
    let node = |tree: &egui::accesskit::TreeUpdate, role: egui::Role, label: &str| {
        tree.nodes
            .iter()
            .find(|(_, node)| node.role() == role && node.label() == Some(label))
            .map(|(id, _)| *id)
            .unwrap_or_else(|| panic!("no {label:?}"))
    };
    let click = |target| {
        vec![egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_node: target,
            target_tree: egui::accesskit::TreeId::ROOT,
            data: None,
        })]
    };
    // Code | Visual: each side is a radio button.
    let visual = node(&tree, egui::Role::RadioButton, "Visual");
    frames.step(&mut app, click(visual));
    assert!(app.editor_mode == EditorMode::Visual);
    // Compile asks to trust the project before its first build.
    let tree = frames.step(&mut app, vec![]);
    let compile = node(&tree, egui::Role::Button, "Compile");
    frames.step(&mut app, click(compile));
    assert!(matches!(app.pending.as_ref().map(|pending| &pending.confirmation), Some(Confirmation::BuildTrust { .. })));
}

#[test]
fn an_idle_editor_schedules_no_repaint() {
    let ctx = crate::fonts::test_context();
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    let mut frame = eframe::Frame::_new_kittest();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
    let mut delay = Duration::ZERO;
    // Let the opening work settle (outline throttle, fonts, layout), then drop the toast.
    for step in 0..60 {
        if step == 8 {
            app.toast = None;
        }
        if step < 8 {
            std::thread::sleep(Duration::from_millis(60));
        }
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.ui(ui, &mut frame));
        output.textures_delta.clear();
        delay = output.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |viewport| viewport.repaint_delay);
    }
    assert!(delay > Duration::from_secs(60), "an idle editor asked to repaint after {delay:?}: {:?}", ctx.repaint_causes());
}

/// A throwaway copy of the hello sample, for tests that edit and run frames.
fn sample_copy() -> tempfile::TempDir {
    let sample = sample_dir().unwrap();
    let copy = tempfile::tempdir().unwrap();
    std::fs::create_dir(copy.path().join("sections")).unwrap();
    for file in ["main.tex", "typesetcraft.toml", "sections/method.tex"] {
        std::fs::copy(sample.join(file), copy.path().join(file)).unwrap();
    }
    copy
}

/// End to end with the local TeX install: skipped when no TeX engine is present.
#[test]
fn equation_preview_renders_the_formula_under_the_cursor() {
    if typesetcraft_build::Toolchain::detect().pdflatex.is_none() {
        return;
    }
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    // These frames run for seconds: never let autosave write the edit to disk.
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    app.build_trusted = true;
    app.session.execute("file.insert", &serde_json::json!({ "offset": 0, "text": "% $\\sum_{i=1}^n x_i$\n$\\frac{a}{b}$\n" })).unwrap();
    let path = app.session.active_document().unwrap().path.clone();
    app.editor_cursor = Some((path, 24));
    let mut frame = eframe::Frame::_new_kittest();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
    let mut seen = false;
    for _ in 0..120 {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.ui(ui, &mut frame));
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.unwrap();
        if tree.nodes.iter().any(|(_, node)| node.label() == Some("Equation preview")) {
            seen = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(seen, "no equation preview after 12 s");
    assert_eq!(app.cursor_char, 24);
}

#[test]
fn equation_preview_waits_for_build_approval() {
    let ctx = crate::fonts::test_context();
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    app.session.execute("file.insert", &serde_json::json!({ "offset": 0, "text": "$x$\n" })).unwrap();
    let path = app.session.active_document().unwrap().path.clone();
    app.editor_cursor = Some((path, 1));
    let mut frame = eframe::Frame::_new_kittest();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
    for _ in 0..4 {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.ui(ui, &mut frame));
        output.textures_delta.clear();
    }
    assert!(!app.math_preview.is_active());
}

#[test]
fn rail_tabs_switch_the_side_panel_like_overleaf() {
    let mut app = TypesetCraftApp::empty();
    assert!(app.show_left && app.side_tab == SideTab::Files);
    app.open_project_search();
    assert!(app.show_left && app.side_tab == SideTab::Search);
    app.select_side_tab(SideTab::Bibliography);
    assert!(app.show_left && app.side_tab == SideTab::Bibliography);
    // Choosing the tab that is already shown hides the panel; choosing it again brings it back.
    app.select_side_tab(SideTab::Bibliography);
    assert!(!app.show_left);
    app.select_side_tab(SideTab::Files);
    assert!(app.show_left && app.side_tab == SideTab::Files);
}

#[test]
fn selection_survives_frames_where_the_editor_is_not_focused() {
    let ctx = crate::fonts::test_context();
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    let path = app.session.active_document().unwrap().path.clone();
    app.selection = Some((path, 0, 14));
    let mut frame = eframe::Frame::_new_kittest();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
    for _ in 0..3 {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.ui(ui, &mut frame));
        output.textures_delta.clear();
    }
    // A menu took focus: Bold must still wrap the selected text.
    assert_eq!(app.selection.as_ref().map(|(_, start, end)| (*start, *end)), Some((0, 14)));
    app.apply_format(format::FormatAction::Bold);
    assert!(app.session.active_document().unwrap().text.starts_with("\\textbf{\\documentclass}"));
}

#[test]
fn layout_preference_round_trips() {
    let mut saved = settings::UiSettings::default();
    assert_eq!(saved.pane_layout, PaneLayout::Split);
    saved.pane_layout = PaneLayout::PdfOnly;
    let text = serde_json::to_string(&saved).unwrap();
    assert!(text.contains("\"pdf-only\""));
    let loaded: settings::UiSettings = serde_json::from_str(&text).unwrap();
    assert_eq!(loaded.pane_layout, PaneLayout::PdfOnly);
    // The Code | Visual choice is kept too, and a file from before it existed reads as Code.
    let visual = settings::UiSettings { editor_view: EditorMode::Visual, ..settings::UiSettings::default() };
    let text = serde_json::to_string(&visual).unwrap();
    assert!(text.contains("\"editor_view\":\"visual\""));
    assert_eq!(serde_json::from_str::<settings::UiSettings>(&text).unwrap().editor_view, EditorMode::Visual);
    assert_eq!(serde_json::from_str::<settings::UiSettings>("{}").unwrap().editor_view, EditorMode::Source);
}

#[test]
fn ai_settings_lists_providers_and_models_without_sending() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_settings(&ctx, dialogs::SettingsTab::Ai);
    assert!(app.settings_dialog.is_some());
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    let first = step(&mut app, vec![]);
    let second = step(&mut app, vec![]);
    let labels: Vec<_> = first.nodes.iter().chain(&second.nodes).filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(first.nodes.iter().chain(&second.nodes).any(|(_, node)| node.role() == egui::Role::Dialog && node.label() == Some("Settings")));
    assert!(labels.iter().any(|label| label.contains("Provider")));
    assert!(labels.iter().any(|label| label.contains("Model")));
    assert!(labels.iter().any(|label| label.contains("Save")));
    // Provider and Model sit in one control column and share both edges.
    let bounds = |role: egui::Role, name: &str| {
        second.nodes.iter().find(|(_, node)| node.role() == role && node.label() == Some(name)).and_then(|(_, node)| node.bounds()).unwrap()
    };
    let provider = bounds(egui::Role::ComboBox, "Provider");
    let model = bounds(egui::Role::TextInput, "Model");
    assert!((provider.x0 - model.x0).abs() < 0.5 && (provider.x1 - model.x1).abs() < 0.5, "{provider:?} vs {model:?}");
}

#[test]
fn rewrite_selection_shows_the_exact_request_before_sending() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    let path = app.session.active_document().unwrap().path.clone();
    app.begin_rewrite("grammar".into(), path, 0, 5);
    assert!(matches!(app.rewrite.as_ref().map(|rewrite| &rewrite.stage), Some(RewriteStage::Preview(_))));
    assert!(!app.session.has_build_worker());
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    let first = step(&mut app, vec![]);
    let second = step(&mut app, vec![]);
    let labels: Vec<_> = first.nodes.iter().chain(&second.nodes).filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(labels.iter().any(|label| label.contains("This exact request will be sent")));
    assert!(labels.iter().any(|label| label.contains("Send request")));
    assert!(labels.iter().any(|label| label.contains("Cancel AI rewrite")));
}

#[test]
fn a_selection_offers_the_two_rewrite_actions() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    let path = app.session.active_document().unwrap().path.clone();
    app.selection = Some((path.clone(), 0, 5));
    app.editor_cursor = Some((path, 0));
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    let tree = step(&mut app, vec![]);
    let labels: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(labels.iter().any(|label| label.contains("Fix grammar")));
    assert!(labels.iter().any(|label| label.contains("Make concise")));
}

#[test]
fn a_rewrite_that_changes_protected_content_has_no_apply_button() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.rewrite = Some(RewriteSession {
        path: PathBuf::from("main.tex"),
        start: 0,
        end: 10,
        original: "3.5 kg text".into(),
        action: "grammar".into(),
        provider: "Anthropic".into(),
        model: "claude-opus-5-5".into(),
        stage: RewriteStage::Result { text: "3 kg text".into(), violations: vec!["number removed or changed: 3.5".into()] },
    });
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    let first = step(&mut app, vec![]);
    let second = step(&mut app, vec![]);
    let nodes: Vec<_> = first.nodes.iter().chain(&second.nodes).collect();
    let labels: Vec<_> = nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(nodes.iter().any(|(_, node)| node.role() == egui::Role::Dialog && node.label() == Some("Rewrite selection")));
    assert!(labels.iter().any(|label| label.contains("changed protected content")));
    assert!(!labels.contains(&"Apply rewrite"));
}

#[test]
fn ai_request_requires_a_visible_preview_before_sending() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.diagnostic_help = Some(DiagnosticHelp {
        file: PathBuf::from("main.tex"),
        path: PathBuf::from("main.tex"),
        line: 1,
        index: 0,
        line_text: "\\sectoin{Intro}".into(),
        explanation: "The command is not defined.".into(),
        suggestion: None,
    });
    app.diagnostic_ai = AiState::Preview {
        content: "File: main.tex\nLine: 1\nProblem: Undefined control sequence.".into(),
        provider: "Anthropic".into(),
        model: "claude-opus-5-5".into(),
    };
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    let first = step(&mut app, vec![]);
    let second = step(&mut app, vec![]);
    let labels: Vec<_> = first.nodes.iter().chain(&second.nodes).filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(labels.iter().any(|label| label.contains("This exact request will be sent")));
    assert!(labels.contains(&"Send request"));
    assert!(labels.contains(&"Cancel AI request"));
}

#[test]
fn diagnostic_help_is_a_named_window_and_escape_closes_it() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.diagnostic_help = Some(DiagnosticHelp {
        file: PathBuf::from("main.tex"),
        path: PathBuf::from("main.tex"),
        line: 3,
        index: 0,
        line_text: "\\sectoin{Intro}".into(),
        explanation: "The command is not defined.".into(),
        suggestion: None,
    });
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    step(&mut app, vec![]);
    let tree = step(&mut app, vec![]);
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Dialog && node.label() == Some("Problem explanation")));
    step(
        &mut app,
        vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
    );
    assert!(app.diagnostic_help.is_none());
}

#[test]
fn template_picker_is_modal_and_escape_closes_it() {
    let ctx = host_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.template_open = true;
    app.template_focus = true;
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    step(&mut app, vec![]);
    let tree = step(&mut app, vec![]);
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Dialog && node.label() == Some("New from template")));
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Button && node.label() == Some("Cancel")));
    step(
        &mut app,
        vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
    );
    assert!(!app.template_open);
}

#[test]
fn symbol_picker_inserts_a_command_at_the_cursor() {
    let ctx = host_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    app.session.active_document_mut().unwrap().text.clear();
    app.cursor_char = 0;
    app.symbol_open = true;
    app.symbol_focus = true;
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    step(&mut app, vec![]);
    let tree = step(&mut app, vec![]);
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Dialog && node.label() == Some("Insert symbol")));
    let alpha =
        tree.nodes.iter().find_map(|(id, node)| (node.role() == egui::Role::Button && node.label() == Some("\\alpha")).then_some(*id)).unwrap();
    let click = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Click,
        target_node: alpha,
        target_tree: egui::accesskit::TreeId::ROOT,
        data: None,
    });
    step(&mut app, vec![click]);
    assert!(!app.symbol_open);
    assert_eq!(app.session.active_document().unwrap().text, "\\alpha");
}

#[test]
fn compile_menu_entries_reflect_and_change_the_build_options() {
    let ctx = crate::fonts::test_context();
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    let checked = |app: &TypesetCraftApp, pick: BuildPick| app.build_entries().iter().any(|entry| entry.value() == Some(&pick) && entry.is_checked());
    let auto = app.build_on_save;
    assert_eq!(checked(&app, BuildPick::AutoCompile), auto);
    app.apply_build_pick(&ctx, BuildPick::AutoCompile);
    assert_eq!(app.build_on_save, !auto);
    assert_eq!(checked(&app, BuildPick::AutoCompile), !auto);
    app.apply_build_pick(&ctx, BuildPick::Engine(Some(Engine::XeLatex)));
    assert_eq!(app.engine_choice, Some(Engine::XeLatex));
    assert!(checked(&app, BuildPick::Engine(Some(Engine::XeLatex))) && !checked(&app, BuildPick::Engine(None)));
    // Draft mode is offered only where the engine supports it.
    let draft = app.build_entries().into_iter().find(|entry| entry.value() == Some(&BuildPick::Draft)).unwrap();
    assert!(!draft.is_enabled());
    app.apply_build_pick(&ctx, BuildPick::HaltOnError);
    assert!(checked(&app, BuildPick::HaltOnError) == app.halt_on_error);
}

#[test]
fn problems_view_shows_an_empty_state_and_switches_to_the_raw_log() {
    let ctx = host_context();
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    app.right_tab = RightTab::Log;
    let mut frames = Frames::new(&ctx);
    frames.step(&mut app, vec![]);
    let tree = frames.step(&mut app, vec![]);
    let labels: Vec<&str> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(labels.contains(&"No problems"), "{labels:?}");
    let raw = tree.nodes.iter().find_map(|(id, node)| (node.label() == Some("Raw log")).then_some(*id)).unwrap();
    let click = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Click,
        target_node: raw,
        target_tree: egui::accesskit::TreeId::ROOT,
        data: None,
    });
    frames.step(&mut app, vec![click]);
    frames.step(&mut app, vec![]);
    assert!(app.log_raw);
    // The Compile button names its action.
    let tree = frames.step(&mut app, vec![]);
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Button && node.label() == Some("Compile")));
}

#[test]
fn tabs_expose_tab_roles() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    app.session.open_file(sample_dir().unwrap().join("sections/method.tex")).unwrap();
    app.session.set_active(0);
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    let tree = step(&mut app, vec![]);
    let tabs: Vec<_> = tree.nodes.iter().filter(|(_, node)| node.role() == egui::Role::Tab).collect();
    // The two editor tabs and the rail's three panel tabs; Problems, Help and Settings are buttons.
    let mut labels: Vec<_> = tabs.iter().filter_map(|(_, node)| node.label()).collect();
    labels.sort_unstable();
    assert_eq!(labels, ["Bibliography", "File tree", "Project search", "main.tex", "sections/method.tex"]);
    let mut selected: Vec<_> = tabs.iter().filter(|(_, node)| node.is_selected() == Some(true)).filter_map(|(_, node)| node.label()).collect();
    selected.sort_unstable();
    assert_eq!(selected, ["File tree", "main.tex"]);
}

#[test]
fn bibliography_edit_window_exposes_structured_fields() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.bib_edit = Some(BibEditState {
        key: "smith2024".into(),
        entry_type: "article".into(),
        title: "A Study".into(),
        author: "Smith, Ada".into(),
        year: "2024".into(),
        venue: "Journal".into(),
        error: None,
        focus: true,
    });
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    step(&mut app, vec![]);
    let tree = step(&mut app, vec![]);
    let labels: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(labels.contains(&"Edit bibliography entry"));
    for field in ["Title", "Author", "Year", "Venue"] {
        assert!(labels.contains(&field), "{field}");
    }
    assert!(labels.contains(&"Save"));
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Button && node.label() == Some("Cancel")));
}

#[test]
fn bibliography_import_window_lists_parsed_items() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    app.bib_import_open = true;
    app.bib_import_focus = true;
    app.bib_import_items = vec![DoiPreview {
        doi: "10.1000/xyz".into(),
        url: String::new(),
        key: "lovelace2024".into(),
        title: "A Study".into(),
        entry: "@article{lovelace2024, title={A Study}}\n".into(),
    }];
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    step(&mut app, vec![]);
    let tree = step(&mut app, vec![]);
    let labels: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(labels.contains(&"Import bibliography"));
    assert!(labels.contains(&"A Study"));
    assert!(labels.contains(&"Add"));
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Button && node.label() == Some("Close")));
}

#[test]
fn zotero_window_lists_local_items_without_connecting() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    app.zotero_open = true;
    app.zotero_focus = true;
    app.zotero_items = vec![DoiPreview {
        doi: "10.1000/xyz".into(),
        url: String::new(),
        key: "lovelace2024".into(),
        title: "A Study".into(),
        entry: "@article{lovelace2024, title={A Study}}\n".into(),
    }];
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    step(&mut app, vec![]);
    let tree = step(&mut app, vec![]);
    let labels: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(labels.contains(&"Import from Zotero"));
    assert!(labels.contains(&"A Study"));
    assert!(labels.contains(&"Connect"));
    assert!(labels.contains(&"Add"));
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Button && node.label() == Some("Close")));
}

#[test]
fn doi_window_shows_the_request_and_preview_before_adding() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    app.doi_open = true;
    app.doi_focus = true;
    app.doi_input = "10.1000/xyz".into();
    app.doi_url = Some("https://api.crossref.org/works/10.1000/xyz".into());
    app.doi_preview = Some(DoiPreview {
        doi: "10.1000/xyz".into(),
        url: "https://api.crossref.org/works/10.1000/xyz".into(),
        key: "lovelace2024".into(),
        title: "A Study".into(),
        entry: "@article{lovelace2024,\\n  title = {A Study},\\n}\\n".into(),
    });
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    step(&mut app, vec![]);
    let tree = step(&mut app, vec![]);
    let labels: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(labels.contains(&"Import DOI"));
    assert!(labels.contains(&"A Study"));
    assert!(labels.contains(&"Add to bibliography"));
    assert!(labels.iter().any(|label| label.contains("api.crossref.org")));
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::TextInput));
}

#[test]
fn doi_lookup_runs_off_the_ui_thread_and_fills_the_open_dialog() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    app.doi_open = true;
    app.doi_input = "10.1000/xyz".into();
    // A slow stand-in for Crossref: the frames keep drawing while it waits.
    let (release, gate) = std::sync::mpsc::channel::<()>();
    app.doi_fetch = Some(crate::bibliography::BibFetch::spawn(move || {
        let _ = gate.recv();
        Err(typesetcraft_engine::EngineError::Io("Crossref request failed: offline".into()))
    }));
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    step(&mut app, vec![]);
    let tree = step(&mut app, vec![]);
    let labels: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(labels.contains(&"Contacting Crossref…"));
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.doi_fetch.is_some() && Instant::now() < deadline {
        step(&mut app, vec![]);
    }
    let tree = step(&mut app, vec![]);
    let labels: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(labels.iter().any(|label| label.contains("offline")), "{labels:?}");
    assert!(!labels.contains(&"Contacting Crossref…"));
}

#[test]
fn doi_and_zotero_lookups_run_independently() {
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    let (_release, gate) = std::sync::mpsc::channel::<()>();
    app.doi_fetch = Some(crate::bibliography::BibFetch::spawn(move || {
        let _ = gate.recv();
        Ok(serde_json::Value::Null)
    }));
    // A running DOI lookup must not swallow a Zotero Connect.
    app.fetch_zotero();
    assert!(app.zotero_fetch.is_some());
    assert!(app.doi_fetch.is_some());
}

#[test]
fn spelling_window_lists_issues_and_suggestions() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    app.spell_open = true;
    app.spell_focus = true;
    app.spell_issues = vec![SpellIssue { word: "wrld".into(), line: 1, column: 7, start: 6, end: 10, suggestions: vec!["world".into()] }];
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    step(&mut app, vec![]);
    let tree = step(&mut app, vec![]);
    let labels: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(labels.contains(&"Spelling"));
    assert!(labels.contains(&"wrld"));
    assert!(labels.contains(&"world"));
    assert!(labels.contains(&"Recheck"));
    // The language choice is a combo box named Language whose value is the current choice.
    assert!(
        tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::ComboBox && node.label() == Some("Language") && node.value() == Some("Default"))
    );
    assert!(labels.contains(&"Ignore"));
    assert!(labels.contains(&"Ignore all"));
    assert!(labels.contains(&"Add to dictionary"));
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Button && node.label() == Some("Close")));
}

#[test]
fn history_view_restore_asks_for_confirmation() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.screen = Screen::Editor;
    app.history_view = Some(history_view::HistoryView::new(vec![HistoryEntry { id: "1-abc".into(), created: 0, files: 2, label: None }]));
    let mut frames = Frames::new(&ctx);
    let mut step = |app: &mut TypesetCraftApp, events| frames.step(app, events);
    step(&mut app, vec![]);
    let tree = step(&mut app, vec![]);
    assert!(tree.nodes.iter().any(|(_, node)| node.label() == Some("Back to editor")));
    assert!(tree.nodes.iter().any(|(_, node)| node.label() == Some("Snapshot now")));
    let restore = tree
        .nodes
        .iter()
        .find_map(|(id, node)| {
            (node.role() == egui::Role::Button && node.label().is_some_and(|label| label.starts_with("Restore snapshot from"))).then_some(*id)
        })
        .unwrap();
    let click = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Click,
        target_node: restore,
        target_tree: egui::accesskit::TreeId::ROOT,
        data: None,
    });
    step(&mut app, vec![click]);
    assert!(app.history_view.is_some());
    assert!(matches!(app.pending.as_ref().map(|pending| &pending.confirmation), Some(Confirmation::RestoreHistory(id)) if id == "1-abc"));
    let tree = step(&mut app, vec![]);
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Dialog && node.label() == Some("Restore history snapshot?")));
    assert!(tree.nodes.iter().any(|(_, node)| node.label() == Some("Restore")));
}

#[test]
fn native_close_with_unsaved_changes_focuses_cancel_and_escape_keeps_buffer() {
    let ctx = host_context();
    ctx.enable_accesskit();
    let mut app = TypesetCraftApp::empty();
    app.open_project(sample_dir().unwrap(), None, false);
    app.session.execute("file.insert", &serde_json::json!({ "offset": 0, "text": "% unsaved\n" })).unwrap();
    let mut frame = eframe::Frame::_new_kittest();
    let mut step = |input| {
        let mut output = ctx.run_ui(input, |ui| {
            app.logic(ui.ctx(), &mut frame);
            app.ui(ui, &mut frame);
        });
        output.textures_delta.clear();
        output
    };
    let key = |key| egui::RawInput {
        events: vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        ..Default::default()
    };
    step(key(egui::Key::Tab));
    let mut input = egui::RawInput::default();
    input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().events.push(egui::ViewportEvent::Close);
    let output = step(input);
    assert!(output.viewport_output[&egui::ViewportId::ROOT].commands.contains(&egui::ViewportCommand::CancelClose));
    let tree = step(egui::RawInput::default()).platform_output.accesskit_update.unwrap();
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Dialog && node.is_modal() && node.label() == Some("Unsaved changes")));
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Button && node.label() == Some("Cancel")));

    let output = step(key(egui::Key::Escape));
    assert!(!output.viewport_output[&egui::ViewportId::ROOT].commands.contains(&egui::ViewportCommand::Close));
    step(egui::RawInput::default());
    step(egui::RawInput::default());
    assert!(app.pending.is_none());
    assert!(app.session.active_document().is_some_and(|document| document.dirty && document.text.starts_with("% unsaved\n")));
}

/// Renders Visual mode with its pictures (a formula compiled by TeX, a PNG figure, a table and a
/// nested list) to `$VISUAL_PICTURE` (a `.png` path), for a person to look at.
/// `VISUAL_PICTURE=/tmp/visual.png cargo test -p typesetcraft-ui-egui visual_picture -- --ignored`
#[test]
#[ignore = "writes a picture for review"]
fn visual_picture() {
    let _gpu = crate::snapshots::gpu_lock();
    let Some(out) = std::env::var_os("VISUAL_PICTURE") else { return };
    let copy = sample_copy();
    let main = copy.path().join("main.tex");
    let text = std::fs::read_to_string(&main).unwrap();
    let extra = "\\section{Pictures}\n\\begin{enumerate}\n  \\item First\n  \\begin{itemize}\n    \\item nested\n  \\end{itemize}\n  \\item Second\n\\end{enumerate}\n\\[ \\int_0^1 x^2\\,dx = \\frac{1}{3} \\]\n\\begin{tabular}{lr}\n\\hline\n\\multicolumn{2}{c}{Budget} \\\\\nItem & Cost \\\\\nPaper & 3 \\\\\nInk & 12 \\\\\n\\hline\n\\end{tabular}\n\n\\begin{figure}[h]\n\\centering\n\\includegraphics[width=4cm]{plot}\n\\caption{A blue gradient}\n\\end{figure}\n\\begin{twocolentry}{2025}\nCustom environment\n\\end{twocolentry}\n";
    let at = text.find("\\section{Result}").unwrap();
    std::fs::write(&main, format!("{}{extra}\n{}", &text[..at], &text[at..])).unwrap();
    // A small original figure: a blue gradient.
    let figure = image::RgbaImage::from_fn(240, 120, |x, y| image::Rgba([(x / 2) as u8, (y * 2) as u8, 200, 255]));
    figure.save(copy.path().join("plot.png")).unwrap();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    app.pane_layout = PaneLayout::EditorOnly;
    app.editor_mode = EditorMode::Visual;
    app.build_trusted = std::env::var_os("VISUAL_UNTRUSTED").is_none();
    app.toast = None;
    // The caret in the "Pictures" heading: the preamble folds, the blocks below show.
    let document = app.session.active_document().unwrap();
    let caret = document.text[..document.text.find("{Pictures}").unwrap()].chars().count();
    app.editor_cursor = Some((document.path.clone(), caret));
    let theme = if std::env::var_os("VISUAL_LIGHT").is_some() { egui::Theme::Light } else { egui::Theme::Dark };
    let mut frame = eframe::Frame::_new_kittest();
    let mut harness = egui_kittest::Harness::builder()
        .with_context(crate::snapshots::context())
        .with_size(egui::vec2(1280.0, 1000.0))
        .with_theme(theme)
        .wgpu()
        .build_ui(|ui| app.ui(ui, &mut frame));
    for _ in 0..200 {
        crate::fonts::craft_input(&harness.ctx);
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    crate::snapshots::render(&mut harness).unwrap().save(out).unwrap();
}

/// Visual takes the toolbar's Format commands on its selection, undoes each in one step, and
/// takes typing and IME input like Code (UI-PLAN V4).
#[test]
fn visual_mode_takes_format_commands_undo_and_typing() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    app.pane_layout = PaneLayout::EditorOnly;
    app.editor_mode = EditorMode::Visual;
    let mut frames = Frames::new(&ctx);
    frames.step(&mut app, vec![]);
    let (_, id) = app.editor_id.clone().unwrap();
    // Select "Welcome" in "\section{Welcome}" as a drag in Visual would.
    let text = app.session.active_document().unwrap().text.clone();
    let start = text[..text.find("Welcome}").unwrap()].chars().count();
    let mut state = egui::text_edit::TextEditState::load(&ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(start), egui::text::CCursor::new(start + 7))));
    state.store(&ctx, id);
    ctx.memory_mut(|memory| memory.request_focus(id));
    frames.step(&mut app, vec![]);
    assert_eq!(app.selection.as_ref().map(|(_, from, to)| (*from, *to)), Some((start, start + 7)));
    app.apply_format(format::FormatAction::Italic);
    frames.step(&mut app, vec![]);
    let edited = app.session.active_document().unwrap().text.clone();
    assert!(edited.contains("\\section{\\textit{Welcome}}"), "{}", &edited[..400]);
    // One undo takes the whole command back.
    app.undo_redo(&ctx, false);
    frames.step(&mut app, vec![]);
    assert_eq!(app.session.active_document().unwrap().text, text);
    app.undo_redo(&ctx, true);
    frames.step(&mut app, vec![]);
    assert!(app.session.active_document().unwrap().text.contains("\\textit{Welcome}"));
    // Typing and a committed IME composition land in the source at the caret.
    ctx.memory_mut(|memory| memory.request_focus(id));
    frames.step(&mut app, vec![egui::Event::Text("Hi ".into())]);
    frames.step(&mut app, vec![egui::Event::Ime(egui::ImeEvent::Preedit { text: "ệ".into(), active_range_chars: None })]);
    frames.step(&mut app, vec![egui::Event::Ime(egui::ImeEvent::Commit("ệ".into()))]);
    let typed = app.session.active_document().unwrap().text.clone();
    assert!(typed.contains("Hi ệ"), "{}", &typed[..400]);
}

/// The folded preamble is a disclosure button of its own: named, collapsed, and pressing it (here
/// through a screen reader) opens the preamble as source.
#[test]
fn the_folded_preamble_is_a_disclosure_button() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    app.pane_layout = PaneLayout::EditorOnly;
    app.editor_mode = EditorMode::Visual;
    let document = app.session.active_document().unwrap();
    let body = document.text[..document.text.find("\\section{Welcome}").unwrap()].chars().count();
    app.editor_cursor = Some((document.path.clone(), body));
    let mut frames = Frames::new(&ctx);
    frames.step(&mut app, vec![]);
    let tree = frames.step(&mut app, vec![]);
    let bar = tree.nodes.iter().find(|(_, node)| node.role() == egui::Role::Button && node.label() == Some("Show document preamble"));
    let (id, node) = bar.expect("no preamble button");
    assert_eq!(node.is_expanded(), Some(false));
    let click = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Click,
        target_node: *id,
        target_tree: egui::accesskit::TreeId::ROOT,
        data: None,
    });
    frames.step(&mut app, vec![click]);
    frames.step(&mut app, vec![]);
    let tree = frames.step(&mut app, vec![]);
    // The caret went to the start of the file, so the preamble is source and the button is gone.
    assert_eq!(app.cursor_char, 0);
    assert!(!tree.nodes.iter().any(|(_, node)| node.label() == Some("Show document preamble")));
}

/// Overleaf's keys: Ctrl/⌘ B and I format the selection, Ctrl/⌘ Enter compiles (here it asks
/// about the unsaved edit first), and none of them reaches the editor as typing.
#[test]
fn overleaf_shortcuts_format_and_compile() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let copy = sample_copy();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    app.pane_layout = PaneLayout::EditorOnly;
    let mut frames = Frames::new(&ctx);
    frames.step(&mut app, vec![]);
    let path = app.session.active_document().unwrap().path.clone();
    let text = app.session.active_document().unwrap().text.clone();
    let start = text[..text.find("Welcome}").unwrap()].chars().count();
    app.selection = Some((path, start, start + 7));
    let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
    frames.step_with(&mut app, vec![key(egui::Key::B)], egui::Modifiers::COMMAND);
    assert!(app.session.active_document().unwrap().text.contains("\\section{\\textbf{Welcome}}"));
    let before = app.session.active_document().unwrap().text.clone();
    let path = app.session.active_document().unwrap().path.clone();
    app.selection = Some((path, 0, 0));
    app.cursor_char = 0;
    frames.step_with(&mut app, vec![key(egui::Key::I)], egui::Modifiers::COMMAND);
    assert!(app.session.active_document().unwrap().text.starts_with("\\textit{}"));
    assert_ne!(app.session.active_document().unwrap().text, before);
    frames.step_with(&mut app, vec![key(egui::Key::Enter)], egui::Modifiers::COMMAND);
    // The file has unsaved edits, so the build first asks whether to save them.
    assert!(matches!(app.pending.as_ref().map(|pending| &pending.confirmation), Some(Confirmation::BuildDirty | Confirmation::BuildTrust { .. })));
    assert!(!app.session.active_document().unwrap().text.starts_with("\\textit{}\n"));
}

/// A screen reader reads the PDF line by line: each text line of a page in view is a text run
/// inside that page's document node. Needs the sample's built PDF; skipped without one.
#[test]
fn pdf_pages_expose_their_text_lines_to_screen_readers() {
    let Some(sample) = sample_dir().filter(|sample| sample.join("main.pdf").is_file()) else { return };
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let copy = sample_copy();
    std::fs::copy(sample.join("main.pdf"), copy.path().join("main.pdf")).unwrap();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    app.pane_layout = PaneLayout::PdfOnly;
    app.load_pdf();
    let mut frames = Frames::new(&ctx);
    let mut found = None;
    for _ in 0..100 {
        let tree = frames.step(&mut app, vec![]);
        let page = tree.nodes.iter().find(|(_, node)| node.role() == egui::Role::Document && node.label() == Some("Page 1 of 3"));
        if let Some((page, node)) = page
            && let Some(line) = node.children().iter().find_map(|child| {
                tree.nodes
                    .iter()
                    .find(|(id, line)| id == child && line.role() == egui::Role::TextRun && line.value().is_some_and(|text| text.contains("Welcome")))
            })
        {
            found = Some((*page, line.1.bounds()));
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let (_, bounds) = found.expect("no text line under page 1");
    assert!(bounds.is_some_and(|bounds| bounds.x1 > bounds.x0 && bounds.y1 > bounds.y0));
}

/// The PDF's text by keyboard: Tab to a page, arrows move a reading caret that the page reports to
/// screen readers, Shift selects, Ctrl/⌘ A selects the page; a screen reader can set the
/// selection too. Needs the sample's built PDF; skipped without one.
#[test]
fn pdf_text_is_read_and_selected_by_keyboard() {
    let Some(sample) = sample_dir().filter(|sample| sample.join("main.pdf").is_file()) else { return };
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let copy = sample_copy();
    std::fs::copy(sample.join("main.pdf"), copy.path().join("main.pdf")).unwrap();
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(copy.path().to_path_buf(), None, false);
    app.screen = Screen::Editor;
    app.pane_layout = PaneLayout::PdfOnly;
    app.load_pdf();
    let mut frames = Frames::new(&ctx);
    let page = |tree: &egui::accesskit::TreeUpdate| {
        tree.nodes
            .iter()
            .find(|(_, node)| node.role() == egui::Role::Document && node.label() == Some("Page 1 of 3"))
            .map(|(id, node)| (*id, node.clone()))
    };
    let mut target = None;
    for _ in 0..100 {
        let tree = frames.step(&mut app, vec![]);
        if let Some((id, node)) = page(&tree)
            && !node.children().is_empty()
        {
            target = Some(id);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let page_node = target.expect("page 1 with text");
    // Focus the page as Tab or a screen reader would, then move the caret right twice.
    let focus = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Focus,
        target_node: page_node,
        target_tree: egui::accesskit::TreeId::ROOT,
        data: None,
    });
    frames.step(&mut app, vec![focus]);
    let key = |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    frames.step(&mut app, vec![key(egui::Key::ArrowRight, egui::Modifiers::NONE)]);
    let tree = frames.step(&mut app, vec![key(egui::Key::ArrowRight, egui::Modifiers::NONE)]);
    let selection = page(&tree).and_then(|(_, node)| node.text_selection().copied()).expect("a caret");
    assert_eq!(selection.anchor, selection.focus);
    assert_eq!(selection.focus.character_index, 2);
    // Shift+End selects to the end of the line.
    frames.step_with(&mut app, vec![key(egui::Key::End, egui::Modifiers::SHIFT)], egui::Modifiers::SHIFT);
    let text = app.pdf.selected_text_for_test().expect("selected text");
    assert!(!text.is_empty() && !text.contains('\n'), "{text:?}");
    // Ctrl+A selects the whole page.
    frames.step_with(&mut app, vec![key(egui::Key::A, egui::Modifiers::COMMAND)], egui::Modifiers::COMMAND);
    assert!(app.pdf.selected_text_for_test().is_some_and(|text| text.contains("Welcome") && text.contains("Method")));
    // A screen reader places its caret at the start of the page's second line.
    let tree = frames.step(&mut app, vec![]);
    let (_, node) = page(&tree).unwrap();
    let second = node.children()[1];
    let set = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::SetTextSelection,
        target_node: page_node,
        target_tree: egui::accesskit::TreeId::ROOT,
        data: Some(egui::accesskit::ActionData::SetTextSelection(egui::accesskit::TextSelection {
            anchor: egui::accesskit::TextPosition { node: second, character_index: 0 },
            focus: egui::accesskit::TextPosition { node: second, character_index: 0 },
        })),
    });
    frames.step(&mut app, vec![set]);
    let tree = frames.step(&mut app, vec![]);
    let selection = page(&tree).and_then(|(_, node)| node.text_selection().copied()).expect("the reader's caret");
    assert_eq!((selection.focus.node, selection.focus.character_index), (second, 0));
}

/// Renders the app right after Ctrl/⌘ K, to `$PALETTE_PICTURE`, for a person to check that the
/// palette's field shows the keyboard focus ring.
/// `PALETTE_PICTURE=/tmp/palette.png cargo test -p typesetcraft-ui-egui palette_picture -- --ignored`
#[test]
#[ignore = "writes a picture for review"]
fn palette_picture() {
    let _gpu = crate::snapshots::gpu_lock();
    let Some(out) = std::env::var_os("PALETTE_PICTURE") else { return };
    let mut app = TypesetCraftApp::empty();
    app.autosave = false;
    app.open_project(sample_dir().unwrap(), None, false);
    app.screen = Screen::Editor;
    app.pane_layout = PaneLayout::EditorOnly;
    app.toast = None;
    let mut frame = eframe::Frame::_new_kittest();
    let mut harness = egui_kittest::Harness::builder()
        .with_context(crate::snapshots::context())
        .with_size(egui::vec2(1280.0, 720.0))
        .with_theme(egui::Theme::Dark)
        .wgpu()
        .build_ui(|ui| app.ui(ui, &mut frame));
    for _ in 0..4 {
        crate::fonts::craft_input(&harness.ctx);
        harness.step();
    }
    let command = egui::Modifiers::COMMAND;
    harness.event(egui::Event::ModifiersChanged(command));
    harness.event(egui::Event::Key { key: egui::Key::K, physical_key: None, pressed: true, repeat: false, modifiers: command });
    harness.event(egui::Event::Key { key: egui::Key::K, physical_key: None, pressed: false, repeat: false, modifiers: command });
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    for _ in 0..6 {
        crate::fonts::craft_input(&harness.ctx);
        harness.step();
    }
    crate::snapshots::render(&mut harness).unwrap().save(out).unwrap();
}

fn setup_rows() -> Vec<crate::setup_view::SetupRow> {
    vec![
        crate::setup_view::SetupRow {
            component: "typst".into(),
            name: "Typst".into(),
            role: "Typst".into(),
            installed: None,
            plan: Some(crate::setup_view::SetupPlan {
                version: "0.15.1".into(),
                from: "https://github.com/typst/typst/releases/download/v0.15.1/typst-x86_64-unknown-linux-musl.tar.xz".into(),
                download_bytes: Some(17_462_992),
                installed_bytes_estimate: 56_000_000,
                sha256: Some("a6d077d0a95eed5a2eba715b2dae06be954f624ccbf85758a03f389ded33118c".into()),
                destination: "/home/user/.local/share/typesetcraft/tools/typst".into(),
                licence: "Apache-2.0".into(),
            }),
            unavailable: None,
        },
        crate::setup_view::SetupRow {
            component: "tinytex".into(),
            name: "TinyTeX".into(),
            role: "TeX".into(),
            installed: Some("/usr/bin/latexmk".into()),
            plan: None,
            unavailable: None,
        },
    ]
}

#[test]
fn install_compilers_lists_then_confirms_with_the_exact_download() {
    let ctx = host_context();
    let mut app = TypesetCraftApp::empty();
    app.setup = Some(crate::setup_view::SetupState { rows: setup_rows(), focus: true, ..Default::default() });
    let mut frames = Frames::new(&ctx);
    frames.step(&mut app, vec![]);
    let tree = frames.step(&mut app, vec![]);
    let labels: Vec<&str> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Dialog && node.label() == Some("Install compilers")));
    for expected in ["Typst", "Missing", "Install Typst…", "Installed", "/usr/bin/latexmk", "Version 0.15.1 · 17.5 MB download"] {
        assert!(labels.iter().any(|label| label.contains(expected)), "{expected} missing from {labels:?}");
    }
    // Close has focus: nothing is downloaded by pressing Enter.
    let focused = ctx.memory(|memory| memory.focused()).and_then(|id| tree.nodes.iter().find(|(node, _)| *node == id.accesskit_id()));
    assert_eq!(focused.and_then(|(_, node)| node.label()), Some("Close"));

    app.apply_setup(crate::setup_view::SetupAction::Review(0));
    frames.step(&mut app, vec![]);
    let tree = frames.step(&mut app, vec![]);
    let labels: Vec<&str> = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value())).collect();
    for expected in [
        "a6d077d0a95eed5a2eba715b2dae06be954f624ccbf85758a03f389ded33118c",
        "17.5 MB",
        "/home/user/.local/share/typesetcraft/tools/typst",
        "Apache-2.0",
        "Download and install",
    ] {
        assert!(labels.iter().any(|label| label.contains(expected)), "{expected} missing from {labels:?}");
    }
    let focused = ctx.memory(|memory| memory.focused()).and_then(|id| tree.nodes.iter().find(|(node, _)| *node == id.accesskit_id()));
    assert_eq!(focused.and_then(|(_, node)| node.label()), Some("Back"));

    // Escape closes the dialog and forgets it.
    let escape =
        vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }];
    frames.step(&mut app, escape);
    frames.step(&mut app, vec![]);
    assert!(app.setup.is_none());
}

#[test]
fn install_progress_is_announced() {
    let ctx = host_context();
    let mut state = crate::setup_view::SetupState {
        rows: setup_rows(),
        selected: Some(0),
        running: Some(crate::setup_view::SetupProgress { stage: "Downloading".into(), done: 8_000_000, total: 17_462_992 }),
        ..Default::default()
    };
    let mut tree = None;
    for _ in 0..2 {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let (mut result, mut cancelled) = (None, false);
            crate::setup_view::show(ui, &mut state, &mut result, &mut cancelled);
        });
        output.textures_delta.clear();
        tree = output.platform_output.accesskit_update;
    }
    let tree = tree.unwrap();
    assert!(tree.nodes.iter().any(|(_, node)| node.live() == Some(egui::accesskit::Live::Polite)
        && node.label().or(node.value()).is_some_and(|text| text.contains("Downloading Typst: 8.0 MB of 17.5 MB"))));
    assert!(tree.nodes.iter().any(|(_, node)| node.label() == Some("Cancel")));
}

/// Install compilers on the empty editor screen: the list in dark, the confirmation in light.
#[test]
fn snapshot_install_compilers() {
    for (theme, name, review) in [(egui::Theme::Dark, "setup-list-dark", false), (egui::Theme::Light, "setup-confirm-light", true)] {
        let _gpu = crate::snapshots::gpu_lock();
        let mut app = TypesetCraftApp::empty();
        app.autosave = false;
        app.open_project(sample_dir().unwrap(), None, false);
        app.screen = Screen::Editor;
        app.pane_layout = PaneLayout::EditorOnly;
        app.toast = None;
        app.setup = Some(crate::setup_view::SetupState { rows: setup_rows(), selected: review.then_some(0), focus: true, ..Default::default() });
        let mut frame = eframe::Frame::_new_kittest();
        let mut harness = egui_kittest::Harness::builder()
            .with_context(crate::snapshots::context())
            .with_size(egui::vec2(1280.0, 720.0))
            .with_theme(theme)
            .wgpu()
            .build_ui(|ui| app.ui(ui, &mut frame));
        for _ in 0..6 {
            crate::fonts::craft_input(&harness.ctx);
            harness.step();
        }
        if let Some(image) = crate::snapshots::render(&mut harness) {
            crate::snapshots::compare(name, &image);
        }
    }
}

/// craft-ui measures a dialog's body before showing it, in the same pass; the two runs must not
/// use the same widget IDs (egui's debug build then draws a red "ID clash" label on each widget).
#[test]
fn dialogs_raise_no_id_clash_on_their_first_frames() {
    type Open = fn(&mut TypesetCraftApp);
    let open: [(&str, Open); 4] = [
        ("about", |app| app.about_open = true),
        ("shortcuts", |app| app.shortcuts_open = true),
        ("word count", |app| {
            app.open_project(sample_dir().unwrap(), None, false);
            app.open_word_count();
        }),
        ("install compilers", |app| app.setup = Some(crate::setup_view::SetupState { rows: setup_rows(), focus: true, ..Default::default() })),
    ];
    for (name, open) in open {
        let ctx = host_context();
        ctx.options_mut(|options| options.warn_on_id_clash = true);
        let mut app = TypesetCraftApp::empty();
        open(&mut app);
        let mut frame = eframe::Frame::_new_kittest();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.ui(ui, &mut frame));
            output.textures_delta.clear();
            let clashes: Vec<String> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text().contains("use of widget ID") => Some(text.galley.text().to_string()),
                    _ => None,
                })
                .collect();
            assert!(clashes.is_empty(), "{name}: {clashes:?}");
        }
    }
}
