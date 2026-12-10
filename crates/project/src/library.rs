//! The local project library: a registry of projects for the dashboard.
//!
//! Records live in `projects.json` under a per-user base directory. The registry only stores
//! metadata; it never creates, edits or deletes project files. A lock file keeps one process at a
//! time from writing the registry.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

/// The default owner shown for locally added projects.
pub const DEFAULT_OWNER: &str = "You";
/// The largest registry file we are willing to read.
const MAX_STORE_BYTES: u64 = 2 * 1024 * 1024;

/// One entry in the project library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRecord {
    /// Stable identifier derived from the canonical project root.
    pub id: String,
    /// Canonical project root.
    pub root: PathBuf,
    /// Last explicitly opened document, relative to root. Never persists build trust.
    #[serde(default)]
    pub main: Option<PathBuf>,
    /// Display title.
    pub title: String,
    /// Free-form tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Pinned to the dashboard's Favorites section; metadata only.
    #[serde(default)]
    pub favorite: bool,
    /// Owner label; `"You"` for projects added here.
    #[serde(default = "default_owner")]
    pub owner: String,
    /// Unix seconds when the record was created.
    pub created_at: u64,
    /// Unix seconds of the root directory's last modification.
    pub modified_at: u64,
    /// Unix seconds when the project was last opened.
    pub last_opened_at: u64,
    /// Hidden from the main list, files untouched.
    #[serde(default)]
    pub archived: bool,
    /// In the trash, files untouched.
    #[serde(default)]
    pub trashed: bool,
    /// The root directory is no longer present.
    #[serde(default)]
    pub missing: bool,
}

fn default_owner() -> String {
    DEFAULT_OWNER.to_string()
}

/// An open project library. Mutations are in memory until [`ProjectStore::save`].
#[derive(Debug)]
pub struct ProjectStore {
    base: PathBuf,
    records: Vec<ProjectRecord>,
    /// Held for the lifetime of the store to keep other processes out.
    _lock: File,
}

