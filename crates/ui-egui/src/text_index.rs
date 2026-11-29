//! What the editor asks about its text every frame (length, longest line, the cursor's line and
//! column, a char offset as a byte offset), answered from a line index built once per edit.
//!
//! Each of those questions used to scan the whole buffer; on 5,000 lines that was most of an
//! idle frame. The index keeps its own copy of the text to notice a change, which costs a
//! comparison per frame; an edit re-reads only the lines it touched and shifts the rest.

/// How many leading bytes `a` and `b` share. Compares 64-byte blocks first, then bytes inside
/// the first block that differs.
pub(crate) fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let blocks = a.chunks(64).zip(b.chunks(64)).take_while(|(x, y)| x == y).count() * 64;
    let blocks = blocks.min(a.len()).min(b.len());
    blocks + a[blocks..].iter().zip(&b[blocks..]).take_while(|(x, y)| x == y).count()
}

/// How many trailing bytes `a` and `b` share, at most `limit`, block by block like
/// [`common_prefix`].
pub(crate) fn common_suffix(a: &[u8], b: &[u8], limit: usize) -> usize {
    let (a, b) = (&a[a.len() - limit.min(a.len())..], &b[b.len() - limit.min(b.len())..]);
    let blocks = a.rchunks(64).zip(b.rchunks(64)).take_while(|(x, y)| x == y).count() * 64;
    let blocks = blocks.min(a.len()).min(b.len());
    blocks + a[..a.len() - blocks].iter().rev().zip(b[..b.len() - blocks].iter().rev()).take_while(|(x, y)| x == y).count()
}

/// Line starts and totals for one text.
#[derive(Default)]
pub(crate) struct TextIndex {
    text: String,
    built: bool,
    chars: usize,
    longest: usize,
    /// `(byte, char)` offset of each line's first character.
    lines: Vec<(usize, usize)>,
}

impl TextIndex {
    /// Rebuilds the index when `text` differs from the one it was built for.
    pub(crate) fn update(&mut self, text: &str) -> &Self {
        if self.built && self.text == text {
            return self;
        }
        if self.built {
            self.patch(text);
        } else {
            self.rebuild(text);
        }
        self
    }

    fn rebuild(&mut self, text: &str) {
        self.text.clear();
        self.text.push_str(text);
        self.lines.clear();
        self.lines.push((0, 0));
        let (mut chars, mut longest, mut line_start) = (0, 0, 0);
        for (byte, ch) in text.char_indices() {
            chars += 1;
            if ch == '\n' {
                longest = longest.max(chars - 1 - line_start);
                line_start = chars;
                self.lines.push((byte + 1, chars));
            }
        }
        self.chars = chars;
        self.longest = longest.max(chars - line_start);
        self.built = true;
    }

    /// Updates the index after an edit: lines before the change are kept, the changed span is
    /// read again, and the lines after it are shifted.
    fn patch(&mut self, text: &str) {
        let (old, new) = (self.text.as_bytes(), text.as_bytes());
        let mut prefix = common_prefix(old, new);
        while !text.is_char_boundary(prefix) {
            prefix -= 1;
        }
        let room = old.len().min(new.len()) - prefix;
        let mut suffix = common_suffix(old, new, room);
        while !text.is_char_boundary(new.len() - suffix) {
            suffix -= 1;
        }
        let (old_end, new_end) = (old.len() - suffix, new.len() - suffix);
        let char_delta = text[prefix..new_end].chars().count() as isize - self.text[prefix..old_end].chars().count() as isize;
        let byte_delta = new.len() as isize - old.len() as isize;
        // Lines starting at or before the change keep their place; the change's own line is
        // re-read from its start, and old lines whose newline lies after the change are shifted.
        let first = self.lines.partition_point(|(byte, _)| *byte <= prefix).saturating_sub(1);
        let kept = self.lines.partition_point(|(byte, _)| *byte <= old_end);
        let (mut byte, mut chars) = self.lines[first];
        let mut fresh = Vec::new();
        for ch in text[byte..new_end].chars() {
            byte += ch.len_utf8();
            chars += 1;
            if ch == '\n' {
                fresh.push((byte, chars));
            }
        }
        let shifted: Vec<(usize, usize)> = self.lines[kept..]
            .iter()
            .map(|(byte, chars)| ((*byte as isize + byte_delta) as usize, (*chars as isize + char_delta) as usize))
            .collect();
        self.lines.truncate(first + 1);
        self.lines.extend(fresh);
        self.lines.extend(shifted);
        self.chars = (self.chars as isize + char_delta) as usize;
        self.longest = self
            .lines
            .windows(2)
            .map(|pair| pair[1].1 - pair[0].1 - 1)
            .chain(self.lines.last().map(|(_, start)| self.chars - start))
            .max()
            .unwrap_or(0);
        self.text.replace_range(prefix..old_end, &text[prefix..new_end]);
    }

    /// How many lines the text has; a final `\n` starts an empty last line.
    pub(crate) fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// The bytes of line `line`, without its `\n`.
    pub(crate) fn line_bytes(&self, line: usize) -> std::ops::Range<usize> {
        let start = self.lines[line].0;
        let end = self.lines.get(line + 1).map_or(self.text.len(), |(next, _)| next - 1);
        start..end
    }

