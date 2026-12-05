//! Offline tests: a local HTTP server stands in for GitHub and archives are built here.

use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

use super::*;

/// Serves `body` (or 404 when `None`) to every request, `chunk` bytes at a time with `pause`
/// between chunks. Returns the URL of the file.
fn serve(body: Option<Vec<u8>>, chunk: usize, pause: Duration) -> &'static str {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let body = body.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                    line.clear();
                }
                let Some(body) = body else {
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    return;
                };
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                if stream.write_all(head.as_bytes()).is_err() {
                    return;
                }
                for part in body.chunks(chunk) {
                    if stream.write_all(part).is_err() {
                        return;
                    }
                    std::thread::sleep(pause);
                }
            });
        }
    });
    Box::leak(format!("http://127.0.0.1:{port}/typst.tar.xz").into_boxed_str())
}

enum Item<'a> {
    File(&'a str, &'a [u8], u32),
    Dir(&'a str),
    Symlink(&'a str, &'a str),
    Hardlink(&'a str, &'a str),
    Fifo(&'a str),
}

/// A tar archive with names written as given (the `tar` builder itself refuses `..`).
fn tar(items: &[Item]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for item in items {
        let mut header = tar::Header::new_gnu();
        let (name, kind, data, link, mode): (&str, tar::EntryType, &[u8], Option<&str>, u32) = match item {
            Item::File(name, data, mode) => (name, tar::EntryType::Regular, data, None, *mode),
            Item::Dir(name) => (name, tar::EntryType::Directory, b"", None, 0o755),
            Item::Symlink(name, target) => (name, tar::EntryType::Symlink, b"", Some(target), 0o777),
            Item::Hardlink(name, target) => (name, tar::EntryType::Link, b"", Some(target), 0o644),
            Item::Fifo(name) => (name, tar::EntryType::Fifo, b"", None, 0o644),
        };
        let old = header.as_old_mut();
        old.name[..name.len()].copy_from_slice(name.as_bytes());
        if let Some(link) = link {
            old.linkname[..link.len()].copy_from_slice(link.as_bytes());
        }
        header.set_entry_type(kind);
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        builder.append(&header, data).unwrap();
    }
    builder.into_inner().unwrap()
}

fn xz(bytes: &[u8]) -> Vec<u8> {
    let mut writer = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
    writer.write_all(bytes).unwrap();
    writer.finish().unwrap()
}

const GOOD_TYPST: &[u8] = b"#!/bin/sh\necho 'typst 0.15.1 (fixture)'\n";

fn typst_archive(script: &[u8]) -> Vec<u8> {
    xz(&tar(&[
        Item::Dir("typst-x86_64-unknown-linux-musl/"),
        Item::File("typst-x86_64-unknown-linux-musl/typst", script, 0o4755),
        Item::File("typst-x86_64-unknown-linux-musl/LICENSE", b"Apache-2.0\n", 0o644),
        Item::Symlink("typst-x86_64-unknown-linux-musl/typst-link", "typst"),
    ]))
}

fn sha256(bytes: &[u8]) -> &'static str {
    Box::leak(Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect::<String>().into_boxed_str())
}

fn typst_plan(url: &'static str, archive: &[u8], destination: PathBuf) -> Plan {
    let release = Release { version: "0.15.1", url, size: archive.len() as u64, sha256: sha256(archive), unpacked_estimate: 1_000_000 };
    Plan {
        component: Component::Typst,
        version: "0.15.1".into(),
        source: Source::Archive(release),
        check: Check { program: destination.join("typst"), args: vec!["--version".into()], expect: "0.15.1".into() },
        destination,
    }
}

fn has_curl() -> bool {
    let found = Command::new("curl").arg("--version").stdout(Stdio::null()).status().is_ok_and(|status| status.success());
    if !found {
        eprintln!("skipping: curl is not installed");
    }
    found
}

/// Names in `dir` left by an install (its staging folder).
fn leftovers(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".typesetcraft-setup-"))
        .collect()
}

fn run(plan: &Plan, cancel: &AtomicBool) -> (Result<Installed, SetupError>, Vec<Progress>) {
    let mut seen = Vec::new();
    let result = install(plan, cancel, &mut |progress| seen.push(progress));
    (result, seen)
}

