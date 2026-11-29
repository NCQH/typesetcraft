//! Source highlighting for the egui editor.

use std::{ops::Range, sync::Arc};

use egui::{
    Color32, FontId, Galley, Stroke, TextFormat,
    text::{ByteIndex, LayoutJob, LayoutSection},
};

pub(crate) use crate::theme::Palette;

/// What a line hands to the next: whether it ends inside math or a verbatim block. Highlighting
/// a line depends only on its text and this state, which lets an edit re-colour from the changed
/// line and stop as soon as a later line is unchanged and starts in the same state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LineState {
    math: bool,
    verbatim: bool,
}

/// A coloured run inside one line: byte range relative to the line start, and its colour.
type Run = (usize, usize, Color32);

/// Colours one LaTeX line (including its `\n`) starting in `state`; returns the state after it.
fn latex_line(line: &str, mut state: LineState, palette: &Palette, runs: &mut Vec<Run>) -> LineState {
    if state.verbatim {
        runs.push((0, line.len(), palette.comment));
        if line.contains("\\end{verbatim}") || line.contains("\\end{Verbatim}") {
            state.verbatim = false;
        }
        return state;
    }
    if line.trim_start().starts_with('%') {
        runs.push((0, line.len(), palette.comment));
        return state;
    }
    // Neighbouring runs of one colour merge, so the job holds as few sections as possible.
    let mut push = |from: usize, to: usize, color: Color32| {
        if from >= to {
            return;
        }
        match runs.last_mut() {
            Some(last) if last.1 == from && last.2 == color => last.1 = to,
            _ => runs.push((from, to, color)),
        }
    };
    let mut index = 0;
    while index < line.len() {
        let rest = &line[index..];
        let Some(ch) = rest.chars().next() else { break };
        match ch {
            '%' => {
                push(index, line.len(), palette.comment);
                index = line.len();
            }
            '\\' => {
                let command_end = command_end(rest);
                let name = rest[..command_end].trim_start_matches('\\');
                if name == "begin" || name == "end" {
                    let after = &rest[command_end..];
                    let (group, consumed) = leading_group(after);
                    push(index, index + command_end, palette.command);
                    if let Some(group) = group {
                        let group_start = index + command_end + consumed - group.len();
                        push(index + command_end, group_start, palette.text);
                        push(group_start, group_start + group.len(), palette.environment);
                        index += command_end + consumed;
                    } else {
                        index += command_end;
                    }
                    if name == "begin" && group.is_some_and(|g| g.contains("verbatim") || g.contains("Verbatim")) {
                        state.verbatim = true;
                    }
                } else if name == "[" || name == "]" {
                    push(index, index + command_end, palette.math);
                    state.math = name == "[";
                    index += command_end;
                } else {
                    push(index, index + command_end, palette.command);
                    index += command_end;
                }
            }
            '$' => {
                let token = if rest.starts_with("$$") { 2 } else { 1 };
                push(index, index + token, palette.math);
                state.math = !state.math;
                index += token;
            }
            '{' | '}' => {
                push(index, index + 1, palette.punctuation);
                index += 1;
            }
            '&' if state.math => {
                push(index, index + 1, palette.math);
                index += 1;
            }
            _ => {
                let next = rest.char_indices().skip(1).find_map(|(offset, c)| matches!(c, '%' | '\\' | '$' | '{' | '}').then_some(offset));
                let end = next.unwrap_or(rest.len());
                push(index, index + end, if state.math { palette.math } else { palette.text });
                index += end;
            }
        }
    }
    state
}

/// Colours one Typst line: comments and headings, nothing carried to the next line.
/// ponytail: only line comments and markup headings, not a Typst parser.
fn typst_line(line: &str, state: LineState, palette: &Palette, runs: &mut Vec<Run>) -> LineState {
    let color = if line.trim_start().starts_with("//") {
        palette.comment
    } else if typst_heading(line).is_some() {
        palette.command
    } else {
        palette.text
    };
    if !line.is_empty() {
        runs.push((0, line.len(), color));
    }
    state
}

