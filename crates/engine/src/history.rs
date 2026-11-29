use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use typesetcraft_project::{FileKind, Project};

const MAX_ENTRIES: usize = 50;
const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub created: u64,
    pub files: usize,
    /// A name the user gave this snapshot; labelled snapshots are never pruned.
    #[serde(default)]
    pub label: Option<String>,
}

const LABELS: &str = "labels.json";
const MAX_LABEL: usize = 120;

#[derive(Serialize, Deserialize)]
struct Snapshot {
    root: PathBuf,
    created: u64,
    fingerprint: u64,
    files: Vec<FileText>,
}

#[derive(Serialize, Deserialize)]
struct FileText {
    path: PathBuf,
    text: String,
}

pub struct History {
    root: PathBuf,
    dir: PathBuf,
}

impl History {
    pub fn open(base: &Path, root: &Path) -> std::io::Result<Self> {
        let hash =
            root.as_os_str().as_encoded_bytes().iter().fold(0xcbf29ce484222325_u64, |acc, &byte| (acc ^ u64::from(byte)).wrapping_mul(0x100000001b3));
        let dir = base.join(format!("{hash:016x}"));
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir)?;
        Ok(Self { root: root.to_path_buf(), dir })
    }

    pub fn capture(&self, project: &Project) -> std::io::Result<Option<Entry>> {
        self.capture_with(project, &[])
    }

    /// [`History::capture`], taking the text of the files in `unsaved` from the editor instead of
    /// the disk.
    fn capture_with(&self, project: &Project, unsaved: &[(PathBuf, String)]) -> std::io::Result<Option<Entry>> {
        let mut files = Vec::new();
        let mut bytes = 0_u64;
        for file in project.files() {
            if !source(file.kind) {
                continue;
            }
            let text = match unsaved.iter().find(|(path, _)| *path == file.path) {
                Some((_, text)) => text.clone(),
                None => {
                    let Ok(text) = project.read_text(&file.path) else { continue };
                    text
                }
            };
            bytes = bytes.saturating_add(text.len() as u64);
            if bytes > MAX_BYTES {
                break;
            }
            files.push(FileText { path: file.path.strip_prefix(&self.root).unwrap_or(&file.path).to_path_buf(), text });
        }
        if files.is_empty() {
            return Ok(None);
        }
        let fingerprint = files.iter().fold(0xcbf29ce484222325_u64, |acc, file| {
            let mut hash = acc;
            for byte in file.path.as_os_str().as_encoded_bytes().iter().chain(file.text.as_bytes()) {
                hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
            }
            hash
        });
        if let Some(latest) = self.entries()?.first().and_then(|entry| self.read(&entry.id).ok()).flatten()
            && latest.fingerprint == fingerprint
        {
            return Ok(None);
        }
        let created = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_secs());
        let id = format!("{created}-{fingerprint:016x}");
        let snapshot = Snapshot { root: self.root.clone(), created, fingerprint, files };
        let text = serde_json::to_vec(&snapshot).map_err(std::io::Error::other)?;
        let parent = &self.dir;
        let temp = tempfile::NamedTempFile::new_in(parent)?;
        std::io::Write::write_all(&mut temp.as_file(), &text)?;
        temp.persist(self.dir.join(format!("{id}.json")))?;
        let entries = self.entries()?;
        let labels = self.labels();
        let unlabelled = entries.iter().filter(|entry| !labels.contains_key(&entry.id));
        for entry in unlabelled.skip(MAX_ENTRIES) {
            let _ = fs::remove_file(self.dir.join(format!("{}.json", entry.id)));
        }
        Ok(Some(Entry { id, created, files: snapshot.files.len(), label: None }))
    }

    /// The project-relative paths and texts a snapshot holds.
    pub fn files(&self, id: &str) -> std::io::Result<Vec<(PathBuf, String)>> {
        let snapshot = self.checked(id)?;
        Ok(snapshot.files.into_iter().filter(|file| valid_relative(&file.path)).map(|file| (file.path, file.text)).collect())
    }

    /// Names a snapshot; an empty label removes the name.
    pub fn set_label(&self, id: &str, label: &str) -> std::io::Result<()> {
        self.checked(id)?;
        let label: String = label.trim().chars().filter(|ch| !ch.is_control()).take(MAX_LABEL).collect();
        let mut labels = self.labels();
        if label.is_empty() {
            labels.remove(id);
        } else {
            labels.insert(id.to_owned(), label);
        }
        let text = serde_json::to_vec(&labels).map_err(std::io::Error::other)?;
        let temp = tempfile::NamedTempFile::new_in(&self.dir)?;
        std::io::Write::write_all(&mut temp.as_file(), &text)?;
        temp.persist(self.dir.join(LABELS))?;
        Ok(())
    }

    fn labels(&self) -> BTreeMap<String, String> {
        let path = self.dir.join(LABELS);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() <= 1024 * 1024 => {
                fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
            }
            _ => BTreeMap::new(),
        }
    }

    /// Reads snapshot `id` after checking the id and that it belongs to this project.
    fn checked(&self, id: &str) -> std::io::Result<Snapshot> {
        if id.is_empty() || !id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-') {
            return Err(std::io::Error::other("invalid history id"));
        }
        let snapshot = self.read(id)?.ok_or_else(|| std::io::Error::other("history entry is missing"))?;
        if snapshot.root != self.root {
            return Err(std::io::Error::other("history entry belongs to another project"));
        }
        Ok(snapshot)
    }

    pub fn entries(&self) -> std::io::Result<Vec<Entry>> {
        let labels = self.labels();
        let mut entries = Vec::new();
        for item in fs::read_dir(&self.dir)?.flatten() {
            let path = item.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else { continue };
            if path.file_name().and_then(|name| name.to_str()) == Some(LABELS) {
                continue;
            }
            let Ok(snapshot) = self.read(id) else { continue };
            if let Some(snapshot) = snapshot {
                entries.push(Entry { id: id.to_string(), created: snapshot.created, files: snapshot.files.len(), label: labels.get(id).cloned() });
            }
        }
        entries.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
        Ok(entries)
    }

    /// Writes snapshot `id` back into the project. The current state, with the editor's `unsaved`
    /// text in place of those files, is captured first so the restore can itself be undone; if
    /// that capture fails, or any target would leave the project through a symlink or replace
    /// something other than a regular file, nothing is written.
    pub fn restore(&self, id: &str, project: &Project, unsaved: &[(PathBuf, String)]) -> std::io::Result<Vec<(PathBuf, String)>> {
        let snapshot = self.checked(id)?;
        for file in &snapshot.files {
            if !valid_relative(&file.path) {
                return Err(std::io::Error::other("history entry has an invalid path"));
            }
            check_target(&self.root, &file.path)?;
        }
        self.capture_with(project, unsaved)?;
        let mut restored = Vec::new();
        for file in snapshot.files {
            let path = self.root.join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let temp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(&self.root))?;
            std::io::Write::write_all(&mut temp.as_file(), file.text.as_bytes())?;
            temp.persist(&path)?;
            restored.push((path, file.text));
        }
        Ok(restored)
    }

    fn read(&self, id: &str) -> std::io::Result<Option<Snapshot>> {
        let path = self.dir.join(format!("{id}.json"));
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() <= MAX_BYTES => {
                let bytes = fs::read(path)?;
                serde_json::from_slice(&bytes).map(Some).map_err(std::io::Error::other)
            }
            Ok(_) => Err(std::io::Error::other("invalid history entry")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn source(kind: FileKind) -> bool {
    matches!(kind, FileKind::Tex | FileKind::Typst | FileKind::Bib | FileKind::Class | FileKind::Style)
}

/// Every existing directory on the way to `relative` must be a real directory (not a symlink),
/// and the file itself, if it exists, a regular file.
fn check_target(root: &Path, relative: &Path) -> std::io::Result<()> {
    let mut path = root.to_path_buf();
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        path.push(component);
        let last = components.peek().is_none();
        match fs::symlink_metadata(&path) {
            Ok(meta) if (last && meta.is_file()) || (!last && meta.is_dir()) => {}
            Ok(_) => {
                return Err(std::io::Error::other(format!(
                    "{} is a symlink or not a regular file; the snapshot was not restored",
                    relative.display()
                )));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn valid_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|component| matches!(component, Component::Normal(_)))
}