impl ProjectStore {
    /// Open (or create) the library under `base`.
    ///
    /// `base` is created with mode 0700 on Unix. Another process that owns the lock makes this
    /// fail with [`io::ErrorKind::WouldBlock`]; a corrupt registry fails with
    /// [`io::ErrorKind::InvalidData`].
    pub fn open(base: impl AsRef<Path>) -> io::Result<Self> {
        let base = base.as_ref();
        fs::create_dir_all(base).map_err(|error| io_at(base, "create library directory", error))?;
        #[cfg(unix)]
        fs::set_permissions(base, fs::Permissions::from_mode(0o700)).map_err(|error| io_at(base, "protect library directory", error))?;
        let base = base.canonicalize().map_err(|error| io_at(base, "resolve library directory", error))?;

        let lock_path = base.join("projects.lock");
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|error| io_at(&lock_path, "open library lock", error))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(io::Error::new(io::ErrorKind::WouldBlock, format!("{} is locked by another process", lock_path.display())));
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(io_at(&lock_path, "lock library", error)),
        }

        let records = load_records(&base.join("projects.json"))?;
        Ok(Self { base, records, _lock: lock })
    }

    /// The library directory.
    pub fn base(&self) -> &Path {
        &self.base
    }

    /// Every record, in insertion order.
    pub fn list(&self) -> &[ProjectRecord] {
        &self.records
    }

    pub fn get(&self, id: &str) -> Option<&ProjectRecord> {
        self.records.iter().find(|record| record.id == id)
    }

    /// Add a project or refresh an existing one, returning the stored record.
    ///
    /// The root is canonicalized and the id is derived from it, so the same directory is never
    /// recorded twice. Tags, creation time and the archive/trash flags are kept on an existing
    /// record; the title is replaced only when `title` is `Some`.
    pub fn upsert(&mut self, root: impl AsRef<Path>, title: Option<String>) -> io::Result<&ProjectRecord> {
        let root = root.as_ref().canonicalize().map_err(|error| io_at(root.as_ref(), "resolve project root", error))?;
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, format!("{} is not a directory", root.display())));
        }
        let id = id_for(&root);
        let now = unix_now();
        let modified_at = dir_modified(&root).unwrap_or(now);
        let title = clean_title(title);

        if let Some(index) = self.records.iter().position(|record| record.id == id || record.root == root) {
            let record = &mut self.records[index];
            record.id = id;
            record.root = root;
            if let Some(title) = title {
                record.title = title;
            }
            record.last_opened_at = now;
            record.modified_at = modified_at;
            record.missing = false;
            return Ok(record);
        }

        let title = title.unwrap_or_else(|| default_title(&root));
        self.records.push(ProjectRecord {
            id,
            root,
            main: None,
            title,
            tags: Vec::new(),
            favorite: false,
            owner: default_owner(),
            created_at: now,
            modified_at,
            last_opened_at: now,
            archived: false,
            trashed: false,
            missing: false,
        });
        let index = self.records.len() - 1;
        Ok(&self.records[index])
    }

    pub fn set_main(&mut self, id: &str, main: PathBuf) -> io::Result<()> {
        if main.as_os_str().is_empty() || main.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "main must be project-relative"));
        }
        let record =
            self.records.iter_mut().find(|record| record.id == id).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "project not found"))?;
        record.main = Some(main);
        Ok(())
    }

    pub fn clear_main(&mut self, id: &str) -> io::Result<()> {
        let index = self.index_of(id)?;
        self.records[index].main = None;
        Ok(())
    }

    pub fn rename_title(&mut self, id: &str, title: impl Into<String>) -> io::Result<()> {
        let title = title.into().trim().to_string();
        if title.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a project title cannot be empty"));
        }
        let index = self.index_of(id)?;
        self.records[index].title = title;
        Ok(())
    }

    /// Replace a project's tags, trimming blanks and dropping duplicates.
    pub fn set_tags(&mut self, id: &str, tags: Vec<String>) -> io::Result<()> {
        let index = self.index_of(id)?;
        self.records[index].tags = normalize_tags(tags);
        Ok(())
    }

    pub fn add_tag(&mut self, id: &str, tag: impl Into<String>) -> io::Result<()> {
        let tag = tag.into().trim().to_string();
        if tag.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a tag cannot be empty"));
        }
        let index = self.index_of(id)?;
        let tags = &mut self.records[index].tags;
        if !tags.iter().any(|existing| existing.eq_ignore_ascii_case(&tag)) {
            tags.push(tag);
        }
        Ok(())
    }

    pub fn remove_tag(&mut self, id: &str, tag: &str) -> io::Result<()> {
        let index = self.index_of(id)?;
        self.records[index].tags.retain(|existing| !existing.eq_ignore_ascii_case(tag.trim()));
        Ok(())
    }

    pub fn archive(&mut self, id: &str) -> io::Result<()> {
        self.set_archived(id, true)
    }

    pub fn unarchive(&mut self, id: &str) -> io::Result<()> {
        self.set_archived(id, false)
    }

    pub fn trash(&mut self, id: &str) -> io::Result<()> {
        self.set_trashed(id, true)
    }

    /// Take a project out of the trash.
    pub fn restore(&mut self, id: &str) -> io::Result<()> {
        self.set_trashed(id, false)
    }

    pub fn set_archived(&mut self, id: &str, archived: bool) -> io::Result<()> {
        let index = self.index_of(id)?;
        self.records[index].archived = archived;
        Ok(())
    }

    pub fn set_trashed(&mut self, id: &str, trashed: bool) -> io::Result<()> {
        let index = self.index_of(id)?;
        self.records[index].trashed = trashed;
        Ok(())
    }

    pub fn set_favorite(&mut self, id: &str, favorite: bool) -> io::Result<()> {
        let index = self.index_of(id)?;
        self.records[index].favorite = favorite;
        Ok(())
    }

    /// Remove only the registry entry; the project files stay on disk.
    pub fn remove_record(&mut self, id: &str) -> io::Result<()> {
        let index = self.index_of(id)?;
        self.records.remove(index);
        Ok(())
    }

    /// Point a record at a moved project root; the id follows the new canonical root.
    pub fn relocate(&mut self, id: &str, new_root: impl AsRef<Path>) -> io::Result<()> {
        let new_root = new_root.as_ref();
        let root = new_root.canonicalize().map_err(|error| io_at(new_root, "resolve project root", error))?;
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, format!("{} is not a directory", root.display())));
        }
        let new_id = id_for(&root);
        if self.records.iter().any(|record| record.id == new_id && record.id != id) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} is already in the library", root.display())));
        }
        let index = self.index_of(id)?;
        let record = &mut self.records[index];
        record.id = new_id;
        record.root = root;
        record.missing = false;
        record.modified_at = dir_modified(&record.root).unwrap_or_else(unix_now);
        Ok(())
    }

    /// Refresh the `missing` flag for every record; returns how many changed.
    pub fn refresh_missing(&mut self) -> usize {
        let mut changed = 0;
        for record in &mut self.records {
            let missing = !record.root.is_dir();
            if record.missing != missing {
                record.missing = missing;
                changed += 1;
            }
        }
        changed
    }

    /// Write the registry atomically: temp file in the library directory, sync, rename.
    pub fn save(&self) -> io::Result<()> {
        let path = self.base.join("projects.json");
        let mut json = serde_json::to_vec_pretty(&self.records)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("could not encode project library: {error}")))?;
        json.push(b'\n');

        let temp = self.base.join(format!("projects.json.{}.{}.tmp", std::process::id(), unix_nanos()));
        let result = (|| -> io::Result<()> {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.mode(0o600);
            let mut file = options.open(&temp).map_err(|error| io_at(&temp, "create temporary library", error))?;
            file.write_all(&json).map_err(|error| io_at(&temp, "write temporary library", error))?;
            file.sync_all().map_err(|error| io_at(&temp, "sync temporary library", error))?;
            drop(file);
            fs::rename(&temp, &path).map_err(|error| io_at(&path, "replace project library", error))?;
            #[cfg(unix)]
            if let Ok(dir) = File::open(&self.base) {
                let _ = dir.sync_all();
            }
            Ok(())
        })();

        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    fn index_of(&self, id: &str) -> io::Result<usize> {
        self.records
            .iter()
            .position(|record| record.id == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("project {id} is not in the library")))
    }
}

