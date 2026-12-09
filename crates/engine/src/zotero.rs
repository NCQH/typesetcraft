//! Import from Zotero's local API. The request stays on localhost and needs no API key.

use serde_json::Value;

use crate::doi::{self, Entry};

const ENDPOINT: &str = "http://localhost:23119/api/users/0/items?format=json&limit=100";
const PAGE_SIZE: usize = 100;
const MAX_ITEMS: usize = 10_000;

pub fn fetch(existing: &[String]) -> Result<Vec<Entry>, String> {
    fetch_pages(existing, |start| {
        let endpoint = format!("{ENDPOINT}&start={start}");
        let bytes = doi::curl_json(&endpoint, "10", "Zotero")?;
        doi::parse_bounded_json(&bytes, "Zotero")
    })
}

fn fetch_pages(existing: &[String], mut fetch_page: impl FnMut(usize) -> Result<Value, String>) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    let mut keys = doi::ImportKeys::new(existing);
    for start in (0..MAX_ITEMS).step_by(PAGE_SIZE) {
        let page = fetch_page(start)?;
        let items = page.as_array().ok_or_else(|| "Zotero returned an invalid page".to_string())?;
        if items.len() > PAGE_SIZE {
            return Err("Zotero returned more items than the requested page size".into());
        }
        let added = parse_with_keys(&page, &mut keys);
        entries.extend(added);
        if items.len() < PAGE_SIZE {
            return Ok(entries);
        }
    }
    let boundary = fetch_page(MAX_ITEMS)?;
    let items = boundary.as_array().ok_or_else(|| "Zotero returned an invalid page".to_string())?;
    if items.is_empty() { Ok(entries) } else { Err(format!("Zotero library exceeds the supported limit of {MAX_ITEMS} items")) }
}

/// Convert Zotero's JSON array to BibTeX entries for deterministic parser tests.
#[cfg(test)]
fn parse(value: &Value, existing: &[String]) -> Vec<Entry> {
    parse_with_keys(value, &mut doi::ImportKeys::new(existing))
}

fn parse_with_keys(value: &Value, keys: &mut doi::ImportKeys) -> Vec<Entry> {
    let Some(items) = value.as_array() else { return Vec::new() };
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
        let entry = keys.assign(doi::make_entry(kind, &base, title, &fields, &doi, &url));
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
    fn accumulates_pages_assigns_unique_keys_and_skips_non_importable_items() {
        let mut calls = Vec::new();
        let entries = fetch_pages(&[], |start| {
            calls.push(start);
            let count = if start == 0 { PAGE_SIZE - 1 } else { 2 };
            let mut items: Vec<_> = (0..count)
                .map(|_| {
                    serde_json::json!({"data": {
                        "itemType": "journalArticle", "title": "Same title", "date": "2024"
                    }})
                })
                .collect();
            if start == 0 {
                items.push(serde_json::json!({"data": {"itemType": "note", "title": "skip"}}));
            }
            Ok(Value::Array(items))
        })
        .unwrap();
        assert_eq!(calls, [0, 100]);
        assert_eq!(entries.len(), 101);
        assert_eq!(entries.iter().map(|entry| &entry.key).collect::<std::collections::HashSet<_>>().len(), 101);
    }

    #[test]
    fn pagination_errors_at_supported_ceiling() {
        let result = fetch_pages(&[], |_| Ok(Value::Array((0..PAGE_SIZE).map(|_| serde_json::json!({"data": {"itemType": "note"}})).collect())));
        assert!(result.unwrap_err().contains("exceeds the supported limit"));
    }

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
