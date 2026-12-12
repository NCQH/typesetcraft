//! Local review comments per project, stored beside the recovery drafts. Nothing is shared.

use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const MAX_BYTES: u64 = 512 * 1024;
const MAX_COMMENTS: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Comment {
    pub file: String,
    /// Char offsets in the file when the comment was written.
    pub start: usize,
    pub end: usize,
    /// The text the anchor pointed at; a mismatch means the comment moved.
    pub quote: String,
    pub text: String,
    pub resolved: bool,
}

pub(crate) fn path(dir: &Path, root: &Path) -> PathBuf {
    let hash =
        root.as_os_str().as_encoded_bytes().iter().fold(0xcbf29ce484222325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3));
    dir.join(format!("comments-{hash:016x}.json"))
}

pub(crate) fn load(path: &Path) -> Vec<Comment> {
    let Ok(file) = fs::File::open(path) else { return Vec::new() };
    let mut bytes = Vec::new();
    if file.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_BYTES {
        return Vec::new();
    }
    serde_json::from_slice::<Vec<Comment>>(&bytes)
        .unwrap_or_default()
        .into_iter()
        .filter(|comment| !comment.text.trim().is_empty())
        .take(MAX_COMMENTS)
        .collect()
}

pub(crate) fn save(path: &Path, comments: &[Comment]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let comments: Vec<&Comment> = comments.iter().filter(|comment| !comment.text.trim().is_empty()).take(MAX_COMMENTS).collect();
    let staged = serde_json::to_vec(&comments).map_err(io::Error::other)?;
    let mut file = tempfile::Builder::new().prefix(".comments-").tempfile_in(path.parent().unwrap_or(Path::new(".")))?;
    io::Write::write_all(&mut file, &staged)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// Keep an anchor usable after an edit: if the quote moved, point it at the nearest
/// occurrence; if the quote is gone, keep the old range so the comment shows as moved.
pub(crate) fn relocate(comment: &Comment, text: &str) -> Comment {
    if anchored(comment, text) {
        return comment.clone();
    }
    let mut best: Option<(usize, usize)> = None;
    for (byte, _) in text.match_indices(comment.quote.as_str()) {
        let start = text[..byte].chars().count();
        let distance = start.abs_diff(comment.start);
        if best.is_none_or(|(_, previous)| distance < previous) {
            best = Some((start, distance));
        }
    }
    match best {
        Some((start, _)) => {
            let end = start + comment.quote.chars().count();
            Comment { start, end, ..comment.clone() }
        }
        None => comment.clone(),
    }
}

/// Whether the comment's quote still sits at its char range in `text`.
pub(crate) fn anchored(comment: &Comment, text: &str) -> bool {
    let start = text.char_indices().nth(comment.start).map_or(text.len(), |(byte, _)| byte);
    let end = text.char_indices().nth(comment.end).map_or(text.len(), |(byte, _)| byte);
    !comment.quote.is_empty() && text.get(start..end) == Some(comment.quote.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comment() -> Comment {
        Comment { file: "main.tex".into(), start: 1, end: 4, quote: "his".into(), text: "Check this".into(), resolved: false }
    }

    #[test]
    fn comments_roundtrip_and_anchors_follow_the_quote() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path(), Path::new("/projects/paper"));
        save(&file, &[comment()]).unwrap();
        assert_eq!(load(&file), vec![comment()]);
        assert!(anchored(&comment(), "This line"));
        assert!(!anchored(&comment(), "That line"));
        assert!(!anchored(&comment(), ""));
        let moved = relocate(&comment(), "xx This line");
        assert_eq!((moved.start, moved.end), (4, 7));
        assert!(anchored(&moved, "xx This line"));
        assert_eq!(relocate(&comment(), "no quote"), comment());
    }
}