/// Stable FNV-1a 64-bit id for a canonical project root, as 16 lowercase hex digits.
pub fn project_id(root: impl AsRef<Path>) -> io::Result<String> {
    let root = root.as_ref();
    let root = root.canonicalize().map_err(|error| io_at(root, "resolve project root", error))?;
    Ok(id_for(&root))
}

fn id_for(canonical_root: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in canonical_root.as_os_str().as_encoded_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn clean_title(title: Option<String>) -> Option<String> {
    title.map(|title| title.trim().to_string()).filter(|title| !title.is_empty())
}

fn default_title(root: &Path) -> String {
    root.file_name().and_then(|name| name.to_str()).map(str::to_string).filter(|name| !name.is_empty()).unwrap_or_else(|| root.display().to_string())
}

fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut normalized: Vec<String> = Vec::new();
    for tag in tags {
        let tag = tag.trim().to_string();
        if !tag.is_empty() && !normalized.iter().any(|existing| existing.eq_ignore_ascii_case(&tag)) {
            normalized.push(tag);
        }
    }
    normalized
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0)
}

fn unix_nanos() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_nanos()).unwrap_or(0)
}

fn dir_modified(root: &Path) -> Option<u64> {
    fs::metadata(root)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_secs())
}

fn io_at(path: &Path, action: &str, source: io::Error) -> io::Error {
    io::Error::new(source.kind(), format!("{action} {}: {source}", path.display()))
}

