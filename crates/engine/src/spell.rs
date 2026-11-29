//! Optional spell checking through the local `aspell` command.
//!
//! The command is external and optional: no dictionary or source is bundled. Aspell reads the
//! document from a temporary file, so a large document cannot deadlock the pipe.

use std::{
    io::Write,
    process::{Command, Stdio},
};

use serde::Serialize;
use typesetcraft_project::FileKind;

const MAX_BYTES: usize = 1024 * 1024;
const MAX_ISSUES: usize = 200;
const MAX_SUGGESTIONS: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub word: String,
    pub line: u32,
    pub column: u32,
    /// Character offsets in the active buffer, suitable for `editor.replace`.
    pub start: usize,
    pub end: usize,
    pub suggestions: Vec<String>,
}

/// Dictionaries installed for the local aspell command.
pub fn languages() -> Result<Vec<String>, String> {
    let output = Command::new("aspell").arg("dicts").output().map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => "spell check needs the `aspell` command on PATH".into(),
        _ => format!("could not run aspell: {error}"),
    })?;
    if !output.status.success() {
        return Err("aspell could not list its dictionaries".into());
    }
    let mut languages: Vec<String> =
        String::from_utf8_lossy(&output.stdout).lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_string).collect();
    languages.sort();
    languages.dedup();
    Ok(languages)
}

/// The language aspell uses when none is given (`aspell config lang`), if aspell answers.
pub fn default_language() -> Option<String> {
    let output = Command::new("aspell").args(["config", "lang"]).output().ok()?;
    let language = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !language.is_empty()).then_some(language)
}

/// Check a document. `Err` is a user-facing reason when aspell is absent or fails.
pub fn check(text: &str, kind: FileKind, language: Option<&str>) -> Result<Vec<Issue>, String> {
    if text.len() > MAX_BYTES {
        return Err("spell check is limited to documents smaller than 1 MiB".into());
    }
    if let Some(language) = language
        && (language.is_empty() || language.len() > 64 || !language.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-')))
    {
        return Err("invalid aspell language name".into());
    }
    let mut temp = tempfile::NamedTempFile::new().map_err(|error| format!("could not create the spell-check input: {error}"))?;
    temp.write_all(text.as_bytes()).map_err(|error| format!("could not write the spell-check input: {error}"))?;
    let input = temp.reopen().map_err(|error| format!("could not reopen the spell-check input: {error}"))?;
    let mode = if kind == FileKind::Tex { "tex" } else { "none" };
    let mut command = Command::new("aspell");
    command.args(["-a", "--encoding=utf-8", "--mode", mode]);
    if let Some(language) = language {
        command.arg("--lang").arg(language);
    }
    let output = command.stdin(Stdio::from(input)).stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => "spell check needs the `aspell` command on PATH".into(),
        _ => format!("could not run aspell: {error}"),
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("aspell failed: {}", stderr.trim()));
    }
    Ok(parse(&String::from_utf8_lossy(&output.stdout), text))
}

/// Parse the `aspell -a` protocol. Groups are separated by blank lines and follow the non-empty
/// input lines; offsets inside a group are character offsets in that source line.
pub fn parse(output: &str, text: &str) -> Vec<Issue> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    for (index, line) in text.split('\n').enumerate() {
        if !line.trim().is_empty() {
            lines.push((index, start, line));
        }
        start += line.chars().count() + 1;
    }
    let mut issues = Vec::new();
    let mut cursor = 0usize;
    for raw in output.lines().filter(|line| line.starts_with("& ") || line.starts_with("# ")) {
        if issues.len() >= MAX_ISSUES {
            break;
        }
        let Some((word, column, suggestions)) = parse_item(raw) else { continue };
        let Some((line_index, line_number, line_start, source)) = find_line(&lines, &mut cursor, &word, column) else { continue };
        let start_byte = source.char_indices().nth(column).map(|(index, _)| index).unwrap_or(source.len());
        let end_byte =
            source[start_byte..].char_indices().find_map(|(index, ch)| (!word_char(ch)).then_some(start_byte + index)).unwrap_or(source.len());
        let source_word = &source[start_byte..end_byte];
        if source_word.is_empty() {
            continue;
        }
        issues.push(Issue {
            word: source_word.to_string(),
            line: line_number as u32 + 1,
            column: column as u32 + 1,
            start: line_start + column,
            end: line_start + column + source_word.chars().count(),
            suggestions,
        });
        cursor = line_index;
    }
    issues
}

