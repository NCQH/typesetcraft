//! Presenter notes for the frame around a source line, used with SyncTeX page mapping.

/// `\note{...}` texts in the `frame` that contains `line` (1-based); empty outside a frame.
pub fn notes_in_frame(text: &str, line: u32) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return Vec::new();
    }
    let index = usize::try_from(line.saturating_sub(1)).unwrap_or(0).min(lines.len() - 1);
    let Some(begin) = (0..=index).rev().find(|at| lines[*at].contains("\\begin{frame}")) else { return Vec::new() };
    let Some(end) = (index..lines.len()).find(|at| lines[*at].contains("\\end{frame}")) else { return Vec::new() };
    extract_notes(&lines[begin..=end].join("\n"))
}

fn extract_notes(text: &str) -> Vec<String> {
    let mut notes = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("\\note") {
        rest = &rest[at + "\\note".len()..];
        let after = rest.trim_start();
        let after = match after.strip_prefix('[') {
            Some(options) => match options.find(']') {
                Some(close) => &options[close + 1..],
                None => break,
            },
            None => after,
        };
        let Some(argument) = after.trim_start().strip_prefix('{') else { continue };
        let mut depth = 1usize;
        let mut end = None;
        for (index, ch) in argument.char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(index);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else { break };
        let note = argument[..end].trim();
        if !note.is_empty() {
            notes.push(note.to_owned());
        }
        rest = &argument[end + 1..];
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_read_from_the_enclosing_frame_only() {
        let text = "\\begin{frame}{Title}\nSlide text\n\\note{First note}\n\\note[item]{Second {nested} note}\n\\end{frame}\n\\begin{frame}\nOther\n\\note{Elsewhere}\n\\end{frame}\n";
        let notes = notes_in_frame(text, 3);
        assert_eq!(notes, vec!["First note".to_owned(), "Second {nested} note".to_owned()]);
        assert_eq!(notes_in_frame(text, 1).len(), 2);
        assert!(notes_in_frame("plain text", 1).is_empty());
    }
}
