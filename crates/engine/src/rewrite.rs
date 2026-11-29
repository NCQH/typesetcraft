//! Protected-token analysis and request text for selected-text rewriting (A2).
//!
//! The model may change prose. It must not change numbers, math, citation keys or labels; the app
//! checks that locally before offering an Apply button.

use typesetcraft_project::FileKind;

pub(crate) const MAX_SELECTION: usize = 4000;
const MAX_PROTECTED: usize = 40;

const MATH_ENVIRONMENTS: &[&str] = &["equation", "align", "math", "displaymath", "eqnarray", "gather", "multline", "flalign", "alignat"];
const REF_COMMANDS: &[&str] = &["ref", "eqref", "pageref", "autoref", "cref", "Cref", "label", "input", "include"];

#[derive(Default)]
struct Protected {
    tokens: Vec<String>,
    numbers: Vec<String>,
}

pub(crate) fn preview(kind: FileKind, action: &str, text: &str) -> std::result::Result<String, String> {
    if text.trim().is_empty() {
        return Err("select some text first".into());
    }
    if text.chars().count() > MAX_SELECTION {
        return Err(format!("select at most {MAX_SELECTION} characters"));
    }
    let protected = analyze(text, kind)?;
    let task = match action {
        "grammar" => "Fix grammar, spelling and punctuation without changing the meaning or tone.",
        "concise" => "Make the passage more concise without changing the meaning.",
        _ => return Err("unknown rewrite action".into()),
    };
    let mut tokens = protected.tokens.iter().chain(protected.numbers.iter()).take(MAX_PROTECTED).cloned().collect::<Vec<_>>();
    if tokens.len() == MAX_PROTECTED {
        tokens.push("…".into());
    }
    Ok(format!(
        "Task: {task}\nFormat: {}\n\nPassage:\n<<<\n{text}\n>>>\n\nPreserve every number, math expression, citation key and label exactly. Do not add or remove any of them. Return only the edited passage, without quotes, commentary or Markdown fences.\nProtected tokens: {}",
        match kind {
            FileKind::Typst => "Typst",
            _ => "LaTeX",
        },
        tokens.join(" | "),
    ))
}

pub(crate) fn violations(original: &str, replacement: &str, kind: FileKind) -> std::result::Result<Vec<String>, String> {
    let before = analyze(original, kind)?;
    let after = analyze(replacement, kind)?;
    let mut out = Vec::new();
    compare(&before.tokens, &after.tokens, "protected content", &mut out);
    compare(&before.numbers, &after.numbers, "number", &mut out);
    out.truncate(6);
    Ok(out)
}

pub(crate) fn clean(mut reply: &str) -> String {
    reply = reply.trim();
    if reply.starts_with("```") {
        if let Some(newline) = reply.find('\n') {
            reply = &reply[newline + 1..];
        }
        if let Some(end) = reply.rfind("```") {
            reply = &reply[..end];
        }
    }
    reply.trim().to_string()
}

fn compare(before: &[String], after: &[String], label: &str, out: &mut Vec<String>) {
    let mut before = before.to_vec();
    let mut after = after.to_vec();
    before.sort();
    after.sort();
    let mut i = 0;
    let mut j = 0;
    while i < before.len() || j < after.len() {
        match (before.get(i), after.get(j)) {
            (Some(a), Some(b)) if a == b => {
                i += 1;
                j += 1;
            }
            (Some(a), Some(b)) if a < b => {
                out.push(format!("{label} removed or changed: {}", clip(a)));
                i += 1;
            }
            (_, Some(b)) => {
                out.push(format!("{label} added or changed: {}", clip(b)));
                j += 1;
            }
            (Some(a), None) => {
                out.push(format!("{label} removed or changed: {}", clip(a)));
                i += 1;
            }
            (None, None) => break,
        }
    }
}

fn analyze(text: &str, kind: FileKind) -> std::result::Result<Protected, String> {
    let mut protected = Protected::default();
    match kind {
        FileKind::Typst => typst_tokens(text, &mut protected.tokens)?,
        _ => latex_tokens(text, &mut protected.tokens)?,
    }
    number_tokens(text, &mut protected.numbers);
    Ok(protected)
}

