//! Project discovery: the root folder, main document, source files and local settings.
//!
//! This crate is pure: it reads files and returns data. It does not run a compiler, render PDFs or know
//! about the UI.

#![forbid(unsafe_code)]

use std::{
    collections::HashSet,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub mod library;

pub use library::{ProjectRecord, ProjectStore, project_id};

/// The largest source file we read while looking for the main document.
const MAX_SCAN_BYTES: u64 = 2 * 1024 * 1024;
/// The largest source file the editor opens in the prototype.
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("{path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{path}: {message}")]
    Config { path: String, message: String },
    #[error("no .tex, .ltx or .typ file found under {0}")]
    NoTexFiles(String),
    #[error("{path}: {message}")]
    InvalidMain { path: String, message: &'static str },
    #[error("could not choose a main document among: {0}")]
    AmbiguousMain(String),
    #[error("{path} is too large to open ({size} bytes)")]
    TooLarge { path: String, size: u64 },
    #[error("project scan exceeded its limit (12 directory levels or 4000 source files): {0}")]
    ScanLimit(String),
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    #[default]
    Latexmk,
    PdfLatex,
    XeLatex,
    LuaLatex,
    Typst,
}

impl Engine {
    pub const ALL: [Self; 5] = [Self::Latexmk, Self::PdfLatex, Self::XeLatex, Self::LuaLatex, Self::Typst];

    pub fn id(self) -> &'static str {
        match self {
            Self::Latexmk => "latexmk",
            Self::PdfLatex => "pdflatex",
            Self::XeLatex => "xelatex",
            Self::LuaLatex => "lualatex",
            Self::Typst => "typst",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Latexmk => "Latexmk (recommended)",
            Self::PdfLatex => "pdfLaTeX",
            Self::XeLatex => "XeLaTeX",
            Self::LuaLatex => "LuaLaTeX",
            Self::Typst => "Typst",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "latexmk" | "auto" => Some(Self::Latexmk),
            "pdflatex" | "pdf" => Some(Self::PdfLatex),
            "xelatex" | "xe" => Some(Self::XeLatex),
            "lualatex" | "lua" => Some(Self::LuaLatex),
            "typst" => Some(Self::Typst),
            _ => None,
        }
    }
}

/// Local project settings, saved as `typesetcraft.toml` in the project root.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ProjectConfig {
    /// Main `.tex`, `.ltx` or `.typ` file, relative to the project root.
    pub main: Option<String>,
    /// Preferred engine; `None` means select the default for the main document.
    pub engine: Option<String>,
    /// Output directory, relative to the project root.
    #[serde(alias = "output_dir")]
    pub output_dir: Option<String>,
    /// Extra arguments appended to the TeX command.
    #[serde(alias = "extra_args")]
    pub extra_args: Vec<String>,
    /// Opt in to `-shell-escape`. Off by default.
    #[serde(alias = "shell_escape")]
    pub shell_escape: bool,
}

impl ProjectConfig {
    pub fn load(root: &Path) -> Result<Self, ProjectError> {
        load_config(root)
    }

    pub fn engine(&self) -> Option<Engine> {
        self.engine.as_deref().and_then(Engine::parse)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Tex,
    Typst,
    Bib,
    Class,
    Style,
    Image,
    Other,
}

impl FileKind {
    pub fn from_path(path: &Path) -> Self {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        match ext.as_str() {
            "tex" | "ltx" => Self::Tex,
            "typ" => Self::Typst,
            "bib" => Self::Bib,
            "cls" => Self::Class,
            "sty" | "def" | "clo" => Self::Style,
            "png" | "jpg" | "jpeg" | "pdf" | "eps" | "svg" | "gif" | "bmp" | "tif" | "tiff" => Self::Image,
            _ => Self::Other,
        }
    }