#[cfg(unix)]
#[test]
fn installs_a_verified_archive_and_finds_the_program() {
    use std::os::unix::fs::PermissionsExt;
    if !has_curl() {
        return;
    }
    let archive = typst_archive(GOOD_TYPST);
    let home = tempfile::tempdir().unwrap();
    let plan = typst_plan(serve(Some(archive.clone()), 4096, Duration::ZERO), &archive, home.path().join("tools/typst"));
    let (result, seen) = run(&plan, &AtomicBool::new(false));
    let installed = result.unwrap();
    assert_eq!(installed.version_line, "typst 0.15.1 (fixture)");
    let program = plan.destination.join("typst");
    // setuid from the archive is dropped.
    assert_eq!(fs::metadata(&program).unwrap().permissions().mode() & 0o7777, 0o755);
    assert_eq!(fs::read_link(plan.destination.join("typst-link")).unwrap(), PathBuf::from("typst"));
    let marker: serde_json::Value = serde_json::from_str(&fs::read_to_string(plan.destination.join(MARKER)).unwrap()).unwrap();
    assert_eq!(marker["sha256"], plan.sha256().unwrap());
    assert!(leftovers(&home.path().join("tools")).is_empty());
    let stages: Vec<Stage> = seen.iter().map(|progress| progress.stage).collect();
    for stage in [Stage::Downloading, Stage::Verifying, Stage::Unpacking, Stage::Checking] {
        assert!(stages.contains(&stage), "{stage:?} missing from {stages:?}");
    }
    assert!(seen.iter().any(|progress| progress.stage == Stage::Downloading && progress.done == archive.len() as u64));

    // A second install replaces TypesetCraft's own folder.
    let (again, _) = run(&plan, &AtomicBool::new(false));
    assert!(again.is_ok());
    // A folder someone else made is never replaced.
    fs::remove_file(plan.destination.join(MARKER)).unwrap();
    let (refused, _) = run(&plan, &AtomicBool::new(false));
    assert!(matches!(refused, Err(SetupError::DestinationExists(_))), "{refused:?}");
    assert!(program.is_file());
}

#[test]
fn a_checksum_mismatch_unpacks_nothing() {
    if !has_curl() {
        return;
    }
    let archive = typst_archive(GOOD_TYPST);
    let home = tempfile::tempdir().unwrap();
    let mut plan = typst_plan(serve(Some(archive.clone()), 4096, Duration::ZERO), &archive, home.path().join("typst"));
    let Source::Archive(release) = &mut plan.source else { unreachable!() };
    release.sha256 = sha256(b"something else");
    let (result, seen) = run(&plan, &AtomicBool::new(false));
    assert!(matches!(result, Err(SetupError::ChecksumMismatch { .. })), "{result:?}");
    assert!(!seen.iter().any(|progress| progress.stage == Stage::Unpacking));
    assert!(!plan.destination.exists());
    assert!(leftovers(home.path()).is_empty());
}

#[test]
fn a_short_or_long_download_is_refused() {
    if !has_curl() {
        return;
    }
    let archive = typst_archive(GOOD_TYPST);
    let home = tempfile::tempdir().unwrap();
    let url = serve(Some(archive.clone()), 4096, Duration::ZERO);
    for size in [archive.len() as u64 + 10, archive.len() as u64 - 10] {
        let mut plan = typst_plan(url, &archive, home.path().join("typst"));
        let Source::Archive(release) = &mut plan.source else { unreachable!() };
        release.size = size;
        let (result, _) = run(&plan, &AtomicBool::new(false));
        assert!(matches!(result, Err(SetupError::SizeMismatch { .. })), "{size}: {result:?}");
        assert!(!plan.destination.exists());
    }
}

#[test]
fn cancel_stops_the_download_and_leaves_nothing() {
    if !has_curl() {
        return;
    }
    let archive = xz(&tar(&[Item::File("top/big", &vec![7u8; 400_000], 0o644)]));
    let padded: Vec<u8> = archive.iter().copied().chain(std::iter::repeat_n(0u8, 200_000)).collect();
    let home = tempfile::tempdir().unwrap();
    // 1 KiB every 20 ms: about four seconds for the whole file.
    let plan = typst_plan(serve(Some(padded.clone()), 1024, Duration::from_millis(20)), &padded, home.path().join("typst"));
    let cancel = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    let flag = cancel.clone();
    let result = install(&plan, &cancel, &mut |progress| {
        if progress.stage == Stage::Downloading && progress.done > 0 {
            flag.store(true, Ordering::Relaxed);
        }
    });
    assert!(matches!(result, Err(SetupError::Cancelled)), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(3), "took {:?}", started.elapsed());
    assert!(!plan.destination.exists());
    assert!(leftovers(home.path()).is_empty());
}

