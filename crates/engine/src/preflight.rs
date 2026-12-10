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
        for command in commands(line) {
            let (name, argument) = (&command.name, &command.argument);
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

/// Replace `from` with `to` inside citation commands (any command whose name contains
/// `cite`), leaving comments and every other occurrence untouched. Returns the new text and
/// the number of keys changed.
pub fn rename_citations(text: &str, from: &str, to: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut changed = 0;
    for raw in text.split_inclusive('\n') {
        let (line, newline) = match raw.strip_suffix('\n') {
            Some(line) => (line, true),
            None => (raw, false),
        };
        let visible = strip_comment(line);
        let mut edits: Vec<(usize, usize)> = Vec::new();
        for command in commands(visible) {
            if !command.name.contains("cite") {
                continue;
            }
            for (offset, key) in keys(&command.argument) {
                if key == from {
                    let start = command.start + offset;
                    edits.push((start, start + key.len()));
                }
            }
        }
        edits.sort_unstable();
        let mut next = 0;
        for (start, end) in edits {
            out.push_str(&line[next..start]);
            out.push_str(to);
            next = end;
            changed += 1;
        }
        out.push_str(&line[next..]);
        if newline {
            out.push('\n');
        }
    }
    (out, changed)
}

/// Comma-separated citation keys with the byte offset of each trimmed key.
fn keys(argument: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut start = 0;
    for part in argument.split(',') {
        let trimmed = part.trim();
        if !trimmed.is_empty() {
            found.push((start + part.len() - part.trim_start().len(), trimmed));
        }
        start += part.len() + 1;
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

/// One command and where its argument starts in the scanned text.
pub struct Command {
    pub name: String,
    pub argument: String,
    /// Byte offset of the argument's first character in the scanned text.
    pub start: usize,
}

/// `\name` followed by optional `[...]` groups and one `{...}` argument.
pub fn commands(line: &str) -> Vec<Command> {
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
        // Offset of the argument inside the original line: everything before `argument`.
        let start = line.len() - rest.len() + 1;
        found.push(Command { name, argument: argument[..end].to_owned(), start });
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
    fn rename_changes_only_citation_keys_and_keeps_other_text() {
        let source = "See \\cite{old, other} and \\citep[see][p.~2]{ old }.\n% \\cite{old} in a comment\n\\ref{old}\n";
        let (renamed, count) = rename_citations(source, "old", "new");
        assert_eq!(count, 2);
        assert_eq!(renamed, "See \\cite{new, other} and \\citep[see][p.~2]{ new }.\n% \\cite{old} in a comment\n\\ref{old}\n");
        assert_eq!(rename_citations(&renamed, "old", "new"), (renamed, 0));
    }

    #[test]
    fn unknown_commands_and_malformed_arguments_are_skipped() {
        let found = findings("\\cite broken\n\\section{Title}\n\\ref\n\\cite{ok}\n\\citet*{starred}");
        assert_eq!(found, vec![Finding::Citation { line: 4, key: "ok".into() }, Finding::Citation { line: 5, key: "starred".into() }]);
    }
}
