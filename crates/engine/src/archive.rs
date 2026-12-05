//! A small ZIP writer for "Download source (.zip)": deflated entries, UTF-8 names, no ZIP64.
//!
//! The project's own files are archived as they are on disk; build artifacts (PDF of the main
//! file, logs, aux files, SyncTeX) are left out, as Overleaf's source download does.

use std::{
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

use flate2::{Compression, Crc, write::DeflateEncoder};

/// Archives larger than this are refused instead of needing ZIP64.
const MAX_TOTAL: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 60_000;

/// Extensions of files a TeX or Typst build writes, never sources.
const BUILD_ARTIFACTS: [&str; 14] = ["aux", "log", "blg", "fls", "fdb_latexmk", "out", "toc", "lof", "lot", "nav", "snm", "xdv", "run.xml", "bcf"];

/// Whether `relative` (a project-relative path) is a build artifact of the main file `main_stem`.
pub fn is_build_artifact(relative: &str, main_stem: &str) -> bool {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    if name.ends_with(".synctex.gz") || name.starts_with(".typesetcraft-build-") {
        return true;
    }
    if name == format!("{main_stem}.pdf") && !relative.contains('/') {
        return true;
    }
    BUILD_ARTIFACTS.iter().any(|extension| name.ends_with(&format!(".{extension}")))
}

struct Central {
    name: Vec<u8>,
    crc: u32,
    compressed: u32,
    size: u32,
    offset: u32,
    time: u16,
    date: u16,
}

/// Writes `files` (archive name, file on disk) into a ZIP at `dest`, atomically.
pub fn write_zip(dest: &Path, root: &Path, files: &[(String, std::path::PathBuf)]) -> io::Result<usize> {
    write_zip_limited(dest, root, files, MAX_TOTAL)
}

fn write_zip_limited(dest: &Path, root: &Path, files: &[(String, std::path::PathBuf)], limit: u64) -> io::Result<usize> {
    let root_handle = open_directory(root)?;
    if files.len() > MAX_ENTRIES {
        return Err(io::Error::other("too many files for a ZIP archive"));
    }
    let parent = dest.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    let mut offset: u64 = 0;
    let mut central = Vec::new();
    let mut total_input = 0;
    for (name, path) in files {
        let Some(mut source) = open_beneath(&root_handle, root, path)? else { continue };
        let meta = source.metadata()?;
        if meta.len() > limit - total_input {
            return Err(io::Error::other("the project is too large for a ZIP archive"));
        }
        let (time, date) = dos_time(meta.modified().ok());
        let mut entry = Central { name: name.replace('\\', "/").into_bytes(), crc: 0, compressed: 0, size: 0, offset: small(offset)?, time, date };
        if entry.name.len() > u16::MAX as usize {
            return Err(io::Error::other("file name is too long for a ZIP archive"));
        }
        let mut header = Vec::with_capacity(30 + entry.name.len());
        header.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        header.extend_from_slice(&20_u16.to_le_bytes()); // version needed
        header.extend_from_slice(&0x0800_u16.to_le_bytes()); // UTF-8 names
        header.extend_from_slice(&8_u16.to_le_bytes()); // deflate
        header.extend_from_slice(&entry.time.to_le_bytes());
        header.extend_from_slice(&entry.date.to_le_bytes());
        header.extend_from_slice(&entry.crc.to_le_bytes());
        header.extend_from_slice(&entry.compressed.to_le_bytes());
        header.extend_from_slice(&entry.size.to_le_bytes());
        header.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        header.extend_from_slice(&0_u16.to_le_bytes());
        header.extend_from_slice(&entry.name);
        temp.write_all(&header)?;
        let data_start = temp.stream_position()?;
        let mut crc = Crc::new();
        let mut encoder = DeflateEncoder::new(&mut temp, Compression::default());
        let mut buffer = [0; 64 * 1024];
        loop {
            let count = source.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            total_input += count as u64;
            if total_input > limit {
                return Err(io::Error::other("the project is too large for a ZIP archive"));
            }
            crc.update(&buffer[..count]);
            encoder.write_all(&buffer[..count])?;
            entry.size += count as u32;
        }
        encoder.finish()?;
        offset = temp.stream_position()?;
        entry.crc = crc.sum();
        entry.compressed = small(offset - data_start)?;
        temp.seek(SeekFrom::Start(u64::from(entry.offset) + 14))?;
        temp.write_all(&entry.crc.to_le_bytes())?;
        temp.write_all(&entry.compressed.to_le_bytes())?;
        temp.write_all(&entry.size.to_le_bytes())?;
        temp.seek(SeekFrom::Start(offset))?;
        if offset > MAX_TOTAL {
            return Err(io::Error::other("the project is too large for a ZIP archive"));
        }
        central.push(entry);
    }
    let start = small(offset)?;
    let mut directory = Vec::new();
    for entry in &central {
        directory.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        directory.extend_from_slice(&20_u16.to_le_bytes()); // version made by
        directory.extend_from_slice(&20_u16.to_le_bytes()); // version needed
        directory.extend_from_slice(&0x0800_u16.to_le_bytes());
        directory.extend_from_slice(&8_u16.to_le_bytes());
        directory.extend_from_slice(&entry.time.to_le_bytes());
        directory.extend_from_slice(&entry.date.to_le_bytes());
        directory.extend_from_slice(&entry.crc.to_le_bytes());
        directory.extend_from_slice(&entry.compressed.to_le_bytes());
        directory.extend_from_slice(&entry.size.to_le_bytes());
        directory.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        directory.extend_from_slice(&[0; 12]); // extra, comment, disk, internal and external attributes
        directory.extend_from_slice(&entry.offset.to_le_bytes());
        directory.extend_from_slice(&entry.name);
    }
    temp.write_all(&directory)?;
    let count = central.len() as u16;
    let mut end = Vec::with_capacity(22);
    end.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    end.extend_from_slice(&[0; 4]); // disk numbers
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&small(directory.len() as u64)?.to_le_bytes());
    end.extend_from_slice(&start.to_le_bytes());
    end.extend_from_slice(&0_u16.to_le_bytes());
    temp.write_all(&end)?;
    temp.as_file().sync_all()?;
    temp.persist(dest).map_err(|error| error.error)?;
    Ok(central.len())
}

