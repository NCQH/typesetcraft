//! Format and Insert commands as pure text edits, for LaTeX and Typst.
//!
//! Each command turns the current text and selection (char offsets) into one [`Edit`]: replace
//! `start..end` with `text` and put the cursor at `cursor`. Wrapping commands (bold, italic, math,
//! link) wrap the selection or insert an empty pair; line commands (headings, lists, indent,
//! comment) rewrite the whole lines the selection touches.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormatAction {
    Bold,
    Italic,
    Math,
    Link,
    CrossReference,
    /// 0 is normal text; 1–5 are section … subparagraph (Typst `=` … `=====`).
    Heading(u8),
    BulletList,
    NumberedList,
    Indent,
    Outdent,
    ToggleComment,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub start: usize,
    pub end: usize,
    pub text: String,
    /// The cursor after the edit, as a char offset in the whole new text.
    pub cursor: usize,
}

const LATEX_HEADINGS: [&str; 5] = ["section", "subsection", "subsubsection", "paragraph", "subparagraph"];

/// The heading names the Format menu shows, index 0 = normal text.
pub(crate) const HEADING_LABELS: [&str; 6] = ["Normal", "Section", "Subsection", "Subsubsection", "Paragraph", "Subparagraph"];

pub(crate) fn apply(action: FormatAction, text: &str, start: usize, end: usize, typst: bool) -> Edit {
    let (start, end) = (start.min(end), start.max(end));
    match action {
        FormatAction::Bold => wrap(text, start, end, if typst { ("*", "*") } else { ("\\textbf{", "}") }),
        FormatAction::Italic => wrap(text, start, end, if typst { ("_", "_") } else { ("\\textit{", "}") }),
        FormatAction::Math => wrap(text, start, end, ("$", "$")),
        FormatAction::Link => {
            // The cursor goes to the URL, which the selection never fills.
            let selected = slice(text, start, end);
            let (before, after) = if typst { ("#link(\"", format!("\")[{selected}]")) } else { ("\\href{", format!("}}{{{selected}}}")) };
            let replacement = format!("{before}{after}");
            Edit { start, end, cursor: start + before.chars().count(), text: replacement }
        }
        FormatAction::CrossReference => {
            let (before, after) = if typst { ("@", "") } else { ("\\ref{", "}") };
            Edit { start, end: start, text: format!("{before}{after}"), cursor: start + before.chars().count() }
        }
        FormatAction::Heading(level) => lines(text, start, end, |line| heading(line, level, typst)),
        FormatAction::BulletList | FormatAction::NumberedList => list(text, start, end, action == FormatAction::NumberedList, typst),
        FormatAction::Indent => lines(text, start, end, |line| if line.is_empty() { String::new() } else { format!("  {line}") }),
        FormatAction::Outdent => lines(text, start, end, |line| {
            let trimmed = line.strip_prefix("  ").or_else(|| line.strip_prefix('\t')).or_else(|| line.strip_prefix(' ')).unwrap_or(line);
            trimmed.to_owned()
        }),
        FormatAction::ToggleComment => toggle_comment(text, start, end, if typst { "//" } else { "%" }),
    }
}

fn slice(text: &str, start: usize, end: usize) -> String {
    text.chars().skip(start).take(end - start).collect()
}

fn wrap(text: &str, start: usize, end: usize, (before, after): (&str, &str)) -> Edit {
    let selected = slice(text, start, end);
    let cursor = start + before.chars().count() + selected.chars().count() + if selected.is_empty() { 0 } else { after.chars().count() };
    Edit { start, end, text: format!("{before}{selected}{after}"), cursor }
}

/// The char range of the whole lines that `start..end` touches (without the final newline).
fn line_span(text: &str, start: usize, end: usize) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    let mut first = start.min(chars.len());
    while first > 0 && chars[first - 1] != '\n' {
        first -= 1;
    }
    // A selection that ends right after a newline does not include the next line.
    let mut last = if end > start && end > 0 && chars.get(end - 1) == Some(&'\n') { end - 1 } else { end.min(chars.len()) };
    while last < chars.len() && chars[last] != '\n' {
        last += 1;
    }
    (first, last.max(first))
}

fn lines(text: &str, start: usize, end: usize, map: impl Fn(&str) -> String) -> Edit {
    let (first, last) = line_span(text, start, end);
    let original = slice(text, first, last);
    let replacement: Vec<String> = original.split('\n').map(map).collect();
    let replacement = replacement.join("\n");
    let cursor = first + replacement.chars().count();
    Edit { start: first, end: last, text: replacement, cursor }
}

/// The line's text without any heading markup.
fn heading_content(line: &str, typst: bool) -> String {
    let trimmed = line.trim_start();
    if typst {
        let rest = trimmed.trim_start_matches('=');
        if rest.len() != trimmed.len() && (rest.is_empty() || rest.starts_with(' ')) {
            return rest.trim_start().to_owned();
        }
        return line.to_owned();
    }
    for name in LATEX_HEADINGS {
        for star in ["*", ""] {
            let prefix = format!("\\{name}{star}{{");
            if let Some(rest) = trimmed.strip_prefix(&prefix)
                && let Some(inner) = rest.strip_suffix('}')
            {
                return inner.to_owned();
            }
        }
    }
    line.to_owned()
}