    pub fn is_text(self) -> bool {
        matches!(self, Self::Tex | Self::Typst | Self::Bib | Self::Class | Self::Style | Self::Other)
    }
}

#[derive(Clone, Debug)]
pub struct ProjectFile {
    pub path: PathBuf,
    pub relative: String,
    pub kind: FileKind,
}

#[derive(Clone, Debug)]
pub struct Project {
    root: PathBuf,
    main: PathBuf,
    files: Vec<ProjectFile>,
    config: ProjectConfig,
    warnings: Vec<String>,
}

/// Return source files that can be offered when automatic main selection is ambiguous.
/// Uses the same project scan and TeX document heuristics as `Project::open`.
pub fn main_candidates(root: impl AsRef<Path>) -> Result<Vec<ProjectFile>, ProjectError> {
    let root = root.as_ref();
    let canonical_root = root.canonicalize().map_err(|source| io_error(root, source))?;
    if !canonical_root.is_dir() {
        return Err(io_error(&canonical_root, io::Error::new(io::ErrorKind::NotADirectory, "not a directory")));
    }
    let root = canonical_root;
    let files = scan_files(&root)?;
    let mut warnings = Vec::new();
    match choose_main(&root, &files, &mut warnings) {
        Ok(_) => Ok(Vec::new()),
        Err(ProjectError::AmbiguousMain(_)) => {
            let sources: Vec<_> = files.into_iter().filter(|f| matches!(f.kind, FileKind::Tex | FileKind::Typst)).collect();
            // A long TeX book lists only files that could be the preamble. A mixed TeX/Typst
            // project, or an unreadable source, keeps every candidate so none can be hidden.
            if !sources.iter().all(|f| f.kind == FileKind::Tex) {
                return Ok(sources);
            }
            let mut documents = Vec::new();
            for file in &sources {
                let Ok(bytes) = read_bounded(&file.path, MAX_SCAN_BYTES) else { return Ok(sources) };
                if String::from_utf8_lossy(&bytes).contains("\\documentclass") {
                    documents.push(file.clone());
                }
            }
            Ok(if documents.is_empty() { sources } else { documents })
        }
        Err(error) => Err(error),
    }
}

/// Scan `root` now and return its source files, for pickers that must see files added outside the app.
pub fn source_files(root: impl AsRef<Path>) -> Result<Vec<ProjectFile>, ProjectError> {
    let root = root.as_ref();
    let canonical_root = root.canonicalize().map_err(|source| io_error(root, source))?;
    if !canonical_root.is_dir() {
        return Err(io_error(&canonical_root, io::Error::new(io::ErrorKind::NotADirectory, "not a directory")));
    }
    Ok(scan_files(&canonical_root)?.into_iter().filter(|f| matches!(f.kind, FileKind::Tex | FileKind::Typst)).collect())
}

impl Project {
    /// Open a project rooted at `root` and choose its main document.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, ProjectError> {
        Self::open_with_main(root, None)
    }

    /// Open a project with an explicit main document (from the CLI or a file picker).
    pub fn open_with_main(root: impl AsRef<Path>, explicit_main: Option<&Path>) -> Result<Self, ProjectError> {
        let root = root.as_ref();
        let root = root.canonicalize().map_err(|source| io_error(root, source))?;
        if !root.is_dir() {
            return Err(io_error(&root, io::Error::new(io::ErrorKind::NotADirectory, "not a directory")));
        }

        let config = load_config(&root)?;
        let files = scan_files(&root)?;
        let mut warnings = Vec::new();
        let candidate = explicit_main.or_else(|| config.main.as_deref().map(Path::new));
        let main = match candidate {
            Some(path) => validate_main(&root, &root.join(path))?,
            None => validate_main(&root, &choose_main(&root, &files, &mut warnings)?.path)?,
        };
        Ok(Self { root, main, files, config, warnings })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn main(&self) -> &Path {
        &self.main
    }

    pub fn is_typst(&self) -> bool {
        FileKind::from_path(&self.main) == FileKind::Typst
    }

    pub fn main_relative(&self) -> String {
        self.relative(&self.main)
    }

    pub fn files(&self) -> &[ProjectFile] {
        &self.files
    }

    pub fn config(&self) -> &ProjectConfig {
        &self.config
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| path.to_string_lossy().into_owned())
    }

    pub fn contains(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
    }

    pub fn tex_files(&self) -> impl Iterator<Item = &ProjectFile> {
        self.files.iter().filter(|f| f.kind == FileKind::Tex)
    }

    pub fn read_text(&self, path: &Path) -> Result<String, ProjectError> {
        read_text_bounded(path, MAX_FILE_BYTES)
    }

    /// Update known committed paths even when a concurrent change prevents a full rescan.
    pub fn apply_file_mutation(&mut self, old: Option<&Path>, new: Option<&Path>) {
        let was_main = old.is_some_and(|old| self.main == old);
        self.files.retain(|file| Some(file.path.as_path()) != old && Some(file.path.as_path()) != new);
        if let Some(new) = new {
            self.files.push(ProjectFile { path: new.to_path_buf(), relative: self.relative(new), kind: FileKind::from_path(new) });
            self.files.sort_by_key(|file| file.relative.to_lowercase());
            if was_main {
                self.main = new.to_path_buf();
            }
        }
    }

