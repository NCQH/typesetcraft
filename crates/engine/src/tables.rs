//! `tabular` bodies with the exact byte range of every cell, so a structured edit can replace
//! one cell and leave comments, rules, escaped ampersands and other cells untouched.
//!
//! Only `tabular`/`tabular*`/`tabularx`/`array` are recognised; nested tables are skipped, and
//! anything ambiguous falls back to no cells (the source stays editable as text).

pub struct Cell {
    pub row: usize,
    pub column: usize,
    pub text: String,
    pub start: usize,
    pub end: usize,
}

pub struct Table {
    pub start: usize,
    pub end: usize,
    pub body_start: usize,
    pub cells: Vec<Cell>,
}

impl Table {
    pub fn columns(&self) -> usize {
        self.cells.iter().map(|cell| cell.column).max().map_or(0, |column| column + 1)
    }

    pub fn rows(&self) -> usize {
        self.cells.iter().map(|cell| cell.row).max().map_or(0, |row| row + 1)
    }
}

/// A new empty row with the table's column count, ready to insert after `row`.
pub fn insert_row(text: &str, table: &Table, row: usize) -> Option<String> {
    let (_, end) = row_bounds(text, table, row)?;
    // The new row starts a line; an inline table would be rewritten, so it stays in the source.
    if end != table.body_start && !text[..end].ends_with('\n') {
        return None;
    }
    let cells = vec![""; table.columns()].join(" & ");
    Some(format!("{}{cells} \\\\\n{}", &text[..end], &text[end..]))
}

/// Removes `row`'s line, including its `\\`; the last row may omit it.
pub fn delete_row(text: &str, table: &Table, row: usize) -> Option<String> {
    if table.rows() < 2 {
        return None;
    }
    let (start, mut end) = row_bounds(text, table, row)?;
    if start != table.body_start && !text[..start].ends_with('\n') {
        return None;
    }
    if !text[..end].ends_with('\n') {
        end += text[end..].find('\n')? + 1;
    }
    Some(format!("{}{}", &text[..start], &text[end..]))
}

/// Adds an empty cell after `column` in every row and one `l` to a simple alignment spec.
pub fn insert_column(text: &str, table: &Table, column: usize) -> Option<String> {
    let (spec_start, spec_end) = column_spec(text, table)?;
    let (_, token_end) = token_bounds(&text[spec_start..spec_end], column)?;
    if table.columns() != spec_tokens(&text[spec_start..spec_end])?.len() {
        return None;
    }
    let mut edits = vec![(spec_start + token_end, spec_start + token_end, "l".to_owned())];
    for row in 0..table.rows() {
        let cell = table.cells.iter().find(|cell| cell.row == row && cell.column == column)?;
        edits.push((cell.end, cell.end, " & ".to_owned()));
    }
    apply_edits(text, edits)
}

/// Removes `column` from every row and from a simple alignment spec.
pub fn delete_column(text: &str, table: &Table, column: usize) -> Option<String> {
    if table.columns() < 2 {
        return None;
    }
    let (spec_start, spec_end) = column_spec(text, table)?;
    let tokens = spec_tokens(&text[spec_start..spec_end])?;
    if table.columns() != tokens.len() || column >= tokens.len() {
        return None;
    }
    let (token_start, token_end) = token_bounds(&text[spec_start..spec_end], column)?;
    let mut edits = vec![(spec_start + token_start, spec_start + token_end, String::new())];
    for row in 0..table.rows() {
        let cell = table.cells.iter().find(|cell| cell.row == row && cell.column == column)?;
        match table.cells.iter().find(|next| next.row == row && next.column == column + 1) {
            // The separator before the next cell goes with the removed cell.
            Some(next) => edits.push((cell.start, next.start, String::new())),
            None => {
                let previous = table.cells.iter().find(|next| next.row == row && next.column + 1 == column)?;
                edits.push((previous.end, cell.end, String::new()));
            }
        }
    }
    apply_edits(text, edits)
}

/// The bytes of a `{…}` group whose body is a simple alignment spec (`ll`, `Xc`, `l l`).
/// Anything with rules, `@`, `>`, `p{…}`, `*{…}` or other structure is left to the source.
fn column_spec(text: &str, table: &Table) -> Option<(usize, usize)> {
    let mut index = table.start;
    index += "\\begin{".len();
    let name_end = text[index..].find('}')? + index;
    let name = &text[index..name_end];
    index = name_end + 1;
    if matches!(name, "tabular*" | "tabularx") {
        index = after_group(text, index)?;
    }
    index = skip_spaces(text, index)?;
    if text[index..].starts_with('[') {
        index += text[index..].find(']')? + 1;
        index = skip_spaces(text, index)?;
    }
    if !text[index..].starts_with('{') {
        return None;
    }
    let close = matching_brace(text, index)?;
    (close < table.body_start).then_some((index + 1, close))
}

