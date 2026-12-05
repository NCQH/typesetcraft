//! Import local RIS and CSL-JSON exports (Zotero, Mendeley, arXiv and reference managers).

use std::{collections::BTreeMap, path::Path};

const MAX_IMPORT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IMPORT_ITEMS: usize = 10_000;

use serde_json::Value;

use crate::doi::{self, Entry};

pub fn import_file(path: &Path, existing: &[String]) -> Result<Vec<Entry>, String> {
    let bytes = typesetcraft_bib::read_regular_file(path, MAX_IMPORT_BYTES as usize).map_err(|error| error.to_string())?;
    let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_ascii_lowercase();
    match extension.as_str() {
        "ris" => {
            if text.lines().filter_map(split_ris).filter(|(tag, _)| *tag == "TY").count() > MAX_IMPORT_ITEMS {
                return Err("bibliography import exceeds 10000 records".into());
            }
            let entries = parse_ris(&text, existing);
            if entries.len() > MAX_IMPORT_ITEMS {
                return Err("bibliography import exceeds 10000 records".into());
            }
            Ok(entries)
        }
        "json" => {
            let value: Value = serde_json::from_str(&text).map_err(|error| format!("invalid CSL JSON: {error}"))?;
            if value.as_array().is_some_and(|items| items.len() > MAX_IMPORT_ITEMS) {
                return Err("bibliography import exceeds 10000 records".into());
            }
            Ok(parse_csl(&value, existing))
        }
        _ => Err("choose a .ris or .json bibliography export".into()),
    }
}

pub fn parse_ris(text: &str, existing: &[String]) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut record = BTreeMap::<String, Vec<String>>::new();
    let mut keys = doi::ImportKeys::new(existing);
    for line in text.lines().chain(std::iter::once("ER  - ")) {
        let Some((tag, value)) = split_ris(line) else { continue };
        if tag == "ER" {
            if !record.is_empty()
                && let Some(entry) = ris_record(&record)
            {
                let entry = keys.assign(entry);
                entries.push(entry);
            }
            record.clear();
            continue;
        }
        record.entry(tag.to_string()).or_default().push(value.to_string());
    }
    entries
}

pub fn parse_csl(value: &Value, existing: &[String]) -> Vec<Entry> {
    let items: Vec<&Value> = match value {
        Value::Array(items) => items.iter().collect(),
        Value::Object(_) => vec![value],
        _ => return Vec::new(),
    };
    let mut keys = doi::ImportKeys::new(existing);
    let mut entries = Vec::new();
    for item in items {
        let Some(entry) = csl_item(item) else { continue };
        entries.push(keys.assign(entry));
    }
    entries
}

fn split_ris(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_end_matches('\r');
    let (tag, rest) = line.split_once("  -")?;
    let tag = tag.trim();
    (tag.len() == 2).then_some((tag, rest.trim()))
}

