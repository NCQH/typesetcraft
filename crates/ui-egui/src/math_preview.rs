//! Equation preview: the LaTeX formula under the cursor, compiled by the local TeX install and
//! shown in a small card under the cursor, as Overleaf previews equations while typing.
//!
//! Nothing runs until the cursor has rested on a formula for a moment, a new formula cancels the
//! previous run, and the app only starts it for a project the user has trusted to build.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError, channel},
    },
    time::{Duration, Instant},
};

use craft_pdf::raster::{self, Options, RenderCache};
use egui::{ColorImage, TextureHandle, TextureOptions};
use typesetcraft_build::Toolchain;

const ENVIRONMENTS: [&str; 10] =
    ["equation", "equation*", "align", "align*", "gather", "gather*", "multline", "multline*", "displaymath", "eqnarray"];
/// How many lines above and below the cursor a formula may reach.
const REACH: usize = 200;
const DEBOUNCE: Duration = Duration::from_millis(400);

/// The formula around char offset `cursor`, with its delimiters, ready to compile; `$$…$$` comes
/// back as `\[…\]`. `None` when the cursor is not inside math or the formula is empty.
///
/// TeX ends math at a blank line, so only the paragraph around the cursor is searched: the editor
/// asks every frame, and scanning a 5,000-line file each time cost 7 ms. A paragraph longer than
/// [`REACH`] lines either way is cut there.
#[cfg(test)]
pub(crate) fn math_at(text: &str, cursor: usize) -> Option<String> {
    math_at_byte(text, text.char_indices().nth(cursor).map_or(text.len(), |(byte, _)| byte))
}

/// [`math_at`] with the cursor as a byte offset, which the editor has without scanning the text.
pub(crate) fn math_at_byte(text: &str, at: usize) -> Option<String> {
    let (paragraph, cursor) = paragraph_at(text, at);
    let environments = ENVIRONMENTS.iter().map(|environment| (format!("\\begin{{{environment}}}"), format!("\\end{{{environment}}}")));
    let brackets = [("\\[", "\\]"), ("\\(", "\\)")].into_iter().map(|(open, close)| (open.to_owned(), close.to_owned()));
    for (open, close) in environments.chain(brackets) {
        if let Some((start, end)) = enclosing(paragraph, cursor, &open, &close) {
            let inner = &paragraph[start + open.len()..end - close.len()];
            return (start + open.len() < end - close.len() && !inner.trim().is_empty()).then(|| paragraph[start..end].to_owned());
        }
    }
    let chars: Vec<char> = paragraph.chars().collect();
    dollar_math(&chars, paragraph[..cursor].chars().count())
}

/// The paragraph (text between blank lines, at most [`REACH`] lines either way) holding byte
/// offset `at`, and the cursor's byte offset inside it.
fn paragraph_at(text: &str, at: usize) -> (&str, usize) {
    let blank = |line: &str| line.trim().is_empty();
    // Walk back line by line to the first line after a blank one.
    let mut start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    for _ in 0..REACH {
        if start == 0 {
            break;
        }
        let previous = text[..start - 1].rfind('\n').map_or(0, |newline| newline + 1);
        if blank(&text[previous..start - 1]) {
            break;
        }
        start = previous;
    }
    // Walk forward to the end of the last line before a blank one.
    let mut end = text[at..].find('\n').map_or(text.len(), |newline| at + newline);
    for _ in 0..REACH {
        if end >= text.len() {
            break;
        }
        let next = text[end + 1..].find('\n').map_or(text.len(), |newline| end + 1 + newline);
        if blank(&text[end + 1..next]) {
            break;
        }
        end = next;
    }
    (&text[start..end], at - start)
}

/// Whether `needle` starts at byte `at` and is not escaped: `\\begin` is a line break and text.
fn found(text: &str, at: usize, needle: &str) -> bool {
    text[at..].starts_with(needle) && (at == 0 || text.as_bytes()[at - 1] != b'\\' || !needle.starts_with('\\'))
}

