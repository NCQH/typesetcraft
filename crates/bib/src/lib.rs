//! BibTeX and BibLaTeX reading for the local bibliography panel.
//!
//! The parser is deliberately tolerant: a bibliography is user data and may contain comments,
//! macros, nested braces, quoted values and one malformed entry among many good ones. It keeps
//! the entry line so the editor can jump to it, and reports what it could not read.

#![forbid(unsafe_code)]

use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

const MAX_BIB_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IssueSeverity {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BibIssue {
    pub severity: IssueSeverity,
    pub file: PathBuf,
    pub line: u32,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BibField {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BibEntry {
    pub entry_type: String,
    pub key: String,
    pub fields: Vec<BibField>,
    pub start_line: u32,
    pub end_line: u32,
}

impl BibEntry {
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|field| field.name == name).map(|field| field.value.trim())
    }

    pub fn title(&self) -> Option<&str> {
        self.field("title")
    }

    pub fn author(&self) -> Option<&str> {
        self.field("author").or_else(|| self.field("editor"))
    }

    pub fn year(&self) -> Option<&str> {
        self.field("year").or_else(|| self.field("date").map(|date| date.split('-').next().unwrap_or(date)))
    }

    pub fn venue(&self) -> Option<&str> {
        self.field("journal")
            .or_else(|| self.field("journaltitle"))
            .or_else(|| self.field("booktitle"))
            .or_else(|| self.field("publisher"))
            .or_else(|| self.field("school"))
            .or_else(|| self.field("institution"))
    }

    pub fn summary(&self) -> String {
        let title = self.title().unwrap_or(&self.key);
        match self.year() {
            Some(year) => format!("{title} ({year})"),
            None => title.to_string(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ParsedBib {
    pub entries: Vec<BibEntry>,
    pub strings: HashMap<String, String>,
    pub errors: Vec<ParseIssue>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseIssue {
    pub line: u32,
    pub message: String,
}

#[derive(Clone, Debug, Default)]
pub struct BibFile {
    pub path: PathBuf,
    pub entries: Vec<BibEntry>,
    pub strings: HashMap<String, String>,
    pub errors: Vec<BibIssue>,
}

pub fn read_regular_file(path: &Path, limit: usize) -> std::io::Result<Vec<u8>> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        fs::File::from(open(path, OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty())?)
    };
    #[cfg(not(unix))]
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("bibliography must be a regular file"));
    }
    if meta.len() > limit as u64 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("bibliography exceeds read limit of {limit} bytes (32 MiB per file)"),
        ));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("bibliography exceeds read limit of {limit} bytes")));
    }
    Ok(bytes)
}

impl BibFile {
    /// Parse an open (possibly unsaved) `.bib` buffer instead of reading it from disk.
    pub fn parse_text(path: impl Into<PathBuf>, text: &str) -> Self {
        let path = path.into();
        let parsed = parse(text);
        let errors = parsed
            .errors
            .iter()
            .map(|issue| BibIssue { severity: IssueSeverity::Error, file: path.clone(), line: issue.line, message: issue.message.clone() })
            .collect();
        Self { path, entries: parsed.entries, strings: parsed.strings, errors }
    }

    pub fn load(path: impl AsRef<Path>) -> Self {
        Self::load_limited(path.as_ref(), MAX_BIB_BYTES).0
    }

