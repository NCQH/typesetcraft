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
    push(&mut cells, row, column, cell_start, end);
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
