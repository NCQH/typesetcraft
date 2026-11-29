//! Text extraction for PDF search and selection.
//!
//! The glyphs come from the same `hayro` interpreter that renders the page. Positions are in
//! page points with the origin at the top-left, so the preview can map them with its zoom.

use craft_pdf::{
    interpret::{
        BlendMode, ClipPath, Context, Device, GlyphDrawMode, Image, InterpreterCache, InterpreterSettings, Paint, PathDrawMode, RectExt, SoftMask,
        TransformExt, font::Glyph, hayro_cmap::BfString,
    },
    interpret_page,
    syntax::Pdf,
};
use kurbo::{Affine, BezPath, Point, Shape};

const MAX_GLYPHS: usize = 200_000;

#[derive(Clone, Debug, Default)]
pub(crate) struct PageText {
    pub glyphs: Vec<TextGlyph>,
    /// Byte offset of each glyph in `text`.
    pub starts: Vec<usize>,
    pub text: String,
    last_rect: Option<[f32; 4]>,
}

/// One text line of a page: its text, its box in page points, the glyphs on it and the byte of
/// `PageText::text` it starts at.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextLine {
    pub text: String,
    pub bounds: [f32; 4],
    pub glyphs: std::ops::Range<usize>,
    pub start: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct TextGlyph {
    pub text: String,
    /// Page points: left, top, right, bottom.
    pub rect: [f32; 4],
}

impl PageText {
    fn push(&mut self, glyph: TextGlyph) {
        let separator = self.separator_before(&glyph);
        self.text.push_str(separator);
        self.starts.push(self.text.len());
        self.text.push_str(&glyph.text);
        if glyph.rect[2] > glyph.rect[0] && glyph.rect[3] > glyph.rect[1] {
            self.last_rect = Some(glyph.rect);
        }
        self.glyphs.push(glyph);
    }

    /// The page's text lines (as `text` breaks them) with the box around each, in page points.
    #[cfg(test)]
    pub(crate) fn lines(&self) -> Vec<(String, [f32; 4])> {
        self.text_lines().into_iter().map(|line| (line.text, line.bounds)).collect()
    }