    fn load_limited(path: &Path, limit: usize) -> (Self, usize) {
        let path = path.to_path_buf();
        let bytes = match read_regular_file(&path, limit) {
            Ok(bytes) => bytes,
            Err(error) => {
                return (
                    Self {
                        path: path.clone(),
                        errors: vec![BibIssue {
                            severity: IssueSeverity::Error,
                            file: path,
                            line: 0,
                            message: if limit < MAX_BIB_BYTES && error.kind() == std::io::ErrorKind::InvalidData {
                                "total bibliography input exceeds 64 MiB".into()
                            } else {
                                format!("could not read the bibliography: {error}")
                            },
                        }],
                        ..Self::default()
                    },
                    0,
                );
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        let parsed = parse(&text);
        let errors = parsed
            .errors
            .iter()
            .map(|issue| BibIssue { severity: IssueSeverity::Error, file: path.clone(), line: issue.line, message: issue.message.clone() })
            .collect();
        (Self { path, entries: parsed.entries, strings: parsed.strings, errors }, bytes.len())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Bibliography {
    pub files: Vec<BibFile>,
    pub issues: Vec<BibIssue>,
}

impl Bibliography {
    /// Load every `.bib` path from disk. Paths are kept in the order given.
    pub fn load(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        Self::load_with_buffers(paths, &HashMap::new())
    }

    /// Load every `.bib` path, using `buffers` text for open unsaved files instead of disk.
    pub fn load_with_buffers(paths: impl IntoIterator<Item = PathBuf>, buffers: &HashMap<PathBuf, String>) -> Self {
        let mut bibliography = Self::default();
        let mut seen_keys: HashMap<String, PathBuf> = HashMap::new();
        let mut remaining = 64 * 1024 * 1024;
        for path in paths {
            let (file, read) = match buffers.get(&path) {
                Some(text) => (BibFile::parse_text(path.clone(), text), 0),
                None => BibFile::load_limited(&path, MAX_BIB_BYTES.min(remaining)),
            };
            remaining -= read;
            bibliography.absorb(file, &mut seen_keys);
        }
        bibliography
    }

    fn absorb(&mut self, file: BibFile, seen_keys: &mut HashMap<String, PathBuf>) {
        let path = file.path.clone();
        self.issues.extend(file.errors.iter().cloned());
        for entry in &file.entries {
            if let Some(previous) = seen_keys.get(&entry.key) {
                self.issues.push(BibIssue {
                    severity: IssueSeverity::Warning,
                    file: path.clone(),
                    line: entry.start_line,
                    message: format!("duplicate citation key `{}` (also in {})", entry.key, previous.display()),
                });
            } else {
                seen_keys.insert(entry.key.clone(), path.clone());
            }
            self.issues.extend(validate(entry, &path));
        }
        self.files.push(file);
    }

    pub fn is_empty(&self) -> bool {
        self.files.iter().all(|file| file.entries.is_empty())
    }

    pub fn entry_count(&self) -> usize {
        self.files.iter().map(|file| file.entries.len()).sum()
    }

    pub fn entries(&self) -> impl Iterator<Item = (&BibFile, &BibEntry)> {
        self.files.iter().flat_map(|file| file.entries.iter().map(move |entry| (file, entry)))
    }

    pub fn find(&self, key: &str) -> Option<(&BibFile, &BibEntry)> {
        self.entries().find(|(_, entry)| entry.key == key)
    }

    pub fn citation_keys(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = self.entries().map(|(_, entry)| entry.key.as_str()).collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    pub fn error_count(&self) -> usize {
        self.issues.iter().filter(|issue| issue.severity == IssueSeverity::Error).count()
    }
}

pub fn parse(text: &str) -> ParsedBib {
    let mut parser = Parser { text, pos: 0, line: 1 };
    let mut parsed = ParsedBib::default();
    loop {
        parser.skip_to_at();
        if parser.peek().is_none() {
            break;
        }
        let start = parser.pos;
        let start_line = parser.line;
        parser.bump();
        parser.skip_space();
        let Some(entry_type) = parser.read_identifier() else {
            parsed.errors.push(ParseIssue { line: start_line, message: "expected an entry type after `@`".into() });
            parser.recover_from(start);
            continue;
        };
        let entry_type = entry_type.to_ascii_lowercase();
        parser.skip_space();
        let Some(open) = parser.bump() else {
            parsed.errors.push(ParseIssue { line: start_line, message: "entry is missing `{`".into() });
            break;
        };
        let close = match open {
            '{' => '}',
            '(' => ')',
            other => {
                parsed.errors.push(ParseIssue { line: start_line, message: format!("expected `{{` or `(` after @{entry_type}, found `{other}`") });
                parser.recover_from(start);
                continue;
            }
        };
        parser.skip_space();

        if entry_type == "comment" || entry_type == "preamble" {
            parser.skip_balanced(close);
            continue;
        }
        if entry_type == "string" {
            match parser.parse_string_macro(close) {
                Ok((name, value)) => {
                    parsed.strings.insert(name, value);
                }
                Err(message) => parsed.errors.push(ParseIssue { line: start_line, message }),
            }
            continue;
        }

        let key = parser.read_until(&[',', close]).trim().to_string();
        if key.is_empty() {
            parsed.errors.push(ParseIssue { line: start_line, message: format!("@{entry_type} has an empty citation key") });
            parser.recover_from(start);
            continue;
        }
        parser.skip_space();
        if parser.peek() == Some(',') {
            parser.bump();
        }

        let mut fields = Vec::new();
        let mut valid = true;
        loop {
            parser.skip_space();
            match parser.peek() {
                Some(ch) if ch == close => {
                    parser.bump();
                    break;
                }
                None => {
                    parsed.errors.push(ParseIssue { line: start_line, message: format!("entry `{key}` is not closed") });
                    valid = false;
                    break;
                }
                _ => {}
            }
            let Some(name) = parser.read_identifier() else {
                parsed.errors.push(ParseIssue { line: parser.line, message: format!("expected a field name in entry `{key}`") });
                valid = false;
                parser.recover_from(start);
                break;
            };
            parser.skip_space();
            if parser.bump() != Some('=') {
                parsed.errors.push(ParseIssue { line: parser.line, message: format!("field `{name}` in `{key}` is missing `=`") });
                valid = false;
                parser.recover_from(start);
                break;
            }
            parser.skip_space();
            let value_start = parser.pos;
            let value_line = parser.line;
            let Some(value) = parser.parse_value() else {
                parsed.errors.push(ParseIssue { line: value_line, message: format!("field `{name}` in `{key}` has no value") });
                valid = false;
                parser.pos = value_start;
                parser.line = value_line;
                parser.recover_from(start);
                break;
            };
            fields.push(BibField { name: name.to_ascii_lowercase(), value });
            parser.skip_space();
            match parser.peek() {
                Some(',') => {
                    parser.bump();
                }
                Some(ch) if ch == close => {
                    parser.bump();
                    break;
                }
                _ => {
                    parsed.errors.push(ParseIssue { line: parser.line, message: format!("expected `,` or `{close}` after a field in `{key}`") });
                    valid = false;
                    parser.recover_from(start);
                    break;
                }
            }
        }
        if valid {
            parsed.entries.push(BibEntry { entry_type, key, fields, start_line, end_line: parser.line });
        }
    }
    parsed
}

/// Add a formatted entry to the end of a `.bib` file.
pub fn append_entry(path: &Path, entry_type: &str, key: &str, fields: &[(String, String)]) -> std::io::Result<()> {
    let mut text = fs::read_to_string(path).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format_entry(entry_type, key, fields));
    fs::write(path, text)
}

pub fn format_entry(entry_type: &str, key: &str, fields: &[(String, String)]) -> String {
    let mut text = format!("@{entry_type}{{{key},\n");
    for (name, value) in fields {
        let value = value.replace(['\r', '\n'], " ");
        text.push_str(&format!("  {name} = {{{value}}},\n"));
    }
    text.push_str("}\n\n");
    text
}

fn validate(entry: &BibEntry, path: &Path) -> Vec<BibIssue> {
    let mut issues = Vec::new();
    match entry.entry_type.as_str() {
        "article" => {
            push_missing(&mut issues, entry, path, "author");
            push_missing(&mut issues, entry, path, "title");
            if entry.field("journal").is_none() && entry.field("journaltitle").is_none() {
                push_missing(&mut issues, entry, path, "journal");
            }
            if entry.field("year").is_none() && entry.field("date").is_none() {
                push_missing(&mut issues, entry, path, "year");
            }
        }
        "book" | "booklet" => {
            if entry.field("author").is_none() && entry.field("editor").is_none() {
                issues.push(BibIssue {
                    severity: IssueSeverity::Warning,
                    file: path.to_path_buf(),
                    line: entry.start_line,
                    message: format!("entry `{}` is missing `author` or `editor`", entry.key),
                });
            }
            push_missing(&mut issues, entry, path, "title");
            push_missing(&mut issues, entry, path, "publisher");
            if entry.field("year").is_none() && entry.field("date").is_none() {
                push_missing(&mut issues, entry, path, "year");
            }
        }
        "inproceedings" | "conference" | "incollection" => {
            push_missing(&mut issues, entry, path, "author");
            push_missing(&mut issues, entry, path, "title");
            push_missing(&mut issues, entry, path, "booktitle");
            if entry.field("year").is_none() && entry.field("date").is_none() {
                push_missing(&mut issues, entry, path, "year");
            }
        }
        "phdthesis" | "mastersthesis" => {
            push_missing(&mut issues, entry, path, "author");
            push_missing(&mut issues, entry, path, "title");
            push_missing(&mut issues, entry, path, "school");
            if entry.field("year").is_none() && entry.field("date").is_none() {
                push_missing(&mut issues, entry, path, "year");
            }
        }
        "techreport" => {
            push_missing(&mut issues, entry, path, "author");
            push_missing(&mut issues, entry, path, "title");
            push_missing(&mut issues, entry, path, "institution");
            if entry.field("year").is_none() && entry.field("date").is_none() {
                push_missing(&mut issues, entry, path, "year");
            }
        }
        _ => {}
    }
    issues
}

fn push_missing(issues: &mut Vec<BibIssue>, entry: &BibEntry, path: &Path, field: &str) {
    if entry.field(field).is_none() {
        issues.push(BibIssue {
            severity: IssueSeverity::Warning,
            file: path.to_path_buf(),
            line: entry.start_line,
            message: format!("entry `{}` is missing `{field}`", entry.key),
        });
    }
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
    line: u32,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
        }
        Some(ch)
    }

    fn skip_space(&mut self) {
        loop {
            match self.peek() {
                Some(ch) if ch.is_whitespace() => {
                    self.bump();
                }
                Some('%') => {
                    while let Some(ch) = self.bump() {
                        if ch == '\n' {
                            break;
                        }
                    }
                }
                _ => break,
            }
        }
    }

    fn skip_to_at(&mut self) {
        while let Some(ch) = self.peek() {
            if ch == '@' {
                return;
            }
            self.bump();
        }
    }

    fn recover_from(&mut self, start: usize) {
        if self.pos <= start {
            self.bump();
        }
        while let Some(ch) = self.bump() {
            if ch == '\n' {
                break;
            }
        }
        self.skip_to_at();
    }

    fn read_identifier(&mut self) -> Option<String> {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch.is_alphanumeric() || matches!(ch, '_' | '-' | ':' | '.') {
                self.bump();
            } else {
                break;
            }
        }
        (self.pos > start).then(|| self.text[start..self.pos].to_string())
    }

    fn read_until(&mut self, stops: &[char]) -> String {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if stops.contains(&ch) {
                break;
            }
            self.bump();
        }
        self.text[start..self.pos].to_string()
    }

