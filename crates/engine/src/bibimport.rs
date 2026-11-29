//! Import local RIS and CSL-JSON exports (Zotero, Mendeley, arXiv and reference managers).

use std::{collections::BTreeMap, path::Path};

use serde_json::Value;

use crate::doi::{self, Entry};

pub fn import_file(path: &Path, existing: &[String]) -> Result<Vec<Entry>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_ascii_lowercase();
    match extension.as_str() {
        "ris" => Ok(parse_ris(&text, existing)),
        "json" => {
            let value: Value = serde_json::from_str(&text).map_err(|error| format!("invalid CSL JSON: {error}"))?;
            Ok(parse_csl(&value, existing))
        }
        _ => Err("choose a .ris or .json bibliography export".into()),
    }
}

pub fn parse_ris(text: &str, existing: &[String]) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut record = BTreeMap::<String, Vec<String>>::new();
    let mut keys: Vec<String> = existing.to_vec();
    for line in text.lines().chain(std::iter::once("ER  -")) {
        let Some((tag, value)) = split_ris(line) else { continue };
        if tag == "ER" {
            if let Some(entry) = ris_record(&record) {
                let entry = doi::entry_with_unique_key(entry, &keys);
                keys.push(entry.key.clone());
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
    let mut keys: Vec<String> = existing.to_vec();
    let mut entries = Vec::new();
    for item in items {
        let Some(entry) = csl_item(item, &keys) else { continue };
        keys.push(entry.key.clone());
        entries.push(entry);
    }
    entries
}

fn split_ris(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_end_matches('\r');
    let (tag, rest) = line.split_once("  - ")?;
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
        ("doi", first(&["DO"]).map(str::to_string)),
        ("url", first(&["UR"]).map(str::to_string)),
    ];
    Some(doi::make_entry(kind, &key, title, &fields, first(&["DO"]).unwrap_or(""), first(&["UR"]).unwrap_or("")))
}

fn csl_item(item: &Value, existing: &[String]) -> Option<Entry> {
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
    let mut entry = doi::make_entry(kind, &key, title, &fields, doi, url);
    entry = doi::entry_with_unique_key(entry, existing);
    Some(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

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