    /// The line holding byte offset `byte`.
    pub(crate) fn line_of_byte(&self, byte: usize) -> usize {
        self.lines.partition_point(|(start, _)| *start <= byte).saturating_sub(1)
    }

    /// The char offset of byte offset `byte` (which must be a char boundary).
    pub(crate) fn byte_to_char(&self, byte: usize) -> usize {
        let (start, chars) = self.lines[self.line_of_byte(byte)];
        chars + self.text[start..byte.min(self.text.len())].chars().count()
    }

    pub(crate) fn char_count(&self) -> usize {
        self.chars
    }

    /// The length in chars of the longest line.
    pub(crate) fn longest_line(&self) -> usize {
        self.longest
    }

    /// The line holding char offset `index`, as an index into `lines`.
    fn line_of(&self, index: usize) -> usize {
        self.lines.partition_point(|(_, start)| *start <= index).saturating_sub(1)
    }

    /// 1-based line and column of char offset `index`.
    pub(crate) fn line_col(&self, index: usize) -> (u32, u32) {
        let index = index.min(self.chars);
        let line = self.line_of(index);
        ((line + 1) as u32, (index - self.lines[line].1 + 1) as u32)
    }

    /// The byte offset of char offset `index` (the text's length past the end).
    pub(crate) fn char_to_byte(&self, index: usize) -> usize {
        if index >= self.chars {
            return self.text.len();
        }
        let (byte, start) = self.lines[self.line_of(index)];
        self.text[byte..].char_indices().nth(index - start).map_or(self.text.len(), |(offset, _)| byte + offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_like_a_full_scan() {
        let text = "Đặt $x$\n\nmột dòng dài hơn\nend";
        let mut index = TextIndex::default();
        let index = index.update(text);
        assert_eq!(index.char_count(), text.chars().count());
        assert_eq!(index.longest_line(), "một dòng dài hơn".chars().count());
        for char_index in 0..=text.chars().count() + 2 {
            let before: String = text.chars().take(char_index).collect();
            let line = before.matches('\n').count() as u32 + 1;
            let column = before.rsplit('\n').next().unwrap().chars().count() as u32 + 1;
            assert_eq!(index.line_col(char_index), (line, column), "at {char_index}");
            assert_eq!(index.char_to_byte(char_index), text.char_indices().nth(char_index).map_or(text.len(), |(byte, _)| byte));
        }
    }

    #[test]
    fn an_edit_patches_the_index_like_a_rebuild() {
        let pieces = ["\n", "ạ", "x", "\n\n", "đặt\n", "  "];
        let mut text = "Đặt $x$\n\nmột dòng\nend".to_owned();
        let mut index = TextIndex::default();
        index.update(&text);
        let mut rng = 0x2545_f491_u64;
        let mut next = |bound: usize| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng % bound.max(1) as u64) as usize
        };
        for round in 0..500 {
            let boundaries: Vec<usize> = (0..=text.len()).filter(|at| text.is_char_boundary(*at)).collect();
            let at = boundaries[next(boundaries.len())];
            if next(3) == 0 && at < text.len() {
                let end = boundaries.iter().copied().filter(|end| *end > at).nth(next(5)).unwrap_or(text.len());
                text.replace_range(at..end, "");
            } else {
                text.insert_str(at, pieces[next(pieces.len())]);
            }
            let mut fresh = TextIndex::default();
            fresh.update(&text);
            index.update(&text);
            assert_eq!(index.lines, fresh.lines, "round {round}: {text:?}");
            assert_eq!((index.chars, index.longest), (fresh.chars, fresh.longest), "round {round}");
            assert_eq!(index.text, text);
        }
    }

    #[test]
    fn common_prefix_and_suffix_match_a_byte_walk() {
        let base: Vec<u8> = (0..300u32).map(|i| (i % 7) as u8).collect();
        for cut in [0, 1, 63, 64, 65, 128, 200, 299] {
            let mut other = base.clone();
            other[cut] = 9;
            let walk = |a: &[u8], b: &[u8]| a.iter().zip(b).take_while(|(x, y)| x == y).count();
            assert_eq!(common_prefix(&base, &other), walk(&base, &other));
            assert_eq!(common_prefix(&base, &base[..cut]), cut);
            let rev = |v: &[u8]| v.iter().rev().copied().collect::<Vec<u8>>();
            assert_eq!(common_suffix(&base, &other, base.len()), walk(&rev(&base), &rev(&other)));
            assert_eq!(common_suffix(&base, &base[cut..], base.len() - cut), base.len() - cut);
            assert_eq!(common_suffix(&base, &base, cut), cut);
        }
    }

    #[test]
    fn rebuilds_only_when_the_text_changes() {
        let mut index = TextIndex::default();
        assert_eq!(index.update("").line_col(0), (1, 1));
        assert_eq!(index.update("ab\nc").line_col(4), (2, 2));
        assert_eq!(index.update("ab\nc").longest_line(), 2);
        assert_eq!(index.update("abc\n").longest_line(), 3);
    }
}
