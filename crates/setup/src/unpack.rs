//! Unpacking a verified `.tar.xz` into an empty directory without letting any entry reach outside
//! it.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader, Read},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use tar::EntryType;

use crate::SetupError;

/// Most entries an archive may hold (TinyTeX-1 has about 6 000).
const MAX_ENTRIES: u64 = 200_000;

/// Unpacks `archive` into `root`, dropping each path's first component (the archive's top-level
/// folder). Refuses absolute paths, `..`, links that point outside `root`, devices and FIFOs, and
/// more than `max_bytes` of content. Calls `progress` with the bytes written so far.
pub(crate) fn unpack_tar_xz(
    archive: &Path,
    root: &Path,
    max_bytes: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), SetupError> {
    let file = File::open(archive)?;
    let reader = lzma_rust2::XzReader::new(BufReader::with_capacity(1 << 16, file), true);
    unpack_tar(reader, root, max_bytes, cancel, progress)
}

pub(crate) fn unpack_tar(
    reader: impl Read,
    root: &Path,
    max_bytes: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), SetupError> {
    fs::create_dir_all(root)?;
    let root = fs::canonicalize(root)?;
    let mut archive = tar::Archive::new(reader);
    let mut written = 0u64;
    let mut count = 0u64;
    for entry in archive.entries().map_err(unpack_error)? {
        if cancel.load(Ordering::Relaxed) {
            return Err(SetupError::Cancelled);
        }
        let mut entry = entry.map_err(unpack_error)?;
        count += 1;
        if count > MAX_ENTRIES {
            return Err(SetupError::Unsafe(format!("the archive has more than {MAX_ENTRIES} entries")));
        }
        let raw = entry.path().map_err(unpack_error)?.into_owned();
        let Some(relative) = strip_first(&raw)? else { continue };
        let target = root.join(&relative);
        let kind = entry.header().entry_type();
        match kind {
            EntryType::Directory => {
                create_dirs(&root, &target)?;
            }
            EntryType::Regular | EntryType::Continuous => {
                let size = entry.header().size().map_err(unpack_error)?;
                if written.saturating_add(size) > max_bytes {
                    return Err(SetupError::Unsafe(format!("the archive unpacks to more than {} MB", max_bytes / 1_000_000)));
                }
                let parent = target.parent().ok_or_else(|| unsafe_path(&raw))?;
                create_dirs(&root, parent)?;
                remove_existing(&target)?;
                let mode = entry.header().mode().unwrap_or(0o644);
                let mut out = create_file(&target, mode)?;
                let mut limited = (&mut entry).take(size);
                written += copy_cancellable(&mut limited, &mut out, cancel)?;
                progress(written);
            }
            EntryType::Symlink => {
                let link = entry.link_name().map_err(unpack_error)?.ok_or_else(|| unsafe_path(&raw))?.into_owned();
                let parent = target.parent().ok_or_else(|| unsafe_path(&raw))?;
                create_dirs(&root, parent)?;
                let depth = fs::canonicalize(parent)?.strip_prefix(&root).map_or(0, |dir| dir.components().count());
                if !link_stays_inside(depth, &link) {
                    return Err(SetupError::Unsafe(format!("{} links outside the install folder ({})", raw.display(), link.display())));
                }
                remove_existing(&target)?;
                symlink(&link, &target)?;
            }
            EntryType::Link => {
                let link = entry.link_name().map_err(unpack_error)?.ok_or_else(|| unsafe_path(&raw))?.into_owned();
                let Some(source) = strip_first(&link)? else { return Err(unsafe_path(&link)) };
                let source = root.join(source);
                let meta = fs::symlink_metadata(&source).map_err(|_| unsafe_path(&link))?;
                if !meta.is_file() || !inside(&root, source.parent().unwrap_or(&root))? {
                    return Err(SetupError::Unsafe(format!("{} is a hard link to something that is not a file in the archive", raw.display())));
                }
                let parent = target.parent().ok_or_else(|| unsafe_path(&raw))?;
                create_dirs(&root, parent)?;
                remove_existing(&target)?;
                fs::hard_link(&source, &target)?;
            }
            // Metadata records the tar reader applies itself.
            EntryType::XGlobalHeader | EntryType::XHeader | EntryType::GNULongName | EntryType::GNULongLink => {}
            other => return Err(SetupError::Unsafe(format!("{} is a {other:?} entry, which is not allowed", raw.display()))),
        }
    }
    Ok(())
}

