use std::ops::Range;

use typesetcraft_project::FileKind;

const TEX: &[&str] = &[
    "begin",
    "caption",
    "chapter",
    "cite",
    "documentclass",
    "emph",
    "end",
    "frac",
    "include",
    "includegraphics",
    "input",
    "item",
    "label",
    "left",
    "newcommand",
    "pageref",
    "ref",
    "renewcommand",
    "right",
    "section",
    "sqrt",
    "subsection",
    "subsubsection",
    "textbf",
    "textit",
    "texttt",
    "usepackage",
];
const ENVIRONMENTS: &[&str] = &[
    "align",
    "align*",
    "center",
    "description",
    "document",
    "enumerate",
    "equation",
    "equation*",
    "figure",
    "itemize",
    "matrix",
    "table",
    "tabular",
    "verbatim",
];
const TYPST: &[&str] = &[
    "align",
    "bibliography",
    "block",
    "box",
    "cite",
    "emph",
    "figure",
    "grid",
    "heading",
    "image",
    "include",
    "let",
    "link",
    "list",
    "math",
    "outline",
    "pagebreak",
    "ref",
    "set",
    "show",
    "strong",
    "table",
    "text",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReferenceKind {
    Citation,
    Label,
    TypstAt,
    Input,
    Image,
    Bibliography,
    TypstInclude,
}

pub(crate) struct Reference<'a> {
    pub range: Range<usize>,
    pub prefix: &'a str,
    pub kind: ReferenceKind,
}

/// The byte offset of char offset `cursor` (the text's length right after the last char), or
/// `None` past the end. The editor asks every frame, so char starts are counted a block at a
/// time: walking `char_indices()` to the cursor of a 5,000-line file cost a tenth of a frame.
pub(crate) fn byte_offset(text: &str, cursor: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let is_start = |byte: u8| (byte as i8) >= -0x40;
    let (mut seen, mut at) = (0, 0);
    for block in bytes.chunks(64) {
        let starts = block.iter().filter(|byte| is_start(**byte)).count();
        if seen + starts > cursor {
            break;
        }
        seen += starts;
        at += block.len();
    }
    for (index, byte) in bytes[at..].iter().enumerate() {
        if is_start(*byte) {
            if seen == cursor {
                return Some(at + index);
            }
            seen += 1;
        }
    }
    (seen == cursor).then_some(bytes.len())
}

/// A citation key, reference key or Typst `@key` immediately before the cursor.
pub(crate) fn reference(text: &str, cursor: usize, kind: FileKind) -> Option<Reference<'_>> {
    let offset = byte_offset(text, cursor)?;
    let before = text.get(..offset)?;
    let line = before.rsplit('\n').next()?;
    let after = text.get(offset..).and_then(|rest| rest.chars().next());
    let word = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | ':');
    if after.is_some_and(word) {
        return None;
    }
    match kind {
        FileKind::Tex => {
            let brace = line.rfind('{')?;
            let between = &line[brace + 1..];
            if between.contains('}') {
                return None;
            }
            let head = line[..brace].trim_end();
            let slash = head.rfind('\\')?;
            let name = &head[slash + 1..];
            let reference_command = matches!(name, "ref" | "eqref" | "pageref" | "autoref" | "cref" | "Cref");
            let citation_command = name.starts_with("cite");
            let file_kind = match name {
                "input" | "include" | "subfile" => Some(ReferenceKind::Input),
                "includegraphics" => Some(ReferenceKind::Image),
                "bibliography" | "addbibresource" => Some(ReferenceKind::Bibliography),
                _ => None,
            };
            if !reference_command && !citation_command && file_kind.is_none() {
                return None;
            }
            let segment = &line[brace + 1..];
            let cut = segment.rfind(|c: char| c == ',' || c.is_whitespace()).map_or(0, |index| index + 1);
            let prefix = segment[cut..].trim_start();
            let prefix_len = prefix.chars().count();
            Some(Reference {
                range: cursor - prefix_len..cursor,
                prefix,
                kind: file_kind.unwrap_or(if citation_command { ReferenceKind::Citation } else { ReferenceKind::Label }),
            })
        }
        FileKind::Typst => {
            if let Some(quote) = line.rfind('"') {
                let before = &line[..quote];
                if let Some(hash) = before.rfind('#')
                    && matches!(before[hash + 1..].trim(), "include" | "import")
                {
                    let prefix = &line[quote + 1..];
                    if prefix.chars().all(|ch| !ch.is_whitespace() && ch != '"') {
                        let prefix_len = prefix.chars().count();
                        return Some(Reference { range: cursor - prefix_len..cursor, prefix, kind: ReferenceKind::TypstInclude });
                    }
                }
            }
            let at = line.rfind('@')?;
            if line[..at].chars().next_back().is_some_and(|ch| ch.is_alphanumeric() || ch == '_') {
                return None;
            }
            let prefix = &line[at + 1..];
            if !prefix.chars().all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | ':' | '.')) {
                return None;
            }
            let prefix_len = prefix.chars().count();
            Some(Reference { range: cursor - prefix_len..cursor, prefix, kind: ReferenceKind::TypstAt })
        }
        _ => None,
    }
}

