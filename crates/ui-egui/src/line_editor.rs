//! Spike for UI-PLAN P2b (`--line-editor`): a source editor that lays out a line only when it is
//! first needed and paints only the lines on screen, instead of egui's `TextEdit`, which copies
//! and re-measures the whole buffer on every keystroke.
//!
//! What it keeps from `TextEdit`, so the rest of the app does not notice the swap:
//! - the cursor and selection live in egui's [`TextEditState`] under the editor id, so the app's
//!   go-to-line, find, completion and format code that reads or sets them works unchanged;
//! - IME goes through the fork's [`ImeContextTracker`]: pre-edit text is shown in the buffer,
//!   a commit replaces it, surrounding text and the caret rectangle go to the platform;
//! - undo steps are the differences between frames, so an edit made by the app (format menu,
//!   rewrite, replace all) becomes one step like typing; typed characters merge into one step.
//!
//! Screen readers get text runs for the lines on screen (and the cursor's), the selection, and
//! the set-value, replace-selection and set-selection actions.
//!
//! Known gaps (spike): no cursor blink, Home goes to the line start (not the first non-blank).

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use egui::{
    Align2, CursorIcon, Event, EventFilter, FontId, Galley, IMEPurpose, Id, ImeEvent, Key, Rect, Response, Sense, Ui, Vec2,
    ime_context::{CommittedText, ImeContextTracker, ImeMutationStamp, ImeObservation, ImeTarget},
    output::IMEOutput,
    pos2,
    text::{CCursor, CCursorRange, LayoutJob},
    text_edit::TextEditState,
    vec2,
};

use egui::{accesskit, epaint::text::PlacedRow};

use crate::{highlight, text_index::TextIndex, theme};

/// AccessKit counts word starts in `u8`, so a text run holds at most this many chars.
const MAX_RUN: usize = 255;

/// The text runs of a row as column ranges, as egui's text widgets split them: one bidi level
/// each, at most [`MAX_RUN`] chars. `newline` adds the line's `\n` to the last run; a row
/// always has at least one run.
fn row_runs(row: &PlacedRow, newline: bool) -> Vec<Range<usize>> {
    let glyphs = row.glyphs.len();
    let total = glyphs + usize::from(newline);
    let mut runs = Vec::new();
    let mut start = 0;
    for at in 1..glyphs {
        if row.glyphs[at].bidi_level != row.glyphs[at - 1].bidi_level || at - start == MAX_RUN {
            runs.push(start..at);
            start = at;
        }
    }
    if total - start > MAX_RUN {
        runs.push(start..glyphs);
        start = glyphs;
    }
    runs.push(start..total);
    runs
}

/// The AccessKit node of run `run` of row `row` of line `line`.
fn run_id(editor: Id, line: usize, row: usize, run: usize) -> Id {
    editor.with(("text-run", line, row, run))
}

/// Room left of the text for line numbers, and the padding around the text; the same as the
/// classic editor's margins.
const GUTTER: f32 = 48.0;
const PAD: f32 = 8.0;
/// Width the classic editor leaves for the scroll bar when wrapping.
const SCROLL_BAR: f32 = 14.0;

/// One undo step: `removed` at `at` became `inserted`; the cursors are `(cursor, anchor)`.
#[derive(Clone, Debug)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
    before: (usize, usize),
    after: (usize, usize),
}

pub(crate) struct Options<'a> {
    pub font: &'a FontId,
    pub palette: &'a highlight::Palette,
    pub typst: bool,
    pub wrap: bool,
    pub interactive: bool,
    /// Whether Escape stays with the editor (the completion list uses it).
    pub escape: bool,
    /// Misspelled words to underline, as char ranges of the current text.
    pub spelling: &'a [(usize, usize)],
    pub spelling_color: egui::Color32,
    /// Visual mode: lines away from the caret drawn formatted (`visual.rs`), the caret's own line
    /// as source.
    pub visual: bool,
    /// Pictures for Visual's folded formulas and figures that are ready.
    pub pictures: Option<&'a crate::visual_assets::Ready>,
    /// Shown under a formula while it has no picture: why (builds not approved yet, or rendering).
    pub math_note: Option<&'a str>,
}

/// A laid-out line and whether its galley carries spelling underlines.
#[derive(Clone)]
struct Slot {
    galley: Arc<Galley>,
    underlined: bool,
    /// A formatted (Visual) line: the source byte, within the line, behind each character shown.
    map: Option<Arc<Vec<usize>>>,
    /// A folded line's height when it is not the galley's: 0 inside a closed fold, the block's
    /// height on its first line.
    height: Option<f32>,
    /// What a closed fold's first line paints in place of its galley.
    block: Option<Block>,
}

/// A picture or a table drawn for a closed fold (Visual).
#[derive(Clone)]
enum Block {
    /// A formula is a mask drawn in the text colour and centred, as display math is; a figure
    /// keeps its colours and starts at the text's left edge.
    Picture { texture: egui::TextureId, size: Vec2, formula: bool },
    /// Each row's cells with the columns each spans.
    Table { cells: Vec<Vec<(Arc<Galley>, usize)>>, widths: Vec<f32>, heights: Vec<f32> },
    /// The folded preamble: a full-width bar holding the line's text and a chevron.
    Bar { label: Arc<Galley> },
}

/// Space around a block, and inside a table cell.
const BLOCK_PAD: f32 = 6.0;

pub(crate) struct Output {
    pub response: Response,
    /// The text changed by typing, IME, paste, cut or undo this frame.
    pub changed: bool,
    /// Primary and secondary cursor as char offsets, while focused.
    pub cursor: Option<(usize, usize)>,
    /// The primary cursor on screen.
    pub caret: Option<Rect>,
    /// Pictures Visual's folds would show and the app has not been asked for yet.
    pub wanted: Vec<crate::visual_assets::Asset>,
}

/// What a file keeps while another file is shown: its undo steps and the text they apply to.
#[derive(Default)]
struct History {
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    seen: String,
}

#[derive(Default)]
pub(crate) struct LineEditor {
    path: Option<PathBuf>,
    /// The undo history of every other file shown since start. A file changed while away (a
    /// reload, a replace in all files) comes back with that change as one more undo step.
    histories: std::collections::HashMap<PathBuf, History>,
    /// One galley per line, laid out on first use; `None` after an edit touched the line.
    galleys: Vec<Option<Slot>>,
    /// Visual mode and the line drawn as source (the caret's).
    visual: bool,
    raw_line: Option<usize>,
    /// Visual (LaTeX): the document's lists and folds, whether it matches the text, the fold the
    /// caret is in (drawn as source), the pictures asked for, and the picture generation drawn.
    scan: crate::visual::Scan,
    scan_valid: bool,
    open_fold: Option<usize>,
    wanted: Vec<crate::visual_assets::Asset>,
    pictures_generation: u64,
    /// A file just shown, or Visual just turned on: a caret at the very start moves below the
    /// preamble, so the preamble starts folded, as Overleaf opens a document.
    after_preamble: bool,
    /// The text runs given to screen readers last frame: line, row and the run's first column.
    runs: std::collections::HashMap<accesskit::NodeId, (usize, usize, usize)>,
    /// Spelling underlines in bytes, sorted, and what they were made from.
    spelling: Vec<Range<usize>>,
    spelling_key: u64,
    layout_key: u64,
    /// With wrapping: the top of every line and the bottom of the last; empty when stale.
    tops: Vec<f32>,
    row_height: f32,
    wrap_width: Option<f32>,
    /// The text as of the last frame, to notice edits made elsewhere.
    seen: String,
    seen_valid: bool,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// The last undo step may grow with the next typed character.
    typing: bool,
    /// Byte range of the IME pre-edit text in the buffer.
    preedit: Option<Range<usize>>,
    ime: Option<ImeContextTracker>,
    /// Bumped when the document is replaced, for the IME target.
    epoch: u64,
    /// The x the caret keeps while moving up and down.
    desired_x: Option<f32>,
    /// Cursor and anchor in bytes, valid during [`Self::show`].
    cursor: usize,
    anchor: usize,
}