fn section(from: usize, to: usize, font: &FontId, color: Color32) -> LayoutSection {
    LayoutSection {
        leading_space: 0.0,
        byte_range: ByteIndex(from)..ByteIndex(to),
        format: TextFormat { font_id: font.clone(), color, ..Default::default() },
    }
}

/// One highlighted line of the cached text.
#[derive(Clone, Copy)]
struct Line {
    start: usize,
    state_in: LineState,
    /// Index of the line's first section in the job.
    first_section: usize,
}

/// A highlighted document that can be updated after an edit without re-colouring all of it.
struct Highlighted {
    typst: bool,
    font: FontId,
    palette: Palette,
    job: LayoutJob,
    lines: Vec<Line>,
    /// Lines coloured by the last update (the rest were reused).
    recoloured: usize,
    /// Which lines changed since the line galleys were last brought up to date.
    change: Change,
}

/// How the lines changed since [`Cache::galley`] last laid them out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Change {
    #[default]
    None,
    /// Old lines `first..old_end` became `new_len` new lines starting at `first`.
    Lines { first: usize, old_end: usize, new_len: usize },
    /// Anything else: every line is new.
    All,
}

impl Highlighted {
    fn new(text: &str, typst: bool, font: &FontId, palette: &Palette) -> Self {
        let mut this =
            Self { typst, font: font.clone(), palette: *palette, job: LayoutJob::default(), lines: Vec::new(), recoloured: 0, change: Change::All };
        this.job.wrap.max_width = f32::INFINITY;
        this.colour_from(text, 0, LineState::default());
        this.job.text = text.to_owned();
        this
    }

    /// Colours `text` from the line at byte `start` in `state` up to `stop` (exclusive), or to
    /// the end when `stop` says nothing matches. `stop(at, state)` reports whether the line at
    /// `at` can be reused from before the edit. Returns where colouring stopped.
    fn colour_lines(
        &mut self,
        text: &str,
        start: usize,
        mut state: LineState,
        mut stop: impl FnMut(usize, LineState) -> bool,
    ) -> (Vec<Line>, Vec<LayoutSection>, usize) {
        let (mut lines, mut sections, mut runs) = (Vec::new(), Vec::new(), Vec::new());
        let colour = if self.typst { typst_line } else { latex_line };
        let mut at = start;
        while at < text.len() && !stop(at, state) {
            let end = text[at..].find('\n').map_or(text.len(), |newline| at + newline + 1);
            lines.push(Line { start: at, state_in: state, first_section: sections.len() });
            runs.clear();
            state = colour(&text[at..end], state, &self.palette, &mut runs);
            sections.extend(runs.iter().map(|&(from, to, color)| section(at + from, at + to, &self.font, color)));
            at = end;
        }
        self.recoloured = lines.len();
        (lines, sections, at)
    }

    fn colour_from(&mut self, text: &str, start: usize, state: LineState) {
        let (lines, sections, _) = self.colour_lines(text, start, state, |_, _| false);
        self.lines = lines;
        self.job.sections = sections;
    }