    pub fn reload_config(&mut self) -> Result<(), ProjectError> {
        self.config = load_config(&self.root)?;
        Ok(())
    }

    /// Refresh the file list from disk, keeping the chosen main document when it still exists.
    pub fn refresh_files(&mut self) -> Result<(), ProjectError> {
        self.files = scan_files(&self.root)?;
        Ok(())
    }
}

fn io_error(path: &Path, source: io::Error) -> ProjectError {
    ProjectError::Io { path: path.display().to_string(), source }
}

fn load_config(root: &Path) -> Result<ProjectConfig, ProjectError> {
    let path = root.join("typesetcraft.toml");
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(ProjectConfig::default()),
        Err(error) => return Err(io_error(&path, error)),
        Ok(_) => {}
    }
    let text = read_text_bounded(&path, MAX_FILE_BYTES)?;
    let config: ProjectConfig =
        toml::from_str(&text).map_err(|error| ProjectError::Config { path: path.display().to_string(), message: error.to_string() })?;
    if let Some(value) = &config.engine
        && config.engine().is_none()
    {
        return Err(ProjectError::Config { path: path.display().to_string(), message: format!("unknown engine `{value}`") });
    }
    Ok(config)
}

fn validate_main(root: &Path, path: &Path) -> Result<PathBuf, ProjectError> {
    let invalid = |message| ProjectError::InvalidMain { path: path.display().to_string(), message };
    let kind = FileKind::from_path(path);
    if !matches!(kind, FileKind::Tex | FileKind::Typst) {
        return Err(invalid("main document must be a .tex, .ltx or .typ file"));
    }
    let main = path.canonicalize().map_err(|source| io_error(path, source))?;
    if !main.starts_with(root) {
        return Err(invalid("main document is outside the project root"));
    }
    if FileKind::from_path(&main) != kind || !fs::metadata(&main).map_err(|source| io_error(&main, source))?.is_file() {
        return Err(invalid("main document must resolve to a regular file of the same source kind"));
    }
    Ok(main)
}

fn choose_main<'a>(root: &Path, files: &'a [ProjectFile], warnings: &mut Vec<String>) -> Result<&'a ProjectFile, ProjectError> {
    let (tex_files, typst_files): (Vec<_>, Vec<_>) =
        files.iter().filter(|f| matches!(f.kind, FileKind::Tex | FileKind::Typst)).partition(|f| f.kind == FileKind::Tex);
    match (tex_files.as_slice(), typst_files.as_slice()) {
        ([], []) => Err(ProjectError::NoTexFiles(root.display().to_string())),
        ([], [file]) => Ok(file),
        ([], typst) => {
            let main = root.join("main.typ");
            typst.iter().copied().find(|f| f.path == main).ok_or_else(|| ambiguous_main(typst))
        }
        (tex, []) => choose_tex_main(tex, warnings),
        _ => Err(ProjectError::AmbiguousMain("both TeX and Typst sources; specify --main or set main in typesetcraft.toml".to_string())),
    }
}

fn choose_tex_main<'a>(tex_files: &[&'a ProjectFile], warnings: &mut Vec<String>) -> Result<&'a ProjectFile, ProjectError> {
    let mut full_documents = Vec::new();
    let mut document_classes = Vec::new();
    for file in tex_files {
        if let Ok(bytes) = read_bounded(&file.path, MAX_SCAN_BYTES) {
            let text = String::from_utf8_lossy(&bytes);
            let has_class = text.contains("\\documentclass");
            let has_document = text.contains("\\begin{document}");
            if has_class && has_document {
                full_documents.push(*file);
            } else if has_class {
                document_classes.push(*file);
            }
        }
    }

    if full_documents.len() == 1 {
        return Ok(full_documents[0]);
    }
    if full_documents.len() > 1 {
        if let Some(chosen) = by_common_name(&full_documents) {
            warnings.push(format!("several files look like main documents; chose {}", chosen.relative));
            return Ok(chosen);
        }
        return Err(ambiguous_main(&full_documents));
    }

    if document_classes.len() == 1 {
        return Ok(document_classes[0]);
    }
    if let [file] = tex_files {
        return Ok(file);
    }
    by_common_name(tex_files).ok_or_else(|| ambiguous_main(tex_files))
}

fn ambiguous_main(files: &[&ProjectFile]) -> ProjectError {
    ProjectError::AmbiguousMain(files.iter().map(|f| f.relative.as_str()).collect::<Vec<_>>().join(", "))
}

