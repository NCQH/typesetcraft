//! DOI metadata import through the public Crossref API.
//!
//! Fetching is explicit: the UI shows the exact Crossref URL and only calls `fetch` after a
//! button press. No API key, account or project file is sent.

use std::{
    collections::{HashMap, HashSet},
    io::Read,
    process::{Command, Stdio},
};

const MAX_RESPONSE: u64 = 4 * 1024 * 1024;

pub(crate) fn parse_bounded_json(bytes: &[u8], service: &str) -> Result<Value, String> {
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err(format!("{service} response exceeds the 4 MiB size limit"));
    }
    serde_json::from_slice(bytes).map_err(|error| format!("{service} returned invalid JSON: {error}"))
}

fn read_limited(reader: impl Read, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::other("response size limit exceeded"));
    }
    Ok(bytes)
}

fn bounded_output(command: &mut Command, limit: u64) -> Result<Vec<u8>, String> {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|error| error.to_string())?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("missing response pipe".into());
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("missing error pipe".into());
    };
    std::thread::scope(|scope| {
        // Both readers stop and close their pipe at the bound, so neither can deadlock the other.
        let errors = scope.spawn(|| read_limited(stderr, 4096));
        let response = read_limited(stdout, limit);
        if response.is_err() {
            let _ = child.kill();
        }
        let status = child.wait();
        if status.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let detail = errors.join().map_err(|_| "error reader stopped".to_string())?;
        let bytes = response.map_err(|error| error.to_string())?;
        let detail = detail.map_err(|error| error.to_string())?;
        if !status.map_err(|error| error.to_string())?.success() {
            return Err(String::from_utf8_lossy(&detail).trim().to_string());
        }
        Ok(bytes)
    })
}

pub(crate) fn curl_json(endpoint: &str, timeout: &str, service: &str) -> Result<Vec<u8>, String> {
    let mut command = Command::new("curl");
    command
        .args([
            "-q",
            "--fail",
            "--silent",
            "--show-error",
            "--max-time",
            timeout,
            "--max-filesize",
            &MAX_RESPONSE.to_string(),
            "--user-agent",
            "TypesetCraft/0.1",
            "--url",
            endpoint,
        ])
        .stdin(Stdio::null());
    bounded_output(&mut command, MAX_RESPONSE).map_err(|error| format!("{service} request failed: {error}"))
}

use serde::Serialize;
use serde_json::Value;

const MAX_DOI: usize = 256;

#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    pub doi: String,
    pub url: String,
    pub key: String,
    pub title: String,
    pub entry: String,
}

/// Strip common DOI URL prefixes and validate the identifier.
pub fn normalize(input: &str) -> Result<String, String> {
    let mut doi = input.trim();
    for prefix in ["https://doi.org/", "http://doi.org/", "https://dx.doi.org/", "http://dx.doi.org/", "doi:"] {
        if let Some(rest) = doi.strip_prefix(prefix) {
            doi = rest.trim();
            break;
        }
    }
    if doi.is_empty() || doi.len() > MAX_DOI {
        return Err("enter a DOI".into());
    }
    if !doi.starts_with("10.") || !doi.contains('/') {
        return Err("a DOI starts with 10. and contains a slash".into());
    }
    if doi.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err("the DOI contains whitespace or control characters".into());
    }
    Ok(doi.to_string())
}

/// Crossref endpoint for a DOI. `/` stays literal because Crossref expects the DOI path.
pub fn url(doi: &str) -> String {
    let mut encoded = String::new();
    for byte in doi.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("https://api.crossref.org/works/{encoded}")
}

pub fn fetch(doi: &str) -> Result<Entry, String> {
    let doi = normalize(doi)?;
    let endpoint = url(&doi);
    let bytes = curl_json(&endpoint, "20", "Crossref")?;
    let value = parse_bounded_json(&bytes, "Crossref")?;
    let message = value.get("message").ok_or_else(|| "Crossref response has no message".to_string())?;
    to_entry(message, &doi)
}

fn to_entry(message: &Value, doi: &str) -> Result<Entry, String> {
    let title = string_at(message, &["title", "0"])
        .or_else(|| string_at(message, &["short-title", "0"]))
        .ok_or_else(|| "Crossref response has no title".to_string())?;
    let family = author_family(message).unwrap_or_else(|| "anon".into());
    let year = message
        .get("issued")
        .and_then(|issued| issued.get("date-parts"))
        .and_then(|parts| parts.get(0))
        .and_then(|parts| parts.get(0))
        .and_then(Value::as_u64)
        .map_or_else(|| "nd".into(), |year| year.to_string());
    let key = format!("{}{}{}", key_part(&family), year, key_part(&title));
    let kind = match message.get("type").and_then(Value::as_str) {
        Some("proceedings-article") => "inproceedings",
        Some("book-chapter") => "incollection",
        Some("book") => "book",
        _ => "article",
    };
    let container = string_at(message, &["container-title", "0"]).or_else(|| string_at(message, &["publisher"]));
    let fields = vec![
        ("author", authors(message)),
        ("title", Some(title.clone())),
        ("journal", if kind == "article" { container.clone() } else { None }),
        ("booktitle", if kind == "article" { None } else { container.clone() }),
        ("year", Some(year)),
        ("volume", string_at(message, &["volume"])),
        ("number", string_at(message, &["issue"])),
        ("pages", string_at(message, &["page"])),
        ("publisher", string_at(message, &["publisher"])),
    ];
    Ok(make_entry(kind, &key, &title, &fields, doi, &format!("https://doi.org/{doi}")))
}