fn heading(line: &str, level: u8, typst: bool) -> String {
    let content = heading_content(line, typst);
    match (level, typst) {
        (0, _) => content,
        (level, true) => format!("{} {content}", "=".repeat(usize::from(level.min(5)))),
        (level, false) => format!("\\{}{{{content}}}", LATEX_HEADINGS[usize::from(level.clamp(1, 5) - 1)]),
    }
}

fn list(text: &str, start: usize, end: usize, numbered: bool, typst: bool) -> Edit {
    let (first, last) = line_span(text, start, end);
    let original = slice(text, first, last);
    let replacement = if typst {
        let marker = if numbered { "+ " } else { "- " };
        original
            .split('\n')
            .map(|line| if line.trim().is_empty() { line.to_owned() } else { format!("{marker}{}", line.trim_start()) })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        let environment = if numbered { "enumerate" } else { "itemize" };
        let items: Vec<String> =
            original.split('\n').filter(|line| !line.trim().is_empty()).map(|line| format!("  \\item {}", line.trim())).collect();
        let items = if items.is_empty() { "  \\item ".to_owned() } else { items.join("\n") };
        format!("\\begin{{{environment}}}\n{items}\n\\end{{{environment}}}")
    };
    // Leave the cursor at the end of the last item, ready to type.
    let cursor = if typst {
        first + replacement.chars().count()
    } else {
        first + replacement.chars().count() - format!("\n\\end{{{}}}", if numbered { "enumerate" } else { "itemize" }).chars().count()
    };
    Edit { start: first, end: last, text: replacement, cursor }
}

fn toggle_comment(text: &str, start: usize, end: usize, marker: &str) -> Edit {
    let (first, last) = line_span(text, start, end);
    let original = slice(text, first, last);
    let commented = original.split('\n').filter(|line| !line.trim().is_empty()).all(|line| line.trim_start().starts_with(marker));
    lines(text, start, end, |line| {
        if line.trim().is_empty() {
            line.to_owned()
        } else if commented {
            let indent = line.len() - line.trim_start().len();
            let rest = &line[indent..][marker.len()..];
            format!("{}{}", &line[..indent], rest.strip_prefix(' ').unwrap_or(rest))
        } else {
            format!("{marker} {line}")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(action: FormatAction, text: &str, start: usize, end: usize, typst: bool) -> (String, usize) {
        let edit = apply(action, text, start, end, typst);
        let mut chars: Vec<char> = text.chars().collect();
        chars.splice(edit.start..edit.end, edit.text.chars());
        (chars.into_iter().collect(), edit.cursor)
    }

    #[test]
    fn bold_wraps_the_selection_or_opens_an_empty_pair() {
        assert_eq!(run(FormatAction::Bold, "say hi now", 4, 6, false), ("say \\textbf{hi} now".into(), 15));
        assert_eq!(run(FormatAction::Bold, "ab", 1, 1, false), ("a\\textbf{}b".into(), 9));
        assert_eq!(run(FormatAction::Italic, "tiếng việt", 0, 5, true), ("_tiếng_ việt".into(), 7));
    }

    #[test]
    fn headings_replace_existing_markup_on_the_whole_line() {
        let text = "intro\n\\section{Method}\nend";
        assert_eq!(run(FormatAction::Heading(2), text, 9, 9, false).0, "intro\n\\subsection{Method}\nend");
        assert_eq!(run(FormatAction::Heading(0), text, 9, 9, false).0, "intro\nMethod\nend");
        assert_eq!(run(FormatAction::Heading(1), "= Old\nx", 2, 2, true).0, "= Old\nx");
        assert_eq!(run(FormatAction::Heading(3), "= Old\nx", 2, 2, true).0, "=== Old\nx");
    }

    #[test]
    fn lists_wrap_selected_lines() {
        let (text, cursor) = run(FormatAction::BulletList, "one\ntwo", 0, 7, false);
        assert_eq!(text, "\\begin{itemize}\n  \\item one\n  \\item two\n\\end{itemize}");
        assert_eq!(cursor, text.chars().count() - "\n\\end{itemize}".len());
        assert_eq!(run(FormatAction::NumberedList, "one\ntwo", 0, 7, true).0, "+ one\n+ two");
        assert_eq!(run(FormatAction::BulletList, "", 0, 0, false).0, "\\begin{itemize}\n  \\item \n\\end{itemize}");
    }

    #[test]
    fn indent_comment_and_reference() {
        assert_eq!(run(FormatAction::Indent, "a\nb", 0, 3, false).0, "  a\n  b");
        assert_eq!(run(FormatAction::Outdent, "  a\n b", 0, 6, false).0, "a\nb");
        let commented = run(FormatAction::ToggleComment, "a\n  b", 0, 5, false).0;
        assert_eq!(commented, "% a\n%   b");
        assert_eq!(run(FormatAction::ToggleComment, &commented, 0, 8, false).0, "a\n  b");
        assert_eq!(run(FormatAction::CrossReference, "see ", 4, 4, false), ("see \\ref{}".into(), 9));
        assert_eq!(run(FormatAction::Link, "docs", 0, 4, false), ("\\href{}{docs}".into(), 6));
    }

    #[test]
    fn a_selection_ending_at_a_newline_keeps_the_next_line() {
        assert_eq!(run(FormatAction::Indent, "a\nb", 0, 2, false).0, "  a\nb");
    }
}
