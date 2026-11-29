//! Visual mode (UI-PLAN phase V): one LaTeX or Typst source line drawn formatted, as Overleaf's
//! Visual editor draws the lines the caret is not on. Headings grow, `\textbf` is bold, `\item` a
//! bullet, references read as their key; the markup itself is not shown.
//!
//! Every character shown keeps the byte of the source it stands for (`VisualLine::map`), so a
//! click, a vertical move, a selection or a screen reader lands in the source. Nothing here edits:
//! the editor shows the caret's own line as source and edits that.

use std::ops::Range;

use egui::{
    Color32, FontFamily, FontId, Stroke,
    text::{LayoutJob, TextFormat},
};

use crate::highlight::Palette;

/// Fonts and colours of a formatted line.
pub(crate) struct Look<'a> {
    /// Body text size; headings scale from it.
    pub size: f32,
    pub palette: &'a Palette,
    /// References, labels and citations.
    pub accent: Color32,
    /// The soft fill behind a chip: a reference, a label, an included file.
    pub chip: Color32,
}

/// A formatted line and, for each character it shows, the source byte it stands for; one more
/// entry at the end holds the line's length.
pub(crate) struct VisualLine {
    pub job: LayoutJob,
    pub map: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq)]
struct Style {
    scale: f32,
    bold: bool,
    italic: bool,
    mono: bool,
    underline: bool,
    color: Option<Color32>,
    /// Drawn on a chip fill.
    chip: Chip,
}

/// The fill behind a chip: none, neutral (a label, a figure name), or a tint of the accent (a
/// reference, an included file), so a chip never looks like the text selection.
#[derive(Clone, Copy, PartialEq)]
enum Chip {
    None,
    Neutral,
    Accent,
}

const PLAIN: Style = Style { scale: 1.0, bold: false, italic: false, mono: false, underline: false, color: None, chip: Chip::None };

/// Builds the job a run at a time, merging characters of one style.
struct Builder<'a> {
    look: &'a Look<'a>,
    job: LayoutJob,
    map: Vec<usize>,
    run: String,
    style: Style,
}

impl<'a> Builder<'a> {
    fn new(look: &'a Look<'a>) -> Self {
        Self { look, job: LayoutJob::default(), map: Vec::new(), run: String::new(), style: PLAIN }
    }

    fn format(&self, style: Style) -> TextFormat {
        let family = if style.mono {
            FontFamily::Monospace
        } else if style.bold {
            crate::fonts::semibold_family()
        } else {
            FontFamily::Proportional
        };
        let palette = self.look.palette;
        TextFormat {
            font_id: FontId::new(self.look.size * style.scale, family),
            color: style.color.unwrap_or(palette.text),
            italics: style.italic,
            underline: if style.underline { Stroke::new(1.0, style.color.unwrap_or(palette.text)) } else { Stroke::NONE },
            background: match style.chip {
                Chip::None => Color32::TRANSPARENT,
                Chip::Neutral => self.look.chip,
                Chip::Accent => self.look.accent.gamma_multiply(0.16),
            },
            ..Default::default()
        }
    }

    fn flush(&mut self) {
        if !self.run.is_empty() {
            let format = self.format(self.style);
            self.job.append(&std::mem::take(&mut self.run), 0.0, format);
        }
    }

    /// Shows `ch` in `style`, standing for the source byte `at`.
    fn push(&mut self, ch: char, at: usize, style: Style) {
        if style != self.style {
            self.flush();
            self.style = style;
        }
        self.run.push(ch);
        self.map.push(at);
    }

    /// Shows `text`, every character standing for the same source byte `at` (a bullet for
    /// `\item`, a bracket around a key).
    fn push_str(&mut self, text: &str, at: usize, style: Style) {
        for ch in text.chars() {
            self.push(ch, at, style);
        }
    }

    /// Shows `source[from..to]` as written, each character standing for its own byte.
    fn push_source(&mut self, source: &str, from: usize, to: usize, style: Style) {
        for (offset, ch) in source[from..to].char_indices() {
            self.push(ch, from + offset, style);
        }
    }

    fn finish(mut self, end: usize) -> VisualLine {
        self.flush();
        if self.job.sections.is_empty() {
            // An empty line still has the body's height.
            let format = self.format(PLAIN);
            self.job.append("", 0.0, format);
        }
        self.map.push(end);
        VisualLine { job: self.job, map: self.map }
    }
}

/// A command's name after the backslash at `at`, and where its name ends.
fn command_at(line: &str, at: usize) -> (&str, usize) {
    let rest = &line[at + 1..];
    let letters = rest.char_indices().find(|(_, ch)| !ch.is_ascii_alphabetic()).map_or(rest.len(), |(index, _)| index);
    let mut end = at + 1 + letters;
    if letters == 0 {
        end += rest.chars().next().map_or(0, char::len_utf8);
    } else if line[end..].starts_with('*') {
        end += 1;
    }
    (&line[at + 1..end], end)
}

/// The text of the brace group opening at `open` (no nesting) and the byte after its `}`.
fn simple_group(line: &str, open: usize) -> Option<(usize, usize)> {
    if !line[open..].starts_with('{') {
        return None;
    }
    let close = line[open + 1..].find('}')? + open + 1;
    Some((open + 1, close))
}

/// The style a formatting command gives its argument; `None` for any other command.
fn command_style(name: &str, base: Style, accent: Color32) -> Option<Style> {
    let heading = |scale| Style { scale, bold: true, ..base };
    Some(match name.trim_end_matches('*') {
        "part" | "chapter" => heading(1.7),
        "title" => heading(1.7),
        "section" => heading(1.45),
        "subsection" => heading(1.25),
        "subsubsection" => heading(1.1),
        "paragraph" | "subparagraph" => heading(1.0),
        "textbf" | "bfseries" => Style { bold: true, ..base },
        "textit" | "emph" | "textsl" | "itshape" => Style { italic: true, ..base },
        "texttt" => Style { mono: true, ..base },
        "url" => Style { mono: true, underline: true, color: Some(accent), ..base },
        "underline" => Style { underline: true, ..base },
        "author" | "date" | "footnote" | "textrm" | "textsf" | "mbox" | "text" => base,
        _ => return None,
    })
}