#[test]
fn no_connection_reads_as_offline() {
    if !has_curl() {
        return;
    }
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let url: &'static str = Box::leak(format!("http://127.0.0.1:{port}/typst.tar.xz").into_boxed_str());
    let home = tempfile::tempdir().unwrap();
    let plan = typst_plan(url, b"x", home.path().join("typst"));
    let (result, _) = run(&plan, &AtomicBool::new(false));
    assert!(matches!(&result, Err(SetupError::Offline(host)) if host == "127.0.0.1"), "{result:?}");
    assert!(leftovers(home.path()).is_empty());

    let missing = typst_plan(serve(None, 1, Duration::ZERO), b"x", home.path().join("typst"));
    let (result, _) = run(&missing, &AtomicBool::new(false));
    assert!(matches!(&result, Err(SetupError::Download(message)) if message.contains("404")), "{result:?}");
}

#[test]
fn only_https_or_this_machine_is_downloaded() {
    let home = tempfile::tempdir().unwrap();
    let plan = typst_plan("http://example.com/typst.tar.xz", b"x", home.path().join("typst"));
    let (result, _) = run(&plan, &AtomicBool::new(false));
    assert!(matches!(&result, Err(SetupError::Download(message)) if message.contains("not HTTPS")), "{result:?}");
}

#[cfg(unix)]
#[test]
fn a_failing_check_removes_the_new_install() {
    if !has_curl() {
        return;
    }
    let archive = typst_archive(b"#!/bin/sh\necho 'typst 0.1.0'\n");
    let home = tempfile::tempdir().unwrap();
    let plan = typst_plan(serve(Some(archive.clone()), 4096, Duration::ZERO), &archive, home.path().join("typst"));
    let (result, _) = run(&plan, &AtomicBool::new(false));
    assert!(matches!(&result, Err(SetupError::Check(message)) if message.contains("0.1.0")), "{result:?}");
    assert!(!plan.destination.exists());
}

fn unpack_items(items: &[Item]) -> (tempfile::TempDir, Result<(), SetupError>) {
    let dir = tempfile::tempdir().unwrap();
    let bytes = tar(items);
    let result = unpack::unpack_tar(bytes.as_slice(), &dir.path().join("root"), 1_000_000, &AtomicBool::new(false), &mut |_| {});
    (dir, result)
}

#[cfg(unix)]
#[test]
fn archives_that_reach_outside_are_refused() {
    let cases: Vec<(&str, Vec<Item>)> = vec![
        ("parent", vec![Item::File("top/../../escape", b"x", 0o644)]),
        ("absolute", vec![Item::File("/tmp/typesetcraft-escape", b"x", 0o644)]),
        ("symlink out", vec![Item::Symlink("top/out", "../../escape")]),
        ("absolute symlink", vec![Item::Symlink("top/out", "/etc")]),
        ("climb after a name", vec![Item::Dir("top/a/"), Item::Symlink("top/a/up", ".."), Item::Symlink("top/b", "a/up/..")]),
        ("hard link out", vec![Item::Hardlink("top/passwd", "/etc/passwd")]),
        ("hard link climb", vec![Item::Hardlink("top/passwd", "top/../../escape")]),
        ("fifo", vec![Item::Fifo("top/pipe")]),
    ];
    for (name, items) in cases {
        let (dir, result) = unpack_items(&items);
        assert!(matches!(result, Err(SetupError::Unsafe(_))), "{name}: {result:?}");
        assert!(!dir.path().join("escape").exists(), "{name}");
    }
    assert!(!Path::new("/tmp/typesetcraft-escape").exists());
}