/// Build a BibTeX entry from already normalized metadata. Shared with the Zotero importer.
pub fn make_entry(kind: &str, key: &str, title: &str, fields: &[(&str, Option<String>)], doi: &str, url: &str) -> Entry {
    let mut entry = format!("@{kind}{{{key},\n");
    for (name, value) in fields {
        if let Some(value) = value.as_deref().map(bib_value).filter(|value| !value.is_empty()) {
            entry.push_str(&format!("  {name} = {{{value}}},\n"));
        }
    }
    for (name, value) in [("doi", doi), ("url", url)] {
        if !value.is_empty() {
            // URI fields are verbatim, not TeX text; encode BibTeX delimiters and controls.
            let value = value.replace('\\', "%5C").replace('{', "%7B").replace('}', "%7D").replace('\r', "%0D").replace('\n', "%0A");
            entry.push_str(&format!("  {name} = {{{value}}},\n"));
        }
    }
    entry.push_str("}\n");
    Entry { doi: doi.to_string(), url: url.to_string(), key: key.to_string(), title: title.to_string(), entry }
}

pub fn entry_with_unique_key(entry: Entry, existing: &[String]) -> Entry {
    ImportKeys::new(existing).assign(entry)
}

pub(crate) struct ImportKeys {
    used: HashSet<String>,
    next: HashMap<String, usize>,
}

impl ImportKeys {
    pub(crate) fn new(existing: &[String]) -> Self {
        Self { used: existing.iter().cloned().collect(), next: HashMap::new() }
    }

    pub(crate) fn assign(&mut self, mut entry: Entry) -> Entry {
        if self.used.insert(entry.key.clone()) {
            return entry;
        }
        let base = entry.key.clone();
        let index = self.next.entry(base.clone()).or_default();
        loop {
            let suffix = if *index < 26 { char::from(b'a' + *index as u8).to_string() } else { (*index + 1).to_string() };
            *index += 1;
            let candidate = format!("{base}{suffix}");
            if self.used.insert(candidate.clone()) {
                entry.entry = entry.entry.replacen(&format!("{{{base},"), &format!("{{{candidate},"), 1);
                entry.key = candidate;
                return entry;
            }
        }
    }
}

fn authors(message: &Value) -> Option<String> {
    let list = message.get("author")?.as_array()?;
    let mut names = Vec::new();
    for author in list {
        let family = author.get("family").and_then(Value::as_str).unwrap_or_default();
        let given = author.get("given").and_then(Value::as_str).unwrap_or_default();
        let name = match (family.is_empty(), given.is_empty()) {
            (false, false) => format!("{family}, {given}"),
            (false, true) => family.to_string(),
            (true, false) => given.to_string(),
            _ => continue,
        };
        names.push(name);
    }
    (!names.is_empty()).then(|| names.join(" and "))
}

fn author_family(message: &Value) -> Option<String> {
    message.get("author")?.as_array()?.first()?.get("family")?.as_str().map(str::to_string)
}

fn string_at(value: &Value, path: &[&str]) -> Option<String> {
    let mut current = value;
    for part in path {
        current = match part.parse::<usize>() {
            Ok(index) => current.get(index)?,
            Err(_) => current.get(part)?,
        };
    }
    current.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string)
}

pub(crate) fn key_part(text: &str) -> String {
    text.chars().filter(|ch| ch.is_alphanumeric() || *ch == '-').take(24).collect::<String>().to_lowercase()
}

