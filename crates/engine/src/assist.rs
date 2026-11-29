use serde_json::{Value, json};
use typesetcraft_log::Diagnostic;

use crate::completion;

pub(crate) fn source_line(text: &str, line: u32) -> String {
    text.lines().nth(line.saturating_sub(1) as usize).unwrap_or("").to_string()
}

// ponytail: curated command lists and a small edit distance; use a real syntax index when suggestions need project macros.
pub(crate) fn explain(diagnostic: &Diagnostic, text: &str) -> Value {
    let line_number = diagnostic.line.unwrap_or(1).max(1) as usize;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(line_with_newline) = lines.get(line_number - 1) else {
        return json!({ "line": line_number, "lineText": "", "explanation": explanation(diagnostic), "suggestion": null });
    };
    let line = line_with_newline.trim_end_matches(['\r', '\n']);
    let line_start: usize = lines[..line_number - 1].iter().map(|line| line.chars().count()).sum();
    let suggestion = fix(diagnostic, text, line).map(|(start, before, after)| {
        json!({ "start": line_start + start, "end": line_start + start + before.chars().count(), "before": before, "after": after })
    });
    json!({ "line": line_number, "lineText": line, "explanation": explanation(diagnostic), "suggestion": suggestion })
}

fn explanation(diagnostic: &Diagnostic) -> String {
    if let Some(detail) = &diagnostic.detail {
        return detail.clone();
    }
    let lower = diagnostic.message.to_ascii_lowercase();
    if lower.starts_with("unknown variable") || lower.starts_with("unknown function") {
        "This name is not defined in the current scope. Check its spelling, or define or import it before use.".into()
    } else if lower.contains("undefined control sequence") {
        "This command is not defined. Check its spelling, or load the package that provides it.".into()
    } else if lower.contains("not found") && (lower.contains("file") || lower.contains("package")) {
        "A file or package is missing. Check the path and whether the package is installed.".into()
    } else if lower.contains("undefined reference") || lower.contains("undefined citation") {
        "The reference or citation is not resolved. Check the label or key, then build again so the indexes settle.".into()
    } else {
        "The compiler reported this problem. Check the source line, and fix the first error before later ones.".into()
    }
}

fn fix(diagnostic: &Diagnostic, text: &str, line: &str) -> Option<(usize, String, String)> {
    let lower = diagnostic.message.to_ascii_lowercase();
    let (start, name) = if lower.starts_with("unknown variable:") || lower.starts_with("unknown function:") {
        let name = diagnostic.message.split_once(':')?.1.trim();
        let start = position(line, name, diagnostic.column)?;
        if defined(text, name) {
            return None;
        }
        (start, name.to_string())
    } else if lower.contains("undefined control sequence") {
        let context = diagnostic.context.as_deref().unwrap_or(line);
        let (start, name) = command(context)?;
        if !line.contains(&name) || completion::tex_names().contains(&name.as_str()) || defined(text, &name) {
            return None;
        }
        (start, name)
    } else {
        return None;
    };
    let candidates = if lower.starts_with("unknown variable") || lower.starts_with("unknown function") {
        completion::typst_names()
    } else {
        completion::tex_names()
    };
    let mut best: Option<(&str, usize)> = None;
    let mut tied = false;
    for candidate in candidates.iter().copied().filter(|candidate| *candidate != name) {
        let distance = edit_distance(&name, candidate);
        if distance > 2 {
            continue;
        }
        match best {
            Some((_, found)) if found < distance => {}
            Some((_, found)) if found == distance => tied = true,
            _ => {
                best = Some((candidate, distance));
                tied = false;
            }
        }
    }
    let (after, _) = best?;
    (!tied).then(|| (start, name, after.to_string()))
}

fn position(line: &str, name: &str, column: Option<u32>) -> Option<usize> {
    let matches: Vec<usize> =
        line.char_indices().filter(|(byte, _)| line[*byte..].starts_with(name)).map(|(byte, _)| line[..byte].chars().count()).collect();
    match column {
        Some(column) => {
            let preferred = usize::try_from(column).ok()?.saturating_sub(1);
            matches.iter().copied().find(|start| *start == preferred).or_else(|| matches.first().copied())
        }
        None => matches.first().copied(),
    }
}

/// The first `\command` in a source line, as the character offset of its name.
fn command(text: &str) -> Option<(usize, String)> {
    let mut previous: Option<char> = None;
    for (byte, ch) in text.char_indices() {
        if ch == '\\' && previous != Some('\\') {
            let name: String = text[byte + 1..].chars().take_while(|c| c.is_ascii_alphabetic() || *c == '@').collect();
            if !name.is_empty() {
                return Some((text[..byte + 1].chars().count(), name));
            }
        }
        previous = Some(ch);
    }
    None
}

fn defined(text: &str, name: &str) -> bool {
    ["\\newcommand{\\", "\\newcommand\\", "\\def\\", "\\DeclareMathOperator{\\", "\\DeclareRobustCommand{\\"]
        .iter()
        .any(|prefix| text.contains(&format!("{prefix}{name}")))
        || text.contains(&format!("#let {name}"))
}

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = i;
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if ca == cb { diagonal } else { 1 + diagonal.min(above).min(row[j]) };
            diagonal = above;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use typesetcraft_log::{Severity, Source};

    fn diagnostic(message: &str, line: u32, context: Option<&str>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Error,
            file: Some("main.tex".into()),
            line: Some(line),
            column: None,
            message: message.into(),
            detail: None,
            context: context.map(str::to_string),
            source: Source::Latex,
        }
    }

    #[test]
    fn suggests_a_near_command_and_leaves_defined_macros_alone() {
        let text = "\\sectoin{Intro}\n";
        let value = explain(&diagnostic("Undefined control sequence.", 1, Some("\\sectoin{Intro}")), text);
        assert_eq!(value["suggestion"]["before"], "sectoin");
        assert_eq!(value["suggestion"]["after"], "section");
        assert_eq!(value["suggestion"]["start"], 1);
        let defined = "\\newcommand{\\sectoin}[1]{#1}\n\\sectoin{Intro}\n";
        assert!(explain(&diagnostic("Undefined control sequence.", 1, Some("\\sectoin{Intro}")), defined)["suggestion"].is_null());
    }

    #[test]
    fn suggests_a_near_typst_name_with_unicode_before_it() {
        let mut diagnostic = diagnostic("unknown variable: imgae", 1, None);
        diagnostic.file = Some("main.typ".into());
        diagnostic.source = Source::Typst;
        let value = explain(&diagnostic, "ế #imgae(\"x.png\")\n");
        assert_eq!(value["suggestion"]["before"], "imgae");
        assert_eq!(value["suggestion"]["after"], "image");
        assert_eq!(value["suggestion"]["start"], 3);
    }

    #[test]
    fn explains_without_a_suggestion_when_evidence_is_missing() {
        let value = explain(&diagnostic("Undefined control sequence.", 9, None), "short\n");
        assert!(value["suggestion"].is_null());
        assert!(value["lineText"].as_str().unwrap().is_empty());
    }
}