/// A LaTeX line, formatted. `info` places it in a list; `doc` gives `\maketitle` its title.
pub(crate) fn latex_line(line: &str, look: &Look, info: &LineInfo, doc: &Scan) -> VisualLine {
    let mut out = Builder::new(look);
    if info.verbatim {
        out.push_source(line, 0, line.len(), Style { mono: true, ..PLAIN });
        return out.finish(line.len());
    }
    if info.depth > 0 {
        // Inside a list the source's own indentation is not shown; the depth sets it: two em
        // spaces a level, and a line that continues an item lines up with the item's text.
        let lead = line.len() - line.trim_start().len();
        let item = line.trim_start().starts_with("\\item");
        let levels = usize::from(info.depth - 1) * 2 + usize::from(!item) * 2;
        out.push_str(&"\u{2003}".repeat(levels), 0, PLAIN);
        return latex_rest(line, lead, out, look, info, doc);
    }
    latex_rest(line, 0, out, look, info, doc)
}

/// The marker of an item at `depth`: bullets change shape by level; numbered lists count in
/// digits, then letters, then roman numerals.
fn item_marker(info: &LineInfo) -> String {
    if !info.ordered {
        return ["• ", "◦ ", "▪ "][usize::from(info.depth.max(1) - 1) % 3].to_owned();
    }
    let n = info.number.max(1);
    match (info.depth.max(1) - 1) % 3 {
        0 => format!("{n}. "),
        1 => format!("{}. ", char::from(b'a' + ((n - 1) % 26) as u8)),
        _ => format!("{}. ", roman(n)),
    }
}