fn bib_value(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        escaped.push_str(match ch {
            '\\' => "\\textbackslash{}",
            '{' => "\\textbraceleft{}",
            '}' => "\\textbraceright{}",
            '#' => "\\#",
            '$' => "\\$",
            '%' => "\\%",
            '&' => "\\&",
            '_' => "\\_",
            '^' => "\\textasciicircum{}",
            '~' => "\\textasciitilde{}",
            '\n' | '\r' => " ",
            _ => {
                escaped.push(ch);
                continue;
            }
        });
    }
    escaped.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_reads_are_bounded_before_json_parsing() {
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len(MAX_RESPONSE + 1).unwrap();
        assert!(read_limited(std::fs::File::open(file.path()).unwrap(), MAX_RESPONSE).is_err());
        assert!(parse_bounded_json(&vec![b' '; MAX_RESPONSE as usize + 1], "test").unwrap_err().contains("size limit"));
        std::fs::write(file.path(), b"{}").unwrap();
        assert!(parse_bounded_json(&read_limited(std::fs::File::open(file.path()).unwrap(), MAX_RESPONSE).unwrap(), "test").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn subprocess_output_is_bounded_without_curl_version_or_content_length() {
        let mut command = Command::new("sh");
        command.args(["-c", "while :; do printf '0123456789abcdef'; done"]);
        assert!(bounded_output(&mut command, 1024).unwrap_err().contains("size limit"));
        let mut command = Command::new("sh");
        command.args(["-c", "printf '{}'; printf 'failure' >&2; exit 1"]);
        assert_eq!(bounded_output(&mut command, 1024).unwrap_err(), "failure");
        let mut command = Command::new("sh");
        command.args(["-c", "printf '{}'"]);
        assert_eq!(bounded_output(&mut command, 2).unwrap(), b"{}");
    }

    #[test]
    fn colliding_key_allocation_retains_progress_for_ten_thousand_records() {
        let entry = make_entry("article", "same", "Title", &[], "", "");
        let mut keys = ImportKeys::new(&["same".into(), "samea".into()]);
        for _ in 0..10_000 {
            keys.assign(entry.clone());
        }
        assert_eq!(keys.used.len(), 10_002);
        assert_eq!(keys.next["same"], 10_001);
    }

    #[test]
    fn normalizes_doi_prefixes_and_builds_the_crossref_url() {
        assert_eq!(normalize("https://doi.org/10.1000/xyz").unwrap(), "10.1000/xyz");
        assert_eq!(normalize("doi:10.1000/xyz").unwrap(), "10.1000/xyz");
        assert!(normalize("not a doi").is_err());
        assert_eq!(url("10.1000/a b"), "https://api.crossref.org/works/10.1000/a%20b");
    }

    #[test]
    fn escapes_tex_text_once_without_changing_doi_or_url_fields() {
        let fields = vec![("title", Some(r#"A #50% & {new} _ "" ^ ~ \"#.to_string()))];
        let entry = make_entry("article", "key", "title", &fields, "10.1000/a_b", "https://example.test/a_b?x=1&y=2");
        assert!(
            entry.entry.contains(
                r#"title = {A \#50\% \& \textbraceleft{}new\textbraceright{} \_ "" \textasciicircum{} \textasciitilde{} \textbackslash{}},"#
            )
        );
        assert!(entry.entry.contains("doi = {10.1000/a_b}"));
        assert!(entry.entry.contains("url = {https://example.test/a_b?x=1&y=2}"));
    }

    #[test]
    fn unmatched_literal_braces_preserve_entry_and_following_fields() {
        for title in ["Understanding {", "Understanding }", "}{"] {
            let entry = make_entry("article", "key", title, &[("title", Some(title.into())), ("year", Some("2026".into()))], "", "");
            let parsed = typesetcraft_bib::parse(&entry.entry);
            assert_eq!(parsed.entries.len(), 1, "{}", entry.entry);
            assert_eq!(parsed.entries[0].field("title"), Some(bib_value(title).as_str()));
            assert_eq!(parsed.entries[0].field("year"), Some("2026"));
            let mut depth = 0_i32;
            for ch in entry.entry.chars() {
                if ch == '{' {
                    depth += 1;
                }
                if ch == '}' {
                    depth -= 1;
                }
                assert!(depth >= 0);
            }
            assert_eq!(depth, 0);
        }
    }

    #[test]
    fn uri_fields_cannot_close_the_bibtex_value() {
        let entry = make_entry("article", "key", "title", &[], "10.1000/a}b", "https://example.test/{x}\\\n");
        assert!(entry.entry.contains("doi = {10.1000/a%7Db}"));
        assert!(entry.entry.contains("url = {https://example.test/%7Bx%7D%5C%0A}"));
    }

    #[test]
    fn turns_crossref_metadata_into_a_bibtex_entry() {
        let message = serde_json::json!({
            "title": ["A Study of Things"],
            "author": [{"given": "Ada", "family": "Lovelace"}],
            "issued": {"date-parts": [[2024]]},
            "container-title": ["Journal of Tests"],
            "volume": "12",
            "issue": "3",
            "page": "1-9",
            "DOI": "10.1000/xyz",
            "type": "journal-article"
        });
        let entry = to_entry(&message, "10.1000/xyz").unwrap();
        assert_eq!(entry.key, "lovelace2024astudyofthings");
        assert!(entry.entry.starts_with("@article{lovelace2024astudyofthings,"));
        assert!(entry.entry.contains("author = {Lovelace, Ada}"));
        assert!(entry.entry.contains("doi = {10.1000/xyz}"));
    }
}