/// Labels defined in one source buffer.
pub(crate) fn labels(text: &str, kind: FileKind) -> Vec<String> {
    let mut labels = Vec::new();
    match kind {
        FileKind::Typst => {
            let mut rest = text;
            while let Some(open) = rest.find('<') {
                let after = &rest[open + 1..];
                let Some(close) = after.find('>') else { break };
                let label = &after[..close];
                if !label.is_empty() && label.chars().all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | ':' | '.')) {
                    labels.push(label.to_string());
                }
                rest = &after[close + 1..];
            }
        }
        _ => {
            let mut rest = text;
            while let Some(open) = rest.find("\\label{") {
                let after = &rest[open + 7..];
                let Some(close) = after.find('}') else { break };
                let label = after[..close].trim();
                if !label.is_empty() {
                    labels.push(label.to_string());
                }
                rest = &after[close + 1..];
            }
        }
    }
    labels.sort();
    labels.dedup();
    labels
}

/// User-defined commands and values: LaTeX `\\newcommand`/`\\def`, Typst `#let`.
///
/// This is a line scan, not a parser; it covers the declaration forms people
/// write in preambles and leaves macros built by packages to the package.
pub(crate) fn definitions(text: &str, kind: FileKind) -> Vec<String> {
    let mut names = Vec::new();
    match kind {
        FileKind::Tex => {
            for line in text.lines() {
                for marker in ["\\newcommand", "\\renewcommand", "\\providecommand"] {
                    let Some(index) = line.find(marker) else { continue };
                    let rest = line[index + marker.len()..].trim_start();
                    let rest = rest.strip_prefix('{').unwrap_or(rest).trim_start();
                    let Some(rest) = rest.strip_prefix('\\') else { continue };
                    push_name(rest, &mut names);
                }
                if let Some(index) = line.find("\\def\\") {
                    push_name(&line[index + 5..], &mut names);
                }
            }
        }
        FileKind::Typst => {
            for line in text.lines() {
                let Some(index) = line.find("#let ") else { continue };
                push_name(&line[index + 5..], &mut names);
            }
        }
        _ => {}
    }
    names.sort();
    names.dedup();
    names
}

fn push_name(rest: &str, names: &mut Vec<String>) {
    let name: String = rest.chars().take_while(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '@' | '*')).collect();
    if !name.is_empty() {
        names.push(name);
    }
}

pub(crate) fn tex_names() -> &'static [&'static str] {
    TEX
}

pub(crate) fn typst_names() -> &'static [&'static str] {
    TYPST
}

pub(crate) struct Completion<'a> {
    pub range: Range<usize>,
    pub prefix: &'a str,
    choices: &'static [&'static str],
}

impl Completion<'_> {
    pub fn suggestions(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.choices.iter().copied().filter(|name| name.starts_with(self.prefix) && *name != self.prefix).take(6)
    }
}

// ponytail: standard inline spellings and line comments only; use syntax indexes when adding user definitions or full raw/code context.
pub(crate) fn at(text: &str, cursor: usize, kind: FileKind) -> Option<Completion<'_>> {
    let offset = byte_offset(text, cursor)?;
    let before = text.get(..offset)?;
    let line = before.rsplit('\n').next()?;
    let word = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '*');
    let prefix = line.rsplit(|ch| !word(ch)).next()?;
    let context = &line[..line.len() - prefix.len()];
    let choices = match kind {
        FileKind::Tex => {
            if line.as_bytes().iter().enumerate().any(|(index, &byte)| byte == b'%' && !escaped(&line[..index])) {
                return None;
            }
            if let Some(head) = context.strip_suffix('{') {
                let head = head.trim_end_matches([' ', '\t']);
                let slash = head.rfind('\\')?;
                if escaped(&head[..slash]) || !matches!(&head[slash + 1..], "begin" | "end") {
                    return None;
                }
                ENVIRONMENTS
            } else {
                let head = context.strip_suffix('\\')?;
                if escaped(head) {
                    return None;
                }
                TEX
            }
        }
        FileKind::Typst if !line.contains("//") => {
            if escaped(context.strip_suffix('#')?) {
                return None;
            }
            TYPST
        }
        _ => return None,
    };
    // Replace a partial word only at its end; never append into the middle of another command.
    if text[offset..].starts_with(word) {
        return None;
    }
    Some(Completion { range: offset - prefix.len()..offset, prefix, choices })
}

fn escaped(head: &str) -> bool {
    !(head.len() - head.trim_end_matches('\\').len()).is_multiple_of(2)
}

#[cfg(test)]
mod tests {
    #[test]
    fn byte_offset_matches_walking_the_chars() {
        let text = "ạ\\section{Tựa}\n".repeat(20) + "end";
        let count = text.chars().count();
        for cursor in 0..=count + 2 {
            let expected = if cursor == 0 { Some(0) } else { text.char_indices().nth(cursor - 1).map(|(index, ch)| index + ch.len_utf8()) };
            assert_eq!(super::byte_offset(&text, cursor), expected, "cursor {cursor}");
        }
    }

    use super::*;

    #[test]
    fn finds_user_definitions_without_matching_prose() {
        let tex = "\\newcommand{\\vect}[1]{\\mathbf{#1}}\n\\def\\R{\\mathbb{R}}\n\\newcommand\\pair[2]{(#1,#2)}\n";
        assert_eq!(definitions(tex, FileKind::Tex), ["R", "pair", "vect"]);
        let typst = "#let note(body) = body\n#let accent = blue\nplain #let text\n";
        assert_eq!(definitions(typst, FileKind::Typst), ["accent", "note", "text"]);
    }
}