fn hash_of(value: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Byte offset of char `chars` in `line`.
fn byte_of_char(line: &str, chars: usize) -> usize {
    line.char_indices().nth(chars).map_or(line.len(), |(byte, _)| byte)
}

impl LineEditor {
    /// External reload starts a new undo baseline for this file, not an undoable edit.
    pub(crate) fn forget_document(&mut self, path: &Path) {
        self.histories.remove(path);
        if self.path.as_deref() == Some(path) {
            *self = Self { histories: std::mem::take(&mut self.histories), epoch: self.epoch.wrapping_add(1), ..Self::default() };
        }
    }

    /// Shows another file: keeps this file's undo history and brings back the other's.
    fn switch_to(&mut self, path: &Path) {
        if let Some(old) = self.path.take()
            && self.seen_valid
        {
            let history =
                History { undo: std::mem::take(&mut self.undo), redo: std::mem::take(&mut self.redo), seen: std::mem::take(&mut self.seen) };
            self.histories.insert(old, history);
        }
        let History { undo, redo, seen } = self.histories.remove(path).unwrap_or_default();
        let seen_valid = !undo.is_empty() || !redo.is_empty();
        *self = Self {
            path: Some(path.to_path_buf()),
            histories: std::mem::take(&mut self.histories),
            epoch: self.epoch + 1,
            ime: self.ime.take(),
            undo,
            redo,
            seen,
            seen_valid,
            after_preamble: true,
            ..Self::default()
        };
    }

    /// Brings colouring, the line index and the line galleys up to date with `text`, and records
    /// an edit made elsewhere as an undo step.
    #[allow(clippy::too_many_arguments)]
    fn sync(
        &mut self,
        ctx: &egui::Context,
        text: &str,
        cache: &mut highlight::Cache,
        index: &mut TextIndex,
        opts: &Options,
        wrap_width: Option<f32>,
    ) {
        index.update(text);
        if self.seen_valid && self.seen != text {
            let (old, new) = (self.seen.as_bytes(), text.as_bytes());
            let mut prefix = crate::text_index::common_prefix(old, new);
            while !text.is_char_boundary(prefix) || !self.seen.is_char_boundary(prefix) {
                prefix -= 1;
            }
            let room = old.len().min(new.len()) - prefix;
            let mut suffix = crate::text_index::common_suffix(old, new, room);
            while !text.is_char_boundary(new.len() - suffix) || !self.seen.is_char_boundary(old.len() - suffix) {
                suffix -= 1;
            }
            let end = new.len() - suffix;
            self.undo.push(Edit {
                at: prefix,
                removed: self.seen[prefix..old.len() - suffix].to_owned(),
                inserted: text[prefix..end].to_owned(),
                before: (old.len() - suffix, old.len() - suffix),
                after: (end, end),
            });
            self.redo.clear();
            self.typing = false;
            if self.preedit.take().is_some() {
                ctx.memory_mut(|memory| memory.interrupt_ime());
            }
        }
        if !self.seen_valid || self.seen != text {
            self.seen.clear();
            self.seen.push_str(text);
            self.seen_valid = true;
        }
        let change = cache.sync(text, opts.typst, opts.font, opts.palette);
        let atlas = ctx.fonts(|fonts| (fonts.atlas_generation(), fonts.font_image_size()));
        let key = hash_of((
            opts.font,
            opts.palette.background.to_array(),
            opts.typst,
            opts.visual,
            wrap_width.map(f32::to_bits),
            atlas,
            ctx.pixels_per_point().to_bits(),
        ));
        let lines = index.line_count();
        if opts.visual && !self.visual {
            self.after_preamble = true;
        }
        self.visual = opts.visual;
        if key != self.layout_key {
            self.layout_key = key;
            self.galleys.clear();
            self.tops.clear();
            self.scan_valid = false;
        }
        let rescan = !self.scan_valid || !matches!(change, highlight::Change::None);
        match change {
            highlight::Change::None => {}
            highlight::Change::Lines { first, old_end, new_len } => {
                let end = old_end.min(self.galleys.len());
                let first = first.min(end);
                self.galleys.splice(first..end, std::iter::repeat_n(None, new_len));
                self.tops.clear();
            }
            highlight::Change::All => {
                self.galleys.clear();
                self.tops.clear();
            }
        }
        if self.galleys.len() != lines {
            self.galleys.resize(lines, None);
            self.tops.clear();
        }
        if opts.visual && !opts.typst {
            if rescan {
                self.rescan(text);
            }
            let generation = opts.pictures.map_or(0, |pictures| pictures.generation);
            if generation != self.pictures_generation {
                // A picture arrived: lay the folds' first lines out again.
                self.pictures_generation = generation;
                for fold in &self.scan.folds {
                    if let Some(slot) = self.galleys.get_mut(fold.lines.start) {
                        *slot = None;
                    }
                }
                self.tops.clear();
            }
        } else if self.scan_valid || !self.scan.folds.is_empty() {
            self.scan = crate::visual::Scan::default();
            self.open_fold = None;
            self.scan_valid = false;
        }
        // The pitch `TextEdit` uses: the height of a laid-out line, rounded to pixels, which can
        // differ a little from the font's row height.
        self.row_height =
            ctx.fonts_mut(|fonts| fonts.layout_job(LayoutJob::simple_singleline("x".into(), opts.font.clone(), opts.palette.text)).rect.height());
        self.wrap_width = wrap_width;
    }

    /// Scans the document again (Visual, LaTeX) and lays out again only the lines whose list place
    /// changed; a change of folds or title lays out everything.
    fn rescan(&mut self, text: &str) {
        let scan = crate::visual::scan_latex(text);
        if scan.folds != self.scan.folds || (&scan.title, &scan.author, &scan.date) != (&self.scan.title, &self.scan.author, &self.scan.date) {
            self.galleys.iter_mut().for_each(|slot| *slot = None);
            self.tops.clear();
        } else {
            for (line, info) in scan.lines.iter().enumerate() {
                if self.scan.lines.get(line) != Some(info)
                    && let Some(slot) = self.galleys.get_mut(line)
                {
                    *slot = None;
                    self.tops.clear();
                }
            }
        }
        self.scan = scan;
        self.scan_valid = true;
        self.open_fold = self.raw_line.and_then(|line| self.scan.fold_of(line));
    }

    fn look<'b>(ctx: &egui::Context, opts: &'b Options) -> crate::visual::Look<'b> {
        let tokens = theme::tokens_ctx(ctx);
        crate::visual::Look { size: opts.font.size + 1.0, palette: opts.palette, accent: tokens.accent_text, chip: tokens.hover }
    }

    /// A line of a closed fold: its first line shows the block, the others take no room.
    fn fold_galley(&mut self, ctx: &egui::Context, line: usize, fold: usize, opts: &Options) -> Arc<Galley> {
        let fold = self.scan.folds[fold].clone();
        let width = self.wrap_width.unwrap_or(f32::INFINITY);
        if line != fold.lines.start {
            let galley = ctx.fonts_mut(|fonts| fonts.layout_job(LayoutJob::simple(String::new(), opts.font.clone(), opts.palette.text, width)));
            self.galleys[line] =
                Some(Slot { galley: galley.clone(), underlined: false, map: Some(Arc::new(vec![0])), height: Some(0.0), block: None });
            return galley;
        }
        let look = Self::look(ctx, opts);
        let has_picture = |asset: &crate::visual_assets::Asset| opts.pictures.and_then(|pictures| pictures.get(asset)).is_some();
        let note = match &fold.kind {
            crate::visual::FoldKind::Math { formula } if !has_picture(&crate::visual_assets::Asset::Math(formula.clone())) => opts.math_note,
            _ => None,
        };
        let mut visual = crate::visual::fold_line(&fold, &look, note);
        visual.job.wrap.max_width = width;
        let asset = match &fold.kind {
            crate::visual::FoldKind::Math { formula } => Some(crate::visual_assets::Asset::Math(formula.clone())),
            crate::visual::FoldKind::Graphic { path } => Some(crate::visual_assets::Asset::Graphic(path.clone())),
            _ => None,
        };
        let picture = asset.as_ref().and_then(|asset| opts.pictures.and_then(|pictures| pictures.get(asset)));
        let mut block = None;
        if let Some((texture, size)) = picture {
            // A figure shows as a thumbnail; a formula at its own size, both within the text width.
            let limit = if matches!(fold.kind, crate::visual::FoldKind::Graphic { .. }) { vec2(360.0, 240.0) } else { vec2(f32::INFINITY, 400.0) };
            let room = vec2((width - 2.0 * BLOCK_PAD).min(limit.x), limit.y);
            let scale = (room.x / size.x).min(room.y / size.y).min(1.0);
            block = Some(Block::Picture { texture, size: size * scale, formula: matches!(fold.kind, crate::visual::FoldKind::Math { .. }) });
        }
        if let crate::visual::FoldKind::Table { rows, spans } = &fold.kind {
            block = Some(Self::table(ctx, rows, spans, width, opts));
        }
        let galley = ctx.fonts_mut(|fonts| fonts.layout_job(visual.job));
        if matches!(fold.kind, crate::visual::FoldKind::Preamble) {
            block = Some(Block::Bar { label: galley.clone() });
        }
        let height = match &block {
            Some(Block::Bar { label }) => Some(label.rect.height().max(self.row_height) + 3.0 * BLOCK_PAD),
            Some(Block::Picture { size, .. }) => Some(size.y + 2.0 * BLOCK_PAD),
            Some(Block::Table { heights, .. }) => Some(heights.iter().sum::<f32>() + 2.0 * BLOCK_PAD),
            None => None,
        };
        self.galleys[line] = Some(Slot { galley: galley.clone(), underlined: false, map: Some(Arc::new(visual.map)), height, block });
        galley
    }

    /// A table's cells laid out, with each column's width and each row's height; the first row,
    /// usually the header, is semibold.
    fn table(ctx: &egui::Context, rows: &[Vec<String>], spans: &[Vec<usize>], width: f32, opts: &Options) -> Block {
        let columns = spans.iter().map(|row| row.iter().sum::<usize>()).max().unwrap_or(1).max(1);
        let cell_width = ((width - 2.0 * BLOCK_PAD) / columns as f32 - 2.0 * BLOCK_PAD).max(40.0);
        let font = FontId::proportional(opts.font.size + 1.0);
        let header = FontId::new(opts.font.size + 1.0, crate::fonts::semibold_family());
        // Every row fills all columns: a short row ends in empty cells.
        let cells: Vec<Vec<(Arc<Galley>, usize)>> = rows
            .iter()
            .zip(spans)
            .enumerate()
            .map(|(row, (texts, spans))| {
                let mut out = Vec::new();
                let mut used = 0;
                for (text, span) in texts.iter().zip(spans) {
                    let span = (*span).min(columns - used.min(columns)).max(1);
                    let font = if row == 0 { header.clone() } else { font.clone() };
                    let room = cell_width * span as f32 + 2.0 * BLOCK_PAD * (span - 1) as f32;
                    out.push((ctx.fonts_mut(|fonts| fonts.layout_job(LayoutJob::simple(text.clone(), font, opts.palette.text, room))), span));
                    used += span;
                }
                while used < columns {
                    out.push((
                        ctx.fonts_mut(|fonts| fonts.layout_job(LayoutJob::simple(String::new(), font.clone(), opts.palette.text, cell_width))),
                        1,
                    ));
                    used += 1;
                }
                out
            })
            .collect();
        // Columns take the width of their one-column cells; a spanning cell that needs more widens
        // the last column it covers.
        let mut widths = vec![2.0 * BLOCK_PAD; columns];
        for row in &cells {
            let mut column = 0;
            for (cell, span) in row {
                if *span == 1 && column < columns {
                    widths[column] = widths[column].max(cell.rect.width() + 2.0 * BLOCK_PAD);
                }
                column += span;
            }
        }
        for row in &cells {
            let mut column = 0;
            for (cell, span) in row {
                let end = (column + span).min(columns);
                let have: f32 = widths[column.min(columns)..end].iter().sum();
                let need = cell.rect.width() + 2.0 * BLOCK_PAD;
                if need > have && end > 0 {
                    widths[end - 1] += need - have;
                }
                column = end;
            }
        }
        let heights = cells.iter().map(|row| row.iter().map(|(cell, _)| cell.rect.height()).fold(0.0, f32::max) + 2.0 * BLOCK_PAD).collect();
        Block::Table { cells, widths, heights }
    }

    fn galley(&mut self, ctx: &egui::Context, cache: &highlight::Cache, line: usize, opts: &Options) -> Arc<Galley> {
        if let Some(slot) = &self.galleys[line] {
            return slot.galley.clone();
        }
        if self.visual
            && !opts.typst
            && let Some(fold) = self.scan.fold_of(line)
            && self.open_fold != Some(fold)
        {
            return self.fold_galley(ctx, line, fold, opts);
        }
        let mut underlined = false;
        let mut map = None;
        let mut height = None;
        // In Visual, the caret's line and the open fold (the block being edited) are source.
        let in_open_fold = self.open_fold.is_some_and(|fold| self.scan.folds[fold].lines.contains(&line));
        let formatted = self.visual && self.raw_line != Some(line) && !in_open_fold;
        let job = match cache.editor_line_job(line, self.wrap_width) {
            Some((_, job)) if formatted => {
                let look = Self::look(ctx, opts);
                let mut visual = if opts.typst {
                    crate::visual::typst_line(&job.text, &look)
                } else {
                    crate::visual::latex_line(&job.text, &look, &self.scan.info(line), &self.scan)
                };
                visual.job.wrap.max_width = self.wrap_width.unwrap_or(f32::INFINITY);
                // A line of markup alone (`\begin{itemize}`, `\centering`) shows nothing and takes
                // no room; a blank source line keeps its height, as a paragraph break.
                if visual.job.text.trim().is_empty() && !job.text.trim().is_empty() {
                    height = Some(0.0);
                }
                map = Some(Arc::new(visual.map));
                visual.job
            }
            Some((start, mut job)) => {
                // The same underline as the classic editor: a stroke in the job's sections.
                let end = start + job.text.len();
                let first = self.spelling.partition_point(|range| range.end <= start);
                let ranges: Vec<Range<usize>> = self.spelling[first..]
                    .iter()
                    .take_while(|range| range.start < end)
                    .map(|range| range.start.max(start) - start..range.end.min(end) - start)
                    .collect();
                underlined = !ranges.is_empty();
                highlight::underline(&mut job, &ranges, opts.spelling_color);
                job
            }
            // The empty line after a final `\n`.
            None => LayoutJob::simple(String::new(), opts.font.clone(), opts.palette.text, self.wrap_width.unwrap_or(f32::INFINITY)),
        };
        let galley = ctx.fonts_mut(|fonts| fonts.layout_job(job));
        self.galleys[line] = Some(Slot { galley: galley.clone(), underlined, map, height, block: None });
        galley
    }

    /// Takes the spelling marks for this frame. Lines that lose or gain a mark are laid out again;
    /// the others keep their galleys.
    fn set_spelling(&mut self, index: &TextIndex, spelling: &[(usize, usize)], color: egui::Color32) {
        let key = hash_of((spelling, color.to_array()));
        if key == self.spelling_key {
            return;
        }
        self.spelling_key = key;
        let mut ranges: Vec<Range<usize>> = spelling
            .iter()
            .map(|(start, end)| index.char_to_byte(*start)..index.char_to_byte(*end))
            .filter(|range| range.start < range.end)
            .collect();
        ranges.sort_by_key(|range| range.start);
        for slot in &mut self.galleys {
            if slot.as_ref().is_some_and(|slot| slot.underlined) {
                *slot = None;
            }
        }
        for range in &ranges {
            for line in index.line_of_byte(range.start)..=index.line_of_byte(range.end).min(self.galleys.len().saturating_sub(1)) {
                self.galleys[line] = None;
            }
        }
        self.spelling = ranges;
    }

    /// Line heights vary (wrapping, or Visual's headings), so line tops are measured.
    fn variable(&self) -> bool {
        self.wrap_width.is_some() || self.visual
    }

    /// In Visual mode, draws `line` (the caret's, while the editor has focus) as source and the
    /// line it leaves formatted; `None` draws every line formatted, as Overleaf does until the
    /// editor is focused.
    fn set_raw_line(&mut self, line: Option<usize>) {
        if !self.visual || self.raw_line == line {
            return;
        }
        for old in [self.raw_line, line].into_iter().flatten() {
            if let Some(slot) = self.galleys.get_mut(old) {
                *slot = None;
            }
        }
        self.raw_line = line;
        // Entering a fold opens it as source; leaving one closes it into its block.
        let fold = line.and_then(|line| self.scan.fold_of(line));
        if fold != self.open_fold {
            for index in [self.open_fold, fold].into_iter().flatten() {
                for line in self.scan.folds[index].lines.clone() {
                    if let Some(slot) = self.galleys.get_mut(line) {
                        *slot = None;
                    }
                }
            }
            self.open_fold = fold;
        }
        self.tops.clear();
    }

    /// The galley column of source byte `byte` in `line` (laid out first): through the shown
    /// characters' source bytes on a formatted line.
    fn char_in_line(&self, text: &str, index: &TextIndex, line: usize, byte: usize) -> usize {
        let bytes = index.line_bytes(line);
        let offset = byte.clamp(bytes.start, bytes.end) - bytes.start;
        match self.galleys.get(line).and_then(Option::as_ref).and_then(|slot| slot.map.as_ref()) {
            Some(map) => map.partition_point(|source| *source < offset),
            None => text[bytes.start..bytes.start + offset].chars().count(),
        }
    }

    /// The source byte of galley column `column` in `line` (laid out first).
    fn byte_in_line(&self, text: &str, index: &TextIndex, line: usize, column: usize) -> usize {
        let bytes = index.line_bytes(line);
        match self.galleys.get(line).and_then(Option::as_ref).and_then(|slot| slot.map.as_ref()) {
            Some(map) => bytes.start + map[column.min(map.len() - 1)],
            None => bytes.start + byte_of_char(&text[bytes], column),
        }
    }

    /// With wrapping, lays out every line once to know where each starts.
    fn ensure_tops(&mut self, ctx: &egui::Context, cache: &highlight::Cache, opts: &Options) {
        if !self.variable() || self.tops.len() == self.galleys.len() + 1 {
            return;
        }
        let mut tops = Vec::with_capacity(self.galleys.len() + 1);
        let mut y = 0.0;
        for line in 0..self.galleys.len() {
            tops.push(y);
            y += self.line_height(ctx, cache, line, opts);
        }
        tops.push(y);
        self.tops = tops;
    }

    /// A line's height: its galley's (at least one row), or a fold's own.
    fn line_height(&mut self, ctx: &egui::Context, cache: &highlight::Cache, line: usize, opts: &Options) -> f32 {
        let galley = self.galley(ctx, cache, line, opts);
        self.galleys[line].as_ref().and_then(|slot| slot.height).unwrap_or_else(|| galley.rect.height().max(self.row_height))
    }

    fn top(&self, line: usize) -> f32 {
        if self.variable() { self.tops[line] } else { line as f32 * self.row_height }
    }

    fn line_at(&self, y: f32) -> usize {
        let last = self.galleys.len().saturating_sub(1);
        if self.variable() {
            self.tops.partition_point(|top| *top <= y).saturating_sub(1).min(last)
        } else {
            ((y / self.row_height).floor().max(0.0) as usize).min(last)
        }
    }

    /// The caret rectangle for byte `byte`, relative to the text origin.
    fn caret(&mut self, ctx: &egui::Context, text: &str, cache: &highlight::Cache, index: &TextIndex, byte: usize, opts: &Options) -> Rect {
        let line = index.line_of_byte(byte);
        let galley = self.galley(ctx, cache, line, opts);
        let chars = self.char_in_line(text, index, line, byte);
        galley.pos_from_cursor(CCursor::new(chars)).translate(vec2(0.0, self.top(line)))
    }

    /// The byte under `pos`, relative to the text origin.
    fn hit(&mut self, ctx: &egui::Context, text: &str, cache: &highlight::Cache, index: &TextIndex, pos: Vec2, opts: &Options) -> usize {
        let line = self.line_at(pos.y);
        let galley = self.galley(ctx, cache, line, opts);
        let cursor = galley.cursor_from_pos(vec2(pos.x, pos.y - self.top(line)));
        self.byte_in_line(text, index, line, cursor.index.into())
    }

    /// Replaces `range` with `insert`, keeping the copy used to notice outside edits in step.
    /// `typed` lets consecutive typed characters merge into one undo step.
    fn replace(&mut self, text: &mut String, range: Range<usize>, insert: &str, record: bool, typed: bool) {
        let removed = text[range.clone()].to_owned();
        text.replace_range(range.clone(), insert);
        self.seen.replace_range(range.clone(), insert);
        let after = range.start + insert.len();
        if record {
            let merge = typed && self.typing && removed.is_empty();
            match self.undo.last_mut() {
                Some(last) if merge && last.removed.is_empty() && last.at + last.inserted.len() == range.start => {
                    last.inserted.push_str(insert);
                    last.after = (after, after);
                }
                _ => self.undo.push(Edit {
                    at: range.start,
                    removed,
                    inserted: insert.to_owned(),
                    before: (self.cursor, self.anchor),
                    after: (after, after),
                }),
            }
            self.redo.clear();
        }
        self.typing = typed && !insert.contains('\n');
        self.cursor = after;
        self.anchor = after;
    }

    fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    /// Undoes (or redoes) one step; `false` when there is none.
    fn step(&mut self, text: &mut String, redo: bool) -> bool {
        let Some(edit) = (if redo { self.redo.pop() } else { self.undo.pop() }) else { return false };
        let (range, insert, cursor) = if redo {
            (edit.at..edit.at + edit.removed.len(), &edit.inserted, edit.after)
        } else {
            (edit.at..edit.at + edit.inserted.len(), &edit.removed, edit.before)
        };
        if range.end > text.len() || !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
            // The history no longer fits the text; drop it rather than corrupt the buffer.
            self.undo.clear();
            self.redo.clear();
            return false;
        }
        text.replace_range(range.clone(), insert);
        self.seen.replace_range(range, insert);
        (self.cursor, self.anchor) = cursor;
        self.typing = false;
        if redo {
            self.undo.push(edit)
        } else {
            self.redo.push(edit)
        }
        true
    }

    /// Undo or redo from a menu or toolbar: applies one step and moves the stored cursor.
    pub(crate) fn undo_redo(&mut self, ctx: &egui::Context, id: Id, text: &mut String, redo: bool) -> bool {
        let mut state = TextEditState::load(ctx, id).unwrap_or_default();
        if let Some(range) = state.cursor.char_range() {
            let (primary, secondary): (usize, usize) = (range.primary.index.into(), range.secondary.index.into());
            self.cursor = byte_of_char(text, primary);
            self.anchor = byte_of_char(text, secondary);
        }
        if !self.step(text, redo) {
            return false;
        }
        let (cursor, anchor) = (text[..self.cursor].chars().count(), text[..self.anchor].chars().count());
        state.cursor.set_char_range(Some(CCursorRange { primary: CCursor::new(cursor), secondary: CCursor::new(anchor), h_pos: None }));
        state.store(ctx, id);
        true
    }

    /// The start of the word left of `at`; at a line start, the end of the line before.
    fn word_left(text: &str, at: usize) -> usize {
        let mut chars = text[..at].char_indices().rev().peekable();
        let mut start = at;
        while let Some((byte, _)) = chars.next_if(|(_, ch)| !is_word(*ch) && *ch != '\n') {
            start = byte;
        }
        if start == at
            && let Some((byte, '\n')) = chars.peek().copied()
        {
            return byte;
        }
        while let Some((byte, _)) = chars.next_if(|(_, ch)| is_word(*ch)) {
            start = byte;
        }
        start
    }

    /// The end of the word right of `at`; at a line end, the start of the line after.
    fn word_right(text: &str, at: usize) -> usize {
        let rest = &text[at..];
        if rest.starts_with('\n') {
            return at + 1;
        }
        let mut chars = rest.char_indices().peekable();
        while chars.next_if(|(_, ch)| !is_word(*ch) && *ch != '\n').is_some() {}
        while chars.next_if(|(_, ch)| is_word(*ch)).is_some() {}
        at + chars.peek().map_or(rest.len(), |(byte, _)| *byte)
    }

    /// Moves the caret one row up or down, keeping its x.
    #[allow(clippy::too_many_arguments)]
    fn vertical(&mut self, ctx: &egui::Context, text: &str, cache: &highlight::Cache, index: &TextIndex, opts: &Options, down: bool) -> usize {
        let line = index.line_of_byte(self.cursor);
        let galley = self.galley(ctx, cache, line, opts);
        let ccursor = CCursor::new(self.char_in_line(text, index, line, self.cursor));
        let x = self.desired_x.unwrap_or_else(|| galley.pos_from_cursor(ccursor).center().x);
        self.desired_x = Some(x);
        let row = galley.layout_from_cursor(ccursor).row;
        let in_line = |galley: &Galley, row: usize| galley.cursor_from_pos(vec2(x, galley.rows[row].rect().center().y));
        let (line, target) = if down && row + 1 < galley.rows.len() {
            (line, in_line(&galley, row + 1))
        } else if !down && row > 0 {
            (line, in_line(&galley, row - 1))
        } else if down && line + 1 < index.line_count() {
            let next = self.galley(ctx, cache, line + 1, opts);
            (line + 1, in_line(&next, 0))
        } else if !down && line > 0 {
            let previous = self.galley(ctx, cache, line - 1, opts);
            (line - 1, in_line(&previous, previous.rows.len() - 1))
        } else {
            return if down { text.len() } else { 0 };
        };
        self.byte_in_line(text, index, line, target.index.into())
    }

    /// The byte one page (`view` points less a row) above or below the caret, by the lines as
    /// they are drawn: a closed fold counts as its block's height, not its source lines, and the
    /// caret keeps its x.
    #[allow(clippy::too_many_arguments)]
    fn page(&mut self, ctx: &egui::Context, text: &str, cache: &highlight::Cache, index: &TextIndex, opts: &Options, view: f32, down: bool) -> usize {
        let caret = self.caret(ctx, text, cache, index, self.cursor, opts);
        let x = *self.desired_x.get_or_insert(caret.center().x);
        let step = (view - self.row_height).max(self.row_height);
        let y = caret.center().y + if down { step } else { -step };
        let lines = self.galleys.len();
        let total = if self.variable() { self.tops.get(lines).copied().unwrap_or_default() } else { lines as f32 * self.row_height };
        if y < 0.0 {
            0
        } else if y >= total {
            text.len()
        } else {
            self.hit(ctx, text, cache, index, vec2(x, y), opts)
        }
    }

    #[allow(clippy::too_many_lines, clippy::too_many_arguments)]
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        id: Id,
        path: &Path,
        text: &mut String,
        cache: &mut highlight::Cache,
        index: &mut TextIndex,
        opts: &Options,
    ) -> Output {
        let ctx = ui.ctx().clone();
        if self.path.as_deref() != Some(path) {
            self.switch_to(path);
        }
        // Visual always wraps, as prose does.
        let wrap_width = (opts.wrap || opts.visual).then(|| (ui.available_width() - SCROLL_BAR - GUTTER - PAD).max(80.0));
        self.sync(&ctx, text, cache, index, opts, wrap_width);
        self.set_spelling(index, opts.spelling, opts.spelling_color);
        self.ensure_tops(&ctx, cache, opts);

        // The cursor lives in egui's text-edit state, where the rest of the app reads and sets it.
        let mut state = TextEditState::load(&ctx, id).unwrap_or_default();
        let (primary, secondary) = state.cursor.char_range().map_or((0, 0), |range| (range.primary.index.into(), range.secondary.index.into()));
        let to_byte = |chars: usize| index.char_to_byte(chars.min(index.char_count()));
        (self.cursor, self.anchor) = (to_byte(primary), to_byte(secondary));
        if self.preedit.as_ref().is_some_and(|range| range.end > text.len()) {
            self.preedit = None;
        }
        if std::mem::take(&mut self.after_preamble)
            && self.visual
            && !opts.typst
            && (self.cursor, self.anchor) == (0, 0)
            && let Some(fold) = self.scan.folds.first().filter(|fold| matches!(fold.kind, crate::visual::FoldKind::Preamble))
            && fold.lines.end < index.line_count()
        {
            let body = index.line_bytes(fold.lines.end).start;
            (self.cursor, self.anchor) = (body, body);
        }
        let has_focus = opts.interactive && ctx.memory(|memory| memory.has_focus(id));
        self.set_raw_line(has_focus.then(|| index.line_of_byte(self.cursor)));
        self.ensure_tops(&ctx, cache, opts);

        let lines = self.galleys.len();
        let height = if self.variable() { self.tops[lines] } else { lines as f32 * self.row_height };
        let char_width = ctx.fonts_mut(|fonts| fonts.glyph_width(opts.font, 'x'));
        let width = if self.variable() {
            ui.available_width()
        } else {
            ui.available_width().max(GUTTER + index.longest_line() as f32 * char_width + 2.0 * PAD + SCROLL_BAR)
        };
        let (rect, _) = ui.allocate_exact_size(vec2(width, height + 2.0 * PAD), Sense::hover());
        let sense = if opts.interactive { Sense::click_and_drag() } else { Sense::hover() };
        let response = ui.interact(rect, id, sense);
        let origin = rect.min + vec2(GUTTER, PAD);
        if response.hovered() && opts.interactive {
            ctx.set_cursor_icon(CursorIcon::Text);
        }

        let viewport = ctx.viewport_id();
        let frame_nr = ctx.cumulative_frame_nr_for(viewport);
        let target = ImeTarget::new(id, self.epoch);
        let mut ime = self.ime.take().unwrap_or_default();
        let mut changed = false;
        let mut moved = false;

        // Pointer: press places the caret (Shift extends), drag selects, double and triple click
        // select a word and a line.
        if opts.interactive
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let hit = self.hit(&ctx, text, cache, index, pointer - origin, opts);
            let shift = ui.input(|input| input.modifiers.shift);
            if response.triple_clicked() {
                let bytes = index.line_bytes(index.line_of_byte(hit));
                (self.anchor, self.cursor) = (bytes.start, (bytes.end + 1).min(text.len()));
            } else if response.double_clicked() {
                (self.anchor, self.cursor) = (Self::word_left(text, hit.min(Self::word_right(text, hit))), Self::word_right(text, hit));
            } else if ui.input(|input| input.pointer.primary_pressed()) {
                response.request_focus();
                self.cursor = hit;
                if !shift {
                    self.anchor = hit;
                }
            } else if response.dragged() {
                self.cursor = hit;
            }
            self.desired_x = None;
            self.typing = false;
            if self.preedit.take().is_some() {
                ctx.memory_mut(|memory| memory.interrupt_ime());
            }
        }

        // Screen readers: set the whole value, replace the selection, or move the selection, by
        // positions in the text runs given out last frame.
        if opts.interactive {
            let requests: Vec<accesskit::ActionRequest> = ui.input(|input| {
                input
                    .events
                    .iter()
                    .filter_map(|event| match event {
                        Event::AccessKitActionRequest(request)
                            if request.target_node == id.accesskit_id() && request.target_tree == accesskit::TreeId::ROOT =>
                        {
                            Some(request.clone())
                        }
                        _ => None,
                    })
                    .collect()
            });
            for request in requests {
                match (request.action, request.data) {
                    (accesskit::Action::SetValue, Some(accesskit::ActionData::Value(value))) => {
                        self.replace(text, 0..text.len(), &value, true, false);
                    }
                    (accesskit::Action::ReplaceSelectedText, Some(accesskit::ActionData::Value(value))) => {
                        self.replace(text, self.selection(), &value, true, false);
                    }
                    (accesskit::Action::SetTextSelection, Some(accesskit::ActionData::SetTextSelection(selection))) => {
                        let anchor = self.byte_at(&ctx, text, cache, index, &selection.anchor, opts);
                        let focus = self.byte_at(&ctx, text, cache, index, &selection.focus, opts);
                        if let (Some(anchor), Some(focus)) = (anchor, focus) {
                            (self.anchor, self.cursor) = (anchor, focus);
                            self.typing = false;
                            moved = true;
                        }
                        continue;
                    }
                    _ => continue,
                }
                changed = true;
                moved = true;
                if self.preedit.take().is_some() {
                    ctx.memory_mut(|memory| memory.interrupt_ime());
                }
                ime.note_application_change(viewport, frame_nr, target);
                self.sync(&ctx, text, cache, index, opts, wrap_width);
                self.set_spelling(index, &[], opts.spelling_color);
                self.ensure_tops(&ctx, cache, opts);
            }
        }

        let focused = opts.interactive && ctx.memory(|memory| memory.has_focus(id));
        if !focused {
            // A composition ends with the focus; its text stays as typed.
            self.preedit = None;
        }
        if focused {
            ctx.memory_mut(|memory| {
                memory.set_focus_lock_filter(id, EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: opts.escape })
            });
            let events = ui.input(|input| input.events.clone());
            let word_key = |modifiers: egui::Modifiers| if cfg!(target_os = "macos") { modifiers.alt } else { modifiers.ctrl };
            for event in &events {
                let mut mutated = false;
                let mut ime_receipt = None;
                match event {
                    Event::Text(typed) if !typed.is_empty() && !typed.chars().any(char::is_control) && self.preedit.is_none() => {
                        self.replace(text, self.selection(), typed, true, true);
                        mutated = true;
                    }
                    Event::Paste(pasted) => {
                        let pasted = pasted.replace("\r\n", "\n");
                        self.replace(text, self.selection(), &pasted, true, false);
                        mutated = true;
                    }
                    Event::Copy | Event::Cut => {
                        let selected = self.selection();
                        if !selected.is_empty() {
                            ctx.copy_text(text[selected.clone()].to_owned());
                            if matches!(event, Event::Cut) {
                                self.replace(text, selected, "", true, false);
                                mutated = true;
                            }
                        }
                    }
                    Event::Ime(ime_event) => {
                        let committed =
                            |editor: &Self, text: &str| ImeMutationStamp::from_committed(text, editor.cursor, editor.anchor, editor.preedit.clone());
                        match ime_event {
                            ImeEvent::Preedit { text: preedit, .. } | ImeEvent::Commit(preedit)
                                if (preedit.is_empty() && self.preedit.is_none()) || preedit == "\n" || preedit == "\r" => {}
                            ImeEvent::Preedit { text: preedit, .. } => {
                                let range = self.preedit.take().unwrap_or_else(|| self.selection());
                                let start = range.start;
                                self.replace(text, range, preedit, false, false);
                                if !preedit.is_empty() {
                                    self.preedit = Some(start..start + preedit.len());
                                }
                                mutated = true;
                            }
                            ImeEvent::Commit(commit) => {
                                let receipt_before = committed(self, text);
                                let range = self.preedit.take().unwrap_or_else(|| self.selection());
                                self.replace(text, range.clone(), "", false, false);
                                self.replace(text, range.start..range.start, commit, true, false);
                                ime_receipt = Some((receipt_before, committed(self, text)));
                                mutated = true;
                            }
                            ImeEvent::DeleteSurrounding { before_chars, after_chars } => {
                                let receipt_before = committed(self, text);
                                let around = self.preedit.clone().unwrap_or(self.cursor..self.cursor);
                                let start = around.start - text[..around.start].chars().rev().take(*before_chars).map(char::len_utf8).sum::<usize>();
                                let end = around.end + text[around.end..].chars().take(*after_chars).map(char::len_utf8).sum::<usize>();
                                self.delete_around(text, start..around.start, around.end..end);
                                ime_receipt = Some((receipt_before, committed(self, text)));
                                mutated = true;
                            }
                            ImeEvent::DeleteSurroundingBytes { before_bytes, after_bytes } => {
                                let receipt_before = committed(self, text);
                                let around = self.preedit.clone().unwrap_or(self.cursor..self.cursor);
                                let mut start = around.start.saturating_sub(*before_bytes);
                                while !text.is_char_boundary(start) {
                                    start -= 1;
                                }
                                let mut end = (around.end + after_bytes).min(text.len());
                                while !text.is_char_boundary(end) {
                                    end += 1;
                                }
                                self.delete_around(text, start..around.start, around.end..end);
                                ime_receipt = Some((receipt_before, committed(self, text)));
                                mutated = true;
                            }
                            #[expect(deprecated)]
                            ImeEvent::Enabled | ImeEvent::Disabled => {}
                        }
                    }
                    Event::Key { key, pressed: true, modifiers, .. } if self.preedit.is_none() => {
                        let shift = modifiers.shift;
                        let selected = self.selection();
                        let mut caret = None;
                        match key {
                            Key::Enter if modifiers.is_none() || shift => {
                                self.replace(text, selected, "\n", true, false);
                                mutated = true;
                            }
                            Key::Tab if modifiers.is_none() => {
                                self.replace(text, selected, "\t", true, true);
                                mutated = true;
                            }
                            Key::Backspace | Key::Delete => {
                                let range = if !selected.is_empty() {
                                    selected
                                } else if *key == Key::Backspace {
                                    let start = if word_key(*modifiers) {
                                        Self::word_left(text, self.cursor)
                                    } else {
                                        self.cursor - text[..self.cursor].chars().next_back().map_or(0, char::len_utf8)
                                    };
                                    start..self.cursor
                                } else {
                                    let end = if word_key(*modifiers) {
                                        Self::word_right(text, self.cursor)
                                    } else {
                                        self.cursor + text[self.cursor..].chars().next().map_or(0, char::len_utf8)
                                    };
                                    self.cursor..end
                                };
                                if !range.is_empty() {
                                    self.replace(text, range, "", true, false);
                                    mutated = true;
                                }
                            }
                            Key::ArrowLeft | Key::ArrowRight => {
                                let right = *key == Key::ArrowRight;
                                caret = Some(if !shift && !selected.is_empty() {
                                    if right { selected.end } else { selected.start }
                                } else if word_key(*modifiers) {
                                    if right { Self::word_right(text, self.cursor) } else { Self::word_left(text, self.cursor) }
                                } else if right {
                                    self.cursor + text[self.cursor..].chars().next().map_or(0, char::len_utf8)
                                } else {
                                    self.cursor - text[..self.cursor].chars().next_back().map_or(0, char::len_utf8)
                                });
                                self.desired_x = None;
                            }
                            Key::ArrowUp | Key::ArrowDown => {
                                caret = Some(self.vertical(&ctx, text, cache, index, opts, *key == Key::ArrowDown));
                            }
                            Key::PageUp | Key::PageDown => {
                                caret = Some(self.page(&ctx, text, cache, index, opts, ui.clip_rect().height(), *key == Key::PageDown));
                            }
                            Key::Home | Key::End => {
                                let end = *key == Key::End;
                                caret = Some(if modifiers.command {
                                    if end { text.len() } else { 0 }
                                } else {
                                    let bytes = index.line_bytes(index.line_of_byte(self.cursor));
                                    if end { bytes.end } else { bytes.start }
                                });
                                self.desired_x = None;
                            }
                            Key::A if modifiers.command => {
                                (self.anchor, self.cursor) = (0, text.len());
                                moved = true;
                            }
                            Key::Z | Key::Y if modifiers.command => {
                                mutated = self.step(text, *key == Key::Y || shift);
                            }
                            _ => {}
                        }
                        if let Some(caret) = caret {
                            self.cursor = caret;
                            if !shift {
                                self.anchor = caret;
                            }
                            self.typing = false;
                            moved = true;
                        }
                    }
                    _ => {}
                }
                if mutated {
                    changed = true;
                    moved = true;
                    if !matches!(event, Event::Key { key: Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown, .. }) {
                        self.desired_x = None;
                    }
                    match ime_receipt {
                        Some((before, after)) => {
                            ime.note_input_method_apply(viewport, frame_nr, target, before, after);
                        }
                        None if !matches!(event, Event::Ime(_)) => {
                            ime.note_application_change(viewport, frame_nr, target);
                        }
                        None => {}
                    }
                    self.sync(&ctx, text, cache, index, opts, wrap_width);
                    // The marks belong to the checked text; an edit drops them, as it does in the
                    // classic editor from the next frame on.
                    self.set_spelling(index, &[], opts.spelling_color);
                    self.ensure_tops(&ctx, cache, opts);
                }
            }
        }

        // The caret may have moved to another line: draw that one as source.
        self.set_raw_line(ctx.memory(|memory| memory.has_focus(id)).then(|| index.line_of_byte(self.cursor)));
        self.ensure_tops(&ctx, cache, opts);
        // Paint the lines on screen: active line, selection, text, pre-edit underline, numbers.
        let painter = ui.painter_at(rect.intersect(ui.clip_rect()));
        let visible = ui.clip_rect().intersect(rect);
        let lines = self.galleys.len();
        let first = self.line_at(visible.top() - origin.y);
        let last = self.line_at(visible.bottom() - origin.y);
        let cursor_line = index.line_of_byte(self.cursor);
        let selected = self.selection();
        let selection_fill = ui.visuals().selection.bg_fill;
        for line in first..=last.min(lines.saturating_sub(1)) {
            let galley = self.galley(&ctx, cache, line, opts);
            let top = origin.y + self.top(line);
            let line_height = self.line_height(&ctx, cache, line, opts);
            if line_height == 0.0 {
                // A line folded into the block above.
                continue;
            }
            if line == cursor_line {
                painter.rect_filled(Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), line_height)), 0.0, theme::editor_active_line(ui));
            }
            let bytes = index.line_bytes(line);
            // A closed fold's block: a selection that reaches into it covers the whole block,
            // painted over it below, not the characters of its stand-in text.
            let closed = self.visual.then(|| self.scan.fold_of(line)).flatten().filter(|fold| self.open_fold != Some(*fold));
            let block_selected = closed.is_some_and(|fold| {
                let lines = &self.scan.folds[fold].lines;
                let range = index.line_bytes(lines.start).start..index.line_bytes(lines.end - 1).end;
                !selected.is_empty() && selected.start <= range.end && selected.end >= range.start
            });
            let to_chars = |byte: usize| self.char_in_line(text, index, line, byte);
            let spans = if closed.is_some() { Vec::new() } else { vec![(selected.clone(), None), (self.preedit.clone().unwrap_or(0..0), Some(()))] };
            for (span, underline) in spans {
                if span.is_empty() || span.end < bytes.start || span.start > bytes.end {
                    continue;
                }
                let (from, to) = (to_chars(span.start), to_chars(span.end));
                let past_end = span.end > bytes.end;
                let mut row_start = 0;
                for row in &galley.rows {
                    let row_end = row_start + usize::from(row.char_count_excluding_newline());
                    if to >= row_start && from <= row_end && (from < to || past_end) {
                        let left = galley.pos_from_cursor(CCursor::new(from.max(row_start))).left();
                        let right = if past_end && row_end <= to {
                            row.rect().right() + char_width / 2.0
                        } else {
                            galley.pos_from_cursor(CCursor::new(to.min(row_end))).left()
                        };
                        let y = top + row.pos.y;
                        let area = Rect::from_min_max(pos2(origin.x + left, y), pos2(origin.x + right, y + row.size.y));
                        if underline.is_some() {
                            painter.line_segment([area.left_bottom(), area.right_bottom()], egui::Stroke::new(1.0, opts.palette.text));
                        } else {
                            painter.rect_filled(area, 0.0, selection_fill);
                        }
                    }
                    row_start = row_end + 1;
                }
            }
            let block = self.galleys[line].as_ref().and_then(|slot| slot.block.clone());
            // The folded preamble is a disclosure button of its own: Tab reaches it, Enter, Space,
            // a click or a screen reader's press opens the preamble (the caret moves into it).
            let mut bar = (false, false);
            if let Some(Block::Bar { label }) = &block
                && opts.interactive
            {
                let area = self.bar_rect(ui, pos2(origin.x, top), label);
                let button = ui.interact(area, id.with("preamble-disclosure"), Sense::click());
                let name = label.text().to_owned();
                button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                ui.ctx().accesskit_node_builder(button.id, |node| node.set_expanded(false));
                if button.hovered() {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
                if button.clicked() {
                    let start = index.line_bytes(line).start;
                    (self.cursor, self.anchor) = (start, start);
                    self.desired_x = None;
                    moved = true;
                    ctx.memory_mut(|memory| memory.request_focus(id));
                    ctx.request_repaint();
                }
                bar = (button.hovered(), button.has_focus());
            }
            match block {
                Some(block) => self.paint_block(ui, &painter, &block, pos2(origin.x, top), opts, bar),
                None => {
                    painter.galley(pos2(origin.x, top), galley, opts.palette.text);
                }
            }
            if block_selected {
                let area = Rect::from_min_size(pos2(origin.x, top), vec2(self.wrap_width.unwrap_or(rect.width()), line_height));
                painter.rect_filled(area, theme::radius::SM, selection_fill.gamma_multiply(0.7));
            }
            let number_color = if line == cursor_line { opts.palette.text } else { opts.palette.gutter };
            painter.text(pos2(origin.x - 12.0, top), Align2::RIGHT_TOP, (line + 1).to_string(), opts.font.clone(), number_color);
        }
        let gutter_x = origin.x - 6.0;
        painter
            .line_segment([pos2(gutter_x, visible.top()), pos2(gutter_x, visible.bottom())], egui::Stroke::new(1.0, theme::editor_gutter_line(ui)));

        let caret = self.caret(&ctx, text, cache, index, self.cursor, opts).translate(origin.to_vec2());
        if focused {
            let stroke = ui.visuals().text_cursor.stroke;
            painter.line_segment([caret.center_top(), caret.center_bottom()], stroke);
            if moved {
                ui.scroll_to_rect(caret.expand2(vec2(PAD, self.row_height)), None);
            }
            let committed = CommittedText::new(text, self.cursor, self.anchor);
            let committed = match self.preedit.clone() {
                Some(range) => committed.with_preedit(range),
                None => committed,
            };
            let observation =
                ImeObservation::new(frame_nr, ctx.cumulative_pass_nr_for(viewport), target).purpose(IMEPurpose::Normal).committed(Some(committed));
            if let Some(update) = ime.observe(viewport, Some(observation)) {
                let to_global = ctx.layer_transform_to_global(ui.layer_id()).unwrap_or_default();
                ctx.output_mut(|output| {
                    output.ime = Some(IMEOutput {
                        owner: update.owner,
                        context_generation: update.context_generation,
                        purpose: update.purpose,
                        rect: to_global * rect,
                        cursor_rect: to_global * caret,
                        should_interrupt_composition: false,
                        reset_request: None,
                        change_cause: update.change_cause,
                        surrounding_text: update.surrounding_text,
                    });
                });
            }
        } else {
            ime.observe(viewport, None);
        }
        self.ime = Some(ime);
        let mut lines: Vec<usize> = (first..=last.min(lines.saturating_sub(1))).collect();
        for byte in [self.cursor, self.anchor] {
            let line = index.line_of_byte(byte);
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
        lines.sort_unstable();
        self.update_accesskit(&ctx, id, text, cache, index, &lines, origin, opts);

        let (cursor, anchor) = (index.byte_to_char(self.cursor), index.byte_to_char(self.anchor));
        state.cursor.set_char_range(Some(CCursorRange { primary: CCursor::new(cursor), secondary: CCursor::new(anchor), h_pos: None }));
        state.store(&ctx, id);
        let mut response = response;
        if changed {
            response.mark_changed();
        }
        self.wanted.clear();
        if self.visual {
            // Include cached folds too: layout only runs when a galley is invalidated.
            for (index, fold) in self.scan.folds.iter().enumerate() {
                if self.open_fold == Some(index) || fold.lines.start > last || fold.lines.end <= first {
                    continue;
                }
                let asset = match &fold.kind {
                    crate::visual::FoldKind::Math { formula } => crate::visual_assets::Asset::Math(formula.clone()),
                    crate::visual::FoldKind::Graphic { path } => crate::visual_assets::Asset::Graphic(path.clone()),
                    _ => continue,
                };
                self.wanted.push(asset);
            }
        }
        Output { response, changed, cursor: focused.then_some((cursor, anchor)), caret: Some(caret), wanted: std::mem::take(&mut self.wanted) }
    }

    /// The column of `byte` in its line's galley: (line, row, column within the row).
    #[allow(clippy::too_many_arguments)]
    /// Paints a fold's picture or table with its top-left at `at`, centred in the text width.
    /// Where the folded preamble's bar is drawn for a line whose top-left is `at`.
    fn bar_rect(&self, ui: &Ui, at: egui::Pos2, label: &Galley) -> Rect {
        let width = self.wrap_width.unwrap_or(ui.available_width());
        Rect::from_min_size(pos2(at.x, at.y + BLOCK_PAD / 2.0), vec2(width, label.rect.height().max(self.row_height) + 2.0 * BLOCK_PAD))
    }

    /// `bar`: whether the preamble bar is under the pointer and has keyboard focus.
    fn paint_block(&self, ui: &Ui, painter: &egui::Painter, block: &Block, at: egui::Pos2, opts: &Options, bar: (bool, bool)) {
        let width = self.wrap_width.unwrap_or(ui.available_width());
        match block {
            Block::Bar { label } => {
                let tokens = theme::tokens_ctx(ui.ctx());
                let rect = self.bar_rect(ui, at, label);
                let (hovered, focused) = bar;
                // A quiet disclosure row: a hairline box, the label, a chevron; the item hover
                // under the pointer, the focus ring with keyboard focus.
                let fill = if hovered { tokens.hover } else { tokens.hover.gamma_multiply(0.5) };
                let edge = if focused { egui::Stroke::new(2.0, tokens.focus_ring) } else { egui::Stroke::new(1.0, tokens.separator) };
                painter.rect(rect, theme::radius::MD, fill, edge, egui::StrokeKind::Inside);
                painter.galley(pos2(rect.left() + 2.0 * BLOCK_PAD, rect.center().y - label.rect.height() / 2.0), label.clone(), opts.palette.text);
                let chevron = Rect::from_center_size(pos2(rect.right() - 2.0 * BLOCK_PAD - 7.0, rect.center().y), vec2(14.0, 14.0));
                crate::widgets::paint_symbol(ui, crate::icons::CHEVRON_DOWN, chevron, tokens.text_secondary);
            }
            Block::Picture { texture, size, formula } => {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                if *formula {
                    let left = at.x + ((width - size.x) / 2.0).max(BLOCK_PAD);
                    let rect = Rect::from_min_size(pos2(left, at.y + BLOCK_PAD), *size);
                    painter.image(*texture, rect, uv, opts.palette.text);
                } else {
                    let rect = Rect::from_min_size(pos2(at.x, at.y + BLOCK_PAD), *size);
                    painter.image(*texture, rect, uv, egui::Color32::WHITE);
                    let tokens = theme::tokens_ctx(ui.ctx());
                    painter.rect_stroke(rect, theme::radius::SM, egui::Stroke::new(1.0, tokens.separator), egui::StrokeKind::Outside);
                }
            }
            Block::Table { cells, widths, heights } => {
                let total = widths.iter().sum::<f32>();
                // At the text's left edge, as prose: only display math is centred.
                let left = at.x;
                let top = at.y + BLOCK_PAD;
                let rule = egui::Stroke::new(1.0, opts.palette.gutter.gamma_multiply(0.6));
                let outer = Rect::from_min_size(pos2(left, top), vec2(total, heights.iter().sum()));
                painter.rect_stroke(outer, theme::radius::SM, rule, egui::StrokeKind::Inside);
                let mut y = top;
                for (row, height) in cells.iter().zip(heights) {
                    let mut x = left;
                    let mut column = 0;
                    for (cell, span) in row {
                        painter.galley(pos2(x + BLOCK_PAD, y + BLOCK_PAD), cell.clone(), opts.palette.text);
                        let end = (column + span).min(widths.len());
                        x += widths[column.min(widths.len())..end].iter().sum::<f32>();
                        column = end;
                        // No rule inside a cell that spans columns.
                        if x < outer.right() - 1.0 {
                            painter.vline(x, y..=y + height, rule);
                        }
                    }
                    y += height;
                    if y < outer.bottom() - 1.0 {
                        painter.hline(left..=left + total, y, rule);
                    }
                }
            }
        }
    }

    fn layout_of(
        &mut self,
        ctx: &egui::Context,
        text: &str,
        cache: &highlight::Cache,
        index: &TextIndex,
        byte: usize,
        opts: &Options,
    ) -> (usize, usize, usize) {
        let line = index.line_of_byte(byte);
        let galley = self.galley(ctx, cache, line, opts);
        let layout = galley.layout_from_cursor(CCursor::new(self.char_in_line(text, index, line, byte)));
        (line, layout.row, layout.column.into())
    }

    /// Where `byte` is for a screen reader: a text run and a char index in it.
    #[allow(clippy::too_many_arguments)]
    fn text_position(
        &mut self,
        ctx: &egui::Context,
        id: Id,
        text: &str,
        cache: &highlight::Cache,
        index: &TextIndex,
        byte: usize,
        opts: &Options,
    ) -> accesskit::TextPosition {
        let (line, row, column) = self.layout_of(ctx, text, cache, index, byte, opts);
        let galley = self.galley(ctx, cache, line, opts);
        let newline = line + 1 < index.line_count() && row + 1 == galley.rows.len();
        let runs = row_runs(&galley.rows[row], newline);
        let run = runs.iter().position(|run| column <= run.end).unwrap_or(runs.len() - 1);
        accesskit::TextPosition { node: run_id(id, line, row, run).accesskit_id(), character_index: column - runs[run].start }
    }

    /// The byte a screen reader's text position points at, if it names a run we gave it.
    #[allow(clippy::too_many_arguments)]
    fn byte_at(
        &mut self,
        ctx: &egui::Context,
        text: &str,
        cache: &highlight::Cache,
        index: &TextIndex,
        position: &accesskit::TextPosition,
        opts: &Options,
    ) -> Option<usize> {
        let (line, row, run_start) = *self.runs.get(&position.node)?;
        if line >= index.line_count() {
            return None;
        }
        let galley = self.galley(ctx, cache, line, opts);
        let row_start: usize = galley.rows.get(..row)?.iter().map(|row| row.glyphs.len()).sum();
        let shown = galley.rows.iter().map(|row| row.glyphs.len()).sum::<usize>();
        let column = (row_start + run_start + position.character_index).min(shown);
        Some(self.byte_in_line(text, index, line, column))
    }

    /// Gives screen readers the text runs of `lines` (in order) and the selection, as egui's
    /// text widgets do for a whole galley. Only the lines asked for get nodes.
    #[allow(clippy::too_many_arguments)]
    fn update_accesskit(
        &mut self,
        ctx: &egui::Context,
        id: Id,
        text: &str,
        cache: &highlight::Cache,
        index: &TextIndex,
        lines: &[usize],
        origin: egui::Pos2,
        opts: &Options,
    ) {
        let selection = ctx.accesskit_node_builder(id, |_| ()).is_some().then(|| {
            (self.text_position(ctx, id, text, cache, index, self.anchor, opts), self.text_position(ctx, id, text, cache, index, self.cursor, opts))
        });
        let Some((anchor, focus)) = selection else {
            self.runs.clear();
            return;
        };
        ctx.accesskit_node_builder(id, |node| {
            node.set_role(accesskit::Role::MultilineTextInput);
            if opts.interactive {
                node.add_action(accesskit::Action::SetValue);
                node.add_action(accesskit::Action::ReplaceSelectedText);
                node.add_action(accesskit::Action::SetTextSelection);
            } else {
                node.set_read_only();
            }
            node.set_value(text);
            node.set_text_selection(accesskit::TextSelection { anchor, focus });
        });
        self.runs.clear();
        for &line in lines {
            let galley = self.galley(ctx, cache, line, opts);
            let top = origin + vec2(0.0, self.top(line));
            let last_row = galley.rows.len() - 1;
            for (row_index, row) in galley.rows.iter().enumerate() {
                // A wrapped row starts at a word boundary; a line's first row gets one from
                // AccessKit itself.
                let mut after_word = row_index > 0;
                let mut word_starts = Vec::new();
                for (at, glyph) in row.glyphs.iter().enumerate() {
                    let word = is_word(glyph.chr);
                    if word && after_word {
                        word_starts.push(at);
                    }
                    after_word = !word;
                }
                let newline = row_index == last_row && line + 1 < index.line_count();
                let runs = row_runs(row, newline);
                let row_rect = row.rect_without_leading_space();
                for (run_index, run) in runs.iter().enumerate() {
                    let glyphs = &row.glyphs[run.start..run.end.min(row.glyphs.len())];
                    let rtl = glyphs.first().is_some_and(|glyph| glyph.is_rtl());
                    let (x0, x1) = if glyphs.is_empty() {
                        (row_rect.min.x - row.pos.x, row_rect.max.x - row.pos.x)
                    } else {
                        glyphs.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(x0, x1), glyph| (x0.min(glyph.pos.x), x1.max(glyph.max_x())))
                    };
                    let mut value = String::with_capacity(run.len());
                    let (mut lengths, mut positions, mut widths) = (Vec::new(), Vec::new(), Vec::new());
                    for glyph in glyphs {
                        lengths.push(glyph.chr.len_utf8() as u8);
                        value.push(glyph.chr);
                        positions.push(if rtl { x1 - glyph.max_x() } else { glyph.pos.x - x0 });
                        widths.push(glyph.advance_width);
                    }
                    if glyphs.len() < run.len() {
                        value.push('\n');
                        lengths.push(1);
                        positions.push(x1 - x0);
                        widths.push(0.0);
                    }
                    let node_id = run_id(id, line, row_index, run_index);
                    self.runs.insert(node_id.accesskit_id(), (line, row_index, run.start));
                    ctx.register_accesskit_parent(node_id, id);
                    let bounds =
                        Rect::from_min_max(pos2(row.pos.x + x0, row_rect.min.y), pos2(row.pos.x + x1, row_rect.max.y)).translate(top.to_vec2());
                    ctx.accesskit_node_builder(node_id, |node| {
                        node.set_role(accesskit::Role::TextRun);
                        node.set_text_direction(if rtl { accesskit::TextDirection::RightToLeft } else { accesskit::TextDirection::LeftToRight });
                        if run_index > 0 {
                            node.set_previous_on_line(run_id(id, line, row_index, run_index - 1).accesskit_id());
                        }
                        if run_index + 1 < runs.len() {
                            node.set_next_on_line(run_id(id, line, row_index, run_index + 1).accesskit_id());
                        }
                        node.set_bounds(accesskit::Rect {
                            x0: bounds.min.x.into(),
                            y0: bounds.min.y.into(),
                            x1: bounds.max.x.into(),
                            y1: bounds.max.y.into(),
                        });
                        node.set_value(value);
                        node.set_character_lengths(lengths);
                        node.set_character_positions(positions);
                        node.set_character_widths(widths);
                        node.set_word_starts(
                            word_starts.iter().filter(|start| run.contains(start)).map(|start| (start - run.start) as u8).collect::<Vec<u8>>(),
                        );
                    });
                }
            }
        }
    }

    /// Deletes `before` and `after` around the caret or pre-edit, as the IME asked.
    fn delete_around(&mut self, text: &mut String, before: Range<usize>, after: Range<usize>) {
        let shift = before.len();
        let (cursor, anchor) = (self.cursor, self.anchor);
        self.replace(text, after, "", true, false);
        self.replace(text, before, "", true, false);
        (self.cursor, self.anchor) = (cursor - shift, anchor - shift);
        if let Some(preedit) = &mut self.preedit {
            *preedit = preedit.start - shift..preedit.end - shift;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One editor in a headless context, shown at 600 × 400.
    struct Rig {
        ctx: egui::Context,
        editor: LineEditor,
        cache: highlight::Cache,
        index: TextIndex,
        text: String,
        path: PathBuf,
        id: Id,
        copied: Vec<String>,
        spelling: Vec<(usize, usize)>,
        visual: bool,
        ime: Option<IMEOutput>,
        accesskit: Option<accesskit::TreeUpdate>,
        wanted: Vec<crate::visual_assets::Asset>,
    }

    impl Rig {
        fn new(text: &str) -> Self {
            let ctx = crate::fonts::test_context();
            let mut rig = Self {
                ctx,
                editor: LineEditor::default(),
                cache: highlight::Cache::default(),
                index: TextIndex::default(),
                text: text.to_owned(),
                path: PathBuf::from("main.tex"),
                id: Id::unique("line-editor-test"),
                spelling: Vec::new(),
                visual: false,
                copied: Vec::new(),
                ime: None,
                accesskit: None,
                wanted: Vec::new(),
            };
            rig.frame(vec![]);
            rig.ctx.memory_mut(|memory| memory.request_focus(rig.id));
            rig.frame(vec![]);
            rig
        }

        fn frame(&mut self, events: Vec<Event>) -> bool {
            let palette = highlight::Palette::from_visuals(&egui::Visuals::dark());
            let font = FontId::monospace(13.0);
            let spelling = self.spelling.clone();
            let options = Options {
                font: &font,
                palette: &palette,
                typst: false,
                wrap: false,
                interactive: true,
                escape: false,
                spelling: &spelling,
                spelling_color: egui::Color32::RED,
                visual: self.visual,
                pictures: None,
                math_note: None,
            };
            let mut changed = false;
            let mut wanted = Vec::new();
            let input = egui::RawInput { events, screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 400.0))), ..Default::default() };
            let (editor, cache, index, text, path, id) = (&mut self.editor, &mut self.cache, &mut self.index, &mut self.text, &self.path, self.id);
            let mut output = self.ctx.run_ui(input, |ui| {
                egui::ScrollArea::both().show(ui, |ui| {
                    let result = editor.show(ui, id, path, text, cache, index, &options);
                    changed = result.changed;
                    wanted = result.wanted;
                });
            });
            output.textures_delta.clear();
            for command in &output.platform_output.commands {
                if let egui::OutputCommand::CopyText(copied) = command {
                    self.copied.push(copied.clone());
                }
            }
            self.wanted = wanted;
            self.ime = output.platform_output.ime.clone();
            self.accesskit = output.platform_output.accesskit_update.take();
            changed
        }

        /// The stored cursor and anchor, as char offsets.
        fn cursor(&self) -> (usize, usize) {
            let range = TextEditState::load(&self.ctx, self.id).and_then(|state| state.cursor.char_range()).unwrap();
            (range.primary.index.into(), range.secondary.index.into())
        }

        fn place(&mut self, chars: usize) {
            let mut state = TextEditState::load(&self.ctx, self.id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(chars))));
            state.store(&self.ctx, self.id);
        }

        fn key(&mut self, key: Key, modifiers: egui::Modifiers) -> bool {
            self.frame(vec![
                Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers },
                Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers },
            ])
        }
    }

    const NONE: egui::Modifiers = egui::Modifiers::NONE;
    const COMMAND: egui::Modifiers =
        egui::Modifiers { ctrl: !cfg!(target_os = "macos"), mac_cmd: cfg!(target_os = "macos"), command: true, alt: false, shift: false };
    const WORD: egui::Modifiers = egui::Modifiers {
        ctrl: !cfg!(target_os = "macos"),
        alt: cfg!(target_os = "macos"),
        command: !cfg!(target_os = "macos"),
        mac_cmd: false,
        shift: false,
    };

    #[test]
    fn typing_inserts_at_the_cursor_and_undo_takes_back_the_word() {
        let mut rig = Rig::new("ab\ncd");
        rig.place(1);
        assert!(rig.frame(vec![Event::Text("x".into())]));
        assert!(rig.frame(vec![Event::Text("y".into())]));
        assert_eq!(rig.text, "axyb\ncd");
        assert_eq!(rig.cursor(), (3, 3));
        rig.key(Key::Enter, NONE);
        assert_eq!(rig.text, "axy\nb\ncd");
        // Enter starts a new undo step; the two typed letters are one.
        rig.key(Key::Z, COMMAND);
        assert_eq!(rig.text, "axyb\ncd");
        rig.key(Key::Z, COMMAND);
        assert_eq!(rig.text, "ab\ncd");
        assert_eq!(rig.cursor(), (1, 1));
        rig.key(Key::Y, COMMAND);
        assert_eq!(rig.text, "axyb\ncd");
    }

    #[test]
    fn keys_move_select_and_delete() {
        let mut rig = Rig::new("one two\nthree");
        rig.place(4);
        rig.key(Key::ArrowDown, NONE);
        assert_eq!(rig.cursor().0, 12, "down keeps the column");
        rig.key(Key::ArrowUp, NONE);
        assert_eq!(rig.cursor().0, 4);
        rig.key(Key::End, NONE);
        assert_eq!(rig.cursor().0, 7);
        rig.key(Key::Backspace, WORD);
        assert_eq!(rig.text, "one \nthree");
        rig.key(Key::Home, NONE);
        rig.key(Key::ArrowRight, egui::Modifiers::SHIFT);
        rig.key(Key::ArrowRight, egui::Modifiers::SHIFT);
        assert_eq!(rig.cursor(), (2, 0));
        rig.frame(vec![Event::Text("ạ".into())]);
        assert_eq!(rig.text, "ạe \nthree");
        rig.key(Key::Delete, NONE);
        assert_eq!(rig.text, "ạ \nthree");
        rig.key(Key::A, COMMAND);
        rig.key(Key::Backspace, NONE);
        assert_eq!(rig.text, "");
    }

    #[test]
    fn copy_cut_and_paste() {
        let mut rig = Rig::new("hello world");
        rig.key(Key::ArrowRight, WORD.plus(egui::Modifiers::SHIFT));
        assert_eq!(rig.cursor(), (5, 0));
        rig.frame(vec![Event::Copy]);
        rig.frame(vec![Event::Cut]);
        assert_eq!(rig.copied, ["hello", "hello"]);
        assert_eq!(rig.text, " world");
        rig.key(Key::End, NONE);
        rig.frame(vec![Event::Paste("\r\nx".into())]);
        assert_eq!(rig.text, " world\nx");
    }

    #[test]
    fn a_vietnamese_composition_commits_once_and_reports_surrounding_text() {
        let mut rig = Rig::new("Xin ");
        rig.place(4);
        let preedit = |text: &str| Event::Ime(ImeEvent::Preedit { text: text.into(), active_range_chars: None });
        for step in ["c", "ch", "cha", "chà"] {
            assert!(rig.frame(vec![preedit(step)]));
            assert_eq!(rig.text, format!("Xin {step}"));
        }
        // The pre-edit is not committed text: the platform sees only what is typed for good.
        let ime = rig.ime.clone().expect("the focused editor reports to the IME");
        assert_eq!(ime.surrounding_text.available().unwrap().text, "Xin ");
        rig.frame(vec![Event::Ime(ImeEvent::Commit("chào".into()))]);
        assert_eq!(rig.text, "Xin chào");
        assert_eq!(rig.cursor(), (8, 8));
        let ime = rig.ime.clone().unwrap();
        assert_eq!(ime.surrounding_text.available().unwrap().text, "Xin chào");
        assert_eq!(ime.change_cause, egui::output::ImeChangeCause::InputMethod);
        // Pre-edit steps leave no undo history; the commit is one step.
        rig.key(Key::Z, COMMAND);
        assert_eq!(rig.text, "Xin ");
        // An empty pre-edit cancels a composition.
        rig.frame(vec![preedit("d")]);
        rig.frame(vec![preedit("")]);
        assert_eq!(rig.text, "Xin ");
    }

    #[test]
    fn each_file_keeps_its_own_undo_history() {
        let mut rig = Rig::new("main");
        let show = |rig: &mut Rig, path: &str, text: &str| {
            rig.path = PathBuf::from(path);
            text.clone_into(&mut rig.text);
            rig.place(text.chars().count());
            rig.frame(vec![]);
        };
        show(&mut rig, "main.tex", "main");
        rig.frame(vec![Event::Text("!".into())]);
        let main = rig.text.clone();
        show(&mut rig, "other.tex", "other");
        rig.frame(vec![Event::Text("?".into())]);
        let other = rig.text.clone();
        assert_eq!((main.as_str(), other.as_str()), ("main!", "other?"));
        // Back to the first file: its typing is undone, not the other file's.
        show(&mut rig, "main.tex", &main);
        rig.key(Key::Z, COMMAND);
        assert_eq!(rig.text, "main");
        show(&mut rig, "other.tex", &other);
        rig.key(Key::Z, COMMAND);
        assert_eq!(rig.text, "other");
        rig.key(Key::Y, COMMAND);
        assert_eq!(rig.text, "other?");
        // A change made while the file was away (a reload, a replace in all files) is one step.
        show(&mut rig, "main.tex", "MAIN");
        rig.key(Key::Z, COMMAND);
        assert_eq!(rig.text, "main");
        rig.key(Key::Z, COMMAND);
        assert_eq!(rig.text, "main", "nothing older than the first edit");
    }

    #[test]
    fn spelling_marks_lay_out_only_the_lines_they_touch() {
        let mut rig = Rig::new("one\ntwo\nthree");
        let galleys = |rig: &Rig| -> Vec<(Arc<Galley>, bool)> {
            rig.editor.galleys.iter().map(|slot| slot.as_ref().map(|slot| (slot.galley.clone(), slot.underlined)).unwrap()).collect()
        };
        let plain = galleys(&rig);
        rig.spelling = vec![(4, 7)];
        rig.frame(vec![]);
        let marked = galleys(&rig);
        assert!(Arc::ptr_eq(&plain[0].0, &marked[0].0) && Arc::ptr_eq(&plain[2].0, &marked[2].0), "unmarked lines keep their galleys");
        assert!(marked[1].1 && !marked[0].1 && !marked[2].1);
        let vertices = |galley: &Galley| galley.rows.iter().map(|row| row.visuals.mesh.vertices.len()).sum::<usize>();
        assert!(vertices(&marked[1].0) > vertices(&plain[1].0), "the underline is drawn");
        // The check result goes away: the line is laid out plain again.
        rig.spelling.clear();
        rig.frame(vec![]);
        let cleared = galleys(&rig);
        assert!(!cleared[1].1 && Arc::ptr_eq(&marked[0].0, &cleared[0].0));
        // Typing drops the marks in the same frame: they belong to the checked text.
        rig.spelling = vec![(4, 7)];
        rig.frame(vec![]);
        rig.place(0);
        rig.frame(vec![Event::Text("x".into())]);
        assert!(galleys(&rig).iter().all(|(_, underlined)| !underlined));
    }

    #[test]
    fn screen_readers_read_the_lines_and_move_the_selection() {
        use accesskit::{Action, ActionData, ActionRequest, Role, TextPosition, TextSelection, TreeId};
        let mut rig = Rig::new("ab\nשלום x\nend");
        rig.ctx.enable_accesskit();
        rig.place(4);
        rig.frame(vec![]);
        let update = rig.accesskit.take().expect("AccessKit is on");
        let node = |id: accesskit::NodeId| update.nodes.iter().find(|(node, _)| *node == id).map(|(_, node)| node.clone());
        let editor = node(rig.id.accesskit_id()).unwrap();
        assert_eq!(editor.role(), Role::MultilineTextInput);
        let runs: Vec<(accesskit::NodeId, accesskit::Node)> =
            editor.children().iter().filter_map(|&id| node(id).map(|run| (id, run))).filter(|(_, run)| run.role() == Role::TextRun).collect();
        // The runs spell out the text, line breaks included, in order.
        let read: String = runs.iter().map(|(_, run)| run.value().unwrap()).collect();
        assert_eq!(read, rig.text);
        assert!(runs.iter().any(|(_, run)| run.text_direction() == Some(accesskit::TextDirection::RightToLeft)));
        // The selection points at the caret: char 1 of the Hebrew word on line 2.
        let selection = editor.text_selection().unwrap();
        let focus = runs.iter().find(|(id, _)| *id == selection.focus.node).unwrap();
        assert!(focus.1.value().unwrap().starts_with('ש') && selection.focus.character_index == 1, "{selection:?}");
        // A screen reader selects "ab" in the first run, then types over it.
        let first = runs[0].0;
        let target = rig.id.accesskit_id();
        let request =
            |action, data| Event::AccessKitActionRequest(ActionRequest { action, target_tree: TreeId::ROOT, target_node: target, data: Some(data) });
        let select =
            TextSelection { anchor: TextPosition { node: first, character_index: 0 }, focus: TextPosition { node: first, character_index: 2 } };
        rig.frame(vec![request(Action::SetTextSelection, ActionData::SetTextSelection(select))]);
        assert_eq!(rig.cursor(), (2, 0));
        assert!(rig.frame(vec![request(Action::ReplaceSelectedText, ActionData::Value("cd".into()))]));
        assert_eq!(rig.text, "cd\nשלום x\nend");
        assert!(rig.frame(vec![request(Action::SetValue, ActionData::Value("new".into()))]));
        assert_eq!(rig.text, "new");
        rig.key(Key::Z, COMMAND);
        rig.key(Key::Z, COMMAND);
        assert_eq!(rig.text, "ab\nשלום x\nend");
    }

    #[test]
    fn visual_mode_formats_other_lines_and_edits_the_source() {
        let source = "\\begin{document}\n\\section{Intro}\nA \\textbf{bold} word\n\\end{document}";
        let mut rig = Rig::new(source);
        rig.visual = true;
        // The caret on line 3 ("A \textbf{bold} word"): that line is source, the heading is formatted.
        let line3 = source.find("A \\textbf").unwrap();
        rig.place(source[..line3].chars().count());
        rig.frame(vec![]);
        let shown = |rig: &Rig, line: usize| rig.editor.galleys[line].as_ref().map(|slot| (slot.galley.text().to_owned(), slot.map.is_some()));
        assert_eq!(shown(&rig, 1), Some(("Intro".to_owned(), true)));
        assert_eq!(shown(&rig, 2), Some(("A \\textbf{bold} word".to_owned(), false)));
        // Up from the start of line 3 lands on the heading's first shown letter: the source byte
        // after `\section{`, not column 0 of the source.
        rig.key(Key::ArrowUp, NONE);
        let heading = source.find("Intro").unwrap();
        assert_eq!(rig.cursor().0, source[..heading].chars().count());
        // Now the heading is source and line 3 formatted.
        assert_eq!(shown(&rig, 1), Some(("\\section{Intro}".to_owned(), false)));
        assert_eq!(shown(&rig, 2), Some(("A bold word".to_owned(), true)));
        // Typing edits the source itself.
        rig.frame(vec![Event::Text("My ".into())]);
        assert!(rig.text.contains("\\section{My Intro}"));
        // Away from the caret the preamble folds into one summary line.
        assert!(shown(&rig, 0).is_some_and(|(text, _)| text == "Show document preamble"));
    }

    #[test]
    fn a_file_opened_in_visual_starts_with_the_preamble_folded() {
        let source = "\\documentclass{article}\n\\usepackage{x}\n\\begin{document}\nBody\n\\end{document}";
        let mut rig = Rig::new(source);
        rig.visual = true;
        rig.frame(vec![]);
        // The caret went to the first body line, so the preamble is one folded bar.
        assert_eq!(rig.cursor().0, source.find("Body").unwrap());
        assert!(rig.editor.galleys[0].as_ref().is_some_and(|slot| slot.galley.text() == "Show document preamble"));
    }

    #[test]
    fn page_down_moves_by_what_is_drawn_not_by_folded_source_lines() {
        // A formula with 100 source lines that shows as one line while folded, then prose.
        let formula = format!("\\begin{{equation}}\nx\n{}\\end{{equation}}", "\n".repeat(100));
        let after: String = (0..60).map(|n| format!("After {n}\n")).collect();
        let source = format!("Before\n{formula}\n{after}");
        let mut rig = Rig::new(&source);
        rig.visual = true;
        rig.place(0);
        rig.frame(vec![]);
        rig.key(Key::PageDown, NONE);
        let byte = rig.text.char_indices().nth(rig.cursor().0).map_or(rig.text.len(), |(byte, _)| byte);
        let line = rig.text[..byte].matches('\n').count();
        // Past the fold (lines 1..=103), well into the prose: about one 400-point page of it.
        assert!(line > 110, "PageDown stopped at line {line}");
        // PageUp comes back above the fold.
        rig.key(Key::PageUp, NONE);
        assert_eq!(rig.cursor().0, 0);
    }

    #[test]
    fn visual_asset_requests_survive_cached_layout_and_stop_when_fold_opens() {
        let source = "Before\n\\begin{equation}\nx\n\\end{equation}\nAfter";
        let mut rig = Rig::new(source);
        rig.visual = true;
        rig.place(0);
        rig.frame(vec![]);
        assert_eq!(rig.wanted.len(), 1);
        let wanted = rig.wanted.clone();
        rig.frame(vec![]);
        assert_eq!(rig.wanted, wanted);
        rig.place(source.find("x\n").unwrap());
        rig.frame(vec![]);
        assert!(rig.wanted.is_empty());
    }

    #[test]
    fn a_fold_is_one_block_until_the_caret_enters_it() {
        let source = "\\begin{document}\nBefore\n\\begin{equation}\n  E = mc^2\n\\end{equation}\nAfter\n\\end{document}";
        let mut rig = Rig::new(source);
        rig.visual = true;
        rig.place(source.find("After").unwrap());
        rig.frame(vec![]);
        let height = |rig: &Rig, line: usize| rig.editor.galleys[line].as_ref().and_then(|slot| slot.height);
        // Closed: the first line shows the formula as text (no picture yet), the others take no room.
        assert_eq!(rig.editor.galleys[2].as_ref().unwrap().galley.text().trim_start_matches('\u{2003}'), "E = mc^2");
        assert_eq!(height(&rig, 3), Some(0.0));
        assert_eq!(height(&rig, 4), Some(0.0));
        assert_eq!(rig.editor.top(5), rig.editor.top(3));
        assert_eq!(rig.editor.open_fold, None);
        // Up from "After" enters the fold at its last line: the whole block opens as source.
        rig.key(Key::ArrowUp, NONE);
        assert_eq!(rig.cursor().0, source.find("\\end{equation}").unwrap());
        assert_eq!(rig.editor.galleys[3].as_ref().unwrap().galley.text(), "  E = mc^2");
        assert_eq!(height(&rig, 3), None);
        // Typing inside edits the source.
        rig.frame(vec![Event::Text("x".into())]);
        assert!(rig.text.contains("\\end{equation}x") || rig.text.contains("x\\end{equation}"));
    }

    #[test]
    fn an_edit_made_elsewhere_is_one_undo_step() {
        let mut rig = Rig::new("text");
        rig.text = "\\textbf{text}".into();
        rig.frame(vec![]);
        rig.key(Key::Z, COMMAND);
        assert_eq!(rig.text, "text");
    }
}
