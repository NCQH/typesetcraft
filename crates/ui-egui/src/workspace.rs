//! Bounded, per-user UI snapshots. Source text, trust and credentials never enter this format.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

const LIMIT: u64 = 256 * 1024;
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Tab {
    pub path: PathBuf,
    pub caret: usize,
    pub scroll: [f32; 2],
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    pub version: u8,
    /// Identifies this project instance, so a recreated project at the same path is not resumed.
    #[serde(default)]
    pub identity: String,
    pub root: PathBuf,
    pub main: PathBuf,
    pub tabs: Vec<Tab>,
    /// Positions of drafts still waiting for a restore decision; `tabs` tracks disk buffers.
    #[serde(default)]
    pub drafts: Vec<Tab>,
    pub active: PathBuf,
    pub layout: crate::PaneLayout,
    pub view: crate::EditorMode,
    pub show_left: bool,
    #[serde(default = "default_panels")]
    pub panels: [f32; 2],
    pub pdf: (usize, f32, bool),
}
pub(crate) fn default_panels() -> [f32; 2] {
    [crate::theme::size::SIDE_PANEL, crate::theme::size::PDF_PANE]
}

/// A stable token for this project directory instance. Creation time separates a recreated
/// project at the same path; filesystems without it fall back to the path alone.
// ponytail: metadata.created() is best-effort; upgrade to a token stored in typesetcraft.toml when identity must be authoritative.
pub(crate) fn identity_of(root: &Path) -> String {
    let created = fs::metadata(root)
        .and_then(|metadata| metadata.created())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |age| age.as_nanos());
    let created = created.to_string();
    let bytes = root.as_os_str().as_encoded_bytes().iter().copied().chain([0]).chain(created.bytes());
    let hash = bytes.fold(0xcbf29ce484222325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3));
    format!("{hash:016x}")
}

pub(crate) fn filename(dir: &Path, root: &Path, main: &Path) -> PathBuf {
    let hash = root
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .chain([0].iter())
        .chain(main.as_os_str().as_encoded_bytes())
        .fold(0xcbf29ce484222325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3));
    dir.join(format!("{hash:016x}.json"))
}
fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|part| matches!(part, Component::Normal(_)))
}
impl Snapshot {
    fn valid(&self, root: &Path, main: &Path) -> bool {
        self.version == 2
            && self.identity == identity_of(root)
            && self.root == root
            && self.main == main
            && relative(&self.main)
            && (relative(&self.active) || (self.tabs.is_empty() && self.active.as_os_str().is_empty()))
            && self.tabs.len() <= 64
            && (self.tabs.is_empty() || self.tabs.iter().any(|tab| tab.path == self.active))
            && self.tabs.iter().map(|tab| &tab.path).collect::<std::collections::HashSet<_>>().len() == self.tabs.len()
            && self.panels.iter().all(|size| size.is_finite() && (80.0..=4096.0).contains(size))
            && self.tabs.iter().all(|tab| relative(&tab.path) && tab.scroll.iter().all(|value| value.is_finite() && *value >= 0.0 && *value <= 1e7))
            && self.drafts.len() <= 64
            && self.drafts.iter().map(|tab| &tab.path).collect::<std::collections::HashSet<_>>().len() == self.drafts.len()
            && self.drafts.iter().all(|tab| relative(&tab.path) && tab.scroll.iter().all(|value| value.is_finite() && *value >= 0.0 && *value <= 1e7))
            && self.pdf.1.is_finite()
            && (0.25..=4.0).contains(&self.pdf.1)
    }
}
#[cfg(test)]
pub(crate) fn load(dir: &Path, root: &Path, main: &Path) -> Option<Snapshot> {
    read(dir, root, main).ok().flatten()
}
fn read(dir: &Path, root: &Path, main: &Path) -> io::Result<Option<Snapshot>> {
    let path = filename(dir, root, main);
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        fs::File::from(open(&path, OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty()).map_err(io::Error::from)?)
    };
    #[cfg(not(unix))]
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Ok(None);
    }
    let Ok(snapshot) = serde_json::from_slice::<Snapshot>(&bytes) else { return Ok(None) };
    Ok(snapshot.valid(root, main).then_some(snapshot))
}
/// What a restore found. `Invalid` has already moved the unreadable file aside.
pub(crate) enum Loaded {
    Missing,
    Invalid,
    Unreadable,
    Snapshot(Snapshot),
}
pub(crate) fn load_checked(dir: &Path, root: &Path, main: &Path) -> Loaded {
    let path = filename(dir, root, main);
    if !path.exists() {
        return Loaded::Missing;
    }
    // A transient I/O error must not move a good snapshot aside; only bad bytes are quarantined.
    match read(dir, root, main) {
        Ok(Some(snapshot)) => Loaded::Snapshot(snapshot),
        Err(_) => Loaded::Unreadable,
        Ok(None) => {
            // Keep the bytes for inspection instead of overwriting them on the next checkpoint.
            if path.is_file()
                && let Some(name) = path.file_name()
            {
                let mut quarantine = path.with_file_name(format!("{}.invalid", name.to_string_lossy()));
                if quarantine.exists() {
                    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
                    quarantine = path.with_file_name(format!("{}.{stamp}.invalid", name.to_string_lossy()));
                }
                if fs::rename(&path, quarantine).is_err() {
                    // The bytes were not moved aside, so a checkpoint must not overwrite them.
                    return Loaded::Unreadable;
                }
            }
            Loaded::Invalid
        }
    }
}
/// Bound the state folder: renamed/moved projects leave snapshots nothing will read again.
pub(crate) fn prune(dir: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.to_string_lossy().ends_with(".json") || path.to_string_lossy().ends_with(".invalid"))
        .filter_map(|path| Some((path.metadata().ok()?.modified().ok()?, path)))
        .collect();
    if files.len() <= keep {
        return;
    }
    files.sort_by_key(|(modified, _)| *modified);
    for (_, path) in &files[..files.len() - keep] {
        let _ = fs::remove_file(path);
    }
}

