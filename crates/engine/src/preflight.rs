//! Source scanning for the submission preflight: citations, references and figures.
//!
//! This is deliberately a conservative scanner for common LaTeX commands, not a TeX parser.
//! It ignores commented text and cannot see keys built by macros; the dialog reports only what
//! it found and never claims the document is compliant.

/// One unresolved name found in a source line (1-based line number).
#[derive(Debug, PartialEq, Eq)]
pub enum Finding {
    Citation { line: u32, key: String },
    Reference { line: u32, key: String },
    Image { line: u32, path: String },
}

const REFERENCE_COMMANDS: [&str; 5] = ["ref", "eqref", "autoref", "pageref", "cref"];

/// Findings in `text`; membership against the bibliography/labels/files is the caller's.
pub fn findings(text: &str) -> Vec<Finding> {
    let mut found = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = strip_comment(raw);
        for (name, argument) in commands(line) {
            let line = index as u32 + 1;
            match name.as_str() {
                "includegraphics" => {
                    let path = argument.trim();
                    if !path.is_empty() {
                        found.push(Finding::Image { line, path: path.to_owned() });
                    }
                }
                name if REFERENCE_COMMANDS.contains(&name) => {
                    let key = argument.trim();
                    if !key.is_empty() {
                        found.push(Finding::Reference { line, key: key.to_owned() });
                    }
                }
                name if name.contains("cite") => {
                    for key in argument.split(',').map(str::trim).filter(|key| !key.is_empty()) {
                        found.push(Finding::Citation { line, key: key.to_owned() });
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// The line up to an unescaped `%`.
fn strip_comment(line: &str) -> &str {
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        match ch {
            '%' if !escaped => return &line[..index],
            '\\' => escaped = !escaped,
            _ => escaped = false,
        }
    }
    line
}

/// `\name` followed by optional `[...]` groups and one `{...}` argument.
fn commands(line: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('\\') {
        rest = &rest[start + 1..];
        let name: String = rest.chars().take_while(|ch| ch.is_ascii_alphabetic()).collect();
        if name.is_empty() {
            continue;
        }
        rest = &rest[name.len()..];
        // Starred forms (`\citet*{key}`) keep the star before optional arguments.
        rest = rest.strip_prefix('*').unwrap_or(rest);
        // Optional arguments, e.g. `\includegraphics[width=3cm]{plot}`.
        loop {
            let trimmed = rest.trim_start();
            if let Some(after) = trimmed.strip_prefix('[') {
                match after.find(']') {
                    Some(end) => rest = &after[end + 1..],
                    None => return found,
                }
            } else {
                rest = trimmed;
                break;
            }
        }
        let Some(argument) = rest.strip_prefix('{') else { continue };
        let Some(end) = argument.find('}') else { continue };
        found.push((name, argument[..end].to_owned()));
        rest = &argument[end + 1..];
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citations_references_and_figures_are_found_but_comments_are_not() {
        let source = "Text \\cite{a, b} and \\citep[p.~2]{c}.\n% \\cite{hidden}\nSee \\ref{fig:x} and \\eqref{eq:y}.\n\\includegraphics[width=3cm]{figs/a_b.pdf}\n50\\% done \\cite{shown}\n";
        let found = findings(source);
        assert_eq!(
            found,
            vec![
                Finding::Citation { line: 1, key: "a".into() },
                Finding::Citation { line: 1, key: "b".into() },
                Finding::Citation { line: 1, key: "c".into() },
                Finding::Reference { line: 3, key: "fig:x".into() },
                Finding::Reference { line: 3, key: "eq:y".into() },
                Finding::Image { line: 4, path: "figs/a_b.pdf".into() },
                Finding::Citation { line: 5, key: "shown".into() },
            ]
        );
    }

    #[test]
    fn unknown_commands_and_malformed_arguments_are_skipped() {
        let found = findings("\\cite broken\n\\section{Title}\n\\ref\n\\cite{ok}\n\\citet*{starred}");
        assert_eq!(found, vec![Finding::Citation { line: 4, key: "ok".into() }, Finding::Citation { line: 5, key: "starred".into() }]);
    }
}