fn ris_record(fields: &BTreeMap<String, Vec<String>>) -> Option<Entry> {
    let first = |names: &[&str]| names.iter().find_map(|name| fields.get(*name)).and_then(|values| values.first()).map(String::as_str);
    let all = |names: &[&str]| names.iter().find_map(|name| fields.get(*name)).cloned().unwrap_or_default();
    let title = first(&["TI", "T1"]).unwrap_or("Untitled");
    let authors: Vec<String> = all(&["AU", "A1"]).into_iter().filter(|name| !name.trim().is_empty()).collect();
    let author = (!authors.is_empty()).then(|| authors.join(" and "));
    let year = first(&["PY", "Y1"]).and_then(|date| date.split(['-', '/']).next()).filter(|year| year.len() == 4).unwrap_or("nd");
    let kind = match first(&["TY"]).unwrap_or("GEN") {
        "JOUR" | "JFULL" => "article",
        "CONF" | "CPAPER" => "inproceedings",
        "CHAP" => "incollection",
        "BOOK" => "book",
        "THES" => "phdthesis",
        "RPRT" => "techreport",
        _ => "misc",
    };
    let journal = first(&["JO", "T2", "JA"]).map(str::to_string);
    let booktitle = first(&["BT", "T2"]).map(str::to_string);
    let pages = match (first(&["SP"]), first(&["EP"])) {
        (Some(start), Some(end)) => Some(format!("{start}--{end}")),
        (Some(start), None) => Some(start.to_string()),
        _ => None,
    };
    let family = authors.first().and_then(|name| name.split(',').next()).map(str::trim).unwrap_or("anon");
    let key = format!("{}{}{}", doi::key_part(family), year, doi::key_part(title));
    let fields = vec![
        ("author", author),
        ("title", Some(title.to_string())),
        ("journal", if kind == "article" { journal.clone() } else { None }),
        ("booktitle", if kind == "article" { None } else { booktitle.clone() }),
        ("year", Some(year.to_string())),
        ("volume", first(&["VL"]).map(str::to_string)),
        ("number", first(&["IS"]).map(str::to_string)),
        ("pages", pages),
        ("publisher", first(&["PB"]).map(str::to_string)),
    ];
    Some(doi::make_entry(kind, &key, title, &fields, first(&["DO"]).unwrap_or(""), first(&["UR"]).unwrap_or("")))
}