/// A newly created project at an old path starts with a fresh workspace.
pub(crate) fn forget(dir: &Path, root: &Path, main: &Path) {
    let _ = fs::remove_file(filename(dir, root, main));
}
pub(crate) fn save(dir: &Path, snapshot: &Snapshot) -> io::Result<()> {
    if !snapshot.valid(&snapshot.root, &snapshot.main) {
        return Err(io::Error::other(crate::i18n::t("invalid workspace snapshot")));
    }
    fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec(snapshot)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::other(crate::i18n::t("workspace snapshot is too large")));
    }
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(&bytes)?;
    // ponytail: no fsync for UI layout state; a crash loses at most this snapshot, never a source.
    file.persist(filename(dir, &snapshot.root, &snapshot.main)).map_err(|error| error.error)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot(root: &Path) -> Snapshot {
        Snapshot {
            version: 2,
            identity: identity_of(root),
            root: root.into(),
            main: "main.tex".into(),
            tabs: vec![Tab { path: "main.tex".into(), caret: 42, scroll: [0.0, 100.0] }],
            drafts: Vec::new(),
            active: "main.tex".into(),
            layout: Default::default(),
            view: Default::default(),
            show_left: true,
            panels: default_panels(),
            pdf: (3, 1.5, false),
        }
    }
    #[test]
    fn splitter_sizes_roundtrip_and_old_snapshots_use_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let mut state = snapshot(&root);
        state.panels = [312.0, 620.0];
        save(dir.path(), &state).unwrap();
        assert_eq!(load(dir.path(), &root, Path::new("main.tex")).unwrap().panels, state.panels);
        let mut json = serde_json::to_value(&state).unwrap();
        json.as_object_mut().unwrap().remove("panels");
        fs::write(filename(dir.path(), &root, Path::new("main.tex")), serde_json::to_vec(&json).unwrap()).unwrap();
        assert_eq!(load(dir.path(), &root, Path::new("main.tex")).unwrap().panels, default_panels());
    }

    #[test]
    fn bounded_versioned_snapshot_roundtrips_without_source_or_trust() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let mut state = snapshot(&root);
        state.drafts = vec![Tab { path: "main.tex".into(), caret: 500, scroll: [0.0, 800.0] }];
        save(dir.path(), &state).unwrap();
        let loaded = load(dir.path(), &root, Path::new("main.tex")).unwrap();
        assert_eq!(loaded.tabs, state.tabs);
        assert_eq!(loaded.drafts, state.drafts);
        state.drafts[0].path = "../outside.tex".into();
        assert!(save(dir.path(), &state).is_err());
        let state = snapshot(&root);
        save(dir.path(), &state).unwrap();
        let bytes = fs::read(filename(dir.path(), &root, Path::new("main.tex"))).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for key in ["text", "trust", "api_key"] {
            assert!(json.get(key).is_none());
        }
        let mut invalid = state.clone();
        invalid.tabs[0].path = "../outside.tex".into();
        assert!(save(dir.path(), &invalid).is_err());
        invalid = state.clone();
        invalid.active = "not-open.tex".into();
        assert!(save(dir.path(), &invalid).is_err());
        invalid = state.clone();
        invalid.tabs.push(invalid.tabs[0].clone());
        assert!(save(dir.path(), &invalid).is_err());
        invalid = state.clone();
        invalid.panels[0] = f32::NAN;
        assert!(save(dir.path(), &invalid).is_err());
        invalid = state.clone();
        invalid.version = 3;
        fs::write(filename(dir.path(), &root, Path::new("main.tex")), serde_json::to_vec(&invalid).unwrap()).unwrap();
        assert!(load(dir.path(), &root, Path::new("main.tex")).is_none());
        fs::File::create(filename(dir.path(), &root, Path::new("main.tex"))).unwrap().set_len(LIMIT + 1).unwrap();
        assert!(load(dir.path(), &root, Path::new("main.tex")).is_none());
    }

    #[test]
    fn recreated_project_at_the_same_path_is_not_resumed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        let state = snapshot(&root);
        save(dir.path(), &state).unwrap();
        assert!(load(dir.path(), &root, Path::new("main.tex")).is_some());
        fs::remove_dir_all(&root).unwrap();
        fs::create_dir(&root).unwrap();
        if identity_of(&root) == state.identity {
            // The filesystem has no creation time; identity falls back to the path.
            return;
        }
        assert!(load(dir.path(), &root, Path::new("main.tex")).is_none());
    }

    #[test]
    fn an_invalid_snapshot_is_moved_aside_and_pruning_stays_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let path = filename(dir.path(), &root, Path::new("main.tex"));
        fs::write(&path, b"broken").unwrap();
        assert!(matches!(load_checked(dir.path(), &root, Path::new("main.tex")), Loaded::Invalid));
        assert!(!path.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        for n in 0..3 {
            let mut state = snapshot(&dir.path().join(format!("p{n}")));
            state.main = "main.tex".into();
            save(dir.path(), &state).unwrap();
        }
        let files = || fs::read_dir(dir.path()).unwrap().count();
        assert!(files() > 2);
        prune(dir.path(), 2);
        assert_eq!(files(), 2);
    }
}