fn unpack_error(error: io::Error) -> SetupError {
    SetupError::Unpack(error.to_string())
}

fn unsafe_path(path: &Path) -> SetupError {
    SetupError::Unsafe(format!("{} is not a safe path inside the install folder", path.display()))
}

/// The path without its first component, or `None` for the top-level folder itself. Only plain
/// names (and `.`) are accepted.
fn strip_first(path: &Path) -> Result<Option<PathBuf>, SetupError> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return Err(unsafe_path(path)),
        }
    }
    if parts.len() <= 1 {
        return Ok(None);
    }
    Ok(Some(parts[1..].iter().collect()))
}

/// Whether a symlink in a real folder `depth` levels below the root, pointing to `link`, resolves
/// inside the root. `link` must be relative, climb (`..`) only at its start and never above the
/// root; after the climb come plain names, so no earlier link can turn a later `..` outward.
fn link_stays_inside(depth: usize, link: &Path) -> bool {
    let mut climbing = true;
    let mut depth = depth as isize;
    for component in link.components() {
        match component {
            Component::ParentDir if climbing => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            Component::Normal(_) => climbing = false,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

/// Whether `dir` (which exists) resolves inside `root` once symlinks are followed.
fn inside(root: &Path, dir: &Path) -> Result<bool, SetupError> {
    Ok(fs::canonicalize(dir)?.starts_with(root))
}

/// Creates `dir` and its parents, refusing any that resolves outside `root` (a symlinked folder
/// from an earlier entry).
fn create_dirs(root: &Path, dir: &Path) -> Result<(), SetupError> {
    fs::create_dir_all(dir)?;
    if !inside(root, dir)? {
        return Err(SetupError::Unsafe(format!("{} resolves outside the install folder", dir.display())));
    }
    Ok(())
}

/// Removes a file or link already at `path` (archives may repeat a name); never follows a link and
/// never removes a folder.
fn remove_existing(path: &Path) -> Result<(), SetupError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Err(SetupError::Unsafe(format!("{} is both a folder and a file in the archive", path.display()))),
        Ok(_) => Ok(fs::remove_file(path)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// A new file: executable (0o755) when the archive marks any execute bit, otherwise 0o644. Never
/// setuid, setgid or sticky.
fn create_file(path: &Path, mode: u32) -> Result<File, SetupError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if mode & 0o111 != 0 { 0o755 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(options.open(path)?)
}

fn copy_cancellable(reader: &mut impl Read, writer: &mut File, cancel: &AtomicBool) -> Result<u64, SetupError> {
    use io::Write;
    let mut buffer = vec![0u8; 1 << 16];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(SetupError::Cancelled);
        }
        let read = reader.read(&mut buffer).map_err(unpack_error)?;
        if read == 0 {
            return Ok(total);
        }
        writer.write_all(&buffer[..read])?;
        total += read as u64;
    }
}

#[cfg(unix)]
fn symlink(link: &Path, target: &Path) -> Result<(), SetupError> {
    Ok(std::os::unix::fs::symlink(link, target)?)
}

#[cfg(not(unix))]
fn symlink(_link: &Path, target: &Path) -> Result<(), SetupError> {
    Err(SetupError::Unsafe(format!("{} is a symbolic link, which is not supported on this platform", target.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_component_is_dropped_and_climbing_refused() {
        assert_eq!(strip_first(Path::new("top")).ok().flatten(), None);
        assert_eq!(strip_first(Path::new("./top/bin/x")).ok().flatten(), Some(PathBuf::from("bin/x")));
        assert!(strip_first(Path::new("top/../../x")).is_err());
        assert!(strip_first(Path::new("/etc/passwd")).is_err());
    }

    #[test]
    fn links_are_judged_by_name() {
        assert!(link_stays_inside(2, Path::new("pdftex")));
        assert!(link_stays_inside(2, Path::new("../../texmf-dist/scripts/texlive/tlmgr.pl")));
        assert!(!link_stays_inside(1, Path::new("../../outside")));
        assert!(!link_stays_inside(1, Path::new("/usr/bin/perl")));
        assert!(!link_stays_inside(2, Path::new("a/../..")));
    }
}
