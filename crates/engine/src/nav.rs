use typesetcraft_project::FileKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TargetKind {
    Citation,
    CitationOrLabel,
    Label,
    File,
}

pub(crate) struct Target {
    pub kind: TargetKind,
    pub key: String,
}

/// The command argument or Typst token under the cursor.
pub(crate) fn target(text: &str, cursor: usize, kind: FileKind) -> Option<Target> {
    let offset = crate::completion::byte_offset(text, cursor)?;
    let line_start = text[..offset].rfind('\n').map_or(0, |index| index + 1);
    let line_end = text[offset..].find('\n').map_or(text.len(), |index| offset + index);
    let line = &text[line_start..line_end];
    let at = offset - line_start;
    match kind {
        FileKind::Typst => typst_target(line, at),
        _ => latex_target(line, at),
    }
}

fn typst_target(line: &str, at: usize) -> Option<Target> {
    let word = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-' | ':' | '.');
    let mut index = 0;
    while index < line.len() {
        let rest = &line[index..];
        if rest.starts_with('@') {
            let end = rest.char_indices().skip(1).find(|(_, ch)| !word(*ch)).map_or(line.len(), |(offset, _)| index + offset);
            // As in Typst, a trailing `.` or `:` ends the sentence rather than the reference.
            let key = line[index + 1..end].trim_end_matches(['.', ':']);
            if !key.is_empty() && at > index && at <= index + 1 + key.len() {
                return Some(Target { kind: TargetKind::CitationOrLabel, key: key.to_string() });
            }
            index = end;
        } else if rest.starts_with('<')
            && let Some(end) = rest.find('>')
            && end > 1
            && rest[1..end].chars().all(word)
        {
            // Only a well-formed `<label>` is skipped as a unit; a lone `<` (as in `$a < b$`) is
            // ordinary text, so references after it on the same line stay reachable.
            if at > index && at <= index + end {
                return Some(Target { kind: TargetKind::Label, key: rest[1..end].to_string() });
            }
            index += end + 1;
        } else {
            index += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    None
}

fn latex_target(line: &str, at: usize) -> Option<Target> {
    let open = line[..at].rfind('{')?;
    let close = line[at..].find('}')? + at;
    // The cursor must sit inside one argument, not between `\ref{a}` and a later `{...}`.
    if close <= open || line[open..at].contains('}') {
        return None;
    }
    let head = line[..open].trim_end();
    let slash = head.rfind('\\')?;
    let name = &head[slash + 1..];
    let kind = if name.starts_with("cite") {
        TargetKind::Citation
    } else if matches!(name, "ref" | "eqref" | "pageref" | "autoref" | "cref" | "Cref") {
        TargetKind::Label
    } else if matches!(name, "input" | "include" | "subfile") {
        TargetKind::File
    } else {
        return None;
    };
    let segment = &line[open + 1..close];
    let relative = at.saturating_sub(open + 1).min(segment.len());
    let start = segment[..relative].rfind(',').map_or(0, |index| index + 1);
    let end = segment[relative..].find(',').map_or(segment.len(), |index| relative + index);
    let key = segment[start..end].trim();
    if key.is_empty() {
        return None;
    }
    Some(Target { kind, key: key.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_key_under_the_cursor_for_both_formats() {
        let text = "\\cite{smith2020} \\ref{fig:one}";
        let cite = text.find("smith").unwrap() + 2;
        assert_eq!(target(text, cite, FileKind::Tex).map(|target| (target.kind, target.key)), Some((TargetKind::Citation, "smith2020".into())));
        let reference = text.find("fig:").unwrap() + 1;
        assert_eq!(target(text, reference, FileKind::Tex).map(|target| target.key), Some("fig:one".into()));
        assert_eq!(target("See @smith and <fig>.", 6, FileKind::Typst).map(|target| target.key), Some("smith".into()));
        assert_eq!(target("See @smith and <fig>.", 19, FileKind::Typst).map(|target| target.kind), Some(TargetKind::Label));
    }

    #[test]
    fn typst_comparison_signs_do_not_hide_later_references() {
        let lone = "If $a < b$ see @smith.";
        let cursor = lone.find("smith").unwrap() + 1;
        assert_eq!(target(lone, cursor, FileKind::Typst).map(|target| target.key), Some("smith".into()));
        let paired = "If $a < b > c$ see @smith.";
        let cursor = paired.find("smith").unwrap() + 1;
        assert_eq!(target(paired, cursor, FileKind::Typst).map(|target| target.key), Some("smith".into()));
        assert_eq!(target("See @fig:a.b.", 7, FileKind::Typst).map(|target| target.key), Some("fig:a.b".into()));
    }

    #[test]
    fn latex_prose_between_two_commands_is_not_a_target() {
        let text = "\\ref{a} chữ \\ref{b}";
        let prose = text.chars().position(|ch| ch == 'ữ').unwrap();
        assert!(target(text, prose, FileKind::Tex).is_none());
        let second = text.chars().count() - 1;
        assert_eq!(target(text, second, FileKind::Tex).map(|target| target.key), Some("b".into()));
    }
}