fn find_line<'a>(lines: &'a [(usize, usize, &'a str)], cursor: &mut usize, word: &str, column: usize) -> Option<(usize, usize, usize, &'a str)> {
    for (index, (line_number, line_start, source)) in lines.iter().enumerate().skip(*cursor) {
        let Some(start) = source.char_indices().nth(column).map(|(index, _)| index) else { continue };
        let end = source[start..].char_indices().find_map(|(index, ch)| (!word_char(ch)).then_some(start + index)).unwrap_or(source.len());
        if source.get(start..end) == Some(word) {
            return Some((index, *line_number, *line_start, source));
        }
    }
    None
}

fn parse_item(line: &str) -> Option<(String, usize, Vec<String>)> {
    let rest = line.strip_prefix("& ").or_else(|| line.strip_prefix("# "))?;
    let mut fields = rest.splitn(3, ' ');
    let word = decode(fields.next()?);
    let _count = fields.next()?;
    let tail = fields.next()?;
    let (offset, suggestions) = match tail.split_once(':') {
        Some((offset, suggestions)) => (offset.trim(), suggestions),
        None => (tail.trim(), ""),
    };
    let column: usize = offset.parse().ok()?;
    let suggestions: Vec<String> =
        suggestions.split(',').map(str::trim).filter(|suggestion| !suggestion.is_empty()).take(MAX_SUGGESTIONS).map(decode).collect();
    Some((word, column, suggestions))
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'M' && bytes.get(index + 1) == Some(&b'-') && bytes.get(index + 2).is_some_and(|byte| byte.is_ascii_graphic()) {
            out.push(bytes[index + 2] | 0x80);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn word_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '\'' | '’' | '-' | '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_aspell_groups_and_character_offsets_back_to_the_source() {
        let text = "Hello wrld.\n\\section{Wrld}\nHéllo wrld\n";
        let output = "@(#) test\n*\n& wrld 46 6: weld, world, Wald\n\n& Wrld 43 9: World\n\n& HM-CM-)llo 30 0: Hello, Jello\n& wrld 46 6: world\n\n";
        let issues = parse(output, text);
        assert_eq!(issues.len(), 4);
        assert_eq!(issues[0].word, "wrld");
        assert_eq!((issues[0].line, issues[0].column), (1, 7));
        assert_eq!(issues[0].suggestions, ["weld", "world", "Wald"]);
        assert_eq!((issues[1].line, issues[1].column), (2, 10));
        assert_eq!(issues[1].word, "Wrld");
        assert_eq!((issues[2].line, issues[2].column), (3, 1));
        assert_eq!(issues[2].word, "Héllo");
        assert_eq!(issues[3].word, "wrld");
        assert_eq!(decode("cafM-CM-)"), "café");
        assert_eq!(decode("HM-CM-)llo"), "Héllo");
    }

    #[test]
    fn skipped_regions_do_not_shift_later_issues() {
        let text = "\\begin{verbatim}\nthis is code\n\\end{verbatim}\nWrld after\n";
        let output = "@(#) test\n\n*\n*\n*\n\n\n& Wrld 43 0: World\n*\n\n";
        let issues = parse(output, text);
        assert_eq!(issues.len(), 1);
        assert_eq!((issues[0].line, issues[0].word.as_str()), (4, "Wrld"));
    }

    #[test]
    fn a_clean_document_has_no_issues() {
        assert!(parse("@(#) test\n*\n\n*\n\n", "Hello\nWorld\n").is_empty());
    }
}