fn roman(mut n: u32) -> String {
    let mut out = String::new();
    for (value, digits) in [(10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
        while n >= value {
            out.push_str(digits);
            n -= value;
        }
    }
    out
}

fn latex_rest<'a>(line: &str, start: usize, mut out: Builder<'a>, look: &'a Look<'a>, info: &LineInfo, doc: &Scan) -> VisualLine {
    let palette = look.palette;
    // The styles of the open groups: (brace depth that closes it, style inside).
    let mut stack: Vec<(usize, Style)> = Vec::new();
    let mut depth = 0usize;
    let style = |stack: &[(usize, Style)]| stack.last().map_or(PLAIN, |(_, style)| *style);
    let mut at = start;
    while at < line.len() {
        let rest = &line[at..];
        let ch = rest.chars().next().unwrap_or(' ');
        let current = style(&stack);
        match ch {
            '%' => {
                // A comment: the rest of the line, quiet.
                out.push_source(line, at, line.len(), Style { color: Some(palette.comment), ..current });
                break;
            }
            '{' => {
                depth += 1;
                at += 1;
            }
            '}' => {
                if stack.last().is_some_and(|(close, _)| *close == depth) {
                    stack.pop();
                }
                depth = depth.saturating_sub(1);
                at += 1;
            }
            '~' => {
                out.push(' ', at, current);
                at += 1;
            }
            '$' => {
                // Inline math: its content, italic in the math colour, without the dollars.
                let close = line[at + 1..].find('$').map(|offset| at + 1 + offset);
                match close {
                    Some(close) if close > at + 1 => {
                        let math = Style { italic: true, color: Some(palette.math), ..current };
                        for (offset, ch) in line[at + 1..close].char_indices() {
                            out.push(ch, at + 1 + offset, math);
                        }
                        at = close + 1;
                    }
                    _ => {
                        out.push('$', at, current);
                        at += 1;
                    }
                }
            }
            '\\' => {
                let (name, end) = command_at(line, at);
                match name {
                    "verb" | "verb*" => {
                        // `\verb|…|`: the text between the delimiters, as written, in mono.
                        let Some(delimiter) = line[end..].chars().next() else {
                            out.push_source(line, at, end, Style { color: Some(palette.command), ..current });
                            break;
                        };
                        let body = end + delimiter.len_utf8();
                        let close = line[body..].find(delimiter).map_or(line.len(), |offset| body + offset);
                        out.push_source(line, body, close, Style { mono: true, ..current });
                        at = (close + delimiter.len_utf8()).min(line.len());
                    }
                    "href" => {
                        // `\href{url}{label}`: the label, as a link; the address is not shown.
                        match balanced_group(line, end).and_then(|(_, after)| simple_group(line, after).map(|group| (after, group))) {
                            Some((_, (from, to))) => {
                                out.push_source(line, from, to, Style { color: Some(look.accent), underline: true, ..current });
                                at = to + 1;
                            }
                            None => {
                                out.push_source(line, at, end, Style { color: Some(palette.command), ..current });
                                at = end;
                            }
                        }
                    }
                    "%" | "&" | "_" | "#" | "$" | "{" | "}" => {
                        out.push_str(name, at + 1, current);
                        at = end;
                    }
                    "\\" | "," | ";" | " " | "noindent" | "centering" | "par" | "newline" => {
                        if name == " " || name == "," {
                            out.push(' ', at, current);
                        }
                        at = end;
                    }
                    "item" => {
                        // A bullet or number in place of `\item`, then the item's text.
                        if info.depth == 0 {
                            // An item outside a known list (a custom environment) stays as written.
                            out.push_source(line, at, end, Style { color: Some(palette.command), ..current });
                            at = end;
                            continue;
                        }
                        out.push_str(&item_marker(info), at, Style { color: Some(palette.command), ..current });
                        at = end;
                        if line[at..].starts_with(' ') {
                            at += 1;
                        }
                    }
                    "begin" | "end" => {
                        let group = simple_group(line, end);
                        let env = group.map_or("", |(from, to)| &line[from..to]);
                        let after = group.map_or(end, |(_, to)| to + 1);
                        // Environments Visual draws (lists, the document, figure and table floats,
                        // alignment) leave no marker; any other stays as written, as Overleaf keeps
                        // `\begin{twocolentry}`.
                        const DRAWN: [&str; 11] = [
                            "itemize",
                            "enumerate",
                            "description",
                            "document",
                            "center",
                            "flushleft",
                            "flushright",
                            "figure",
                            "figure*",
                            "table",
                            "table*",
                        ];
                        if !DRAWN.contains(&env) {
                            // With the arguments that follow, as written.
                            let mut stop = after;
                            loop {
                                if let Some((_, next)) = balanced_group(line, stop) {
                                    stop = next;
                                } else if line[stop..].starts_with('[')
                                    && let Some(close) = line[stop..].find(']')
                                {
                                    stop += close + 1;
                                } else {
                                    break;
                                }
                            }
                            out.push_source(line, at, stop, Style { color: Some(palette.command), ..current });
                            at = stop;
                        } else {
                            // A float's placement (`[h]`, `[!tbp]`) is not shown either.
                            at = after;
                            if line[at..].starts_with('[')
                                && let Some(close) = line[at..].find(']')
                            {
                                at += close + 1;
                            }
                        }
                    }
                    "caption" if line[end..].starts_with('{') => {
                        // A caption reads as one: a quiet "Caption:" label, then its text in italic.
                        out.push_str(&format!("{} ", crate::i18n::t("Caption:")), at, Style { color: Some(palette.gutter), scale: 0.9, ..current });
                        depth += 1;
                        stack.push((depth, Style { italic: true, ..current }));
                        at = end + 1;
                    }
                    "maketitle" if doc.title.is_some() => {
                        // The title block the command typesets: title, then author and date, quiet.
                        let title = doc.title.as_deref().unwrap_or_default();
                        out.push_str(title, at, Style { scale: 1.7, bold: true, ..current });
                        for part in [doc.author.as_deref(), doc.date.as_deref()].into_iter().flatten().filter(|part| !part.is_empty()) {
                            out.push('\n', at, current);
                            out.push_str(part, at, Style { color: Some(palette.gutter), ..current });
                        }
                        at = end;
                    }
                    "input" | "include" | "subfile" | "includeonly" => {
                        // An included file, as a chip with the file's path.
                        match simple_group(line, end) {
                            Some((from, to)) => {
                                let chip = Style { color: Some(look.accent), chip: Chip::Accent, ..current };
                                out.push_str("\u{2192} ", at, chip);
                                out.push_source(line, from, to, chip);
                                at = to + 1;
                            }
                            None => {
                                out.push_source(line, at, end, Style { color: Some(palette.command), ..current });
                                at = end;
                            }
                        }
                    }
                    "label" | "ref" | "eqref" | "cref" | "Cref" | "autoref" | "pageref" | "cite" | "citep" | "citet" | "parencite" | "textcite" => {
                        // The key, in the accent colour; a reference in brackets, a label after a mark.
                        match simple_group(line, end) {
                            Some((from, to)) => {
                                // Both are chips: a reference in the accent, a label (which shows
                                // nothing in the PDF) quiet and smaller.
                                let key = if name == "label" {
                                    Style { color: Some(palette.gutter), scale: 0.85, chip: Chip::Neutral, ..current }
                                } else {
                                    Style { color: Some(look.accent), chip: Chip::Accent, ..current }
                                };
                                let (open, close) = if name == "label" { ("#", "") } else { ("[", "]") };
                                out.push_str(open, at, key);
                                for (offset, ch) in line[from..to].char_indices() {
                                    out.push(ch, from + offset, key);
                                }
                                out.push_str(close, to, key);
                                at = to + 1;
                            }
                            None => {
                                out.push_source(line, at, end, Style { color: Some(palette.command), ..current });
                                at = end;
                            }
                        }
                    }
                    _ => match command_style(name, current, look.accent) {
                        // A formatting command: its group takes the style, the name is not shown.
                        Some(inner) if line[end..].starts_with('{') => {
                            depth += 1;
                            stack.push((depth, inner));
                            at = end + 1;
                        }
                        // A declaration (`\bfseries`) styles the rest of the group.
                        Some(inner) => {
                            stack.push((depth, inner));
                            at = end;
                        }
                        // Anything else stays as written, in the command colour, with its
                        // argument and braces (`\\input{sections/method}`).
                        None => {
                            let end = balanced_group(line, end).map_or(end, |(_, after)| after);
                            out.push_source(line, at, end, Style { color: Some(palette.command), ..current });
                            at = end;
                        }
                    },
                }
            }
            _ => {
                out.push(ch, at, current);
                at += ch.len_utf8();
            }
        }
    }
    out.finish(line.len())
}