    /// Brings the colouring up to date with `text`. Lines before the edit are kept as they are;
    /// lines from the edit on are re-coloured until one lies in the unchanged tail and starts in
    /// the same state as before; from there the old colours are kept and only shifted.
    fn update(&mut self, text: &str) {
        let old = &self.job.text;
        if old.as_str() == text {
            return;
        }
        let prefix = crate::text_index::common_prefix(old.as_bytes(), text.as_bytes());
        let room = old.len().min(text.len()) - prefix;
        let suffix = crate::text_index::common_suffix(old.as_bytes(), text.as_bytes(), room);
        let delta = text.len() as isize - old.len() as isize;
        let tail_start = text.len() - suffix;
        // The first line the edit touches; every line before it keeps its colours.
        let first = self.lines.partition_point(|line| line.start <= prefix).saturating_sub(1);
        let (start, state) = self.lines.get(first).map_or((0, LineState::default()), |line| (line.start, line.state_in));
        let old_lines = std::mem::take(&mut self.lines);
        let mut resume = None;
        let (new_lines, new_sections, _) = self.colour_lines(text, start, state, |at, state| {
            if at < tail_start {
                return false;
            }
            let found = old_lines.binary_search_by_key(&(at as isize - delta), |line| line.start as isize).ok();
            resume = found.filter(|found| old_lines[*found].state_in == state);
            resume.is_some()
        });
        let mut lines = old_lines;
        let sections = &mut self.job.sections;
        let keep = lines.get(first).map_or(sections.len(), |line| line.first_section);
        let (old_end_line, old_end_section) = match resume {
            Some(found) => (found, lines[found].first_section),
            None => (lines.len(), sections.len()),
        };
        // Shift the reused tail in place, then splice the re-coloured lines in.
        let section_delta = (keep + new_sections.len()) as isize - old_end_section as isize;
        for section in &mut sections[old_end_section..] {
            let range = &mut section.byte_range;
            *range = ByteIndex((range.start.0 as isize + delta) as usize)..ByteIndex((range.end.0 as isize + delta) as usize);
        }
        for line in &mut lines[old_end_line..] {
            line.start = (line.start as isize + delta) as usize;
            line.first_section = (line.first_section as isize + section_delta) as usize;
        }
        let new_lines: Vec<Line> = new_lines.into_iter().map(|line| Line { first_section: line.first_section + keep, ..line }).collect();
        sections.splice(keep..old_end_section, new_sections);
        let edit = Change::Lines { first: first.min(old_end_line), old_end: old_end_line, new_len: new_lines.len() };
        // Two edits between layouts are not merged; the next layout redoes every line.
        self.change = if self.change == Change::None { edit } else { Change::All };
        lines.splice(first.min(old_end_line)..old_end_line, new_lines);
        self.lines = lines;
        self.job.text.clear();
        self.job.text.push_str(text);
    }
}

/// The editor's colouring and layout, kept between frames. The layouter runs every frame: an
/// unchanged text returns the last galley, and an edit re-colours only from the changed line.
#[derive(Default)]
pub(crate) struct Cache {
    highlighted: Option<Highlighted>,
    galley_key: u64,
    galley: Option<Arc<Galley>>,
    lines: Option<LineGalleys>,
}

/// One galley per line, joined into the galley `TextEdit` shows. An edit lays out only the lines
/// it changed and joins the rest as they were.
struct LineGalleys {
    /// Font, colours, wrap width, atlas and scale the lines were laid out with.
    key: u64,
    lines: Vec<Arc<Galley>>,
    joined: Arc<Galley>,
}

/// The job for line `index` alone, split as egui's galley cache splits a text into paragraphs: a
/// line's `\n` is left out, except on the last line, which keeps it.
fn line_job(job: &LayoutJob, lines: &[Line], index: usize, wrap: Option<f32>, keep_last_newline: bool) -> LayoutJob {
    let line = lines[index];
    let next = lines.get(index + 1);
    let start = line.start;
    let mut end = next.map_or(job.text.len(), |next| next.start - 1);
    if !keep_last_newline && next.is_none() && job.text[start..end].ends_with('\n') {
        end -= 1;
    }
    let last_section = next.map_or(job.sections.len(), |next| next.first_section);
    let mut sections = Vec::new();
    for section in &job.sections[line.first_section..last_section] {
        let range = &section.byte_range;
        if range.end <= ByteIndex(start) {
            continue;
        }
        if ByteIndex(end) < range.start {
            break;
        }
        sections.push(LayoutSection {
            leading_space: if ByteIndex(start) <= range.start { section.leading_space } else { 0.0 },
            byte_range: range.start.saturating_sub(start)..range.end.min(ByteIndex(end)).saturating_sub(start),
            format: section.format.clone(),
        });
    }
    let mut wrapping = job.wrap.clone();
    if let Some(width) = wrap {
        wrapping.max_width = width;
    }
    LayoutJob {
        text: job.text[start..end].to_owned(),
        sections,
        wrap: wrapping,
        first_row_min_height: if index == 0 { job.first_row_min_height } else { 0.0 },
        ..job_settings(job)
    }
}

/// `job`'s settings without its text and sections, for building a line's job from it.
fn job_settings(job: &LayoutJob) -> LayoutJob {
    LayoutJob {
        text: String::new(),
        sections: Vec::new(),
        wrap: job.wrap.clone(),
        language: job.language.clone(),
        break_on_newline: job.break_on_newline,
        direction: job.direction,
        halign: job.halign,
        halign_min_is_start: job.halign_min_is_start,
        justify: job.justify,
        first_row_min_height: job.first_row_min_height,
        round_output_to_gui: job.round_output_to_gui,
        keep_trailing_whitespace: job.keep_trailing_whitespace,
    }
}