fn after_group(text: &str, mut index: usize) -> Option<usize> {
    index = skip_spaces(text, index)?;
    if !text[index..].starts_with('{') {
        return None;
    }
    matching_brace(text, index).map(|close| close + 1)
}

fn skip_spaces(text: &str, mut index: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    while matches!(bytes.get(index), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        index += 1;
    }
    (index <= text.len()).then_some(index)
}

fn matching_brace(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (offset, byte) in text.as_bytes()[open..].iter().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + offset);
                }
            }
            _ => {}
        }
    }
    None
}

fn spec_tokens(spec: &str) -> Option<Vec<char>> {
    let tokens: Vec<char> = spec.chars().filter(|ch| !ch.is_whitespace()).collect();
    tokens.iter().all(char::is_ascii_alphabetic).then_some(tokens)
}

/// The byte range of the `index`th non-space character in `spec`.
fn token_bounds(spec: &str, index: usize) -> Option<(usize, usize)> {
    spec.char_indices().filter(|(_, ch)| !ch.is_whitespace()).nth(index).map(|(start, ch)| (start, start + ch.len_utf8()))
}

/// Applies disjoint `(start, end, replacement)` edits, refusing overlaps and invalid ranges.
fn apply_edits(text: &str, mut edits: Vec<(usize, usize, String)>) -> Option<String> {
    edits.sort_by_key(|(start, end, _)| (*start, *end));
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for (start, end, replacement) in edits {
        if start < cursor || end < start || end > text.len() || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            return None;
        }
        out.push_str(&text[cursor..start]);
        out.push_str(&replacement);
        cursor = end;
    }
    out.push_str(&text[cursor..]);
    Some(out)
}

/// The line holding `row`: from the start of its first cell's line through its terminator
/// (`\\` with optional spacing and the newline), or through the last cell when it has none.
fn row_bounds(text: &str, table: &Table, row: usize) -> Option<(usize, usize)> {
    let first = table.cells.iter().filter(|cell| cell.row == row).min_by_key(|cell| cell.column)?;
    let last = table.cells.iter().filter(|cell| cell.row == row).max_by_key(|cell| cell.column)?;
    let start = text[..first.start].rfind('\n').map_or(table.body_start, |newline| newline + 1);
    let bytes = text.as_bytes();
    let mut index = last.end;
    while matches!(bytes.get(index), Some(b' ' | b'\t')) {
        index += 1;
    }
    if text[index..].starts_with("\\\\") {
        index += 2;
        while matches!(bytes.get(index), Some(b' ' | b'\t')) {
            index += 1;
        }
        if bytes.get(index) == Some(&b'[')
            && let Some(close) = text[index..].find(']')
        {
            index += close + 1;
        }
        while matches!(bytes.get(index), Some(b' ' | b'\t')) {
            index += 1;
        }
        if bytes.get(index) == Some(&b'\n') {
            index += 1;
        }
    } else if bytes.get(index) == Some(&b'\n') {
        index += 1;
    }
    Some((start, index.max(last.end)))
}

const ENVIRONMENTS: [&str; 4] = ["tabular", "tabular*", "tabularx", "array"];

pub fn scan(text: &str) -> Vec<Table> {
    let mut tables = Vec::new();
    let mut cursor = 0;
    while let Some(begin) = text[cursor..].find("\\begin{") {
        let begin = cursor + begin;
        let Some(name) = environment(&text[begin + 7..]) else { break };
        if !ENVIRONMENTS.contains(&name.as_str()) {
            cursor = begin + 7;
            continue;
        }
        let body_start = match text[begin..].find('\n') {
            Some(newline) => begin + newline + 1,
            None => break,
        };
        let end_tag = format!("\\end{{{name}}}");
        let Some(body_end) = text[body_start..].find(&end_tag).map(|index| body_start + index) else { break };
        if text[body_start..body_end].contains("\\begin{") {
            // Nested environments are not rewritten by the cell editor.
            cursor = body_end + end_tag.len();
            continue;
        }
        let cells = cells(text, body_start, body_end);
        if !cells.is_empty() {
            tables.push(Table { start: begin, end: body_end + end_tag.len(), body_start, cells });
        }
        cursor = body_end + end_tag.len();
    }
    tables
}