/// A Typst line, formatted: `=` headings, `*bold*`, `_italic_`, `-`/`+` items, `//` comments,
/// `$math$` and `@references`.
pub(crate) fn typst_line(line: &str, look: &Look) -> VisualLine {
    let palette = look.palette;
    let mut out = Builder::new(look);
    let mut base = PLAIN;
    let mut at = 0;
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    out.push_str(&line[..indent], 0, base);
    at += indent;
    if let Some(level) = crate::highlight::typst_heading(line).map(|(level, _)| level) {
        base = Style {
            scale: match level {
                1 => 1.45,
                2 => 1.25,
                _ => 1.1,
            },
            bold: true,
            ..base
        };
        at += usize::from(level) + 1;
    } else if trimmed.starts_with("- ") || trimmed.starts_with("+ ") {
        out.push_str("• ", at, Style { color: Some(palette.command), ..base });
        at += 2;
    }
    let (mut bold, mut italic) = (false, false);
    while at < line.len() {
        let rest = &line[at..];
        let ch = rest.chars().next().unwrap_or(' ');
        let style = Style { bold: base.bold || bold, italic: italic || base.italic, ..base };
        if rest.starts_with("//") {
            out.push_source(line, at, line.len(), Style { color: Some(palette.comment), ..style });
            break;
        }
        match ch {
            '*' => {
                bold = !bold;
                at += 1;
            }
            '_' => {
                italic = !italic;
                at += 1;
            }
            '\\' if rest.len() > 1 => {
                let next = rest[1..].chars().next().unwrap_or(' ');
                out.push(next, at + 1, style);
                at += 1 + next.len_utf8();
            }
            '$' => match line[at + 1..].find('$') {
                Some(offset) if offset > 0 => {
                    let close = at + 1 + offset;
                    for (index, ch) in line[at + 1..close].char_indices() {
                        out.push(ch, at + 1 + index, Style { italic: true, color: Some(palette.math), ..style });
                    }
                    at = close + 1;
                }
                _ => {
                    out.push('$', at, style);
                    at += 1;
                }
            },
            '@' => {
                let end = rest[1..]
                    .find(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.')))
                    .map_or(line.len(), |offset| at + 1 + offset);
                let key = Style { color: Some(look.accent), ..style };
                out.push('[', at, key);
                for (offset, ch) in line[at + 1..end].char_indices() {
                    out.push(ch, at + 1 + offset, key);
                }
                out.push(']', end, key);
                at = end;
            }
            _ => {
                out.push(ch, at, style);
                at += ch.len_utf8();
            }
        }
    }
    out.finish(line.len())
}

/// Where a line sits in a list: its depth (0 outside any list), whether the innermost list is
/// numbered, and the number of the item that starts on the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LineInfo {
    pub depth: u8,
    pub ordered: bool,
    pub number: u32,
    /// Inside `verbatim`, `lstlisting` and the like: shown exactly as written.
    pub verbatim: bool,
}

/// What a folded block shows while the caret is away from it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FoldKind {
    /// Everything before the body, as one quiet line.
    Preamble,
    /// Display math; `formula` is the source with its delimiters, as `math_preview` compiles it.
    Math { formula: String },
    /// A `tabular`, cell by cell, as plain text; `spans` gives each cell's column count
    /// (`\multicolumn`), 1 for most.
    Table { rows: Vec<Vec<String>>, spans: Vec<Vec<usize>> },
    /// An `\includegraphics` line and the path it names.
    Graphic { path: String },
}

/// Lines drawn as one block while the caret is outside them, and as source while it is inside.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fold {
    pub lines: Range<usize>,
    pub kind: FoldKind,
}

/// A whole-document pass for Visual (LaTeX): the folds, each line's list place, and what
/// `\maketitle` shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Scan {
    pub folds: Vec<Fold>,
    pub lines: Vec<LineInfo>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub date: Option<String>,
}

impl Scan {
    /// The fold holding `line`, if any.
    pub(crate) fn fold_of(&self, line: usize) -> Option<usize> {
        let index = self.folds.partition_point(|fold| fold.lines.end <= line);
        self.folds.get(index).is_some_and(|fold| fold.lines.contains(&line)).then_some(index)
    }

    pub(crate) fn info(&self, line: usize) -> LineInfo {
        self.lines.get(line).copied().unwrap_or_default()
    }
}

/// Display-math environments folded into one formula.
const MATH: [&str; 12] =
    ["equation", "equation*", "align", "align*", "gather", "gather*", "multline", "multline*", "displaymath", "eqnarray", "flalign", "flalign*"];
const TABLES: [&str; 4] = ["tabular", "tabular*", "tabularx", "array"];
/// A block longer than this stays source: it is more likely a missing `\end` than a formula.
const MAX_BLOCK: usize = 200;

/// Environments whose content is literal text, never structure.
const VERBATIM: [&str; 8] = ["verbatim", "verbatim*", "Verbatim", "lstlisting", "minted", "comment", "alltt", "filecontents"];

/// The line as structure sees it: the comment cut off, and the text of `\verb|…|` blanked to
/// spaces (byte for byte, so offsets still match the line).
fn code_of(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut escaped = false;
    let mut chars = line.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        match ch {
            '%' if !escaped => break,
            '\\' if !escaped && line[at + 1..].starts_with("verb") && !line[at + 5..].starts_with(|ch: char| ch.is_ascii_alphabetic()) => {
                // `\verb`, an optional `*`, then a delimiter and the text up to its twin.
                let mut start = at + 5;
                if line[start..].starts_with('*') {
                    start += 1;
                }
                let Some(delimiter) = line[start..].chars().next() else {
                    out.push_str(&line[at..]);
                    break;
                };
                let body = start + delimiter.len_utf8();
                let end = line[body..].find(delimiter).map_or(line.len(), |offset| body + offset + delimiter.len_utf8());
                out.push_str(&" ".repeat(end - at));
                while chars.peek().is_some_and(|(next, _)| *next < end) {
                    chars.next();
                }
                escaped = false;
                continue;
            }
            '\\' => {
                out.push(ch);
                escaped = !escaped;
                continue;
            }
            _ => {}
        }
        out.push(ch);
        escaped = false;
    }
    out
}

/// Where each `\begin{env}` and `\end{env}` of `env` sits in `code`, in order: (byte, opens).
fn markers(code: &str, env: &str) -> Vec<(usize, bool)> {
    let mut found: Vec<(usize, bool)> = [("\\begin", true), ("\\end", false)]
        .iter()
        .flat_map(|(word, opens)| {
            code.match_indices(word).filter_map(move |(at, _)| {
                let (from, to) = simple_group(code, at + word.len())?;
                (&code[from..to] == env).then_some((at, *opens))
            })
        })
        .collect();
    found.sort_unstable();
    found
}

/// The environment named by `\begin{…}` or `\end{…}` (`word`) in `code`, if any.
fn environment<'a>(code: &'a str, word: &str) -> Option<&'a str> {
    let at = code.find(word)?;
    let (from, to) = simple_group(code, at + word.len())?;
    Some(&code[from..to])
}