/// The nearest `open … close` pair around byte `cursor` (the cursor may touch either delimiter).
fn enclosing(text: &str, cursor: usize, open: &str, close: &str) -> Option<(usize, usize)> {
    // The last opener that starts at or before the cursor.
    let mut limit = (cursor + open.len()).min(text.len());
    while !text.is_char_boundary(limit) {
        limit -= 1;
    }
    let start = loop {
        let at = text[..limit].rfind(open)?;
        if found(text, at, open) {
            break at;
        }
        limit = at + open.len() - 1;
    };
    // A close between the opener and the cursor means the cursor is past this formula.
    let mut from = start + open.len();
    while let Some(offset) = text[from..].find(close) {
        let at = from + offset;
        if found(text, at, close) {
            let end = at + close.len();
            return (cursor <= end).then_some((start, end));
        }
        from = at + 1;
    }
    None
}

/// `$…$` or `$$…$$` in the paragraph around the cursor, skipping `\$` and `%` comments.
fn dollar_math(chars: &[char], cursor: usize) -> Option<String> {
    let blank =
        |at: usize| at + 1 < chars.len() && chars[at] == '\n' && chars[at + 1..].iter().take_while(|ch| **ch != '\n').all(|ch| ch.is_whitespace());
    let mut first = cursor;
    while first > 0 && !blank(first - 1) {
        first -= 1;
    }
    let mut last = cursor;
    while last < chars.len() && !blank(last) {
        last += 1;
    }
    let mut at = first;
    let mut open: Option<(usize, bool)> = None;
    while at < last {
        let ch = chars[at];
        if ch == '\\' {
            at += 2;
            continue;
        }
        if ch == '%' {
            while at < last && chars[at] != '\n' {
                at += 1;
            }
            continue;
        }
        if ch == '$' {
            let double = chars.get(at + 1) == Some(&'$');
            match open {
                None => open = Some((at, double)),
                Some((start, display)) => {
                    let end = at + if display { 2 } else { 1 };
                    if (start..=end).contains(&cursor) {
                        let inner: String = chars[start + if display { 2 } else { 1 }..at].iter().collect();
                        if inner.trim().is_empty() {
                            return None;
                        }
                        return Some(if display { format!("\\[{inner}\\]") } else { format!("${inner}$") });
                    }
                    open = None;
                    at = end;
                    continue;
                }
            }
            at += if double { 2 } else { 1 };
            continue;
        }
        at += 1;
    }
    None
}

/// The project's single-line macro definitions from a preamble, so previews know `\R` and friends.
pub(crate) fn macros(preamble_source: &str) -> String {
    let preamble = preamble_source.split("\\begin{document}").next().unwrap_or("");
    preamble
        .lines()
        .map(str::trim)
        .filter(|line| {
            ["\\newcommand", "\\renewcommand", "\\providecommand", "\\DeclareMathOperator", "\\def\\", "\\let\\"]
                .iter()
                .any(|start| line.starts_with(start))
        })
        .filter(|line| {
            let (open, close) = line.chars().fold((0, 0), |(open, close), ch| (open + usize::from(ch == '{'), close + usize::from(ch == '}')));
            open == close
        })
        .collect::<Vec<_>>()
        .join("\n")
}

struct Job {
    key: String,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<Option<ColorImage>, String>>,
}

#[derive(Default)]
pub(crate) struct MathPreview {
    wanted: Option<(String, Instant)>,
    job: Option<Job>,
    shown: Option<(String, Result<TextureHandle, String>)>,
}

impl MathPreview {
    /// Whether a run is pending, running, or shown.
    #[cfg(test)]
    pub(crate) fn is_active(&self) -> bool {
        self.wanted.is_some() || self.job.is_some() || self.shown.is_some()
    }

    /// The last finished preview, for a dialog that shows it in place instead of a cursor card.
    pub(crate) fn shown(&self) -> Option<&Result<TextureHandle, String>> {
        self.shown.as_ref().map(|(_, result)| result)
    }

    /// Stops any run and hides the card.
    pub(crate) fn clear(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.wanted = None;
        self.shown = None;
    }