fn latex_tokens(text: &str, out: &mut Vec<String>) -> std::result::Result<(), String> {
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if let Some(after) = rest.strip_prefix("$$") {
            let Some(end) = after.find("$$") else { return Err("the selection has an unclosed $$ math block".into()) };
            let end = i + 2 + end + 2;
            out.push(text[i..end].to_string());
            i = end;
        } else if let Some(after) = rest.strip_prefix('$') {
            let Some(end) = after.find('$') else { return Err("the selection has an unclosed $ math block".into()) };
            let end = i + 1 + end + 1;
            out.push(text[i..end].to_string());
            i = end;
        } else if let Some(after) = rest.strip_prefix("\\(") {
            let Some(end) = after.find("\\)") else { return Err("the selection has an unclosed \\( \\) math block".into()) };
            let end = i + 2 + end + 2;
            out.push(text[i..end].to_string());
            i = end;
        } else if let Some(after) = rest.strip_prefix("\\[") {
            let Some(end) = after.find("\\]") else { return Err("the selection has an unclosed \\[ \\] math block".into()) };
            let end = i + 2 + end + 2;
            out.push(text[i..end].to_string());
            i = end;
        } else if let Some(after) = rest.strip_prefix("\\begin{") {
            let Some(close) = after.find('}') else { break };
            let environment = &after[..close];
            let end_marker = format!("\\end{{{environment}}}");
            if MATH_ENVIRONMENTS.contains(&environment) {
                let Some(end) = text[i + 7 + close + 1..].find(&end_marker) else {
                    return Err(format!("the selection has an unclosed {environment} environment"));
                };
                let end = i + 7 + close + 1 + end + end_marker.len();
                out.push(text[i..end].to_string());
                i = end;
            } else {
                i += 1;
            }
        } else if rest.starts_with('\\') {
            if let Some((token, end)) = command_token(text, i) {
                out.push(token);
                i = end;
            } else {
                i += 1;
            }
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    Ok(())
}

fn typst_tokens(text: &str, out: &mut Vec<String>) -> std::result::Result<(), String> {
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if let Some(after) = rest.strip_prefix('$') {
            let Some(end) = after.find('$') else { return Err("the selection has an unclosed $ math block".into()) };
            let end = i + 1 + end + 1;
            out.push(text[i..end].to_string());
            i = end;
        } else if rest.starts_with('@') {
            let end = rest
                .char_indices()
                .skip(1)
                .find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.')))
                .map_or(text.len(), |(offset, _)| i + offset);
            out.push(text[i..end].to_string());
            i = end;
        } else if rest.starts_with('<') {
            let Some(end) = rest.find('>') else {
                i += 1;
                continue;
            };
            out.push(text[i..i + end + 1].to_string());
            i += end + 1;
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    Ok(())
}

fn command_token(text: &str, start: usize) -> Option<(String, usize)> {
    let rest = &text[start + 1..];
    let name_end = rest.char_indices().take_while(|(_, c)| c.is_ascii_alphabetic() || *c == '@').map(|(offset, c)| offset + c.len_utf8()).last()?;
    let name = &rest[..name_end];
    if !name.starts_with("cite") && !REF_COMMANDS.contains(&name) {
        return None;
    }
    let brace = text[start + 1 + name_end..].find('{')? + start + 1 + name_end;
    let close = text[brace..].find('}')? + brace;
    Some((text[start..=close].to_string(), close + 1))
}

fn number_tokens(text: &str, out: &mut Vec<String>) {
    let mut i = 0;
    while i < text.len() {
        let ch = text[i..].chars().next().unwrap_or(' ');
        if ch.is_ascii_digit() {
            let mut end = i + 1;
            while end < text.len() {
                let next = text[end..].chars().next().unwrap_or(' ');
                if next.is_ascii_digit() {
                    end += 1;
                } else if matches!(next, '.' | ',') && text[end + 1..].chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    end += 2;
                } else {
                    break;
                }
            }
            out.push(text[i..end].to_string());
            i = end;
        } else {
            i += ch.len_utf8();
        }
    }
}

fn clip(text: &str) -> String {
    text.chars().take(80).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_can_change_but_numbers_math_citations_and_labels_cannot() {
        let original = "We use 3.5 kg at $x^2$ in \\cite{smith2020}, see \\label{fig:one}.";
        let good = "At 3.5 kg and $x^2$, we cite \\cite{smith2020}; see \\label{fig:one}.";
        assert!(violations(original, good, FileKind::Tex).unwrap().is_empty());
        let number = "We use 3 kg at $x^2$ in \\cite{smith2020}, see \\label{fig:one}.";
        assert!(violations(original, number, FileKind::Tex).unwrap().iter().any(|v| v.contains("number")));
        let math = "We use 3.5 kg at $x$ in \\cite{smith2020}, see \\label{fig:one}.";
        assert!(violations(original, math, FileKind::Tex).unwrap().iter().any(|v| v.contains("protected")));
        let cite = "We use 3.5 kg at $x^2$ in \\cite{jones2021}, see \\label{fig:one}.";
        assert!(violations(original, cite, FileKind::Tex).unwrap().iter().any(|v| v.contains("protected")));
    }

    #[test]
    fn typst_citations_labels_and_unclosed_math_are_checked() {
        let original = "See @smith2020 and <fig:one> with $x$.";
        let good = "With $x$, see @smith2020 and <fig:one>.";
        assert!(violations(original, good, FileKind::Typst).unwrap().is_empty());
        let changed = "See @smith2021 and <fig:one> with $x$.";
        assert!(!violations(original, changed, FileKind::Typst).unwrap().is_empty());
        assert!(preview(FileKind::Typst, "grammar", "unclosed $x").is_err());
    }

    #[test]
    fn preview_is_bounded_and_cleans_code_fences() {
        assert!(preview(FileKind::Tex, "grammar", &"x".repeat(MAX_SELECTION + 1)).is_err());
        assert_eq!(clean("```latex\nHello.\n```"), "Hello.");
    }
}