/// The text of the balanced group opening at `open` (escaped braces `\{` `\}` do not count), and
/// the byte after it.
pub(crate) fn balanced_group(text: &str, open: usize) -> Option<(&str, usize)> {
    if !text[open..].starts_with('{') {
        return None;
    }
    let mut depth = 0usize;
    let mut escaped = false;
    for (offset, ch) in text[open..].char_indices() {
        match ch {
            '\\' => {
                escaped = !escaped;
                continue;
            }
            '{' if !escaped => depth += 1,
            '}' if !escaped => {
                depth -= 1;
                if depth == 0 {
                    return Some((&text[open + 1..open + offset], open + offset + 1));
                }
            }
            _ => {}
        }
        escaped = false;
    }
    None
}

/// LaTeX as plain words: commands dropped (their arguments kept), escapes resolved, `\\` and
/// `\and` read as separators.
pub(crate) fn plain(source: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < source.len() {
        let ch = source[at..].chars().next().unwrap_or(' ');
        match ch {
            '{' | '}' => at += 1,
            '~' => {
                out.push(' ');
                at += 1;
            }
            '$' => at += 1,
            '\\' => {
                let (name, end) = command_at(source, at);
                match name {
                    "%" | "&" | "_" | "#" | "$" | "{" | "}" => out.push_str(name),
                    "\\" | "and" | "newline" => out.push_str(", "),
                    "," | " " => out.push(' '),
                    _ => {}
                }
                at = end;
            }
            _ => {
                out.push(ch);
                at += ch.len_utf8();
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ").replace(" ,", ",").trim_matches([',', ' ']).to_owned()
}

/// The argument of `\name{…}` in `text` as plain words.
fn argument(text: &str, name: &str) -> Option<String> {
    let at = text.find(&format!("\\{name}"))?;
    let open = at + 1 + name.len();
    let open = open + text[open..].len() - text[open..].trim_start().len();
    balanced_group(text, open).map(|(group, _)| plain(group))
}

/// The cells of a `tabular` body: rows split at `\\`, cells at `&`, rules dropped.
fn table_rows(body: &str) -> (Vec<Vec<String>>, Vec<Vec<usize>>) {
    let mut rows = Vec::new();
    let mut spans = Vec::new();
    for row in body.split("\\\\") {
        let mut row = row.to_owned();
        for rule in ["\\hline", "\\toprule", "\\midrule", "\\bottomrule"] {
            row = row.replace(rule, "");
        }
        while let Some(at) = row.find("\\cline") {
            let end = simple_group(&row, at + 6).map_or(at + 6, |(_, close)| close + 1);
            row.replace_range(at..end, "");
        }
        // `&` splits cells unless escaped.
        let mut cells = Vec::new();
        let mut cell = String::new();
        let mut escaped = false;
        for ch in row.chars() {
            if ch == '&' && !escaped {
                cells.push(table_cell(&cell));
                cell.clear();
            } else {
                cell.push(ch);
            }
            escaped = ch == '\\' && !escaped;
        }
        cells.push(table_cell(&cell));
        if cells.iter().any(|(cell, _)| !cell.is_empty()) {
            spans.push(cells.iter().map(|(_, span)| *span).collect());
            rows.push(cells.into_iter().map(|(text, _)| text).collect());
        }
    }
    (rows, spans)
}

/// A cell's text and the columns it spans: `\multicolumn{n}{spec}{text}` spans `n`.
fn table_cell(cell: &str) -> (String, usize) {
    let trimmed = cell.trim_start();
    if let Some(rest) = trimmed.strip_prefix("\\multicolumn") {
        let offset = cell.len() - rest.len();
        if let Some((count, after)) = balanced_group(cell, offset)
            && let Some((_, after)) = balanced_group(cell, after)
            && let Some((text, _)) = balanced_group(cell, after)
        {
            return (plain(text), count.trim().parse::<usize>().unwrap_or(1).clamp(1, 64));
        }
    }
    (plain(cell), 1)
}

/// The path an `\includegraphics[…]{path}` names, when the line holds nothing else to show (a
/// `\centering` beside it is fine).
fn graphic_path(code: &str) -> Option<String> {
    let at = code.find("\\includegraphics")?;
    if !code[..at].replace("\\centering", "").trim().is_empty() {
        return None;
    }
    let mut rest = at + "\\includegraphics".len();
    if code[rest..].starts_with('*') {
        rest += 1;
    }
    if code[rest..].starts_with('[') {
        rest += code[rest..].find(']')? + 1;
    }
    let (from, to) = simple_group(code, rest)?;
    code[to + 1..].trim().is_empty().then(|| code[from..to].trim().to_owned())
}

/// Scans a LaTeX document for Visual: lists, folds and the title.
///
/// It is conservative: a block folds only when it stands on lines of its own and its end is found
/// (nested blocks of the same kind counted); anything else stays as written.
pub(crate) fn scan_latex(text: &str) -> Scan {
    let lines: Vec<&str> = text.split('\n').collect();
    let codes: Vec<String> = lines.iter().map(|line| code_of(line)).collect();
    let mut scan = Scan { lines: vec![LineInfo::default(); lines.len()], ..Scan::default() };
    let body = codes.iter().position(|code| code.contains("\\begin{document}"));
    if let Some(body) = body {
        // The preamble folds with the `\begin{document}` line, unless text follows it there.
        let after = &codes[body][codes[body].find("\\begin{document}").unwrap_or(0) + "\\begin{document}".len()..];
        let end = if after.trim().is_empty() { body + 1 } else { body };
        if end > 0 {
            scan.folds.push(Fold { lines: 0..end, kind: FoldKind::Preamble });
        }
        let preamble = codes[..body].join("\n");
        scan.title = argument(&preamble, "title").filter(|title| !title.is_empty());
        scan.author = argument(&preamble, "author");
        scan.date = argument(&preamble, "date");
    }
    // The line that closes the `env` block opened on `line`, counting nested ones; `None` when it
    // is not found within reach.
    let closing = |line: usize, env: &str| -> Option<usize> {
        let mut depth = 0usize;
        for (end, code) in codes.iter().enumerate().skip(line).take(MAX_BLOCK) {
            for (_, opens) in markers(code, env) {
                if opens {
                    depth += 1;
                } else {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(end);
                    }
                }
            }
        }
        None
    };
    // A block stands alone: nothing before its opening on the first line, nothing after its
    // closing on the last.
    let alone = |line: usize, open: &str, end: usize, close: &str| {
        let first = &codes[line];
        let last = &codes[end];
        let before = first.find(open).is_some_and(|at| first[..at].trim().is_empty());
        let after = last.rfind(close).is_some_and(|at| last[at + close.len()..].trim().is_empty());
        before && after
    };
    // (numbered, items so far) of each open list.
    let mut lists: Vec<(bool, u32)> = Vec::new();
    let mut line = body.map_or(0, |body| body + 1);
    while line < lines.len() {
        let code = codes[line].as_str();
        let begin = environment(code, "\\begin");
        if let Some(env) = begin.filter(|env| VERBATIM.contains(env)) {
            // Literal text up to its end: shown as written, never read as structure.
            let close = format!("\\end{{{env}}}");
            let end = (line + 1..lines.len()).find(|&end| lines[end].contains(&close)).unwrap_or(lines.len() - 1);
            for info in &mut scan.lines[line..=end] {
                info.verbatim = true;
            }
            line = end + 1;
            continue;
        }
        if let Some(env) = begin.filter(|env| MATH.contains(env) || TABLES.contains(env)) {
            let (open, close) = (format!("\\begin{{{env}}}"), format!("\\end{{{env}}}"));
            if let Some(end) = closing(line, env).filter(|&end| alone(line, &open, end, &close)) {
                let source = codes[line..=end].join("\n");
                let start = source.find(&open).unwrap_or(0);
                let stop = source.rfind(&close).map_or(source.len(), |at| at + close.len());
                let kind = if MATH.contains(&env) {
                    FoldKind::Math { formula: source[start..stop].to_owned() }
                } else {
                    // The body starts after `\begin{tabular}` and its column spec (and, for
                    // `tabular*`/`tabularx`, the width before it).
                    let mut at = start + open.len();
                    for _ in 0..if env == "tabular" || env == "array" { 1 } else { 2 } {
                        while source[at..].starts_with(['[', ' ']) {
                            at += source[at..].find(']').map_or(1, |close| close + 1);
                        }
                        at = balanced_group(&source, at).map_or(at, |(_, after)| after);
                    }
                    let stop = source.rfind(&close).unwrap_or(source.len()).max(at);
                    let (rows, spans) = table_rows(&source[at..stop]);
                    FoldKind::Table { rows, spans }
                };
                scan.folds.push(Fold { lines: line..end + 1, kind });
                line = end + 1;
                continue;
            }
        }
        if code.trim_start().starts_with("\\[")
            && let Some(end) = (line..lines.len().min(line + MAX_BLOCK)).find(|&end| {
                let code = &codes[end];
                if end == line { code[code.find("\\[").unwrap_or(0) + 2..].contains("\\]") } else { code.contains("\\]") }
            })
            && alone(line, "\\[", end, "\\]")
        {
            let source = codes[line..=end].join("\n");
            let start = source.find("\\[").unwrap_or(0);
            let stop = source.rfind("\\]").map_or(source.len(), |at| at + 2);
            scan.folds.push(Fold { lines: line..end + 1, kind: FoldKind::Math { formula: source[start..stop].to_owned() } });
            line = end + 1;
            continue;
        }
        if let Some(path) = graphic_path(code) {
            scan.folds.push(Fold { lines: line..line + 1, kind: FoldKind::Graphic { path } });
        }
        // Lists, token by token in order: an item's depth is the number of lists open around it.
        let mut tokens: Vec<(usize, u8)> = Vec::new();
        for env in ["itemize", "enumerate", "description"] {
            tokens.extend(markers(code, env).into_iter().map(|(at, opens)| (at, if opens { u8::from(env == "enumerate") + 1 } else { 0 })));
        }
        tokens.extend(
            code.match_indices("\\item").filter(|(at, _)| !code[at + 5..].starts_with(|ch: char| ch.is_ascii_alphabetic())).map(|(at, _)| (at, 3)),
        );
        tokens.sort_unstable();
        let mut info: Option<LineInfo> = None;
        for (_, token) in tokens {
            match token {
                0 => {
                    lists.pop();
                }
                3 => {
                    let depth = lists.len().min(usize::from(u8::MAX)) as u8;
                    if let Some((ordered, count)) = lists.last_mut() {
                        *count += 1;
                        info.get_or_insert(LineInfo { depth, ordered: *ordered, number: *count, verbatim: false });
                    }
                }
                opens => lists.push((opens == 2, 0)),
            }
        }
        scan.lines[line] = info.unwrap_or_else(|| LineInfo {
            depth: lists.len().min(usize::from(u8::MAX)) as u8,
            ordered: lists.last().is_some_and(|(ordered, _)| *ordered),
            number: 0,
            verbatim: false,
        });
        line += 1;
    }
    scan
}

/// The line a closed fold shows: the preamble's summary, or a formula as text while no image of
/// it is at hand. A table and an image are painted by the editor; their line still carries text
/// for screen readers. Every character stands for the fold's first byte.
///
/// `note` follows a formula shown as text: why no picture of it is shown yet.
pub(crate) fn fold_line(fold: &Fold, look: &Look, note: Option<&str>) -> VisualLine {
    let palette = look.palette;
    let mut out = Builder::new(look);
    match &fold.kind {
        FoldKind::Preamble => {
            // Drawn by the editor as a full-width bar with a chevron, as Overleaf's.
            out.push_str(crate::i18n::t("Show document preamble"), 0, Style { color: Some(palette.text), ..PLAIN });
        }
        FoldKind::Math { formula } => {
            let inner = formula_body(formula);
            let lines: Vec<&str> = inner.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
            out.push_str("\u{2003}\u{2003}", 0, PLAIN);
            out.push_str(&lines.join("\n\u{2003}\u{2003}"), 0, Style { italic: true, color: Some(palette.math), ..PLAIN });
            if let Some(note) = note {
                out.push_str(&format!("\n\u{2003}\u{2003}{note}"), 0, Style { color: Some(palette.gutter), scale: 0.85, ..PLAIN });
            }
        }
        FoldKind::Table { rows, .. } => {
            let text = rows.iter().map(|row| row.join(" | ")).collect::<Vec<_>>().join("\n");
            out.push_str(&text, 0, PLAIN);
        }
        FoldKind::Graphic { path } => {
            let text = crate::i18n::tf("Figure: {path}", &[("path", path)]);
            out.push_str(&text, 0, Style { color: Some(palette.gutter), chip: Chip::Neutral, ..PLAIN });
        }
    }
    out.finish(0)
}

/// A formula without its delimiters and `\label`.
fn formula_body(formula: &str) -> String {
    let mut body = formula.trim();
    if let Some(rest) = body.strip_prefix("\\[") {
        body = rest.strip_suffix("\\]").unwrap_or(rest);
    } else if body.starts_with("\\begin")
        && let Some((_, after)) = simple_group(body, 6).map(|(from, to)| (from, to + 1))
    {
        let end = body.rfind("\\end").unwrap_or(body.len());
        body = &body[after.min(end)..end];
    }
    let mut out = body.to_owned();
    while let Some(at) = out.find("\\label") {
        let end = simple_group(&out, at + 6).map_or(at + 6, |(_, close)| close + 1);
        out.replace_range(at..end, "");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look_with<'a>(palette: &'a Palette) -> Look<'a> {
        Look { size: 13.0, palette, accent: palette.command, chip: palette.background }
    }

    /// What the line shows, and the source byte under each shown character.
    fn shown(line: &str) -> (String, Vec<usize>) {
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let visual = latex_line(line, &look_with(&palette), &LineInfo::default(), &Scan::default());
        (visual.job.text.clone(), visual.map)
    }

    #[test]
    fn markup_is_hidden_and_every_shown_char_points_into_the_source() {
        let cases = [
            ("\\section{Intro} text", "Intro text"),
            ("A \\textbf{bold} and \\emph{soft} word", "A bold and soft word"),
            // Outside a list (no scan context) an item stays as written.
            ("\\item First point", "\\item First point"),
            ("Costs 5\\% and R\\&D~now", "Costs 5% and R&D now"),
            ("see \\ref{sec:a} and \\cite{knuth84}", "see [sec:a] and [knuth84]"),
            ("\\label{sec:a}", "#sec:a"),
            ("Energy $E = mc^2$ holds", "Energy E = mc^2 holds"),
            ("text % a note", "text % a note"),
            ("\\begin{itemize}", ""),
            ("\\begin{equation}", "\\begin{equation}"),
            ("\\begin{twocolentry}{x}", "\\begin{twocolentry}{x}"),
            ("\\begin{figure}[h]", ""),
            ("\\caption{A plot}", "Caption: A plot"),
            ("\\unknown{x} y", "\\unknown{x} y"),
            ("\\input{sections/method}", "\u{2192} sections/method"),
        ];
        for (line, expected) in cases {
            let (text, map) = shown(line);
            assert_eq!(text, expected, "{line}");
            assert_eq!(map.len(), text.chars().count() + 1, "{line}");
            assert_eq!(*map.last().unwrap(), line.len());
            // A shown letter comes from the same letter in the source.
            for (ch, byte) in text.chars().zip(&map) {
                if ch.is_alphanumeric() && *byte < line.len() && !matches!(line[*byte..].chars().next(), Some('\\' | '[')) {
                    assert_eq!(line[*byte..].chars().next(), Some(ch), "{line}: {ch} at {byte}");
                }
            }
        }
    }

    #[test]
    fn headings_are_larger_and_bold_is_semibold() {
        let palette = Palette::from_visuals(&egui::Visuals::light());
        let look = look_with(&palette);
        let (info, doc) = (LineInfo::default(), Scan::default());
        let heading = latex_line("\\section{Results}", &look, &info, &doc);
        assert!(heading.job.sections[0].format.font_id.size > 13.0);
        let bold = latex_line("\\textbf{x}", &look, &info, &doc);
        assert_eq!(bold.job.sections[0].format.font_id.family, crate::fonts::semibold_family());
    }

    #[test]
    fn typst_lines() {
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let look = look_with(&palette);
        let heading = typst_line("== Method", &look);
        assert_eq!(heading.job.text, "Method");
        assert_eq!(heading.map[0], 3);
        assert_eq!(typst_line("- a *bold* @ref here", &look).job.text, "• a bold [ref] here");
    }

    const DOCUMENT: &str = "\\documentclass{article}\n\\title{A \\textbf{Study}}\n\\author{Ann \\and Bo}\n\\begin{document}\n\\maketitle\n\\begin{itemize}\n  \\item one\n  \\begin{enumerate}\n    \\item two\n    \\item three\n    more\n  \\end{enumerate}\n\\end{itemize}\n\\begin{equation}\n  E = mc^2 \\label{eq:e}\n\\end{equation}\n\\begin{tabular}{l|r}\n\\hline\nName & Value \\\\\nA \\& B & 1 \\\\\n\\end{tabular}\n\\includegraphics[width=3cm]{figs/plot}\n\\[ a + b \\]\n\\end{document}";

    #[test]
    fn the_scan_finds_lists_folds_and_the_title() {
        let scan = scan_latex(DOCUMENT);
        assert_eq!(scan.title.as_deref(), Some("A Study"));
        assert_eq!(scan.author.as_deref(), Some("Ann, Bo"));
        let kinds: Vec<(Range<usize>, &FoldKind)> = scan.folds.iter().map(|fold| (fold.lines.clone(), &fold.kind)).collect();
        assert_eq!(kinds[0], (0..4, &FoldKind::Preamble));
        assert!(
            matches!(kinds[1], (ref lines, FoldKind::Math { formula }) if *lines == (13..16) && formula.starts_with("\\begin{equation}") && formula.ends_with("\\end{equation}"))
        );
        assert!(
            matches!(kinds[2], (ref lines, FoldKind::Table { rows, .. }) if *lines == (16..21) && rows == &vec![vec!["Name".to_owned(), "Value".to_owned()], vec!["A & B".to_owned(), "1".to_owned()]])
        );
        assert_eq!(kinds[3], (21..22, &FoldKind::Graphic { path: "figs/plot".to_owned() }));
        assert!(matches!(kinds[4], (ref lines, FoldKind::Math { formula }) if *lines == (22..23) && formula == "\\[ a + b \\]"));
        assert_eq!(scan.info(6), LineInfo { depth: 1, ordered: false, number: 1, verbatim: false });
        assert_eq!(scan.info(8), LineInfo { depth: 2, ordered: true, number: 1, verbatim: false });
        assert_eq!(scan.info(9), LineInfo { depth: 2, ordered: true, number: 2, verbatim: false });
        assert_eq!(scan.info(10), LineInfo { depth: 2, ordered: true, number: 0, verbatim: false });
        assert_eq!(scan.fold_of(14), Some(1));
        assert_eq!(scan.fold_of(12), None);
    }

    #[test]
    fn lists_indent_by_depth_and_number_their_items() {
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let look = look_with(&palette);
        let scan = scan_latex(DOCUMENT);
        let lines: Vec<&str> = DOCUMENT.split('\n').collect();
        let text = |line: usize| latex_line(lines[line], &look, &scan.info(line), &scan).job.text;
        assert_eq!(text(6), "• one");
        assert_eq!(text(8), "\u{2003}\u{2003}a. two");
        assert_eq!(text(9), "\u{2003}\u{2003}b. three");
        assert_eq!(text(10), "\u{2003}\u{2003}\u{2003}\u{2003}more");
        assert_eq!(text(4), "A Study\nAnn, Bo");
        let math = fold_line(&scan.folds[1], &look, None).job.text;
        assert_eq!(math.trim_start_matches('\u{2003}'), "E = mc^2");
    }
    /// Codex's review cases (docs/reviews/2026-11-29-visual-codex.md): what must not fold or be
    /// read as structure.
    #[test]
    fn the_scan_folds_only_what_stands_alone_and_ignores_literal_text() {
        let folds = |text: &str| scan_latex(text).folds.into_iter().map(|fold| (fold.lines, fold.kind)).collect::<Vec<_>>();
        // Text around a block on its line keeps the block as source.
        assert!(folds("Before \\begin{equation}x=1\\end{equation} After").is_empty());
        assert!(folds("\\includegraphics{plot}\\caption{Measured}").is_empty());
        assert_eq!(folds("\\centering\\includegraphics[width=2cm]{plot}").len(), 1);
        // Text after \begin{document} stays out of the preamble fold.
        assert_eq!(folds("\\documentclass{article}\n\\begin{document}Hello")[0].0, 0..1);
        // Literal text is not structure.
        assert!(folds("\\begin{verbatim}\n\\begin{equation}\nx=1\n\\end{equation}\n\\end{verbatim}").is_empty());
        assert!(scan_latex("\\verb|\\begin{document}| text").folds.is_empty());
        assert!(scan_latex("\\begin{verbatim}\n\\item x\n\\end{verbatim}").lines[1].verbatim);
        // Nested tables close at the outer end.
        let nested = folds("\\begin{tabular}{c}\n\\begin{tabular}{c}\ninner\n\\end{tabular}\n\\end{tabular}");
        assert_eq!(nested.len(), 1);
        assert_eq!(nested[0].0, 0..5);
        // An unclosed block stays source.
        assert!(folds("\\begin{equation}\nx = 1\n").is_empty());
        // Lists on one line are read in order.
        let scan = scan_latex("\\begin{itemize}\\item a\\begin{enumerate}\\item b\n\\item c\n\\end{enumerate}\\end{itemize}");
        assert_eq!(scan.info(0), LineInfo { depth: 1, ordered: false, number: 1, verbatim: false });
        assert_eq!(scan.info(1), LineInfo { depth: 2, ordered: true, number: 2, verbatim: false });
        assert_eq!(scan.info(2).depth, 0);
    }

    #[test]
    fn inline_commands_keep_literal_and_unknown_text() {
        assert_eq!(shown("\\verb|a%b| tail").0, "a%b tail");
        assert_eq!(shown("\\href{https://example.com}{Example} x").0, "Example x");
        assert_eq!(shown("\\unknown{a{b}c} y").0, "\\unknown{a{b}c} y");
        assert_eq!(shown("\\item outside a list").0, "\\item outside a list");
        assert_eq!(plain("A \\} B"), "A } B");
        assert_eq!(balanced_group("{A \\} B} rest", 0).map(|(group, _)| group), Some("A \\} B"));
    }
    #[test]
    fn multicolumn_cells_span_their_columns() {
        let (rows, spans) = table_rows("\\multicolumn{2}{c}{Both} \\\\ a & b \\\\ \\multicolumn{3}{l}{\\textbf{Wide}}");
        assert_eq!(rows, vec![vec!["Both".to_owned()], vec!["a".to_owned(), "b".to_owned()], vec!["Wide".to_owned()]]);
        assert_eq!(spans, vec![vec![2], vec![1, 1], vec![3]]);
    }
}