fn by_name<'a>(files: &[&'a ProjectFile], name: &str) -> Option<&'a ProjectFile> {
    files.iter().copied().find(|f| f.relative.eq_ignore_ascii_case(name))
}

fn by_common_name<'a>(files: &[&'a ProjectFile]) -> Option<&'a ProjectFile> {
    const COMMON: [&str; 8] = ["main.tex", "root.tex", "thesis.tex", "paper.tex", "document.tex", "report.tex", "article.tex", "manuscript.tex"];
    COMMON.into_iter().find_map(|name| by_name(files, name))
}

fn read_text_bounded(path: &Path, limit: u64) -> Result<String, ProjectError> {
    let bytes = read_bounded(path, limit)?;
    String::from_utf8(bytes).map_err(|source| io_error(path, io::Error::new(io::ErrorKind::InvalidData, source.utf8_error())))
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, ProjectError> {
    let check = |metadata: fs::Metadata| {
        if !metadata.is_file() {
            Err(io_error(path, io::Error::new(io::ErrorKind::InvalidInput, "not a regular file")))
        } else if metadata.len() > limit {
            Err(ProjectError::TooLarge { path: path.display().to_string(), size: metadata.len() })
        } else {
            Ok(())
        }
    };
    let map_io = |source| io_error(path, source);
    check(fs::metadata(path).map_err(map_io)?)?;
    let file = fs::File::open(path).map_err(map_io)?;
    check(file.metadata().map_err(map_io)?)?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).map_err(map_io)?;
    if bytes.len() as u64 > limit {
        return Err(ProjectError::TooLarge { path: path.display().to_string(), size: bytes.len() as u64 });
    }
    Ok(bytes)
}

/// Scan `root` now, including data/config files, for callers that must see files added outside
/// the app without reopening the project.
pub fn scan_root(root: impl AsRef<Path>) -> Result<Vec<ProjectFile>, ProjectError> {
    scan_files(root.as_ref())
}

fn scan_files(root: &Path) -> Result<Vec<ProjectFile>, ProjectError> {
    let mut files = Vec::new();
    let mut seen_dirs = HashSet::new();
    walk(root, root, 0, &mut files, &mut seen_dirs)?;
    files.sort_by_key(|file| file.relative.to_lowercase());
    Ok(files)
}

fn walk(root: &Path, dir: &Path, depth: usize, files: &mut Vec<ProjectFile>, seen_dirs: &mut HashSet<PathBuf>) -> Result<(), ProjectError> {
    if depth > 12 {
        return Err(ProjectError::ScanLimit(dir.display().to_string()));
    }
    let canonical = dir.canonicalize().map_err(|error| io_error(dir, error))?;
    if !seen_dirs.insert(canonical) {
        return Ok(());
    }

    let entries = fs::read_dir(dir).map_err(|error| io_error(dir, error))?;
    for entry in entries {
        let entry = entry.map_err(|error| io_error(dir, error))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        // Hidden local state may contain credentials; only known build source config is included.
        if name.starts_with('.') && name != ".latexmkrc" {
            continue;
        }
        let file_type = entry.file_type().map_err(|error| io_error(&path, error))?;
        if file_type.is_dir() {
            if is_ignored_dir(&name) {
                continue;
            }
            walk(root, &path, depth + 1, files, seen_dirs)?;
        } else if file_type.is_file() {
            if is_build_artifact(&name) {
                continue;
            }
            if files.len() >= 4000 {
                return Err(ProjectError::ScanLimit(root.display().to_string()));
            }
            let kind = FileKind::from_path(&path);
            let relative = path.strip_prefix(root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| name.clone());
            files.push(ProjectFile { path, relative, kind });
        }
    }
    Ok(())
}

fn is_ignored_dir(name: &str) -> bool {
    // Keep dependency/build trees out; vendor/auto/cache may be document sources.
    matches!(name.to_ascii_lowercase().as_str(), "target" | "node_modules" | "_minted" | ".git" | ".svn" | ".hg")
        || name.starts_with(".typesetcraft-build-")
}

/// Build artefacts are hidden from the project tree by default.
pub fn is_build_artifact(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    if name.ends_with(".synctex.gz") || name.ends_with(".fdb_latexmk") || name.ends_with(".run.xml") {
        return true;
    }
    matches!(
        Path::new(&name).extension().and_then(|e| e.to_str()),
        Some(
            "aux"
                | "log"
                | "out"
                | "toc"
                | "lof"
                | "lot"
                | "fls"
                | "bbl"
                | "blg"
                | "bcf"
                | "nav"
                | "snm"
                | "vrb"
                | "idx"
                | "ind"
                | "ilg"
                | "glo"
                | "gls"
                | "glg"
                | "acn"
                | "acr"
                | "alg"
                | "loa"
                | "lol"
                | "dvi"
                | "xdv"
                | "synctex"
        )
    )
}

