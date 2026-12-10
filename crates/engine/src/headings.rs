//! LaTeX sectioning headings with the exact byte range of their title, for structured edits
//! that change only the title and leave every other byte alone.

#[derive(Debug)]
pub struct Heading {
    pub line: u32,
    pub level: u8,
    pub title: String,
    /// Byte range of the trimmed title inside the whole document (outer braces excluded).
    pub start: usize,
    pub end: usize,
}

pub fn scan(text: &str) -> Vec<Heading> {
    let mut headings = Vec::new();
    let mut offset = 0;
    for (index, raw) in text.split_inclusive('\n').enumerate() {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        if let Some((level, start, end)) = heading(line) {
            headings.push(Heading { line: index as u32 + 1, level, title: line[start..end].to_owned(), start: offset + start, end: offset + end });
        }
        offset += raw.len();
    }
    headings
}

/// `(level, title start, title end)` relative to `line`; comments and other commands are none.
fn heading(line: &str) -> Option<(u8, usize, usize)> {
    let trimmed_start = line.len() - line.trim_start().len();
    if line.trim_start().starts_with('%') {
        return None;
    }
    let rest = line[trimmed_start..].strip_prefix('\\')?;
    let end = rest.find(|ch: char| !(ch.is_ascii_alphabetic() || ch == '@' || ch == '*')).unwrap_or(rest.len());
    let level = match rest[..end].trim_end_matches('*') {
        "part" => 1,
        "chapter" => 2,
        "section" => 3,
        "subsection" => 4,
        "subsubsection" => 5,
        "paragraph" => 6,
        _ => return None,
    };
    let after = trimmed_start + 1 + end;
    let after_line = &line[after..];
    // An optional short title comes first, then the required one.
    let mut cursor = after;
    let mut tail = after_line;
    if let Some(open) = tail.find('[')
        && tail[..open].trim().is_empty()
    {
        let close = tail[open..].find(']')?;
        cursor += open + close + 1;
        tail = &line[cursor..];
    }
    let open = tail.find('{')?;
    let mut depth = 0usize;
    let mut close = None;
    for (index, ch) in tail[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + index);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let raw = &tail[open + 1..close];
    let leading = raw.len() - raw.trim_start().len();
    let trailing = raw.trim_end().len();
    if trailing == 0 {
        return None;
    }
    let start = cursor + open + 1 + leading;
    let end = cursor + open + 1 + trailing;
    Some((level, start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_ranges_cover_only_the_trimmed_title() {
        let text = "\\section{One}\n% \\section{Hidden}\n\\subsection[Short]{  Two \\textbf{bold} }\nText\n";
        let found = scan(text);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].line, found[0].level), (1, 3));
        assert_eq!(&text[found[0].start..found[0].end], "One");
        assert_eq!((found[1].line, found[1].level), (3, 4));
        assert_eq!(&text[found[1].start..found[1].end], "Two \\textbf{bold}");
        assert_eq!(found[1].title, "Two \\textbf{bold}");
    }
}