fn environment(rest: &str) -> Option<String> {
    let end = rest.find('}')?;
    Some(rest[..end].to_owned())
}

/// Rows split at an unescaped `\\`, cells at an unescaped `&`, both outside braces.
fn cells(text: &str, start: usize, end: usize) -> Vec<Cell> {
    let mut cells = Vec::new();
    let (mut row, mut column) = (0usize, 0usize);
    let mut cell_start = start;
    let mut depth = 0i32;
    let mut escaped = false;
    let mut math = false;
    let bytes = text.as_bytes();
    let push = |cells: &mut Vec<Cell>, row: usize, column: usize, from: usize, to: usize| {
        // Rules sit on their own lines inside the body but not between cells: strip any that
        // start this cell rather than dropping the cell text after them.
        let mut from = from;
        let mut stripped_rule = false;
        loop {
            let raw = &text[from..to];
            let trimmed = raw.trim_start();
            let Some(rule) = rule_prefix(trimmed) else { break };
            from += raw.len() - trimmed.len() + rule;
            stripped_rule = true;
        }
        let raw = &text[from..to];
        let leading = raw.len() - raw.trim_start().len();
        let trailing = raw.trim_end().len();
        if trailing <= leading {
            // A rules-only row is not a cell; a genuinely empty cell stays editable.
            if stripped_rule {
                return;
            }
            cells.push(Cell { row, column, text: String::new(), start: from, end: from });
            return;
        }
        cells.push(Cell { row, column, text: raw[leading..trailing].to_owned(), start: from + leading, end: from + trailing });
    };
    let mut index = start;
    while index < end {
        let byte = bytes[index];
        if escaped {
            escaped = false;
            index += 1;
            continue;
        }
        match byte {
            b'\\' => {
                // A row break is two backslashes; a lone backslash escapes the next byte.
                if bytes.get(index + 1) == Some(&b'\\') && depth == 0 {
                    push(&mut cells, row, column, cell_start, index);
                    row += 1;
                    column = 0;
                    index += 2;
                    // Skip an optional `[2pt]` row spacing.
                    if bytes.get(index) == Some(&b'[')
                        && let Some(close) = text[index..].find(']')
                    {
                        index += close + 1;
                    }
                    cell_start = index;
                    continue;
                }
                escaped = true;
            }
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b'$' => math = !math,
            b'&' if depth == 0 && !math => {
                push(&mut cells, row, column, cell_start, index);
                column += 1;
                cell_start = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    // Text after the last row break and before `\end{tabular}` is not a cell; an empty segment
    // after an `&`, on the other hand, is a deliberately empty cell.
    if !(row > 0 && column == 0 && text[cell_start..end].trim().is_empty()) {
        push(&mut cells, row, column, cell_start, end);
    }
    // Rules-only pseudo-cells (`\hline`, `\toprule`) are not columns.
    cells.retain(|cell| !is_rule(&cell.text));
    cells
}

fn is_rule(text: &str) -> bool {
    rule_prefix(text.trim()).is_some()
}

/// Length of a leading rule command, including `\cline{...}`'s argument.
fn rule_prefix(text: &str) -> Option<usize> {
    for rule in ["\\hline", "\\toprule", "\\midrule", "\\bottomrule"] {
        if text.starts_with(rule) {
            return Some(rule.len());
        }
    }
    let rest = text.strip_prefix("\\cline")?;
    let open = rest.find('{')?;
    let close = rest.find('}')?;
    (open < close).then_some("\\cline".len() + close + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_keep_exact_ranges_and_escaped_ampersands() {
        let text = "\\begin{tabular}{ll}\n\\toprule\nName & A \\& B \\\\\n50\\% & $x & y$ \\\\\n\\bottomrule\n\\end{tabular}\n";
        let tables = scan(text);
        assert_eq!(tables.len(), 1);
        let cells = &tables[0].cells;
        assert_eq!(cells.len(), 4, "{cells:?}", cells = cells.iter().map(|cell| &cell.text).collect::<Vec<_>>());
        assert_eq!((cells[0].row, cells[0].column), (0, 0));
        assert_eq!(cells[1].text, "A \\& B");
        assert_eq!(&text[cells[1].start..cells[1].end], "A \\& B");
        assert_eq!(cells[3].text, "$x & y$");
        assert_eq!(&text[cells[3].start..cells[3].end], "$x & y$");
    }

    #[test]
    fn nested_tables_are_not_rewritten() {
        let text = "\\begin{tabular}{l}\n\\begin{tabular}{l}x\\end{tabular}\n\\end{tabular}\n";
        assert!(scan(text).is_empty());
    }
}