fn load_records(path: &Path) -> io::Result<Vec<ProjectRecord>> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_at(path, "read project library", error)),
    };
    if !metadata.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} is not a regular file", path.display())));
    }
    if metadata.len() > MAX_STORE_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} is too large to be a project library", path.display())));
    }
    let bytes = fs::read(path).map_err(|error| io_at(path, "read project library", error))?;
    if bytes.len() as u64 > MAX_STORE_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} is too large to be a project library", path.display())));
    }
    serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("{}: invalid project library: {error}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project_dir(base: &Path, name: &str) -> PathBuf {
        let root = base.join(name);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn upsert_adds_then_updates_one_record() {
        let base = tempfile::tempdir().unwrap();
        let root = project_dir(base.path(), "paper");
        let mut store = ProjectStore::open(base.path()).unwrap();

        let first = store.upsert(&root, None).unwrap().clone();
        assert_eq!(first.id.len(), 16);
        assert!(first.id.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(first.title, "paper");
        assert_eq!(first.owner, DEFAULT_OWNER);
        assert_eq!(first.created_at, first.last_opened_at);
        assert!(!first.archived && !first.trashed && !first.missing);

        store.set_tags(&first.id, vec!["thesis".into(), " spine ".into(), "Thesis".into()]).unwrap();
        store.archive(&first.id).unwrap();
        let updated = store.upsert(root.join("."), Some("My paper".into())).unwrap().clone();
        assert_eq!(store.list().len(), 1);
        assert_eq!(updated.id, first.id);
        assert_eq!(updated.created_at, first.created_at);
        assert_eq!(updated.title, "My paper");
        assert_eq!(updated.tags, vec!["thesis".to_string(), "spine".to_string()]);
        assert!(updated.archived);
    }

    #[test]
    fn same_root_is_never_duplicated() {
        let base = tempfile::tempdir().unwrap();
        let root = project_dir(base.path(), "paper");
        let mut store = ProjectStore::open(base.path()).unwrap();
        let id = store.upsert(&root, None).unwrap().id.clone();
        let from_inside = root.join(".");
        let id_again = store.upsert(&from_inside, None).unwrap().id.clone();
        assert_eq!(id, id_again);
        assert_eq!(store.list().len(), 1);
    }

    #[test]
    fn tags_are_normalized_and_removed() {
        let base = tempfile::tempdir().unwrap();
        let root = project_dir(base.path(), "paper");
        let mut store = ProjectStore::open(base.path()).unwrap();
        let id = store.upsert(&root, None).unwrap().id.clone();

        store.add_tag(&id, " Research ").unwrap();
        store.add_tag(&id, "research").unwrap();
        store.add_tag(&id, "Draft").unwrap();
        assert_eq!(store.get(&id).unwrap().tags, vec!["Research".to_string(), "Draft".to_string()]);
        store.remove_tag(&id, "RESEARCH").unwrap();
        assert_eq!(store.get(&id).unwrap().tags, vec!["Draft".to_string()]);
        store.set_tags(&id, vec![" ".into(), "b".into(), "B".into(), "a".into()]).unwrap();
        assert_eq!(store.get(&id).unwrap().tags, vec!["b".to_string(), "a".to_string()]);
        assert!(store.add_tag(&id, "  ").is_err());
    }

    #[test]
    fn archive_and_trash_only_flip_flags() {
        let base = tempfile::tempdir().unwrap();
        let root = project_dir(base.path(), "paper");
        fs::write(root.join("main.tex"), "source").unwrap();
        let mut store = ProjectStore::open(base.path()).unwrap();
        let id = store.upsert(&root, None).unwrap().id.clone();

        store.archive(&id).unwrap();
        assert!(store.get(&id).unwrap().archived);
        store.unarchive(&id).unwrap();
        assert!(!store.get(&id).unwrap().archived);
        store.trash(&id).unwrap();
        assert!(store.get(&id).unwrap().trashed);
        store.restore(&id).unwrap();
        assert!(!store.get(&id).unwrap().trashed);
        assert_eq!(fs::read_to_string(root.join("main.tex")).unwrap(), "source");

        store.remove_record(&id).unwrap();
        assert!(store.list().is_empty());
        assert!(root.join("main.tex").is_file(), "remove_record must not delete files");
        assert!(store.remove_record(&id).is_err());
    }

    #[test]
    fn refresh_marks_missing_roots() {
        let base = tempfile::tempdir().unwrap();
        let root = project_dir(base.path(), "paper");
        let mut store = ProjectStore::open(base.path()).unwrap();
        let id = store.upsert(&root, None).unwrap().id.clone();
        assert_eq!(store.refresh_missing(), 0);

        fs::remove_dir_all(&root).unwrap();
        assert_eq!(store.refresh_missing(), 1);
        assert!(store.get(&id).unwrap().missing);
        assert_eq!(store.refresh_missing(), 0);
    }

    #[test]
    fn save_reloads_after_reopen() {
        let base = tempfile::tempdir().unwrap();
        let root = project_dir(base.path(), "paper");
        let id = {
            let mut store = ProjectStore::open(base.path()).unwrap();
            let id = store.upsert(&root, Some("Paper".into())).unwrap().id.clone();
            store.set_tags(&id, vec!["a".into()]).unwrap();
            store.save().unwrap();
            id
        };

        let store = ProjectStore::open(base.path()).unwrap();
        let record = store.get(&id).unwrap();
        assert_eq!(record.title, "Paper");
        assert_eq!(record.tags, vec!["a".to_string()]);
        assert_eq!(store.list().len(), 1);
        let leftovers: Vec<_> = fs::read_dir(base.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temporary files must be renamed, not left behind");
    }

    #[test]
    fn corrupt_registry_is_an_error() {
        let base = tempfile::tempdir().unwrap();
        fs::write(base.path().join("projects.json"), "{ not json").unwrap();
        let error = ProjectStore::open(base.path()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("invalid project library"));
    }

    #[test]
    fn oversized_registry_is_an_error() {
        let base = tempfile::tempdir().unwrap();
        let file = File::create(base.path().join("projects.json")).unwrap();
        file.set_len(MAX_STORE_BYTES + 1).unwrap();
        let error = ProjectStore::open(base.path()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("too large"));
    }

    #[test]
    fn second_process_cannot_open_the_store() {
        let base = tempfile::tempdir().unwrap();
        let _first = ProjectStore::open(base.path()).unwrap();
        let error = ProjectStore::open(base.path()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert!(error.to_string().contains("another process"));
    }

    #[test]
    fn id_is_stable_and_follows_a_move() {
        let base = tempfile::tempdir().unwrap();
        let root = project_dir(base.path(), "paper");
        let id = project_id(&root).unwrap();
        assert_eq!(id, project_id(root.join(".")).unwrap());
        assert_eq!(id, project_id(&root).unwrap());

        let mut store = ProjectStore::open(base.path()).unwrap();
        let record_id = store.upsert(&root, None).unwrap().id.clone();
        assert_eq!(record_id, id);

        let moved = base.path().join("renamed");
        fs::rename(&root, &moved).unwrap();
        store.relocate(&id, &moved).unwrap();
        let new_id = store.list()[0].id.clone();
        assert_ne!(new_id, id);
        assert_eq!(new_id, project_id(&moved).unwrap());
        assert_eq!(store.get(&new_id).unwrap().root, moved.canonicalize().unwrap());
    }

    #[test]
    fn relocate_refuses_a_root_already_in_the_library() {
        let base = tempfile::tempdir().unwrap();
        let first = project_dir(base.path(), "first");
        let second = project_dir(base.path(), "second");
        let mut store = ProjectStore::open(base.path()).unwrap();
        let first_id = store.upsert(&first, None).unwrap().id.clone();
        store.upsert(&second, None).unwrap();
        let error = store.relocate(&first_id, &second).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn upsert_rejects_a_missing_root() {
        let base = tempfile::tempdir().unwrap();
        let mut store = ProjectStore::open(base.path()).unwrap();
        assert!(store.upsert(base.path().join("nope"), None).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn favorite_flag_roundtrips_without_touching_project_files() {
        let base = tempfile::tempdir().unwrap();
        let root = project_dir(base.path(), "paper");
        let mut store = ProjectStore::open(base.path().join("library")).unwrap();
        let id = store.upsert(&root, None).unwrap().id.clone();
        store.set_favorite(&id, true).unwrap();
        store.save().unwrap();
        drop(store);
        let reopened = ProjectStore::open(base.path().join("library")).unwrap();
        assert!(reopened.get(&id).unwrap().favorite);
        assert!(!reopened.get(&id).unwrap().archived && !reopened.get(&id).unwrap().trashed);
    }

    #[test]
    fn library_permissions_are_private() {
        let base = tempfile::tempdir().unwrap();
        let root = project_dir(base.path(), "paper");
        let mut store = ProjectStore::open(base.path().join("library")).unwrap();
        store.upsert(&root, None).unwrap();
        store.save().unwrap();
        let library = base.path().join("library");
        assert_eq!(fs::metadata(&library).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(fs::metadata(library.join("projects.json")).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