fn csl_item(item: &Value) -> Option<Entry> {
    let title = item.get("title").and_then(Value::as_str).map(str::trim).filter(|title| !title.is_empty())?;
    let kind = match item.get("type").and_then(Value::as_str).unwrap_or_default() {
        "article-journal" => "article",
        "paper-conference" => "inproceedings",
        "chapter" => "incollection",
        "book" => "book",
        "thesis" => "phdthesis",
        "report" => "techreport",
        _ => "misc",
    };
    let authors = item.get("author").and_then(Value::as_array).map(|authors| {
        authors
            .iter()
            .filter_map(|author| {
                let family = author.get("family").and_then(Value::as_str).unwrap_or_default();
                let given = author.get("given").and_then(Value::as_str).unwrap_or_default();
                (!family.is_empty()).then(|| if given.is_empty() { family.to_string() } else { format!("{family}, {given}") })
            })
            .collect::<Vec<_>>()
            .join(" and ")
    });
    let authors = authors.filter(|names| !names.is_empty());
    let family = authors.as_deref().and_then(|names| names.split(',').next()).map(str::trim).unwrap_or("anon");
    let year = item
        .get("issued")
        .and_then(|issued| issued.get("date-parts"))
        .and_then(|parts| parts.get(0))
        .and_then(|parts| parts.get(0))
        .and_then(Value::as_u64)
        .map_or_else(|| "nd".into(), |year| year.to_string());
    let key = format!("{}{}{}", doi::key_part(family), year, doi::key_part(title));
    let container = item.get("container-title").and_then(Value::as_str).map(str::to_string);
    let doi = item.get("DOI").and_then(Value::as_str).unwrap_or("");
    let url = item.get("URL").and_then(Value::as_str).unwrap_or("");
    let fields = vec![
        ("author", authors),
        ("title", Some(title.to_string())),
        ("journal", if kind == "article" { container.clone() } else { None }),
        ("booktitle", if kind == "article" { None } else { container.clone() }),
        ("year", Some(year)),
        ("volume", item.get("volume").and_then(Value::as_str).map(str::to_string)),
        ("number", item.get("issue").and_then(Value::as_str).map(str::to_string)),
        ("pages", item.get("page").and_then(Value::as_str).map(str::to_string)),
        ("publisher", item.get("publisher").and_then(Value::as_str).map(str::to_string)),
    ];
    Some(doi::make_entry(kind, &key, title, &fields, doi, url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ris_uri_fields_are_written_once_without_tex_escaping() {
        let entries = parse_ris("TY  - JOUR\nTI  - Test\nDO  - 10.1000/a_b\nUR  - https://example.test/a%20b?q=x_y\nER  - \n", &[]);
        assert_eq!(entries.len(), 1);
        let entry = &entries[0].entry;
        assert_eq!(entry.matches("  doi = ").count(), 1);
        assert_eq!(entry.matches("  url = ").count(), 1);
        let parsed = typesetcraft_bib::parse(entry);
        assert_eq!(parsed.entries[0].field("doi"), Some("10.1000/a_b"));
        assert_eq!(parsed.entries[0].field("url"), Some("https://example.test/a%20b?q=x_y"));
    }

    #[test]
    fn local_imports_allocate_ten_thousand_colliding_keys_once_per_import() {
        let existing = vec!["anonndsame".to_owned(), "anonndsamea".to_owned()];
        let ris = "TY  - JOUR\nTI  - Same\nER  - \n".repeat(10_000);
        let csl = serde_json::json!(vec![serde_json::json!({"title": "Same"}); 10_000]);
        for entries in [parse_ris(&ris, &existing), parse_csl(&csl, &existing)] {
            assert_eq!(entries.len(), 10_000);
            let keys: std::collections::HashSet<_> = entries.iter().map(|entry| &entry.key).collect();
            assert_eq!(keys.len(), 10_000);
            assert!(existing.iter().all(|key| !keys.contains(key)));
            assert_eq!(entries[0].key, "anonndsameb");
            assert_eq!(entries.last().unwrap().key, "anonndsame10001");
        }
    }

    #[test]
    fn ris_flushes_final_record_without_duplicating_terminated_or_empty_records() {
        let record = "TY  - JOUR\nTI  - Final reference\n";
        for ending in ["", "ER  - \n"] {
            let entries = parse_ris(&format!("{record}{ending}"), &[]);
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].title, "Final reference");
        }
        assert!(parse_ris("", &[]).is_empty());
        assert!(parse_ris("ER  - \nER  - \n", &[]).is_empty());
    }

    #[test]
    fn ris_accepts_empty_terminators_without_trailing_spaces() {
        let entries = parse_ris("TY  - JOUR\nTI  - First\nER  -\nTY  - JOUR\nTI  - Second\nER  -\n", &[]);
        assert_eq!(entries.iter().map(|entry| entry.title.as_str()).collect::<Vec<_>>(), ["First", "Second"]);
    }

    #[test]
    fn import_rejects_oversized_files_and_record_counts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.ris");
        std::fs::File::create(&path).unwrap().set_len(MAX_IMPORT_BYTES + 1).unwrap();
        assert!(import_file(&path, &[]).unwrap_err().contains("32 MiB"));
        std::fs::write(&path, "TY  - JOUR\nTI  - Test\nER  -\n".repeat(MAX_IMPORT_ITEMS + 1)).unwrap();
        assert!(import_file(&path, &[]).unwrap_err().contains("10000"));
    }

    #[cfg(unix)]
    #[test]
    fn fifo_import_returns_without_waiting_for_writer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("waiting.ris");
        assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
        assert!(import_file(&path, &[]).is_err());
    }

    #[test]
    fn imports_ris_records() {
        let text = "TY  - JOUR\nAU  - Lovelace, Ada\nTI  - A Study\nPY  - 2024\nJO  - Journal\nSP  - 1\nEP  - 9\nDO  - 10.1000/xyz\nER  - \n";
        let entries = parse_ris(text, &[]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].key, "lovelace2024astudy");
        assert!(entries[0].entry.contains("author = {Lovelace, Ada}"));
        assert!(entries[0].entry.contains("pages = {1--9}"));
    }

    #[test]
    fn imports_csl_json_arrays() {
        let value = serde_json::json!([{
            "type": "article-journal",
            "title": "A Study",
            "author": [{"family": "Lovelace", "given": "Ada"}],
            "issued": {"date-parts": [[2024]]},
            "container-title": "Journal",
            "DOI": "10.1000/xyz"
        }]);
        let entries = parse_csl(&value, &[]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].key, "lovelace2024astudy");
    }
}