#[cfg(unix)]
#[test]
fn links_inside_the_archive_are_kept() {
    let (dir, result) = unpack_items(&[
        Item::Dir("top/bin/x86_64-linux/"),
        Item::File("top/texmf/scripts/tlmgr.pl", b"#!/usr/bin/env perl\n", 0o755),
        Item::File("top/bin/x86_64-linux/pdftex", b"binary", 0o755),
        Item::Symlink("top/bin/x86_64-linux/pdflatex", "pdftex"),
        Item::Symlink("top/bin/x86_64-linux/tlmgr", "../../texmf/scripts/tlmgr.pl"),
        Item::Hardlink("top/bin/x86_64-linux/etex", "top/bin/x86_64-linux/pdftex"),
        // A link to a folder, then a file written through it, stays inside.
        Item::Symlink("top/scripts", "texmf/scripts"),
        Item::File("top/scripts/extra.pl", b"1;\n", 0o644),
    ]);
    result.unwrap();
    let bin = dir.path().join("root/bin/x86_64-linux");
    assert_eq!(fs::read(bin.join("pdflatex")).unwrap(), b"binary");
    assert_eq!(fs::read(bin.join("etex")).unwrap(), b"binary");
    assert!(fs::read_to_string(bin.join("tlmgr")).unwrap().contains("perl"));
    assert!(dir.path().join("root/texmf/scripts/extra.pl").is_file());
}

#[test]
fn an_archive_larger_than_its_limit_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = tar(&[Item::File("top/a", &[0u8; 600], 0o644), Item::File("top/b", &[0u8; 600], 0o644)]);
    let result = unpack::unpack_tar(bytes.as_slice(), &dir.path().join("root"), 1000, &AtomicBool::new(false), &mut |_| {});
    assert!(matches!(&result, Err(SetupError::Unsafe(message)) if message.contains("more than")), "{result:?}");
}

#[test]
fn plans_describe_and_refuse() {
    let home = tempfile::tempdir().unwrap();
    let machine = Machine {
        toolchain: Toolchain::default(),
        typst_dir: Some(home.path().join("tools/typst")),
        tinytex_dir: Some(home.path().join(".TinyTeX")),
    };
    if manifest::typst().is_some() {
        let plan = plan(Component::Typst, &machine).unwrap();
        assert!(plan.origin().starts_with("https://github.com/typst/typst/releases/download/v0.15.1/"));
        assert_eq!(plan.destination, home.path().join("tools/typst"));
        assert_eq!(plan.to_json()["sha256"], plan.sha256().unwrap());
    }
    // biber needs TinyTeX first.
    assert!(matches!(plan(Component::Biber, &machine), Err(SetupError::Unavailable(message)) if message.contains("TinyTeX first")));

    // A TeX somewhere else: no TinyTeX, and no biber mixed into it.
    let mut with_tex = machine.clone();
    with_tex.toolchain.pdflatex = Some(typesetcraft_build::Tool { path: "/usr/bin/pdflatex".into(), version: "pdfTeX 3.14".into() });
    assert!(matches!(plan(Component::TinyTex, &with_tex), Err(SetupError::AlreadyInstalled("TinyTeX", path)) if path == "/usr/bin/pdflatex"));
    assert!(matches!(plan(Component::Biber, &with_tex), Err(SetupError::Unavailable(message)) if message.contains("package manager")));

    // A folder already there that TypesetCraft did not make is refused before downloading.
    fs::create_dir_all(home.path().join(".TinyTeX")).unwrap();
    if manifest::tinytex().is_some() {
        assert!(matches!(plan(Component::TinyTex, &machine), Err(SetupError::DestinationExists(_))));
    }

    // biber goes into the TinyTeX in use.
    if let Some(bin) = typesetcraft_build::tinytex_bin_dir(&home.path().join(".TinyTeX")) {
        let mut tinytex = machine.clone();
        tinytex.toolchain.pdflatex = Some(typesetcraft_build::Tool { path: bin.join("pdflatex"), version: String::new() });
        let plan = plan(Component::Biber, &tinytex).unwrap();
        assert!(matches!(&plan.source, Source::Tlmgr { packages, .. } if packages == &["biber", "biblatex"]));
        assert_eq!(plan.check.program, bin.join("biber"));
    }
}

#[test]
fn every_tlmgr_download_requires_signature_verification() {
    for action in [vec!["update".into(), "--self".into()], vec!["install".into(), "biber".into(), "biblatex".into()]] {
        let args = tlmgr_args(&action);
        assert_eq!(&args[..4], &["--verify-downloads", "--require-verification", "--repository", CTAN]);
        assert_eq!(&args[4..], action.as_slice());
    }
}

#[test]
fn components_round_trip_by_id() {
    for component in Component::ALL {
        assert_eq!(Component::parse(component.id()), Some(component));
    }
    assert_eq!(Component::parse("texlive"), None);
}