    fn parse_string_macro(&mut self, close: char) -> Result<(String, String), String> {
        self.skip_space();
        let Some(name) = self.read_identifier() else { return Err("expected a name in @string".into()) };
        self.skip_space();
        if self.bump() != Some('=') {
            return Err(format!("@string `{name}` is missing `=`"));
        }
        self.skip_space();
        let Some(value) = self.parse_value() else { return Err(format!("@string `{name}` has no value")) };
        self.skip_space();
        if self.peek() == Some(',') {
            self.bump();
        }
        while let Some(ch) = self.bump() {
            if ch == close {
                break;
            }
        }
        Ok((name.to_ascii_lowercase(), value))
    }

    fn parse_value(&mut self) -> Option<String> {
        let mut parts = Vec::new();
        loop {
            self.skip_space();
            let part = match self.peek()? {
                '{' => self.read_braced()?,
                '"' => self.read_quoted()?,
                ch if ch.is_ascii_digit() => {
                    let start = self.pos;
                    while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                        self.bump();
                    }
                    self.text[start..self.pos].to_string()
                }
                ch if ch.is_alphanumeric() || matches!(ch, '_' | '-' | ':' | '.') => self.read_identifier()?,
                _ => return None,
            };
            parts.push(part);
            self.skip_space();
            if self.peek() == Some('#') {
                self.bump();
                continue;
            }
            break;
        }
        Some(parts.join(""))
    }

    fn read_braced(&mut self) -> Option<String> {
        self.bump();
        let start = self.pos;
        let mut depth = 1_u32;
        while let Some(ch) = self.bump() {
            match ch {
                '\\' => {
                    self.bump();
                }
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        let end = self.pos - 1;
                        return Some(self.text[start..end].to_string());
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn read_quoted(&mut self) -> Option<String> {
        self.bump();
        let start = self.pos;
        let mut depth = 0_u32;
        while let Some(ch) = self.bump() {
            match ch {
                '\\' => {
                    self.bump();
                }
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                '"' if depth == 0 => {
                    let end = self.pos - 1;
                    return Some(self.text[start..end].to_string());
                }
                _ => {}
            }
        }
        None
    }

    fn skip_balanced(&mut self, close: char) {
        let open = if close == '}' { '{' } else { '(' };
        let mut depth = 1_u32;
        while let Some(ch) = self.bump() {
            if ch == open {
                depth += 1;
            } else if ch == close {
                depth -= 1;
                if depth == 0 {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_budget_charges_actual_handle_read_and_rejects_over_remaining_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.bib");
        let text = "@misc{ok, title = {Valid}}\n";
        fs::write(&path, "").unwrap();
        let stale_size = fs::metadata(&path).unwrap().len();
        fs::write(&path, text).unwrap();
        let (loaded, charged) = BibFile::load_limited(&path, text.len());
        assert_eq!(stale_size, 0);
        assert_eq!(charged, text.len());
        assert_eq!(loaded.entries.len(), 1);
        let (rejected, charged) = BibFile::load_limited(&path, text.len() - 1);
        assert_eq!(charged, 0);
        assert!(rejected.entries.is_empty());
        assert_eq!(rejected.errors.len(), 1);
        assert!(rejected.errors[0].message.contains("total bibliography input exceeds 64 MiB"));
        assert!(!rejected.errors[0].message.contains("32 MiB"));
    }

    #[test]
    fn rejected_oversized_file_does_not_suppress_later_bibliography() {
        let dir = tempfile::tempdir().unwrap();
        let huge = dir.path().join("huge.bib");
        fs::File::create(&huge).unwrap().set_len(65 * 1024 * 1024).unwrap();
        let valid = dir.path().join("valid.bib");
        fs::write(&valid, "@misc{kept, title = {Valid}}\n").unwrap();
        let bibliography = Bibliography::load([huge, valid]);
        assert_eq!(bibliography.entry_count(), 1);
        assert_eq!(bibliography.files.last().unwrap().entries[0].key, "kept");
    }

    #[cfg(unix)]
    #[test]
    fn fifo_bibliography_returns_without_waiting_for_writer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("waiting.bib");
        assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
        let bib = BibFile::load(&path);
        assert!(bib.entries.is_empty());
        assert_eq!(bib.errors.len(), 1);
    }

    #[test]
    fn oversized_bibliography_is_rejected_before_allocation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.bib");
        fs::File::create(&path).unwrap().set_len(MAX_BIB_BYTES as u64 + 1).unwrap();
        let file = BibFile::load(&path);
        assert!(file.entries.is_empty());
        assert_eq!(file.errors.len(), 1);
        assert!(file.errors[0].message.contains("32 MiB"));
    }

    const SAMPLE: &str = r#"% A comment before the entries
@string{jan = "January"}

@article{smith2024,
  author = {Ada Smith and Grace Hopper},
  title = {Nested {Braces} and {A} Test},
  journal = {Journal of Examples},
  year = 2024,
  month = jan,
  note = "A quoted value with {braces}"
}

@book{doe2022,
  editor = {John Doe},
  title = {A Book Without an Author},
  publisher = {Example Press},
  year = {2022}
}
"#;

    #[test]
    fn parses_entries_and_keeps_line_numbers() {
        let parsed = parse(SAMPLE);
        assert_eq!(parsed.entries.len(), 2);
        assert_eq!(parsed.entries[0].key, "smith2024");
        assert_eq!(parsed.entries[0].title(), Some("Nested {Braces} and {A} Test"));
        assert_eq!(parsed.entries[0].year(), Some("2024"));
        assert!(parsed.entries[0].start_line > 1);
        assert_eq!(parsed.strings.get("jan").map(String::as_str), Some("January"));
    }

    #[test]
    fn keeps_a_malformed_entry_from_hiding_the_next() {
        let text = "@article{broken, title = {No closing brace\n\n@misc{good, title = {Fine}, year = {2026}}\n";
        let parsed = parse(text);
        assert!(parsed.entries.iter().any(|entry| entry.key == "good"));
        assert!(!parsed.errors.is_empty());
    }

    #[test]
    fn accepts_quoted_values_and_numbers() {
        let text = "@misc{one, title = \"A quoted title\", year = 2025, note = alpha # \" beta\"}\n";
        let parsed = parse(text);
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].field("title"), Some("A quoted title"));
        assert_eq!(parsed.entries[0].field("note"), Some("alpha beta"));
    }

    #[test]
    fn validates_required_fields() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("refs.bib");
        std::fs::write(&path, "@article{missing, title = {Only a title}}\n").unwrap();
        let bibliography = Bibliography::load([path]);
        assert_eq!(bibliography.entry_count(), 1);
        assert!(bibliography.issues.iter().any(|issue| issue.message.contains("author")));
    }

    #[test]
    fn detects_duplicate_keys() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("a.bib");
        let second = directory.path().join("b.bib");
        std::fs::write(&first, "@misc{same, title = {One}}\n").unwrap();
        std::fs::write(&second, "@misc{same, title = {Two}}\n").unwrap();
        let bibliography = Bibliography::load([first, second]);
        assert_eq!(bibliography.entry_count(), 2);
        assert!(bibliography.issues.iter().any(|issue| issue.message.contains("duplicate")));
    }

    #[test]
    fn formats_an_entry_without_breaking_braces() {
        let entry = format_entry("misc", "new", &[("title".into(), "A {nested} title".into())]);
        assert!(entry.contains("@misc{new,"));
        assert!(entry.contains("title = {A {nested} title}"));
    }
}
