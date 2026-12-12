//! User snippets kept in the per-user recovery directory as one small JSON file.
//! They are plain text inserted at the cursor; nothing is sent anywhere.

use std::fs;
use std::io::{self, Read as _};
use std::path::Path;

use serde::{Deserialize, Serialize};

const MAX_BYTES: u64 = 256 * 1024;
const MAX_SNIPPETS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Snippet {
    pub name: String,
    pub body: String,
}

pub(crate) fn load(path: &Path) -> Vec<Snippet> {
    let Ok(file) = fs::File::open(path) else { return Vec::new() };
    let mut bytes = Vec::new();
    if file.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_BYTES {
        return Vec::new();
    }
    serde_json::from_slice::<Vec<Snippet>>(&bytes)
        .unwrap_or_default()
        .into_iter()
        .filter(|snippet| !snippet.body.is_empty())
        .take(MAX_SNIPPETS)
        .collect()
}

pub(crate) fn save(path: &Path, snippets: &[Snippet]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let snippets: Vec<&Snippet> = snippets.iter().filter(|snippet| !snippet.body.is_empty()).take(MAX_SNIPPETS).collect();
    let staged = serde_json::to_vec(&snippets).map_err(io::Error::other)?;
    let mut file = tempfile::Builder::new().prefix(".snippets-").tempfile_in(path.parent().unwrap_or(Path::new(".")))?;
    io::Write::write_all(&mut file, &staged)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// Turn `\n` typed as an escape into a real newline for insertion.
pub(crate) fn expand(body: &str) -> String {
    body.replace("\\n", "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_roundtrip_and_skip_empty_bodies() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snippets.json");
        assert!(load(&path).is_empty());
        save(&path, &[Snippet { name: "Figure".into(), body: "\\begin{figure}".into() }, Snippet::default()]).unwrap();
        assert_eq!(load(&path), vec![Snippet { name: "Figure".into(), body: "\\begin{figure}".into() }]);
        assert_eq!(expand("a\\nb"), "a\nb");
    }
}