fn open_directory(path: &Path) -> io::Result<fs::File> {
    #[cfg(unix)]
    {
        use rustix::fs::{Mode, OFlags, open};
        Ok(fs::File::from(open(path, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())?))
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        // No delete sharing: retained directory handles prevent ancestor rename/junction swaps.
        let dir = fs::OpenOptions::new().read(true).share_mode(1 | 2).custom_flags(0x0200_0000 | 0x0020_0000).open(path)?;
        let meta = dir.metadata()?;
        if !meta.is_dir() || meta.file_attributes() & 0x0400 != 0 {
            return Err(io::Error::other("reparse directory in archive source"));
        }
        Ok(dir)
    }
    #[cfg(not(any(unix, windows)))]
    {
        fs::File::open(path)
    }
}

fn open_beneath(root_handle: &fs::File, root: &Path, path: &Path) -> io::Result<Option<fs::File>> {
    use std::path::Component;
    let relative = path.strip_prefix(root).map_err(|_| io::Error::other("archive source outside project"))?;
    let parts: Vec<_> = relative.components().collect();
    if parts.is_empty() || parts.iter().any(|part| !matches!(part, Component::Normal(_))) {
        return Err(io::Error::other("invalid archive source path"));
    }
    #[cfg(unix)]
    {
        use rustix::fs::{Mode, OFlags, openat};
        let mut dir = root_handle.try_clone()?;
        for part in &parts[..parts.len() - 1] {
            dir = fs::File::from(openat(
                &dir,
                part.as_os_str(),
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )?);
        }
        let file = fs::File::from(openat(
            &dir,
            parts[parts.len() - 1].as_os_str(),
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        Ok(file.metadata()?.is_file().then_some(file))
    }
    #[cfg(windows)]
    {
        let mut guards = vec![root_handle.try_clone()?];
        let mut current = root.to_path_buf();
        for part in &parts[..parts.len() - 1] {
            current.push(part.as_os_str());
            guards.push(open_directory(&current)?);
        }
        current.push(parts[parts.len() - 1].as_os_str());
        let before = fs::symlink_metadata(&current)?;
        if !before.is_file() {
            return Ok(None);
        }
        let file = open_checked(&current, &before)?;
        Ok(Some(file))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (root_handle, parts);
        Err(io::Error::other("safe archive traversal unsupported on this platform"))
    }
}

#[cfg(any(windows, test))]
fn open_checked(path: &Path, before: &fs::Metadata) -> io::Result<fs::File> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        fs::File::from(open(path, OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK, Mode::empty())?)
    };
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        // Win32 FILE_FLAG_OPEN_REPARSE_POINT: inspect the link itself, never its target.
        fs::OpenOptions::new().read(true).custom_flags(0x0020_0000).open(path)?
    };
    #[cfg(not(any(unix, windows)))]
    let file = fs::File::open(path)?;
    let after = file.metadata()?;
    #[cfg(unix)]
    let same = {
        use std::os::unix::fs::MetadataExt;
        before.dev() == after.dev() && before.ino() == after.ino()
    };
    #[cfg(windows)]
    let same = {
        use std::os::windows::fs::MetadataExt;
        // Win32 FILE_ATTRIBUTE_REPARSE_POINT, including non-symlink reparse types.
        after.file_attributes() & 0x0400 == 0 && same_file::Handle::from_file(file.try_clone()?)? == same_file::Handle::from_path(path)?
    };
    #[cfg(not(any(unix, windows)))]
    let same = before.len() == after.len() && before.modified().ok() == after.modified().ok();
    if !before.is_file() || !after.is_file() || !same {
        return Err(io::Error::other("source changed while opening; export cancelled"));
    }
    Ok(file)
}