/// `slot`'s highlight brought up to date with `text`, or a new one when the settings changed.
fn highlighted<'a>(slot: &'a mut Option<Highlighted>, text: &str, typst: bool, font: &FontId, palette: &Palette) -> &'a mut Highlighted {
    let highlighted = match slot.take() {
        Some(mut done) if done.typst == typst && done.font == *font && done.palette == *palette => {
            done.update(text);
            done
        }
        _ => Highlighted::new(text, typst, font, palette),
    };
    slot.insert(highlighted)
}

fn hash_of(value: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl Cache {
    /// The highlighted job for `text`.
    pub(crate) fn job(&mut self, text: &str, typst: bool, font: &FontId, palette: &Palette) -> &LayoutJob {
        &highlighted(&mut self.highlighted, text, typst, font, palette).job
    }

    /// Brings the colouring up to date with `text` and reports which lines changed since the
    /// last call (for an editor that keeps its own line galleys).
    pub(crate) fn sync(&mut self, text: &str, typst: bool, font: &FontId, palette: &Palette) -> Change {
        std::mem::take(&mut highlighted(&mut self.highlighted, text, typst, font, palette).change)
    }

    /// Where line `index` starts (in bytes) and its job without the `\n`, wrapped at `wrap` when
    /// given.
    pub(crate) fn editor_line_job(&self, index: usize, wrap: Option<f32>) -> Option<(usize, LayoutJob)> {
        let highlighted = self.highlighted.as_ref()?;
        let line = highlighted.lines.get(index)?;
        Some((line.start, line_job(&highlighted.job, &highlighted.lines, index, wrap, false)))
    }

    /// The laid-out galley for `text`, wrapped at `wrap` when given. Only the lines an edit
    /// changed are laid out again; the others keep their galleys.
    ///
    /// Each line is laid out on its own, as egui's galley cache does when `TextEdit` lays out a
    /// whole text, so the result is the same. One difference: with `TextDirection::Auto` egui
    /// gives a line without strong characters the direction of the line before it; here such a
    /// line decides alone.
    pub(crate) fn line_galley(
        &mut self,
        ctx: &egui::Context,
        text: &str,
        typst: bool,
        font: &FontId,
        palette: &Palette,
        wrap: Option<f32>,
    ) -> Arc<Galley> {
        let atlas = ctx.fonts(|fonts| (fonts.atlas_generation(), fonts.font_image_size()));
        let key = hash_of((typst, font, palette.background.to_array(), wrap.map(f32::to_bits), atlas, ctx.pixels_per_point().to_bits()));
        let highlighted = highlighted(&mut self.highlighted, text, typst, font, palette);
        let change = std::mem::take(&mut highlighted.change);
        let (job, lines) = (&highlighted.job, &highlighted.lines);
        if lines.len() < 2 {
            // One line: nothing to split, lay it out whole.
            self.lines = None;
            let mut job = job.clone();
            if let Some(width) = wrap {
                job.wrap.max_width = width;
            }
            return ctx.fonts_mut(|fonts| fonts.layout_job(job));
        }
        let cached = self.lines.take().filter(|cached| cached.key == key);
        let (mut galleys, redo) = match (cached, change) {
            (Some(cached), Change::None) => {
                let joined = cached.joined.clone();
                self.lines = Some(cached);
                return joined;
            }
            (Some(cached), Change::Lines { mut first, old_end, mut new_len }) => {
                // Lines deleted at the end make the line before them the last, which keeps its `\n`.
                if old_end == cached.lines.len() && new_len == 0 && first > 0 {
                    first -= 1;
                    new_len = 1;
                }
                let mut galleys = cached.lines;
                galleys.splice(first..old_end.max(first), std::iter::empty());
                (galleys, first..first + new_len)
            }
            _ => (Vec::new(), 0..lines.len()),
        };
        let fresh: Vec<Arc<Galley>> =
            ctx.fonts_mut(|fonts| redo.clone().map(|index| fonts.layout_job(line_job(job, lines, index, wrap, true))).collect());
        galleys.splice(redo.start..redo.start, fresh);
        debug_assert_eq!(galleys.len(), lines.len());
        // The joined galley's job carries the text and one section: the lines hold the real
        // formatting, and egui skips painting a galley whose job has no sections at all.
        let mut whole = job_settings(job);
        whole.text = text.to_owned();
        whole.sections = vec![section(0, text.len(), font, palette.text)];
        if let Some(width) = wrap {
            whole.wrap.max_width = width;
        }
        let joined = Arc::new(Galley::concat(Arc::new(whole), &galleys, galleys[0].pixels_per_point));
        self.lines = Some(LineGalleys { key, lines: galleys, joined: joined.clone() });
        joined
    }

    /// The laid-out galley for `text`. `extra` keys everything `finish` adds to the job (wrap
    /// width, underlines); when neither the text nor `extra` changed, the last galley is returned
    /// without copying or laying out anything.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn galley(
        &mut self,
        ctx: &egui::Context,
        text: &str,
        typst: bool,
        font: &FontId,
        palette: &Palette,
        extra: u64,
        finish: impl FnOnce(&mut LayoutJob),
    ) -> Arc<Galley> {
        // A kept galley points into the font atlas it was laid out in; a rebuilt or resized atlas
        // (new glyphs, new sizes) needs a fresh layout, as egui's own galley cache does.
        let atlas = ctx.fonts(|fonts| (fonts.atlas_generation(), fonts.font_image_size()));
        let galley_key = hash_of((text, typst, font, palette.background.to_array(), extra, atlas));
        if let Some(galley) = self.galley.as_ref().filter(|_| self.galley_key == galley_key) {
            return galley.clone();
        }
        self.lines = None;
        let mut job = self.job(text, typst, font, palette).clone();
        finish(&mut job);
        let galley = ctx.fonts_mut(|fonts| fonts.layout_job(job));
        self.galley_key = galley_key;
        self.galley = Some(galley.clone());
        galley
    }
}

