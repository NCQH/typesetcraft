use typesetcraft_project::FileKind;

pub(crate) struct Heading {
    pub line: u32,
    pub level: u8,
    pub title: String,
}

pub(crate) fn scan(text: &str, kind: FileKind) -> Vec<Heading> {
    let mut headings = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if let Some((level, title)) = heading(line, kind) {
            headings.push(Heading { line: index as u32 + 1, level, title });
        }
    }
    headings
}

fn heading(line: &str, kind: FileKind) -> Option<(u8, String)> {
    if kind == FileKind::Typst {
        let line = line.trim_start();
        let rest = line.trim_start_matches('=');
        let level = line.len() - rest.len();
        let title = rest.trim();
        return (level > 0 && rest.starts_with(char::is_whitespace) && !title.is_empty()).then_some((level.min(6) as u8, title.to_string()));
    }
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('\\')?;
    let end = rest.find(|ch: char| !(ch.is_ascii_alphabetic() || ch == '@' || ch == '*')).unwrap_or(rest.len());
    let command = rest[..end].trim_end_matches('*');
    let level = match command {
        "part" => 1,
        "chapter" => 2,
        "section" => 3,
        "subsection" => 4,
        "subsubsection" => 5,
        "paragraph" => 6,
        _ => return None,
    };
    let after = &rest[end..];
    let open = after.find('{')?;
    let close = after[open..].find('}')?;
    let title = after[open + 1..open + close].trim();
    (!title.is_empty()).then_some((level, title.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_latex_and_typst_headings() {
        let tex = "\\section{One}\n\\subsection*{Two}\nText\n\\chapter{Book}\n";
        let headings = scan(tex, FileKind::Tex);
        assert_eq!(headings.len(), 3);
        assert_eq!((headings[0].level, headings[0].title.as_str()), (3, "One"));
        assert_eq!((headings[1].level, headings[1].title.as_str()), (4, "Two"));
        let typst = "= One\n== Two\nnot = three\n";
        let headings = scan(typst, FileKind::Typst);
        assert_eq!(headings.len(), 2);
        assert_eq!((headings[1].level, headings[1].title.as_str()), (2, "Two"));
    }
}
