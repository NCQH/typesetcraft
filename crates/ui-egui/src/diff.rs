//! A small line diff for the History view: what a snapshot changed against the one before it.
//!
//! The common prefix and suffix are matched first; the middle uses a longest-common-subsequence
//! table, bounded so a huge rewrite becomes "all removed, all added" instead of a large table.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub change: Change,
    pub text: String,
    /// The line number in the newer text, for lines that exist there.
    pub number: Option<usize>,
}

/// Cells of the middle table above which the diff stops looking for matches.
const MAX_CELLS: usize = 4_000_000;

pub(crate) fn lines(old: &str, new: &str) -> Vec<Line> {
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..].iter().rev().zip(new[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (old_mid, new_mid) = (&old[prefix..old.len() - suffix], &new[prefix..new.len() - suffix]);

    let mut out = Vec::with_capacity(old.len().max(new.len()));
    let mut number = 0;
    let mut push = |out: &mut Vec<Line>, change: Change, text: &str| {
        let shown = if change == Change::Removed {
            None
        } else {
            number += 1;
            Some(number)
        };
        out.push(Line { change, text: text.to_owned(), number: shown });
    };
    for line in &new[..prefix] {
        push(&mut out, Change::Same, line);
    }
    for (change, text) in middle(old_mid, new_mid) {
        push(&mut out, change, text);
    }
    for line in &new[new.len() - suffix..] {
        push(&mut out, Change::Same, line);
    }
    out
}

fn middle<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(Change, &'a str)> {
    let (n, m) = (old.len(), new.len());
    if n == 0 || m == 0 || (n + 1) * (m + 1) > MAX_CELLS {
        return old.iter().map(|line| (Change::Removed, *line)).chain(new.iter().map(|line| (Change::Added, *line))).collect();
    }
    // table[i][j]: LCS length of old[i..] and new[j..].
    let width = m + 1;
    let mut table = vec![0_u32; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i * width + j] =
                if old[i] == new[j] { table[(i + 1) * width + j + 1] + 1 } else { table[(i + 1) * width + j].max(table[i * width + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n && j < m {
        if old[i] == new[j] {
            out.push((Change::Same, new[j]));
            i += 1;
            j += 1;
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            out.push((Change::Removed, old[i]));
            i += 1;
        } else {
            out.push((Change::Added, new[j]));
            j += 1;
        }
    }
    out.extend(old[i..].iter().map(|line| (Change::Removed, *line)));
    out.extend(new[j..].iter().map(|line| (Change::Added, *line)));
    out
}

/// How many lines a diff adds and removes.
pub(crate) fn counts(lines: &[Line]) -> (usize, usize) {
    lines.iter().fold((0, 0), |(added, removed), line| match line.change {
        Change::Added => (added + 1, removed),
        Change::Removed => (added, removed + 1),
        Change::Same => (added, removed),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(lines: &[Line]) -> Vec<(Change, &str)> {
        lines.iter().map(|line| (line.change, line.text.as_str())).collect()
    }

    #[test]
    fn marks_only_the_changed_lines() {
        let diff = lines("a\nb\nc\nd", "a\nB\nc\nd\ne");
        assert_eq!(
            shape(&diff),
            [(Change::Same, "a"), (Change::Removed, "b"), (Change::Added, "B"), (Change::Same, "c"), (Change::Same, "d"), (Change::Added, "e")]
        );
        assert_eq!(counts(&diff), (2, 1));
        // Numbers follow the newer text; removed lines have none.
        assert_eq!(diff.iter().map(|line| line.number).collect::<Vec<_>>(), [Some(1), None, Some(2), Some(3), Some(4), Some(5)]);
    }

    #[test]
    fn handles_empty_sides_and_identical_text() {
        assert_eq!(counts(&lines("", "x\ny")), (2, 0));
        assert_eq!(counts(&lines("x\ny", "")), (0, 2));
        assert_eq!(counts(&lines("same\ntext", "same\ntext")), (0, 0));
    }

    #[test]
    fn keeps_moved_context_in_order() {
        let diff = lines("1\n2\n3\n4", "1\n3\n2\n4");
        assert_eq!(counts(&diff), (1, 1));
        assert_eq!(diff.first().map(|line| line.text.as_str()), Some("1"));
        assert_eq!(diff.last().map(|line| line.text.as_str()), Some("4"));
    }
}