/// Build a layout job for LaTeX source. Comments, commands, environments and math delimiters
/// get colours; the text itself is preserved byte for byte.
#[cfg(test)]
pub fn highlight(text: &str, font: FontId, palette: &Palette) -> LayoutJob {
    Highlighted::new(text, false, &font, palette).job
}

#[cfg(test)]
pub fn highlight_typst(text: &str, font: FontId, palette: &Palette) -> LayoutJob {
    Highlighted::new(text, true, &font, palette).job
}

pub fn typst_heading(line: &str) -> Option<(u8, &str)> {
    let line = line.trim_start();
    let rest = line.trim_start_matches('=');
    let level = line.len() - rest.len();
    let title = rest.trim();
    (level > 0 && rest.starts_with(char::is_whitespace) && !title.is_empty()).then_some((level.min(6) as u8, title))
}

/// Add an underline to the byte ranges without changing the job's text or other formatting.
pub fn underline(job: &mut LayoutJob, ranges: &[Range<usize>], color: Color32) {
    if ranges.is_empty() {
        return;
    }
    let old = std::mem::take(&mut job.sections);
    let mut sections = Vec::with_capacity(old.len());
    for section in old {
        let start = section.byte_range.start.0;
        let end = section.byte_range.end.0;
        let mut cuts = vec![start, end];
        for range in ranges {
            if range.start > start && range.start < end {
                cuts.push(range.start);
            }
            if range.end > start && range.end < end {
                cuts.push(range.end);
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        for (index, pair) in cuts.windows(2).enumerate() {
            let (from, to) = (pair[0], pair[1]);
            if from >= to {
                continue;
            }
            let mut format = section.format.clone();
            if ranges.iter().any(|range| range.start < to && range.end > from) {
                format.underline = Stroke::new(1.0, color);
            }
            sections.push(LayoutSection {
                leading_space: if index == 0 { section.leading_space } else { 0.0 },
                byte_range: ByteIndex(from)..ByteIndex(to),
                format,
            });
        }
    }
    job.sections = sections;
}

fn command_end(text: &str) -> usize {
    let mut end = 1;
    let mut has_letters = false;
    for (offset, ch) in text.char_indices().skip(1) {
        if ch.is_ascii_alphabetic() || ch == '@' {
            end = offset + ch.len_utf8();
            has_letters = true;
        } else {
            break;
        }
    }
    if !has_letters {
        // `\%`, `\{`, `\$`, `\\`: the escaped character belongs to the command token.
        if let Some((offset, ch)) = text.char_indices().nth(1) {
            end = offset + ch.len_utf8();
        }
    }
    if text[end..].starts_with('*') {
        end += 1;
    }
    end
}

fn leading_group(text: &str) -> (Option<&str>, usize) {
    let trimmed = text.trim_start();
    let spaces = text.len() - trimmed.len();
    if !trimmed.starts_with('{') {
        return (None, spaces);
    }
    let Some(end) = trimmed.find('}') else { return (None, spaces) };
    (Some(&trimmed[..=end]), spaces + end + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Applies `edits` one by one; after each, the incremental result must equal a fresh one.
    fn check_edits(start: &str, typst: bool, seed: u64, rounds: usize) {
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(13.0);
        let pieces = ["$", "$$", "\n", "%", "\\begin{verbatim}\n", "\\end{verbatim}\n", "\\[", "\\]", "ạ", "x", "{", "} ", "== ", "// ", "\\sec"];
        let mut text = start.to_owned();
        let mut cache = Cache::default();
        let mut rng = seed;
        let mut next = |bound: usize| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng % bound.max(1) as u64) as usize
        };
        for round in 0..rounds {
            let boundaries: Vec<usize> = (0..=text.len()).filter(|at| text.is_char_boundary(*at)).collect();
            let at = boundaries[next(boundaries.len())];
            if next(3) == 0 && at < text.len() {
                let end = boundaries.iter().copied().find(|end| *end > at).unwrap_or(text.len());
                let end = boundaries.iter().copied().filter(|e| *e >= end).nth(next(4)).unwrap_or(end);
                text.replace_range(at..end, "");
            } else {
                text.insert_str(at, pieces[next(pieces.len())]);
            }
            let fresh = Highlighted::new(&text, typst, &font, &palette);
            let incremental = cache.job(&text, typst, &font, &palette);
            assert_eq!(incremental.text, text, "round {round}");
            assert_eq!(incremental.sections, fresh.job.sections, "round {round}: {text:?}");
        }
    }

    #[test]
    fn an_edit_recolours_only_what_it_can_affect() {
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(13.0);
        let mut text = "\\section{A} text $x$ % note\n".repeat(1000);
        let mut cache = Cache::default();
        let _ = cache.job(&text, false, &font, &palette);
        let middle = text.len() / 2;
        let middle = (middle..).find(|at| text.is_char_boundary(*at)).unwrap();
        text.insert(middle, 'q');
        let _ = cache.job(&text, false, &font, &palette);
        assert_eq!(cache.highlighted.as_ref().unwrap().recoloured, 1);
        // A `$` inside a comment changes nothing after its line.
        let at = text.find('\n').unwrap();
        text.insert(at, '$');
        let _ = cache.job(&text, false, &font, &palette);
        assert_eq!(cache.highlighted.as_ref().unwrap().recoloured, 1);
        // Opening math at the top changes every later line's state, so colouring runs to the end.
        text.insert(0, '$');
        let _ = cache.job(&text, false, &font, &palette);
        assert_eq!(cache.highlighted.as_ref().unwrap().recoloured, 1000);
    }

    #[test]
    fn incremental_colouring_matches_a_full_recolour_after_every_edit() {
        let latex = "\\documentclass{article}\n% comment\n\\begin{document}\nText $x^2$ and \\[ a & b \\]\n\\begin{verbatim}\n$not math$\n\\end{verbatim}\nEnd ạ.\n";
        for seed in 1..=20 {
            check_edits(latex, false, seed, 60);
        }
        check_edits("= Tựa đề\n// note\ntext\n", true, 7, 200);
        check_edits("", false, 3, 100);
    }

    #[test]
    fn the_cache_matches_a_fresh_highlight_and_follows_edits() {
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(13.0);
        let mut cache = Cache::default();
        let source = "\\section{A} % note\n$x$\n";
        let fresh = highlight(source, font.clone(), &palette);
        assert_eq!(cache.job(source, false, &font, &palette).sections, fresh.sections);
        assert_eq!(cache.job(source, false, &font, &palette).sections, fresh.sections);
        let edited = "\\section{B} % note\n";
        assert_eq!(cache.job(edited, false, &font, &palette).text, edited);
        // A theme change recolours.
        let light = Palette::from_visuals(&egui::Visuals::light());
        assert_eq!(cache.job(edited, false, &font, &light).sections, highlight(edited, font.clone(), &light).sections);
    }

    /// The galley joined from line galleys must be the one egui lays out for the whole text, after
    /// any sequence of edits, wrapped or not.
    #[test]
    fn line_galleys_match_a_whole_layout_after_every_edit() {
        let ctx = crate::fonts::test_context();
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(13.0);
        let pieces = ["$", "\n", "\n\n", "%", "\\begin{verbatim}\n", "\\end{verbatim}\n", "ạ", "x", "a long run of words to wrap ", "} "];
        for wrap in [None, Some(120.0)] {
            let mut text = String::new();
            let mut cache = Cache::default();
            let mut rng = 0x9e37_79b9_u64;
            let mut next = |bound: usize| {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                (rng % bound.max(1) as u64) as usize
            };
            // Edits at the very end first: the last line keeps its `\n`, so deleting the last
            // line changes the one before it.
            let fixed = ["x\na\nb", "x\na\n", "x\na", "x\na\n\n", "x\n", "x\ny\n", "x\ny"];
            for round in 0..fixed.len() + 300 {
                if let Some(start) = fixed.get(round) {
                    (*start).clone_into(&mut text);
                } else {
                    let boundaries: Vec<usize> = (0..=text.len()).filter(|at| text.is_char_boundary(*at)).collect();
                    let at = boundaries[next(boundaries.len())];
                    if next(3) == 0 && at < text.len() {
                        let end = boundaries.iter().copied().filter(|end| *end > at).nth(next(6)).unwrap_or(text.len());
                        text.replace_range(at..end, "");
                    } else {
                        text.insert_str(at, pieces[next(pieces.len())]);
                    }
                }
                let joined = cache.line_galley(&ctx, &text, false, &font, &palette, wrap);
                let mut job = highlight(&text, font.clone(), &palette);
                if let Some(width) = wrap {
                    job.wrap.max_width = width;
                }
                let whole = ctx.fonts_mut(|fonts| fonts.layout_job(job));
                let shape = |galley: &Galley| -> Vec<(egui::Pos2, egui::Vec2, usize, bool)> {
                    galley.rows.iter().map(|row| (row.pos, row.size, row.glyphs.len(), row.ends_with_newline)).collect()
                };
                assert_eq!(joined.text(), text, "round {round}");
                assert_eq!(joined.is_empty(), whole.is_empty(), "round {round}: the painter skips an empty galley");
                assert_eq!(shape(&joined), shape(&whole), "round {round}, wrap {wrap:?}: {text:?}");
                assert_eq!(joined.rect, whole.rect, "round {round}, wrap {wrap:?}");
                // What the tessellator draws: the meshes, their bounds and their counts.
                let visuals = |galley: &Galley| -> Vec<(usize, egui::Rect)> {
                    galley.rows.iter().map(|row| (row.visuals.mesh.vertices.len(), row.visuals.mesh_bounds)).collect()
                };
                assert_eq!(visuals(&joined), visuals(&whole), "round {round}");
                assert_eq!(
                    (joined.mesh_bounds, joined.num_vertices, joined.num_indices),
                    (whole.mesh_bounds, whole.num_vertices, whole.num_indices),
                    "round {round}"
                );
            }
        }
    }

    /// Prints how long a 5,000-line document takes to colour and to look up in the cache.
    /// `cargo test --release -p typesetcraft-ui-egui highlight_timing -- --ignored --nocapture`
    #[test]
    #[ignore = "timing report, not a check"]
    fn highlight_timing() {
        let dense = "\\section{Result} Equation~\\eqref{eq:energy} follows $E = mc^2$ % note\n";
        let prose = "This paragraph cites \\cite{knuth84} and keeps writing ordinary prose here.\n";
        // A realistic mix: one markup-heavy line in five.
        let source: String = (0..5000).map(|line| if line % 5 == 0 { dense } else { prose }).collect();
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(13.0);
        let start = std::time::Instant::now();
        let _ = highlight(&source, font.clone(), &palette);
        let full = start.elapsed();
        let ctx = crate::fonts::test_context();
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let mut cache = Cache::default();
        let _ = cache.galley(&ctx, &source, false, &font, &palette, 0, |_| {});
        let start = std::time::Instant::now();
        let _ = cache.galley(&ctx, &source, false, &font, &palette, 0, |_| {});
        let cached = start.elapsed();
        // One keystroke in the middle: re-colour, then lay out.
        let mut edited = source.clone();
        edited.insert(source.len() / 2, 'x');
        let start = std::time::Instant::now();
        let _ = cache.job(&edited, false, &font, &palette);
        let recolour = start.elapsed();
        let start = std::time::Instant::now();
        let job = cache.job(&edited, false, &font, &palette).clone();
        let copy = start.elapsed();
        let start = std::time::Instant::now();
        let _ = ctx.fonts_mut(|fonts| fonts.layout_job(job));
        let layout = start.elapsed();
        edited.insert(source.len() / 2, 'y');
        let start = std::time::Instant::now();
        let _ = cache.galley(&ctx, &edited, false, &font, &palette, 0, |_| {});
        let keystroke = start.elapsed();
        // The editor's path: one galley per line, only changed lines laid out again.
        let _ = cache.line_galley(&ctx, &edited, false, &font, &palette, None);
        edited.insert(source.len() / 2, 'z');
        let start = std::time::Instant::now();
        let _ = cache.line_galley(&ctx, &edited, false, &font, &palette, None);
        let line_keystroke = start.elapsed();
        println!(
            "5000 lines: full highlight {full:?}, cached frame {cached:?}, re-colour after one edit {recolour:?}, job copy {copy:?}, egui layout {layout:?}, whole keystroke frame {keystroke:?}, line-galley keystroke {line_keystroke:?}"
        );
    }

    #[test]
    fn preserves_the_source_text() {
        let source = "\\section{Hi} % comment\r\n\\begin \t{verbatim}\nText $x^2$ and \\textbf{böld}.\n\\end{verbatim}\n\\begin {unclosed";
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let job = highlight(source, FontId::monospace(12.0), &palette);
        assert_eq!(job.text, source);
    }

    #[test]
    fn highlights_typst_headings_without_changing_the_source() {
        let source = "  == Tựa đề\r\n//= not a heading\n=missing space\n";
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let job = highlight_typst(source, FontId::monospace(12.0), &palette);
        assert_eq!(job.text, source);
        assert_eq!(typst_heading(&source[..source.find('\n').unwrap()]), Some((2, "Tựa đề")));
        assert!(job.sections.iter().any(|section| section.format.color == palette.command));
        assert!(job.sections.iter().any(|section| section.format.color == palette.comment));
        assert!(typst_heading("=missing space").is_none());
    }

    #[test]
    fn marks_commands_and_comments() {
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let job = highlight("\\section{Hi} % note\n", FontId::monospace(12.0), &palette);
        assert!(job.sections.iter().any(|section| section.format.color == palette.command));
        assert!(job.sections.iter().any(|section| section.format.color == palette.comment));
    }

    #[test]
    fn underlining_splits_sections_without_changing_the_text() {
        let palette = Palette::from_visuals(&egui::Visuals::dark());
        let mut job = highlight("Hello wrld", FontId::monospace(12.0), &palette);
        let before = job.text.clone();
        let range = 6..10;
        underline(&mut job, std::slice::from_ref(&range), Color32::RED);
        assert_eq!(job.text, before);
        assert!(job.sections.iter().any(|section| section.format.underline == Stroke::new(1.0, Color32::RED)));
        assert_eq!(job.sections.first().unwrap().byte_range.start.0, 0);
        assert_eq!(job.sections.last().unwrap().byte_range.end.0, job.text.len());
    }
}