fn small(value: u64) -> io::Result<u32> {
    u32::try_from(value).map_err(|_| io::Error::other("the project is too large for a ZIP archive"))
}

/// MS-DOS time and date of `time` (UTC), clamped to the format's 1980–2107 range.
fn dos_time(time: Option<std::time::SystemTime>) -> (u16, u16) {
    let seconds = time.and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(315_532_800, |duration| duration.as_secs());
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let year = year.clamp(1980, 2107);
    let time = (((rest / 3600) << 11) | ((rest % 3600 / 60) << 5) | ((rest % 60) / 2)) as u16;
    let date = (((year - 1980) << 9) | (month << 5) | day) as u16;
    (time, date)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::DeflateDecoder;
    use std::io::Read;

    fn u16_at(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    }

    #[test]
    fn writes_a_readable_archive() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.tex"), "Xin chào\n").unwrap();
        fs::create_dir(dir.path().join("sections")).unwrap();
        fs::write(dir.path().join("sections/a.tex"), "a".repeat(1000)).unwrap();
        let dest = dir.path().join("out.zip");
        let files = vec![("main.tex".to_string(), dir.path().join("main.tex")), ("sections/a.tex".to_string(), dir.path().join("sections/a.tex"))];
        assert_eq!(write_zip(&dest, dir.path(), &files).unwrap(), 2);
        let bytes = fs::read(&dest).unwrap();
        let end = bytes.len() - 22;
        assert_eq!(u32_at(&bytes, end), 0x0605_4b50);
        assert_eq!(u16_at(&bytes, end + 10), 2);
        // The first local entry decompresses to the file and matches its CRC.
        assert_eq!(u32_at(&bytes, 0), 0x0403_4b50);
        let size = u32_at(&bytes, 18) as usize;
        let name_len = u16_at(&bytes, 26) as usize;
        assert_eq!(&bytes[30..30 + name_len], b"main.tex");
        let mut text = String::new();
        DeflateDecoder::new(&bytes[30 + name_len..30 + name_len + size]).read_to_string(&mut text).unwrap();
        assert_eq!(text, "Xin chào\n");
        let mut crc = Crc::new();
        crc.update(text.as_bytes());
        assert_eq!(u32_at(&bytes, 14), crc.sum());
    }

    #[cfg(windows)]
    #[test]
    fn rejects_reparse_substitution_with_matching_size_and_time() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.tex");
        let target = dir.path().join("outside.tex");
        fs::write(&source, b"data").unwrap();
        fs::write(&target, b"leak").unwrap();
        let before = fs::symlink_metadata(&source).unwrap();
        fs::File::options().write(true).open(&target).unwrap().set_modified(before.modified().unwrap()).unwrap();
        assert!(open_checked(&source, &before).is_ok());
        fs::remove_file(&source).unwrap();
        if let Err(error) = std::os::windows::fs::symlink_file(&target, &source) {
            if error.kind() == io::ErrorKind::PermissionDenied {
                eprintln!("skipping symlink case: Windows symlink privilege unavailable");
                return;
            }
            panic!("could not create test symlink: {error}");
        }
        assert_eq!(fs::metadata(&source).unwrap().len(), before.len());
        assert_eq!(fs::metadata(&source).unwrap().modified().unwrap(), before.modified().unwrap());
        assert!(open_checked(&source, &before).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_fifo_and_symlink_substitution_after_metadata_check() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("chapter.tex");
        fs::write(&source, b"source").unwrap();
        let before = fs::symlink_metadata(&source).unwrap();
        fs::remove_file(&source).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&source).status().unwrap().success());
        assert!(open_checked(&source, &before).is_err());
        fs::remove_file(&source).unwrap();
        let secret = dir.path().join("outside.tex");
        fs::write(&secret, b"secret").unwrap();
        std::os::unix::fs::symlink(&secret, &source).unwrap();
        assert!(open_checked(&source, &before).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn skips_a_source_replaced_by_a_fifo_before_export() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("chapter.tex");
        assert!(std::process::Command::new("mkfifo").arg(&source).status().unwrap().success());
        let dest = dir.path().join("out.zip");
        assert_eq!(write_zip(&dest, dir.path(), &[("chapter.tex".into(), source)]).unwrap(), 0);
        assert_eq!(fs::read(dest).unwrap().len(), 22);
    }

    #[cfg(unix)]
    #[test]
    fn ancestor_substitution_is_rejected_and_retained_root_does_not_follow_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let outside = dir.path().join("outside");
        fs::create_dir_all(root.join("sections")).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(root.join("sections/chapter.tex"), b"inside").unwrap();
        fs::write(outside.join("chapter.tex"), b"secret").unwrap();
        let retained = open_directory(&root).unwrap();
        fs::rename(root.join("sections"), root.join("saved")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("sections")).unwrap();
        let dest = dir.path().join("out.zip");
        assert!(write_zip(&dest, &root, &[("sections/chapter.tex".into(), root.join("sections/chapter.tex"))]).is_err());
        assert!(!dest.exists());
        fs::rename(&root, dir.path().join("old-project")).unwrap();
        std::os::unix::fs::symlink(&outside, &root).unwrap();
        let mut source = open_beneath(&retained, &root, &root.join("saved/chapter.tex")).unwrap().unwrap();
        let mut bytes = Vec::new();
        source.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"inside");
    }

    #[cfg(windows)]
    #[test]
    fn retained_directory_handle_blocks_ancestor_rename() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        let guard = open_directory(&root).unwrap();
        assert!(fs::rename(&root, dir.path().join("moved")).is_err());
        drop(guard);
        fs::rename(&root, dir.path().join("moved")).unwrap();
    }

    #[test]
    fn refuses_oversized_sources_without_replacing_destination() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("large.bin");
        fs::File::create(&source).unwrap().set_len(MAX_TOTAL + 1).unwrap();
        let dest = dir.path().join("out.zip");
        fs::write(&dest, b"previous archive").unwrap();
        assert!(write_zip(&dest, dir.path(), &[("large.bin".into(), source)]).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"previous archive");
    }

    #[test]
    fn limits_total_uncompressed_size_even_for_compressible_files() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.tex");
        fs::write(&source, vec![b'a'; 80_000]).unwrap();
        let files = vec![("a.tex".into(), source.clone()), ("b.tex".into(), source)];
        let dest = dir.path().join("out.zip");
        assert!(write_zip_limited(&dest, dir.path(), &files, 100_000).is_err());
        assert!(!dest.exists());
        assert_eq!(write_zip_limited(&dest, dir.path(), &files, 160_000).unwrap(), 2);
    }

    #[test]
    fn skips_build_artifacts_only() {
        for artifact in ["main.pdf", "main.log", "main.aux", "main.synctex.gz", "sub/chapter.aux", "main.fdb_latexmk"] {
            assert!(is_build_artifact(artifact, "main"), "{artifact}");
        }
        for source in ["main.tex", "figures/plot.pdf", "refs.bib", "other.pdf", "logo.png"] {
            assert!(!is_build_artifact(source, "main"), "{source}");
        }
    }

    #[test]
    fn dos_dates_round_to_the_format() {
        let (time, date) = dos_time(Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_764_288_000 + 3_661)));
        // 2025-11-28 01:01:01 UTC.
        assert_eq!(date >> 9, 2025 - 1980);
        assert_eq!((date >> 5) & 0xf, 11);
        assert_eq!(date & 0x1f, 28);
        assert_eq!(time >> 11, 1);
        assert_eq!((time >> 5) & 0x3f, 1);
    }
}