/// A short human-readable summary for the window title and welcome screen.
pub fn project_summary(project: &Project) -> String {
    format!("{} files · main {} · {}", project.files.len(), project.main_relative(), project.root.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    /// Prints scan and refresh time below the 4,000-file hard cap.
    /// `cargo test --release -p typesetcraft-project scan_timing -- --ignored --nocapture`
    #[test]
    #[ignore = "timing report, not a check"]
    fn scan_timing() {
        for count in [100, 1_000, 3_900] {
            let dir = tempfile::tempdir().unwrap();
            for index in 0..count {
                write(&dir.path().join(format!("sections/chapter-{index}.tex")), "% filler\n");
            }
            write(&dir.path().join("main.tex"), "\\documentclass{article}\n");
            let start = std::time::Instant::now();
            let mut project = Project::open(dir.path()).unwrap();
            let open = start.elapsed();
            let start = std::time::Instant::now();
            project.refresh_files().unwrap();
            let refresh = start.elapsed();
            println!("{count:>5} files: open {open:?}, refresh {refresh:?}");
        }
    }

    #[test]
    fn detects_a_single_full_document() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("notes.tex"), "\\documentclass{article}\n\\begin{document}Hi\\end{document}\n");
        let project = Project::open(dir.path()).unwrap();
        assert_eq!(project.main_relative(), "notes.tex");
    }

    #[test]
    fn prefers_common_names_among_several_documents() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("draft.tex"), "\\documentclass{article}\n\\begin{document}Draft\\end{document}\n");
        write(&dir.path().join("main.tex"), "\\documentclass{article}\n\\begin{document}Main\\end{document}\n");
        let project = Project::open(dir.path()).unwrap();
        assert_eq!(project.main_relative(), "main.tex");
    }

    #[test]
    fn config_wins_over_detection() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("main.tex"), "\\documentclass{article}\n\\begin{document}Main\\end{document}\n");
        write(&dir.path().join("other.tex"), "not a document\n");
        write(&dir.path().join("typesetcraft.toml"), "main = \"other.tex\"\n");
        let project = Project::open(dir.path()).unwrap();
        assert_eq!(project.main_relative(), "other.tex");
    }

    #[test]
    fn includes_hidden_config_and_sources_in_ordinary_directories() {
        let dir = tempfile::tempdir().unwrap();
        for path in ["main.tex", ".latexmkrc", ".config/macros.tex", "vendor/macros.tex", "cache/data.csv", "auto/chapter.tex", "target/notes.tex"] {
            write(&dir.path().join(path), "source");
        }
        write(&dir.path().join(".git/config"), "private metadata");
        write(&dir.path().join(".typesetcraft-build-123/main.tex"), "scratch");
        let files = scan_files(dir.path()).unwrap();
        assert_eq!(files.len(), 5);
        assert!(files.iter().any(|file| file.relative == ".latexmkrc"));
        assert!(files.iter().any(|file| file.relative == "vendor/macros.tex"));
    }

    #[test]
    fn credentials_are_excluded_and_dependency_trees_do_not_block_open() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("main.tex"), "source");
        for path in [".env", ".env.local", ".aws/credentials", ".config/token"] {
            write(&dir.path().join(path), "secret");
        }
        for folder in ["node_modules", "target", "_minted"] {
            write(&dir.path().join(folder).join("deep/".repeat(14)).join("data.txt"), "generated");
        }
        let project = Project::open_with_main(dir.path(), Some(Path::new("main.tex"))).unwrap();
        assert_eq!(project.files().len(), 1);
        assert_eq!(project.files()[0].relative, "main.tex");
    }

    #[test]
    fn scan_limit_is_an_error_not_a_partial_file_list() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("d/".repeat(13));
        write(&deep.join("chapter.tex"), "source");
        assert!(matches!(scan_files(dir.path()), Err(ProjectError::ScanLimit(_))));
        let mut files = vec![ProjectFile { path: PathBuf::new(), relative: String::new(), kind: FileKind::from_path(Path::new("a.tex")) }; 4000];
        write(&dir.path().join("main.tex"), "source");
        assert!(matches!(walk(dir.path(), dir.path(), 0, &mut files, &mut HashSet::new()), Err(ProjectError::ScanLimit(_))));
    }

    #[cfg(unix)]
    #[test]
    fn scan_never_follows_file_or_directory_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        write(&dir.path().join("outside.tex"), "secret");
        std::os::unix::fs::symlink(dir.path().join("outside.tex"), root.join("linked.tex")).unwrap();
        std::os::unix::fs::symlink(dir.path(), root.join("linked-dir")).unwrap();
        assert!(scan_files(&root).unwrap().is_empty());
    }

    #[test]
    fn hides_build_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("main.tex"), "\\documentclass{article}\n\\begin{document}Hi\\end{document}\n");
        write(&dir.path().join("main.aux"), "aux");
        write(&dir.path().join("main.synctex.gz"), "gz");
        let project = Project::open(dir.path()).unwrap();
        let names: Vec<_> = project.files().iter().map(|f| f.relative.as_str()).collect();
        assert!(names.contains(&"main.tex"));
        assert!(!names.contains(&"main.aux"));
        assert!(!names.contains(&"main.synctex.gz"));
    }

    #[test]
    fn ambiguous_candidates_prefer_documents_with_a_preamble() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in ["a.tex", "b.tex"] {
            write(&root.join(name), "\\documentclass{article}\\begin{document}x\\end{document}");
        }
        write(&root.join("chapter.tex"), "Only a chapter");
        let names: Vec<_> = main_candidates(root).unwrap().into_iter().map(|file| file.relative).collect();
        assert_eq!(names, ["a.tex", "b.tex"]);
    }

    #[test]
    fn typst_discovery_requires_a_clear_main() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("chapters/intro.typ"), "Intro");
        assert!(Project::open(root).unwrap().is_typst());
        write(&root.join("chapters/main.typ"), "Not the root main");
        assert!(matches!(Project::open(root), Err(ProjectError::AmbiguousMain(_))));
        write(&root.join("main.typ"), "Main");
        assert_eq!(Project::open(root).unwrap().main_relative(), "main.typ");
        write(&root.join("main.tex"), "TeX source");
        assert!(matches!(Project::open(root), Err(ProjectError::AmbiguousMain(_))));

        write(&root.join("typesetcraft.toml"), "main = 'chapters/intro.typ'\nengine = 'typst'\n");
        let project = Project::open(root).unwrap();
        assert_eq!(project.main_relative(), "chapters/intro.typ");
        assert_eq!(project.config().engine(), Some(Engine::Typst));
        let explicit = Project::open_with_main(root, Some(Path::new("chapters/../main.tex"))).unwrap();
        assert!(!explicit.is_typst());
        assert_eq!(explicit.main(), root.join("main.tex").canonicalize().unwrap());
    }

    #[test]
    fn invalid_main_or_config_does_not_fall_back_to_discovery() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        write(&root.join("main.tex"), "TeX source");
        write(&root.join("notes.txt"), "Not a main document");
        write(&dir.path().join("outside.typ"), "Not in the project");
        for path in ["missing.tex", "notes.txt", "../outside.typ"] {
            assert!(Project::open_with_main(&root, Some(Path::new(path))).is_err());
        }
        write(&root.join("typesetcraft.toml"), "main = 'missing.typ'\n");
        assert!(Project::open(&root).is_err());
        write(&root.join("typesetcraft.toml"), "shell-escape = [");
        assert!(matches!(Project::open(&root), Err(ProjectError::Config { .. })));
    }

    #[test]
    fn text_reads_reject_binary_directories_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("main.typ");
        write(&path, "Hi");
        let project = Project::open(root).unwrap();
        assert_eq!(project.read_text(&path).unwrap(), "Hi");
        fs::write(&path, [0xff]).unwrap();
        assert!(matches!(project.read_text(&path), Err(ProjectError::Io { source, .. }) if source.kind() == io::ErrorKind::InvalidData));
        assert!(project.read_text(root).is_err());
        fs::File::create(&path).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
        assert!(matches!(project.read_text(&path), Err(ProjectError::TooLarge { .. })));
    }

    #[test]
    fn reports_ambiguity() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("a.tex"), "\\documentclass{article}\n\\begin{document}A\\end{document}\n");
        write(&dir.path().join("b.tex"), "\\documentclass{article}\n\\begin{document}B\\end{document}\n");
        let error = Project::open(dir.path()).unwrap_err();
        assert!(matches!(error, ProjectError::AmbiguousMain(_)));
    }
}
