use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Read, Write},
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

// ponytail: one bounded snapshot per project; use a journal if larger workspaces need incremental writes.
const MAX_SNAPSHOT: u64 = 64 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub(crate) struct Draft<P = PathBuf, S = String> {
    pub path: P,
    pub original: S,
    pub text: S,
}

impl Draft {
    fn borrowed(&self) -> Draft<&Path, &str> {
        Draft { path: &self.path, original: &self.original, text: &self.text }
    }
}

#[derive(Deserialize)]
struct Snapshot {
    root: PathBuf,
    drafts: Vec<Draft>,
}

pub(crate) struct Recovery {
    pub root: PathBuf,
    pub pending: Vec<Draft>,
    pub warning: Option<PathBuf>,
    path: PathBuf,
    _lock: File,
    exists: bool,
}

impl Drop for Recovery {
    fn drop(&mut self) {
        let _ = self._lock.unlock();
    }
}

impl Recovery {
    pub fn open(base: &Path, root: &Path) -> io::Result<Self> {
        // A stable filename across app versions. The root stored in the snapshot detects collisions.
        let hash =
            root.as_os_str().as_encoded_bytes().iter().fold(0xcbf29ce484222325_u64, |acc, &byte| (acc ^ u64::from(byte)).wrapping_mul(0x100000001b3));
        let folder = base.join(format!("{hash:016x}"));
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&folder)?;
        sync_directory(base)?;
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(folder.join("lock"))?;
        lock.try_lock().map_err(|error| match error {
            fs::TryLockError::WouldBlock => io::Error::other("another window is using this project's recovery files"),
            fs::TryLockError::Error(error) => error,
        })?;
        let path = folder.join("drafts.json");
        let load = || -> io::Result<(Vec<Draft>, bool)> {
            Ok(match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_file() && meta.len() <= MAX_SNAPSHOT => {
                    let mut bytes = Vec::new();
                    File::open(&path)?.take(MAX_SNAPSHOT + 1).read_to_end(&mut bytes)?;
                    if bytes.len() as u64 > MAX_SNAPSHOT {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "recovery snapshot is too large"));
                    }
                    let snapshot: Snapshot = serde_json::from_slice(&bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                    let mut paths = std::collections::HashSet::new();
                    if snapshot.root != root || snapshot.drafts.iter().any(|draft| !relative(&draft.path) || !paths.insert(&draft.path)) {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "recovery snapshot has invalid project or file paths"));
                    }
                    (snapshot.drafts, true)
                }
                Ok(meta) if meta.is_file() => return Err(io::Error::new(io::ErrorKind::InvalidData, "oversized recovery snapshot")),
                Ok(_) => return Err(io::Error::other("invalid recovery snapshot file type")),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), false),
                Err(error) => return Err(error),
            })
        };
        let (pending, exists, warning) = match load() {
            Ok((pending, exists)) => (pending, exists, None),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                // Preserve every byte under a unique name; never overwrite an older quarantine.
                let quarantine = tempfile::Builder::new().prefix("drafts-invalid-").suffix(".json").tempfile_in(&folder)?.into_temp_path();
                fs::rename(&path, &quarantine)?;
                let saved = quarantine.keep().map_err(|error| error.error)?;
                sync_directory(&folder)?;
                (Vec::new(), false, Some(saved))
            }
            Err(error) => return Err(error),
        };
        Ok(Self { root: root.to_path_buf(), pending, warning, path, _lock: lock, exists })
    }

    pub fn write<'a>(&'a mut self, drafts: impl Iterator<Item = Draft<&'a Path, &'a str>>) -> io::Result<()> {
        let drafts: Vec<_> = self.pending.iter().map(Draft::borrowed).chain(drafts).collect();
        if drafts.is_empty() {
            if self.exists {
                match fs::remove_file(&self.path) {
                    Ok(()) => (),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                    Err(error) => return Err(error),
                }
                sync_directory(self.path.parent().ok_or_else(|| io::Error::other("missing recovery directory"))?)?;
                self.exists = false;
            }
        } else {
            let parent = self.path.parent().ok_or_else(|| io::Error::other("missing recovery directory"))?;
            let temp = tempfile::NamedTempFile::new_in(parent)?;
            #[derive(Serialize)]
            struct SnapshotRef<'a> {
                root: &'a Path,
                drafts: Vec<Draft<&'a Path, &'a str>>,
            }
            {
                let mut writer = BufWriter::new(temp.as_file());
                serde_json::to_writer(&mut writer, &SnapshotRef { root: &self.root, drafts })?;
                writer.flush()?;
            }
            if temp.as_file().metadata()?.len() > MAX_SNAPSHOT {
                return Err(io::Error::other("recovery snapshot exceeds 64 MiB"));
            }
            temp.as_file().sync_all()?;
            temp.persist(&self.path)?;
            self.exists = true;
            sync_directory(parent)?;
        }
        Ok(())
    }
}

fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|part| matches!(part, Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoints_replace_and_delete_snapshots_across_reopen() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("project");
        let mut store = Recovery::open(base.path(), &root).unwrap();
        let path = store.path.clone();
        for text in ["first", "replacement"] {
            store.write(std::iter::once(Draft { path: Path::new("main.tex"), original: "disk", text })).unwrap();
            assert!(path.is_file());
        }
        drop(store);
        let mut store = Recovery::open(base.path(), &root).unwrap();
        assert_eq!(store.pending[0].text, "replacement");
        store.pending.clear();
        store.write(std::iter::empty()).unwrap();
        assert!(!path.exists());
        drop(store);
        assert!(Recovery::open(base.path(), &root).unwrap().pending.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn directory_sync_propagates_io_errors() {
        let base = tempfile::tempdir().unwrap();
        assert!(sync_directory(base.path()).is_ok());
        assert!(sync_directory(&base.path().join("missing")).is_err());
    }

    #[test]
    fn quarantines_corrupt_snapshots_without_losing_bytes_or_blocking_reopen() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("project");
        fs::create_dir(&root).unwrap();
        let source = root.join("main.tex");
        fs::write(&source, "source on disk").unwrap();
        let store = Recovery::open(base.path(), &root).unwrap();
        let path = store.path.clone();
        drop(store);
        for corrupt in ["{broken JSON", r#"{"root":"wrong-project","drafts":[]}"#] {
            fs::write(&path, corrupt).unwrap();
            let store = Recovery::open(base.path(), &root).unwrap();
            assert!(store.pending.is_empty());
            assert!(store.warning.is_some());
            assert!(!path.exists());
            drop(store);
        }
        let mut preserved = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|entry| entry.file_name().unwrap().to_string_lossy().starts_with("drafts-invalid-"))
            .map(|entry| fs::read_to_string(entry).unwrap())
            .collect::<Vec<_>>();
        preserved.sort();
        assert_eq!(preserved.len(), 2);
        assert!(preserved.contains(&"{broken JSON".into()));
        assert_eq!(fs::read_to_string(source).unwrap(), "source on disk");
        assert!(Recovery::open(base.path(), &root).unwrap().warning.is_none());
    }

    #[test]
    fn quarantines_oversized_snapshot_and_allows_new_drafts() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("project");
        let store = Recovery::open(base.path(), &root).unwrap();
        let path = store.path.clone();
        drop(store);
        File::create(&path).unwrap().set_len(MAX_SNAPSHOT + 1).unwrap();
        let mut store = Recovery::open(base.path(), &root).unwrap();
        assert!(store.warning.is_some());
        store.write(std::iter::once(Draft { path: Path::new("main.tex"), original: "old", text: "draft" })).unwrap();
        drop(store);
        let store = Recovery::open(base.path(), &root).unwrap();
        assert_eq!(store.pending.len(), 1);
        assert_eq!(store.pending[0].text, "draft");
        assert!(store.warning.is_none());
        assert!(fs::read_dir(path.parent().unwrap()).unwrap().any(|entry| {
            let entry = entry.unwrap();
            entry.file_name().to_string_lossy().starts_with("drafts-invalid-") && entry.metadata().unwrap().len() == MAX_SNAPSHOT + 1
        }));
    }
}