    /// Follows the formula under the cursor: debounces, starts one run at a time, collects results.
    pub(crate) fn update(&mut self, ctx: &egui::Context, formula: Option<String>, start: impl FnOnce() -> (Toolchain, String)) {
        let Some(key) = formula else {
            self.clear();
            return;
        };
        self.poll(ctx);
        if self.shown.as_ref().is_some_and(|(shown, _)| *shown == key) || self.job.as_ref().is_some_and(|job| job.key == key) {
            return;
        }
        let since = match &self.wanted {
            Some((wanted, since)) if *wanted == key => *since,
            _ => {
                self.wanted = Some((key.clone(), Instant::now()));
                Instant::now()
            }
        };
        if since.elapsed() < DEBOUNCE {
            ctx.request_repaint_after(DEBOUNCE - since.elapsed());
            return;
        }
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        let (toolchain, macros) = start();
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let (body, flag, repaint) = (key.clone(), cancel.clone(), ctx.clone());
        let pixels = ctx.pixels_per_point();
        std::thread::spawn(move || {
            let result =
                typesetcraft_build::render_math(&toolchain, &body, &macros, &flag).map_err(|error| error.to_string()).and_then(|pdf| match pdf {
                    Some(bytes) => rasterize(&bytes, pixels).map(Some),
                    None => Ok(None),
                });
            let _ = tx.send(result);
            repaint.request_repaint();
        });
        self.job = Some(Job { key, cancel, rx });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        match job.rx.try_recv() {
            Ok(result) => {
                let key = job.key.clone();
                self.job = None;
                self.shown = match result {
                    Ok(Some(image)) => Some((key, Ok(ctx.load_texture("typesetcraft-math-preview", image, TextureOptions::LINEAR)))),
                    Ok(None) => None,
                    Err(error) => Some((key, Err(error))),
                };
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => self.job = None,
        }
    }

    /// Draws the card at `anchor` (screen position under the cursor line).
    pub(crate) fn show(&self, ctx: &egui::Context, anchor: egui::Pos2) {
        let Some((_, result)) = &self.shown else { return };
        let tokens = crate::theme::tokens_ctx(ctx);
        egui::Area::new(egui::Id::unique("typesetcraft-math-preview")).order(egui::Order::Tooltip).fixed_pos(anchor).interactable(false).show(
            ctx,
            |ui| match result {
                Ok(texture) => {
                    egui::Frame::new()
                        .fill(crate::theme::pdf_page_ctx(ctx))
                        .stroke(egui::Stroke::new(1.0, tokens.text_muted))
                        .corner_radius(crate::theme::radius::MD)
                        .inner_margin(egui::Margin::same(crate::theme::spacing::SM as i8))
                        .show(ui, |ui| {
                            let size = texture.size_vec2() / ctx.pixels_per_point();
                            let image = ui.add(egui::Image::new((texture.id(), size)));
                            ui.ctx().accesskit_node_builder(image.id, |node| node.set_label(crate::i18n::t("Equation preview")));
                        });
                }
                Err(error) => {
                    egui::Frame::new()
                        .fill(tokens.raised)
                        .stroke(egui::Stroke::new(1.0, tokens.error))
                        .corner_radius(crate::theme::radius::MD)
                        .inner_margin(egui::Margin::same(crate::theme::spacing::SM as i8))
                        .show(ui, |ui| {
                            ui.set_max_width(360.0);
                            ui.label(egui::RichText::new(error).small().color(tokens.error));
                        });
                }
            },
        );
    }
}

/// A one-line note in the same place as the preview, for when it cannot run yet.
pub(crate) fn show_hint(ctx: &egui::Context, anchor: egui::Pos2, text: &str) {
    let tokens = crate::theme::tokens_ctx(ctx);
    egui::Area::new(egui::Id::unique("typesetcraft-math-hint")).order(egui::Order::Tooltip).fixed_pos(anchor).interactable(false).show(ctx, |ui| {
        egui::Frame::new()
            .fill(tokens.raised)
            .stroke(egui::Stroke::new(1.0, tokens.text_muted))
            .corner_radius(crate::theme::radius::MD)
            .inner_margin(egui::Margin::same(crate::theme::spacing::SM as i8))
            .show(ui, |ui| {
                ui.label(egui::RichText::new(text).small().color(tokens.text_secondary));
            });
    });
}

fn rasterize(bytes: &[u8], pixels_per_point: f32) -> Result<ColorImage, String> {
    // PDF points to screen pixels, a little larger than body text for readability.
    rasterize_at(bytes, 1.5 * pixels_per_point)
}

/// The first page of a PDF as an image `width` pixels wide (a thumbnail).
pub(crate) fn rasterize_width(bytes: &[u8], width: f32) -> Result<ColorImage, String> {
    let document = craft_pdf::open_slice(bytes, None).map_err(|error| error.to_string())?;
    let page = document.pages().first().ok_or_else(|| "the document has no page".to_string())?;
    let unit = Options { scale: [1.0, 1.0], ..Default::default() };
    let [points, _] = raster::dimensions(page, &unit).map_err(|error| error.to_string())?;
    rasterize_at(bytes, width / points.max(1) as f32)
}

/// The first page of a PDF as an image, `scale` pixels per PDF point.
pub(crate) fn rasterize_at(bytes: &[u8], scale: f32) -> Result<ColorImage, String> {
    // A small file can declare a huge page: the scale is lowered first so the picture stays within
    // 2,048 pixels a side, before anything is allocated.
    const SIDE: f32 = 2048.0;
    let document = craft_pdf::open_slice(bytes, None).map_err(|error| error.to_string())?;
    let page = document.pages().first().ok_or_else(|| "the preview has no page".to_string())?;
    let unit = Options { scale: [1.0, 1.0], ..Default::default() };
    let [width, height] = raster::dimensions(page, &unit).map_err(|error| error.to_string())?;
    let longest = width.max(height).max(1) as f32;
    let scale = scale.min(SIDE / longest);
    let options = Options { scale: [scale, scale], background: [255; 4], ..Default::default() };
    let raster = raster::render(page, &RenderCache::new(), &Default::default(), &options).map_err(|error| error.to_string())?;
    Ok(ColorImage::from_rgba_premultiplied([raster.width as usize, raster.height as usize], raster.bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, marker: &str) -> Option<String> {
        let cursor = text[..text.find(marker).unwrap()].chars().count();
        math_at(&text.replace(marker, ""), cursor)
    }

    #[test]
    fn finds_inline_display_and_environment_math() {
        assert_eq!(at("Đặt $x^|2$ ở đây", "|"), Some("$x^2$".into()));
        assert_eq!(at("see $$a|+b$$ end", "|"), Some("\\[a+b\\]".into()));
        assert_eq!(at("x \\[ e^{i\\pi}| \\] y", "|"), Some("\\[ e^{i\\pi} \\]".into()));
        assert_eq!(at("\\begin{align}\na &= b|\n\\end{align}", "|"), Some("\\begin{align}\na &= b\n\\end{align}".into()));
        // Multi-byte text around the delimiters, and an escaped `\\[` (a line break, then `[`).
        assert_eq!(at("ạạ \\[ ạ|x \\] ạ", "|"), Some("\\[ ạx \\]".into()));
        assert_eq!(at("a \\\\[ x| \\] b", "|"), None);
        // A blank line ends math, so a formula never reaches across paragraphs.
        assert_eq!(at("\\begin{equation}\nx\n\nfoo|\n\\end{equation}", "|"), None);
        assert_eq!(at("one\n\n\\begin{equation}\nx|\n\\end{equation}\n\ntwo", "|"), Some("\\begin{equation}\nx\n\\end{equation}".into()));
    }

    #[test]
    fn ignores_text_outside_math_escapes_and_comments() {
        assert_eq!(at("costs 5\\$ and | more \\$", "|"), None);
        assert_eq!(at("$a$ plain | text $b$", "|"), None);
        assert_eq!(at("% $not| math$\nline", "|"), None);
        assert_eq!(at("\\[ a \\] after |", "|"), None);
        assert_eq!(at("empty $ | $ here", "|"), None);
        assert_eq!(at("para $x\n\n|y$", "|"), None);
    }

    #[test]
    fn keeps_single_line_macros_from_the_preamble() {
        let source = "\\documentclass{article}\n\\newcommand{\\R}{\\mathbb{R}}\n\\usepackage{x}\n\\DeclareMathOperator{\\tr}{tr}\n\\newcommand{\\broken}{\n\\begin{document}\n\\newcommand{\\late}{x}\n";
        assert_eq!(macros(source), "\\newcommand{\\R}{\\mathbb{R}}\n\\DeclareMathOperator{\\tr}{tr}");
    }
}
