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
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(folder.join("lock"))?;
        lock.try_lock().map_err(|error| match error {
            fs::TryLockError::WouldBlock => io::Error::other("another window is using this project's recovery files"),
            fs::TryLockError::Error(error) => error,
        })?;
        let path = folder.join("drafts.json");
        let (pending, exists) = match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() <= MAX_SNAPSHOT => {
                let mut bytes = Vec::new();
                File::open(&path)?.take(MAX_SNAPSHOT + 1).read_to_end(&mut bytes)?;
                if bytes.len() as u64 > MAX_SNAPSHOT {
                    return Err(io::Error::other("recovery snapshot is too large"));
                }
                let snapshot: Snapshot = serde_json::from_slice(&bytes)?;
                let mut paths = std::collections::HashSet::new();
                if snapshot.root != root || snapshot.drafts.iter().any(|draft| !relative(&draft.path) || !paths.insert(&draft.path)) {
                    return Err(io::Error::other("recovery snapshot has invalid project or file paths"));
                }
                (snapshot.drafts, true)
            }
            Ok(_) => return Err(io::Error::other("invalid or oversized recovery snapshot")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), false),
            Err(error) => return Err(error),
        };
        Ok(Self { root: root.to_path_buf(), pending, path, _lock: lock, exists })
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
        }
        Ok(())
    }
}

fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|part| matches!(part, Component::Normal(_)))
}
