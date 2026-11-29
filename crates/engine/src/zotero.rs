//! Import from Zotero's local API. The request stays on localhost and needs no API key.

use std::process::Command;

use serde_json::Value;

use crate::doi::{self, Entry};

const ENDPOINT: &str = "http://localhost:23119/api/users/0/items?format=json&limit=100";
const MAX_ITEMS: usize = 100;

pub fn fetch(existing: &[String]) -> Result<Vec<Entry>, String> {
    let output = Command::new("curl")
        // `-q` first: curl must not read the user's `~/.curlrc` (see `ai::request_http`).
        .args(["-q", "--fail", "--silent", "--show-error", "--max-time", "10", "--user-agent", "TypesetCraft/0.1", ENDPOINT])
        .output()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => "Zotero import needs the `curl` command on PATH".into(),
            _ => format!("could not run curl: {error}"),
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("could not connect to Zotero at localhost:23119: {}", stderr.trim()));
    }
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|error| format!("Zotero returned invalid JSON: {error}"))?;
    Ok(parse(&value, existing))
}

/// Convert Zotero's JSON array to BibTeX entries. Exposed for deterministic parser tests.
pub fn parse(value: &Value, existing: &[String]) -> Vec<Entry> {
    let Some(items) = value.as_array() else { return Vec::new() };
    let mut keys: Vec<String> = existing.to_vec();
    let mut entries = Vec::new();
    for item in items.iter().take(MAX_ITEMS) {
        let Some(data) = item.get("data") else { continue };
        let item_type = data.get("itemType").and_then(Value::as_str).unwrap_or_default();
        if matches!(item_type, "note" | "attachment") {
            continue;
        }
        let Some(title) = data.get("title").and_then(Value::as_str).map(str::trim).filter(|title| !title.is_empty()) else { continue };
        let creators = creators(data);
        let family = creators.as_ref().and_then(|names| names.split(',').next()).map(str::trim).unwrap_or("anon");
        let date = data.get("date").and_then(Value::as_str).unwrap_or_default();
        let year = date.split(['-', '/']).next().filter(|year| year.len() == 4).unwrap_or("nd");
        let base = format!("{}{}{}", doi::key_part(family), year, doi::key_part(title));
        let kind = match item_type {
            "journalArticle" => "article",
            "conferencePaper" => "inproceedings",
            "bookSection" => "incollection",
            "book" => "book",
            "thesis" => "phdthesis",
            "report" => "techreport",
            _ => "misc",
        };
        let container = data
            .get("publicationTitle")
            .or_else(|| data.get("proceedingsTitle"))
            .or_else(|| data.get("bookTitle"))
            .or_else(|| data.get("university"))
            .or_else(|| data.get("institution"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let fields = vec![
            ("author", creators),
            ("title", Some(title.to_string())),
            ("journal", if kind == "article" { container.clone() } else { None }),
            ("booktitle", if kind == "article" { None } else { container.clone() }),
            ("year", Some(year.to_string())),
            ("volume", text(data, "volume")),
            ("number", text(data, "issue")),
            ("pages", text(data, "pages")),
            ("publisher", text(data, "publisher")),
            ("school", text(data, "university")),
            ("institution", text(data, "institution")),
        ];
        let doi = text(data, "DOI").unwrap_or_default();
        let url = text(data, "url").unwrap_or_default();
        let mut entry = doi::make_entry(kind, &base, title, &fields, &doi, &url);
        entry = doi::entry_with_unique_key(entry, &keys);
        keys.push(entry.key.clone());
        entries.push(entry);
    }
    entries
}

fn text(data: &Value, key: &str) -> Option<String> {
    data.get(key).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty()).map(str::to_string)
}

fn creators(data: &Value) -> Option<String> {
    let list = data.get("creators")?.as_array()?;
    let mut names = Vec::new();
    for creator in list {
        let family = creator.get("lastName").and_then(Value::as_str).unwrap_or_default();
        let given = creator.get("firstName").and_then(Value::as_str).unwrap_or_default();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_top_level_zotero_items_and_rejects_notes() {
        let value = serde_json::json!([
            {"key": "AAAA", "data": {
                "itemType": "journalArticle",
                "title": "A Study of Things",
                "creators": [{"firstName": "Ada", "lastName": "Lovelace"}],
                "date": "2024-05-01",
                "publicationTitle": "Journal of Tests",
                "DOI": "10.1000/xyz"
            }},
            {"key": "BBBB", "data": {"itemType": "note", "title": "not an item"}}
        ]);
        let entries = parse(&value, &[]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].key, "lovelace2024astudyofthings");
        assert!(entries[0].entry.contains("author = {Lovelace, Ada}"));
    }
}
