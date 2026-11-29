//! DOI metadata import through the public Crossref API.
//!
//! Fetching is explicit: the UI shows the exact Crossref URL and only calls `fetch` after a
//! button press. No API key, account or project file is sent.

use std::process::Command;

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
    let output = Command::new("curl")
        // `-q` first: curl must not read the user's `~/.curlrc` (see `ai::request_http`).
        .args(["-q", "--fail", "--silent", "--show-error", "--max-time", "20", "--user-agent", "TypesetCraft/0.1", &endpoint])
        .output()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => "DOI import needs the `curl` command on PATH".into(),
            _ => format!("could not run curl: {error}"),
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Crossref request failed: {}", stderr.trim()));
    }
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|error| format!("Crossref returned invalid JSON: {error}"))?;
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
    if !doi.is_empty() {
        entry.push_str(&format!("  doi = {{{}}},\n", bib_value(doi)));
    }
    if !url.is_empty() {
        entry.push_str(&format!("  url = {{{}}},\n", bib_value(url)));
    }
    entry.push_str("}\n");
    Entry { doi: doi.to_string(), url: url.to_string(), key: key.to_string(), title: title.to_string(), entry }
}

pub fn entry_with_unique_key(mut entry: Entry, existing: &[String]) -> Entry {
    if !existing.iter().any(|key| key == &entry.key) {
        return entry;
    }
    let base = entry.key.clone();
    for suffix in 'a'..='z' {
        let candidate = format!("{base}{suffix}");
        if !existing.iter().any(|key| key == &candidate) {
            entry.entry = entry.entry.replacen(&format!("{{{base},"), &format!("{{{candidate},"), 1);
            entry.key = candidate;
            return entry;
        }
    }
    entry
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
    text.replace('\\', "\\textbackslash{}").replace('{', "\\{").replace('}', "\\}").replace('\n', " ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_doi_prefixes_and_builds_the_crossref_url() {
        assert_eq!(normalize("https://doi.org/10.1000/xyz").unwrap(), "10.1000/xyz");
        assert_eq!(normalize("doi:10.1000/xyz").unwrap(), "10.1000/xyz");
        assert!(normalize("not a doi").is_err());
        assert_eq!(url("10.1000/a b"), "https://api.crossref.org/works/10.1000/a%20b");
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