    /// The page's non-blank text lines: text, box, the glyphs on the line and where it starts in
    /// `text`.
    pub(crate) fn text_lines(&self) -> Vec<TextLine> {
        let mut lines = Vec::new();
        let mut start = 0;
        for line in self.text.split('\n') {
            let end = start + line.len();
            let first = self.starts.partition_point(|at| *at < start);
            let last = self.starts.partition_point(|at| *at < end.max(start + 1));
            let bounds = self.glyphs[first..last]
                .iter()
                .map(|glyph| glyph.rect)
                .filter(|r| r[2] > r[0] && r[3] > r[1])
                .reduce(|b, r| [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])]);
            if !line.trim().is_empty()
                && let Some(bounds) = bounds
            {
                lines.push(TextLine { text: line.to_owned(), bounds, glyphs: first..last, start });
            }
            start = end + 1;
        }
        lines
    }

    /// For each character of `line`: its UTF-8 length, and its left edge and width in page points
    /// from the line's left edge (a glyph's box shared evenly by its characters; a space between
    /// glyphs spans the gap), as AccessKit's text runs want them.
    pub(crate) fn char_metrics(&self, line: &TextLine) -> (Vec<u8>, Vec<f32>, Vec<f32>) {
        let mut lengths = Vec::new();
        let mut positions = Vec::new();
        let mut widths = Vec::new();
        let left = line.bounds[0];
        for (offset, ch) in line.text.char_indices() {
            let byte = line.start + offset;
            lengths.push(ch.len_utf8() as u8);
            let glyph = self.glyph_of_byte(line, byte);
            let rect = self.glyphs[glyph].rect;
            let glyph_start = self.starts[glyph];
            let inside = byte >= glyph_start && byte < glyph_start + self.glyphs[glyph].text.len();
            if inside {
                let chars = self.glyphs[glyph].text.chars().count().max(1) as f32;
                let index = self.text[glyph_start..byte].chars().count() as f32;
                let width = (rect[2] - rect[0]) / chars;
                positions.push(rect[0] + index * width - left);
                widths.push(width);
            } else {
                // A separator before the glyph: from the previous glyph's right edge to this one.
                let previous =
                    glyph.checked_sub(1).filter(|previous| line.glyphs.contains(previous)).map_or(rect[0], |previous| self.glyphs[previous].rect[2]);
                positions.push(previous - left);
                widths.push((rect[0] - previous).max(0.0));
            }
        }
        (lengths, positions, widths)
    }

    /// The glyph on `line` that holds (or follows) byte `byte` of `text`.
    pub(crate) fn glyph_of_byte(&self, line: &TextLine, byte: usize) -> usize {
        let at = self.starts.partition_point(|start| *start <= byte).saturating_sub(1);
        let glyph = if self.starts.get(at).is_some_and(|start| *start + self.glyphs[at].text.len() <= byte) && at + 1 < line.glyphs.end {
            at + 1
        } else {
            at
        };
        glyph.clamp(line.glyphs.start, line.glyphs.end.saturating_sub(1))
    }

    /// The character index of glyph `glyph`'s start within `line`.
    pub(crate) fn char_of_glyph(&self, line: &TextLine, glyph: usize) -> usize {
        let byte = self.starts.get(glyph).copied().unwrap_or(line.start).clamp(line.start, line.start + line.text.len());
        self.text[line.start..byte].chars().count()
    }

    #[cfg(test)]
    pub(crate) fn from_glyphs(glyphs: Vec<TextGlyph>) -> Self {
        let mut page = Self::default();
        for glyph in glyphs {
            page.push(glyph);
        }
        page
    }

    fn separator_before(&self, next: &TextGlyph) -> &'static str {
        let Some(previous) = self.last_rect else { return "" };
        if next.rect[2] <= next.rect[0] || next.rect[3] <= next.rect[1] {
            return "";
        }
        let previous_height = (previous[3] - previous[1]).max(1.0);
        let next_height = (next.rect[3] - next.rect[1]).max(1.0);
        let height = previous_height.max(next_height);
        if (next.rect[1] - previous[1]).abs() > height * 0.55 {
            return "\n";
        }
        if next.rect[0] - previous[2] > (height * 0.18).max(0.8) {
            return " ";
        }
        ""
    }
}

/// Extract glyph text and boxes for every page. Pages without text get an empty entry.
pub(crate) fn extract(pdf: &Pdf) -> Vec<PageText> {
    let cache = InterpreterCache::new();
    let settings = InterpreterSettings::default();
    let mut pages = Vec::with_capacity(pdf.pages().len());
    let mut total = 0usize;
    for page in pdf.pages().iter() {
        let mut device = TextDevice { page: PageText::default(), total: &mut total };
        let initial = page.initial_transform(true).to_kurbo();
        let mut context = Context::new(initial, page.intersected_crop_box().to_kurbo(), &cache, pdf.xref(), settings.clone());
        let _ = interpret_page(page, &mut context, &mut device);
        pages.push(device.page);
    }
    pages
}

struct TextDevice<'a> {
    page: PageText,
    total: &'a mut usize,
}

