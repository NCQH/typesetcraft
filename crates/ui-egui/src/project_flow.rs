//! Owned draft for New Project. Editing and cancelling never creates files.
use std::path::{Component, Path, PathBuf};

use crate::{TemplateKind, i18n::t};

#[derive(Clone)]
pub(crate) struct NewProject {
    pub name: String,
    pub location: String,
    pub template: TemplateKind,
    pub focus: bool,
    pub error: Option<String>,
    pub unfinished: Option<(PathBuf, std::sync::Arc<same_file::Handle>)>,
}

impl NewProject {
    pub fn new(template: TemplateKind) -> Self {
        Self { name: String::new(), location: String::new(), template, focus: true, error: None, unfinished: None }
    }

    pub fn owns_unfinished(&self, target: &Path) -> bool {
        self.unfinished.as_ref().is_some_and(|(path, owned)| {
            (path == target || path.canonicalize().ok().zip(target.canonicalize().ok()).is_some_and(|(a, b)| a == b))
                && std::fs::symlink_metadata(target).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
                && same_file::Handle::from_path(target).is_ok_and(|current| &current == owned.as_ref())
                && std::fs::read_dir(target).is_ok_and(|mut entries| entries.next().is_none())
        })
    }

    pub fn target(&self) -> Result<PathBuf, String> {
        let name = self.name.trim();
        if name.is_empty()
            || matches!(name, "." | "..")
            || name.chars().any(|ch| ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
            || name.ends_with(['.', ' '])
        {
            return Err(t("Enter a project name without path separators or reserved characters.").to_owned());
        }
        if Path::new(name).components().any(|part| !matches!(part, Component::Normal(_))) {
            return Err(t("Enter a project name without path separators or reserved characters.").to_owned());
        }
        let device = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
        if matches!(
            device.as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        ) {
            return Err(t("Enter a project name without path separators or reserved characters.").to_owned());
        }
        let parent = Path::new(self.location.trim());
        if !parent.is_dir() {
            return Err(t("Choose an existing parent folder.").to_owned());
        }
        let target = parent.join(name);
        if target.exists() && !self.owns_unfinished(&target) {
            return Err(t("The project folder already exists. Choose another name or open the existing project.").to_owned());
        }
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_validation_is_read_only_and_refuses_existing_folders() {
        let dir = tempfile::tempdir().unwrap();
        let mut draft = NewProject::new(TemplateKind::Article);
        draft.location = dir.path().display().to_string();
        for name in ["", "..", "a/b", "a\\b", "a:b"] {
            draft.name = name.into();
            assert!(draft.target().is_err());
        }
        for name in ["CON", "nul", "COM1", "com9.tex", "LPT8"] {
            draft.name = name.into();
            assert!(draft.target().is_err(), "{name}");
        }
        for name in ["CONSOLE", "COM10", "nulify"] {
            draft.name = name.into();
            assert!(draft.target().is_ok(), "{name}");
        }
        draft.name = "Luận văn".into();
        let target = draft.target().unwrap();
        assert!(!target.exists());
        std::fs::create_dir(&target).unwrap();
        assert!(draft.target().is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn unfinished_folder_is_recognised_through_another_spelling() {
        let parent = tempfile::tempdir().unwrap();
        let mut draft = NewProject::new(TemplateKind::Article);
        draft.name = "Thesis".into();
        draft.location = format!("{}/./", parent.path().display());
        let target = draft.target().unwrap();
        std::fs::create_dir(&target).unwrap();
        draft.unfinished = Some((target.clone(), std::sync::Arc::new(same_file::Handle::from_path(&target).unwrap())));
        draft.location = parent.path().display().to_string();
        assert!(draft.owns_unfinished(&parent.path().join("Thesis")));
        assert!(draft.target().is_ok());
    }
}
