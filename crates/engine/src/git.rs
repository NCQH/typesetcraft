//! Optional local Git: a thin wrapper over the `git` program. No network, no credentials, no
//! destructive commands; a project only becomes a repository when the user asks.

use std::path::Path;
use std::process::{Command, Output};

fn run(root: &Path, args: &[&str]) -> Result<Output, String> {
    Command::new("git").args(args).current_dir(root).env("GIT_TERMINAL_PROMPT", "0").output().map_err(|error| format!("could not run git: {error}"))
}

/// Whether the `git` program is available.
pub fn available() -> bool {
    Command::new("git").arg("--version").output().is_ok_and(|output| output.status.success())
}

/// Whether `root` itself is the top of a Git work tree. A project nested inside a larger
/// repository is not treated as one, so commits never reach a parent repository.
pub fn is_repository(root: &Path) -> bool {
    run(root, &["rev-parse", "--show-toplevel"]).is_ok_and(|output| {
        output.status.success() && Path::new(String::from_utf8_lossy(&output.stdout).trim()).canonicalize().ok() == root.canonicalize().ok()
    })
}

/// `git status --short --branch` plus the diff stat; read-only.
pub fn status(root: &Path) -> Result<String, String> {
    let status = run(root, &["status", "--short", "--branch"])?;
    let stat = run(root, &["diff", "--stat"])?;
    if !status.status.success() {
        return Err(String::from_utf8_lossy(&status.stderr).trim().to_owned());
    }
    let mut text = String::from_utf8_lossy(&status.stdout).into_owned();
    if stat.status.success() && !stat.stdout.is_empty() {
        text.push('\n');
        text.push_str(&String::from_utf8_lossy(&stat.stdout));
    }
    Ok(text)
}

/// Unstaged differences as a plain unified diff, bounded so a huge file cannot flood the dialog.
pub fn diff(root: &Path) -> Result<String, String> {
    const LIMIT: usize = 128 * 1024;
    let output = run(root, &["diff", "--no-color", "--no-ext-diff"])?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    if text.len() > LIMIT {
        let mut cut = LIMIT;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n… diff truncated");
    }
    Ok(text)
}

/// Recent commits, newest first; read-only and bounded. A repository with no commits is empty.
pub fn history(root: &Path, limit: usize) -> Result<String, String> {
    let limit = format!("-{limit}");
    let output = run(root, &["log", &limit, "--format=%h %ad %s", "--date=short"])?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("does not have any commits") { Ok(String::new()) } else { Err(stderr.trim().to_owned()) }
    }
}

/// Create a repository at `root`; the caller has already asked the user.
pub fn init(root: &Path) -> Result<String, String> {
    if is_repository(root) {
        return Ok("already a repository".into());
    }
    let output = run(root, &["init"])?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// Commit everything the user staged or edited; no push, and nothing is added automatically.
pub fn commit(root: &Path, message: &str) -> Result<String, String> {
    let message = message.trim();
    if message.is_empty() {
        return Err("enter a commit message".into());
    }
    let output = run(root, &["commit", "-m", message])?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_inside_a_parent_repository_is_not_treated_as_its_own() {
        if !available() {
            return;
        }
        let parent = tempfile::tempdir().unwrap();
        init(parent.path()).unwrap();
        let project = parent.path().join("project");
        std::fs::create_dir(&project).unwrap();
        assert!(is_repository(parent.path()));
        assert!(!is_repository(&project), "a parent repository must not own the project's commits");
    }

    #[test]
    fn status_init_and_commit_work_in_a_temporary_repository() {
        if !available() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.tex"), "source").unwrap();
        assert!(!is_repository(dir.path()));
        init(dir.path()).unwrap();
        assert!(is_repository(dir.path()));
        for (key, value) in [("user.name", "TypesetCraft test"), ("user.email", "test@example.invalid")] {
            let config = Command::new("git").args(["config", key, value]).current_dir(dir.path()).output().unwrap();
            assert!(config.status.success());
        }
        let status = status(dir.path()).unwrap();
        assert!(status.contains("main.tex"), "{status}");
        // Nothing is staged automatically: commit refuses until the user stages.
        assert!(commit(dir.path(), "first").is_err());
        let add = Command::new("git").args(["add", "main.tex"]).current_dir(dir.path()).output().unwrap();
        assert!(add.status.success());
        assert!(commit(dir.path(), "first").is_ok());
        assert!(history(dir.path(), 10).unwrap().contains("first"));
        std::fs::write(dir.path().join("main.tex"), "changed").unwrap();
        let changes = diff(dir.path()).unwrap();
        assert!(changes.contains("-source"), "{changes}");
        assert!(commit(dir.path(), "  ").is_err());
    }
}