impl Device<'_> for TextDevice<'_> {
    fn set_soft_mask(&mut self, _: Option<SoftMask<'_>>) {}
    fn set_blend_mode(&mut self, _: BlendMode) {}
    fn draw_path(&mut self, _: &BezPath, _: Affine, _: &Paint<'_>, _: &PathDrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'_>>, _: BlendMode) {}
    fn draw_image(&mut self, _: Image<'_, '_>, _: Affine) {}
    fn pop_clip_path(&mut self) {}
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph(&mut self, glyph: &Glyph<'_>, transform: Affine, glyph_transform: Affine, _: &Paint<'_>, _: &GlyphDrawMode) {
        if *self.total >= MAX_GLYPHS {
            return;
        }
        let Some(unicode) = glyph.as_unicode() else { return };
        let text = match unicode {
            BfString::Char(ch) => ch.to_string(),
            BfString::String(text) => text,
        };
        if text.is_empty() {
            return;
        }
        let combined = transform * glyph_transform;
        let rect = match glyph {
            Glyph::Outline(outline) => {
                let bounds = outline.outline().bounding_box();
                let points = [
                    combined * Point::new(bounds.x0, bounds.y0),
                    combined * Point::new(bounds.x1, bounds.y0),
                    combined * Point::new(bounds.x0, bounds.y1),
                    combined * Point::new(bounds.x1, bounds.y1),
                ];
                let mut left = f64::INFINITY;
                let mut top = f64::INFINITY;
                let mut right = f64::NEG_INFINITY;
                let mut bottom = f64::NEG_INFINITY;
                for point in points {
                    left = left.min(point.x);
                    top = top.min(point.y);
                    right = right.max(point.x);
                    bottom = bottom.max(point.y);
                }
                [left as f32, top as f32, right as f32, bottom as f32]
            }
            Glyph::Type3(_) => {
                let point = combined * Point::ZERO;
                [point.x as f32, point.y as f32 - 6.0, point.x as f32 + 5.0, point.y as f32 + 1.0]
            }
        };
        if !rect.iter().all(|value| value.is_finite()) {
            return;
        }
        *self.total += 1;
        self.page.push(TextGlyph { text, rect });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_text_and_boxes_from_a_built_sample() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample/hello/main.pdf");
        let Ok(bytes) = std::fs::read(&path) else { return };
        let pdf = craft_pdf::open_slice(&bytes, None).unwrap();
        let pages = extract(&pdf);
        let text: String = pages.iter().map(|page| page.text.as_str()).collect();
        assert!(text.contains("Welcome"), "{text}");
        assert!(text.contains("TypesetCraft Sample"), "{text}");
        let glyph = pages[0].glyphs.iter().find(|glyph| glyph.text.contains('W')).unwrap();
        assert!(glyph.rect[2] > glyph.rect[0] && glyph.rect[3] > glyph.rect[1], "{:?}", glyph.rect);
    }

    #[test]
    fn folding_keeps_a_map_back_to_source_bytes() {
        let (folded, map) = super::super::pdf::fold("İSTANBUL");
        assert_eq!(folded, "i̇stanbul");
        assert_eq!(map[0], 0);
        assert_eq!(map[folded.len()], "İSTANBUL".len());
    }

    #[test]
    fn lines_carry_their_text_and_the_box_around_their_glyphs() {
        let glyph = |text: &str, rect: [f32; 4]| TextGlyph { text: text.into(), rect };
        let page = PageText::from_glyphs(vec![
            glyph("Hi", [10.0, 10.0, 20.0, 20.0]),
            glyph("there", [24.0, 10.0, 50.0, 21.0]),
            glyph("Next", [10.0, 40.0, 30.0, 50.0]),
        ]);
        assert_eq!(page.text, "Hi there\nNext");
        assert_eq!(page.lines(), vec![("Hi there".to_owned(), [10.0, 10.0, 50.0, 21.0]), ("Next".to_owned(), [10.0, 40.0, 30.0, 50.0])]);
        let lines = page.text_lines();
        assert_eq!(lines[0].glyphs, 0..2);
        assert_eq!(lines[1].glyphs, 2..3);
        // Characters: H i (glyph 0), the space (between glyphs), t h e r e (glyph 1).
        let (lengths, positions, widths) = page.char_metrics(&lines[0]);
        assert_eq!(lengths.len(), "Hi there".len());
        assert_eq!((positions[0], widths[0]), (0.0, 5.0));
        assert_eq!((positions[2], widths[2]), (10.0, 4.0));
        assert_eq!(positions[3], 14.0);
        // Byte 3 ('t') is in glyph 1; glyph 1 starts at character 3.
        assert_eq!(page.glyph_of_byte(&lines[0], 3), 1);
        assert_eq!(page.char_of_glyph(&lines[0], 1), 3);
    }
}
