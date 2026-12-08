//! PDF preview: a background renderer using the shared `craft-pdf` stack.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use crate::pdf_text::{self, PageText};
use craft_pdf::{
    open_slice,
    raster::{self, Options, RenderCache},
};
use egui::{
    Align, Align2, Color32, ColorImage, FontId, Key, Layout, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2,
    emath::GuiRounding as _, pos2, vec2,
};

const MAX_PAGE_TEXTURES: usize = 24;
const MAX_THUMBNAILS: usize = 160;
/// An icon button's side on the PDF bar.
const ICON: f32 = 24.0;
/// The page box with its "/ N" and the gap before it.
const PAGE_GROUP: f32 = 80.0;

enum Command {
    Load { generation: u64, bytes: Vec<u8> },
    Render { generation: u64, page: usize, scale_milli: u32, thumbnail: bool },
    Shutdown,
}

enum Message {
    Loaded { generation: u64, pages: Vec<[f32; 2]>, texts: Vec<PageText>, error: Option<String> },
    Rendered { generation: u64, page: usize, scale_milli: u32, width: u32, height: u32, rgba: Vec<u8>, thumbnail: bool, error: Option<String> },
    Error { generation: u64, message: String, thumbnail: bool },
}

/// Canvas left on each side of the widest page: the fit-width zoom leaves it, and a page zoomed
/// wider than the pane keeps it inside the horizontal scroll.
const PAGE_SIDE_MARGIN: f32 = 14.0;

pub struct PdfPane {
    tx: Sender<Command>,
    rx: Receiver<Message>,
    generation: u64,
    pages: Vec<Vec2>,
    texts: Vec<PageText>,
    textures: HashMap<(usize, u32), TextureHandle>,
    texture_order: VecDeque<(usize, u32)>,
    thumbnails: HashMap<usize, TextureHandle>,
    thumbnail_order: VecDeque<usize>,
    thumbnail_pending: HashSet<usize>,
    show_thumbnails: bool,
    invert: bool,
    pending: HashSet<(usize, u32)>,
    zoom: f32,
    fit_width: bool,
    /// A zoom change is waiting to centre the pages horizontally, so zooming keeps the middle of
    /// the page in view rather than jumping to its left edge.
    center_after_zoom: bool,
    scale_milli: u32,
    loading: bool,
    error: Option<String>,
    scroll_offset: f32,
    pending_offset: Option<f32>,
    scroll_to: Option<usize>,
    current_page: usize,
    /// The page point at the centre of the visible area, for jumping from the PDF to the code.
    view_anchor: Option<(u32, f32, f32)>,
    highlight: Option<(u32, f32, f32)>,
    click: Option<(u32, f32, f32)>,
    query: String,
    page_input: String,
    matches: Vec<PdfMatch>,
    current_match: usize,
    search_limited: bool,
    search_open: bool,
    search_focus: bool,
    selection: Option<PdfSelection>,
    selection_drag: bool,
    /// The text runs given to screen readers last frame: (page, line) of each run node.
    a11y_runs: HashMap<egui::accesskit::NodeId, (usize, usize)>,
    /// Last frame's page ids and rectangles, for keys handled before the pages are drawn.
    last_pages: (Vec<egui::Id>, Vec<Rect>),
}

#[derive(Clone, Debug)]
struct PdfMatch {
    page: usize,
    rects: Vec<[f32; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SelectionPoint {
    page: usize,
    glyph: usize,
}

#[derive(Clone, Debug)]
struct PdfSelection {
    anchor: SelectionPoint,
    focus: SelectionPoint,
    /// A reading caret at `focus` (before that glyph) with nothing selected, as the keyboard
    /// leaves it; a drag or Shift selects from `anchor` to `focus`, both included.
    collapsed: bool,
}

impl PdfSelection {
    fn ordered(&self) -> (SelectionPoint, SelectionPoint) {
        if (self.anchor.page, self.anchor.glyph) <= (self.focus.page, self.focus.glyph) {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }
}

impl Drop for PdfPane {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
    }
}

impl Default for PdfPane {
    fn default() -> Self {
        Self::new()
    }
}

impl PdfPane {
    pub fn new() -> Self {
        let (tx, command_rx) = mpsc::channel();
        let (message_tx, rx) = mpsc::channel();
        thread::spawn(move || worker(command_rx, message_tx));
        Self {
            tx,
            rx,
            generation: 0,
            pages: Vec::new(),
            texts: Vec::new(),
            textures: HashMap::new(),
            texture_order: VecDeque::new(),
            thumbnails: HashMap::new(),
            thumbnail_order: VecDeque::new(),
            thumbnail_pending: HashSet::new(),
            show_thumbnails: false,
            invert: false,
            pending: HashSet::new(),
            zoom: 1.0,
            fit_width: true,
            center_after_zoom: false,
            scale_milli: 0,
            loading: false,
            error: None,
            scroll_offset: 0.0,
            pending_offset: None,
            scroll_to: None,
            current_page: 1,
            view_anchor: None,
            highlight: None,
            click: None,
            query: String::new(),
            page_input: "1".to_owned(),
            matches: Vec::new(),
            current_match: 0,
            search_limited: false,
            search_open: false,
            search_focus: false,
            selection: None,
            selection_drag: false,
            a11y_runs: HashMap::new(),
            last_pages: (Vec::new(), Vec::new()),
        }
    }

    pub fn load(&mut self, bytes: Vec<u8>) {
        let previous_offset = self.scroll_offset;
        self.generation = self.generation.wrapping_add(1);
        self.pages.clear();
        self.texts.clear();
        self.textures.clear();
        self.texture_order.clear();
        self.thumbnails.clear();
        self.thumbnail_order.clear();
        self.thumbnail_pending.clear();
        self.pending.clear();
        self.matches.clear();
        self.selection = None;
        self.selection_drag = false;
        self.loading = true;
        self.error = None;
        self.scale_milli = 0;
        self.highlight = None;
        self.pending_offset = Some(previous_offset);
        let generation = self.generation;
        let _ = self.tx.send(Command::Load { generation, bytes });
    }

    pub fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pages.clear();
        self.texts.clear();
        self.textures.clear();
        self.texture_order.clear();
        self.thumbnails.clear();
        self.thumbnail_order.clear();
        self.thumbnail_pending.clear();
        self.pending.clear();
        self.matches.clear();
        self.selection = None;
        self.selection_drag = false;
        self.loading = false;
        self.error = None;
        self.highlight = None;
        self.click = None;
        self.scroll_to = None;
        self.current_page = 1;
        self.scroll_offset = 0.0;
        self.pending_offset = Some(0.0);
    }

    pub(crate) fn workspace_view(&self) -> (usize, f32, bool) {
        (self.current_page, self.zoom, self.fit_width)
    }

    pub(crate) fn restore_workspace_view(&mut self, view: (usize, f32, bool)) {
        self.zoom = view.1.clamp(0.25, 4.0);
        self.fit_width = view.2;
        if !self.pages.is_empty() {
            self.go_to_page(view.0);
        }
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn zoom_in(&mut self) {
        self.set_zoom((self.zoom * 1.2).min(4.0));
    }

    pub fn zoom_out(&mut self) {
        self.set_zoom((self.zoom / 1.2).max(0.25));
    }

    pub fn fit_width(&mut self) {
        self.fit_width = true;
    }

    pub fn set_highlight(&mut self, page: u32, x: f32, y: f32) {
        self.highlight = Some((page, x, y));
        self.current_page = page as usize;
        self.scroll_to = Some(page as usize);
    }

    pub fn previous_page(&mut self) {
        self.step_page(-1);
    }

    pub fn next_page(&mut self) {
        self.step_page(1);
    }

    fn step_page(&mut self, delta: isize) {
        if self.pages.is_empty() {
            return;
        }
        self.current_page = (self.current_page as isize + delta).clamp(1, self.pages.len() as isize) as usize;
        self.scroll_to = Some(self.current_page);
    }

    /// The page and page point at the centre of the visible area.
    pub fn view_anchor(&self) -> Option<(u32, f32, f32)> {
        self.view_anchor
    }

    pub fn take_click(&mut self) -> Option<(u32, f32, f32)> {
        self.click.take()
    }

    fn set_zoom(&mut self, zoom: f32) {
        let zoom = zoom.clamp(0.25, 4.0);
        if (zoom - self.zoom).abs() > 0.001 {
            self.zoom = zoom;
            self.fit_width = false;
            self.center_after_zoom = true;
            self.textures.clear();
            self.texture_order.clear();
            self.pending.clear();
            self.scale_milli = 0;
        }
    }

    fn drain(&mut self, ctx: &egui::Context) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Loaded { generation, pages, texts, error } => {
                    if generation != self.generation {
                        continue;
                    }
                    self.loading = false;
                    self.error = error;
                    self.pages = pages.into_iter().map(|[w, h]| vec2(w.max(1.0), h.max(1.0))).collect();
                    self.texts = texts;
                    self.textures.clear();
                    self.pending.clear();
                    self.search();
                }
                Message::Rendered { generation, page, scale_milli, width, height, mut rgba, thumbnail, error } => {
                    if generation != self.generation {
                        continue;
                    }
                    if thumbnail {
                        self.thumbnail_pending.remove(&page);
                    } else {
                        self.pending.remove(&(page, scale_milli));
                    }
                    if let Some(error) = error {
                        if !thumbnail {
                            self.error = Some(error);
                        }
                        continue;
                    }
                    if width == 0 || height == 0 {
                        continue;
                    }
                    if self.invert {
                        for pixel in rgba.as_chunks_mut::<4>().0 {
                            pixel[0] = 255 - pixel[0];
                            pixel[1] = 255 - pixel[1];
                            pixel[2] = 255 - pixel[2];
                        }
                    }
                    let image = ColorImage::from_rgba_premultiplied([width as usize, height as usize], &rgba);
                    // Pages are drawn one texel per pixel, so nearest sampling keeps glyph edges
                    // sharp; thumbnails are scaled and keep linear sampling.
                    let options = if thumbnail { TextureOptions::LINEAR } else { TextureOptions::NEAREST };
                    let texture = ctx.load_texture(format!("pdf-{generation}-{page}-{scale_milli}"), image, options);
                    if thumbnail {
                        if self.thumbnails.insert(page, texture).is_none() {
                            self.thumbnail_order.push_back(page);
                        }
                        while self.thumbnail_order.len() > MAX_THUMBNAILS {
                            if let Some(old) = self.thumbnail_order.pop_front() {
                                self.thumbnails.remove(&old);
                            }
                        }
                    } else {
                        if self.textures.insert((page, scale_milli), texture).is_none() {
                            self.texture_order.push_back((page, scale_milli));
                        }
                        while self.texture_order.len() > MAX_PAGE_TEXTURES {
                            if let Some(old) = self.texture_order.pop_front() {
                                self.textures.remove(&old);
                            }
                        }
                    }
                }
                Message::Error { generation, message, thumbnail } => {
                    if generation == self.generation && !thumbnail {
                        self.error = Some(message);
                    }
                }
            }
        }
    }

    fn search(&mut self) {
        self.matches.clear();
        self.current_match = 0;
        self.search_limited = false;
        let query = self.query.trim().to_lowercase();
        if query.is_empty() {
            return;
        }
        let mut found = Vec::new();
        'pages: for (page_index, page) in self.texts.iter().enumerate() {
            let (haystack, map) = fold(&page.text);
            for (start, _) in haystack.match_indices(&query) {
                let end = start + query.len();
                let Some(original_start) = map.get(start).copied() else { continue };
                let original_end = map.get(end).copied().unwrap_or(page.text.len());
                let rects = self.text_rects(page_index, original_start, original_end);
                found.push(PdfMatch { page: page_index, rects });
                if found.len() >= 500 {
                    self.search_limited = true;
                    break 'pages;
                }
            }
        }
        self.matches = found;
        if let Some(first) = self.matches.first() {
            self.scroll_to = Some(first.page + 1);
        }
    }

    fn next_match(&mut self, delta: isize) {
        if self.matches.is_empty() {
            return;
        }
        let len = self.matches.len() as isize;
        self.current_match = (self.current_match as isize + delta).rem_euclid(len) as usize;
        self.scroll_to = Some(self.matches[self.current_match].page + 1);
    }

    fn selected_text(&self) -> Option<String> {
        let selection = self.selection.as_ref().filter(|selection| !selection.collapsed)?;
        let (first, last) = selection.ordered();
        let mut text = String::new();
        for page_index in first.page..=last.page {
            let page = self.texts.get(page_index)?;
            if page.glyphs.is_empty() {
                continue;
            }
            let start = if page_index == first.page { first.glyph } else { 0 };
            let end = if page_index == last.page { last.glyph } else { page.glyphs.len().checked_sub(1)? };
            let byte_start = *page.starts.get(start)?;
            let byte_end = page.starts.get(end)? + page.glyphs.get(end)?.text.len();
            if page_index > first.page {
                text.push('\n');
            }
            text.push_str(page.text.get(byte_start..byte_end)?);
        }
        let text = text.trim_end().to_string();
        (!text.is_empty()).then_some(text)
    }

    fn glyph_at(&self, page_index: usize, point: Vec2) -> Option<usize> {
        let glyphs = &self.texts.get(page_index)?.glyphs;
        let mut nearest = None;
        let mut nearest_distance = 36.0_f32;
        for (index, glyph) in glyphs.iter().enumerate() {
            let [left, top, right, bottom] = glyph.rect;
            if right - left < 0.01 || bottom - top < 0.01 {
                continue;
            }
            if point.x >= left - 1.0 && point.x <= right + 1.0 && point.y >= top - 1.0 && point.y <= bottom + 1.0 {
                return Some(index);
            }
            let center = vec2((left + right) / 2.0, (top + bottom) / 2.0);
            let distance = (center - point).length_sq();
            if distance < nearest_distance {
                nearest_distance = distance;
                nearest = Some(index);
            }
        }
        nearest
    }

    fn text_rects(&self, page_index: usize, start: usize, end: usize) -> Vec<[f32; 4]> {
        let Some(page) = self.texts.get(page_index) else { return Vec::new() };
        let mut rects = Vec::new();
        for (index, glyph) in page.glyphs.iter().enumerate() {
            let glyph_start = page.starts[index];
            let glyph_end = glyph_start + glyph.text.len();
            if glyph_end <= start {
                continue;
            }
            if glyph_start >= end {
                break;
            }
            if glyph.rect[2] > glyph.rect[0] && glyph.rect[3] > glyph.rect[1] {
                rects.push(glyph.rect);
            }
        }
        merge_rects(rects)
    }

    fn current_match_rects(&self, page_index: usize) -> Vec<[f32; 4]> {
        let Some(item) = self.matches.get(self.current_match).filter(|item| item.page == page_index) else { return Vec::new() };
        item.rects.clone()
    }

    fn search_rects(&self, page_index: usize) -> Vec<[f32; 4]> {
        self.matches.iter().filter(|item| item.page == page_index).flat_map(|item| item.rects.iter().copied()).collect()
    }

    fn selection_rects(&self, page_index: usize) -> Vec<[f32; 4]> {
        let Some(page) = self.texts.get(page_index) else { return Vec::new() };
        let Some((start, end)) = self.selection_range(page_index, page.glyphs.len()) else { return Vec::new() };
        let mut rects = Vec::new();
        for glyph in page.glyphs.iter().take(end + 1).skip(start) {
            if glyph.rect[2] > glyph.rect[0] && glyph.rect[3] > glyph.rect[1] {
                rects.push(glyph.rect);
            }
        }
        merge_rects(rects)
    }

    fn selection_range(&self, page_index: usize, glyphs: usize) -> Option<(usize, usize)> {
        let selection = self.selection.as_ref().filter(|selection| !selection.collapsed)?;
        if glyphs == 0 {
            return None;
        }
        let (first, last) = selection.ordered();
        if page_index < first.page || page_index > last.page {
            return None;
        }
        if first.page == last.page {
            return Some((first.glyph.min(glyphs - 1), last.glyph.min(glyphs - 1)));
        }
        if page_index == first.page {
            Some((first.glyph.min(glyphs - 1), glyphs - 1))
        } else if page_index == last.page {
            Some((0, last.glyph.min(glyphs - 1)))
        } else {
            Some((0, glyphs - 1))
        }
    }

    fn glyph_at_screen(&self, page_rects: &[Rect], pointer: egui::Pos2) -> Option<(usize, usize)> {
        for (page_index, page_rect) in page_rects.iter().enumerate() {
            if page_rect.contains(pointer) {
                let point = screen_to_page(*page_rect, self.zoom, pointer);
                return self.glyph_at(page_index, point).map(|glyph| (page_index, glyph));
            }
        }
        None
    }

    fn show_thumbnail_drawer(&mut self, ui: &mut Ui) {
        if !self.show_thumbnails || self.pages.len() <= 1 {
            return;
        }
        let pages = self.pages.clone();
        ui.allocate_ui_with_layout(vec2(92.0, ui.available_height()), Layout::top_down(Align::Center), |ui| {
            ScrollArea::vertical().id_salt("pdf-thumbnails").show(ui, |ui| {
                for (index, page_size) in pages.iter().enumerate() {
                    let width = 72.0;
                    let height = (page_size.y / page_size.x * width).clamp(24.0, 96.0);
                    let (rect, response) = ui.allocate_exact_size(vec2(width + 8.0, height + 18.0), Sense::click());
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, crate::i18n::tf("Page {page}", &[("page", &(index + 1).to_string())]))
                    });
                    let thumbnail = Rect::from_min_size(pos2(rect.min.x + 4.0, rect.min.y + 2.0), vec2(width, height));
                    if ui.clip_rect().intersects(rect) {
                        if let Some(texture) = self.thumbnails.get(&index) {
                            ui.painter().image(texture.id(), thumbnail, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        } else {
                            ui.painter().rect_filled(thumbnail, 1.0, crate::theme::pdf_page(ui));
                            ui.painter().text(
                                thumbnail.center(),
                                Align2::CENTER_CENTER,
                                "…",
                                FontId::proportional(crate::theme::text::TITLE),
                                crate::theme::pdf_page_text(ui),
                            );
                            if !self.thumbnail_pending.contains(&index) {
                                self.thumbnail_pending.insert(index);
                                let _ = self.tx.send(Command::Render { generation: self.generation, page: index, scale_milli: 250, thumbnail: true });
                            }
                        }
                        let selected = self.current_page == index + 1;
                        let color = if selected { crate::theme::pdf_sync_stroke(ui) } else { crate::theme::pdf_page_border(ui) };
                        ui.painter().rect_stroke(thumbnail, 1.0, Stroke::new(if selected { 2.0 } else { 1.0 }, color), StrokeKind::Outside);
                        ui.painter().text(
                            pos2(rect.center().x, thumbnail.bottom() + 3.0),
                            Align2::CENTER_TOP,
                            (index + 1).to_string(),
                            FontId::proportional(crate::theme::text::MICRO),
                            crate::theme::pdf_page_number(ui),
                        );
                    }
                    if response.clicked() {
                        self.scroll_to = Some(index + 1);
                    }
                }
            });
        });
    }

    pub fn open_search(&mut self) {
        self.search_open = true;
        self.search_focus = true;
    }

    pub fn toggle_invert(&mut self) {
        self.invert = !self.invert;
        self.textures.clear();
        self.texture_order.clear();
        self.pending.clear();
        self.thumbnails.clear();
        self.thumbnail_order.clear();
        self.thumbnail_pending.clear();
    }

    pub fn go_to_page(&mut self, page: usize) {
        if self.pages.is_empty() {
            return;
        }
        self.current_page = page.clamp(1, self.pages.len());
        self.scroll_to = Some(self.current_page);
    }

    pub fn toolbar(&mut self, ui: &mut Ui) {
        self.drain(ui.ctx());
        ui.horizontal(|ui| {
            if let Some(text) = self.selected_text() {
                let (kind, density) = (crate::components::Kind::Secondary, crate::components::Density::Compact);
                let copy = crate::components::button_with(ui, crate::i18n::t("Copy text"), kind, None, density, true);
                copy.response.clone().on_hover_text(crate::i18n::t("Copy selected PDF text"));
                if copy.clicked() {
                    ui.ctx().copy_text(text);
                }
            }
            if self.loading {
                crate::components::spinner(ui);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let zoom_text = format!("{:.0}%", self.zoom * 100.0);
                let zoom = crate::components::menu_button(ui, &zoom_text, Some("400%"));
                zoom.response.clone().on_hover_text(crate::i18n::t("Zoom"));
                let loaded = self.page_count() > 0;
                crate::components::menu_for(&zoom).align(egui::RectAlign::BOTTOM_END).show(|ui| {
                    ui.set_min_width(150.0);
                    if crate::components::menu_item_key(ui, crate::i18n::t("Zoom in"), &crate::components::chord("="), loaded).clicked() {
                        self.zoom_in();
                        ui.close();
                    }
                    if crate::components::menu_item_key(ui, crate::i18n::t("Zoom out"), &crate::components::chord("-"), loaded).clicked() {
                        self.zoom_out();
                        ui.close();
                    }
                    if crate::components::menu_item_key(ui, crate::i18n::t("Fit width"), &crate::components::chord("0"), loaded).clicked() {
                        self.fit_width();
                        ui.close();
                    }
                    crate::components::menu_separator(ui);
                    // The view options, here too: the bar shows them only when the pane is wide enough.
                    let count = self.page_count();
                    if count > 1 {
                        let mut thumbnails = self.show_thumbnails;
                        if crate::components::menu_check(ui, &mut thumbnails, crate::i18n::t("Page thumbnails")) {
                            self.show_thumbnails = thumbnails;
                            ui.close();
                        }
                    }
                    let mut invert = self.invert;
                    if crate::components::menu_check(ui, &mut invert, crate::i18n::t("Invert PDF preview colors")) {
                        self.toggle_invert();
                        ui.close();
                    }
                    if count > 1 {
                        crate::components::menu_separator(ui);
                        if crate::components::menu_item(ui, crate::i18n::t("Previous page"), true).clicked() {
                            self.previous_page();
                            ui.close();
                        }
                        if crate::components::menu_item(ui, crate::i18n::t("Next page"), true).clicked() {
                            self.next_page();
                            ui.close();
                        }
                    }
                    crate::components::menu_separator(ui);
                    if loaded {
                        for percent in [50, 75, 100, 150, 200, 400] {
                            let selected = (self.zoom * 100.0 - percent as f32).abs() < 0.5;
                            if crate::components::menu_radio(ui, &format!("{percent}%"), selected).clicked() {
                                self.set_zoom(percent as f32 / 100.0);
                                ui.close();
                            }
                        }
                    }
                });
                // As Overleaf's PDF bar, right to left from the zoom menu: [Invert] [Previous Next]
                // [page / N] [Zoom out, Zoom in] [zoom ▾]; 4 points inside a group, 8 between
                // groups. The page box always shows; the other groups show in this order while
                // they fit (zoom buttons, then page buttons, then invert), and the zoom menu holds
                // them all for a narrow pane.
                let count = self.page_count();
                ui.spacing_mut().item_spacing.x = crate::theme::spacing::XS;
                let pair = ICON * 2.0 + crate::theme::spacing::XS * 2.0 + crate::theme::spacing::SM;
                let page_box = if count > 0 { PAGE_GROUP } else { 0.0 };
                let fits = |ui: &Ui, width: f32, reserve: f32| ui.available_width() >= width + reserve;
                let zoom_buttons = count > 0 && fits(ui, pair, page_box);
                if zoom_buttons {
                    ui.add_space(crate::theme::spacing::XS);
                    if crate::icons::icon_button(ui, crate::icons::PLUS, crate::i18n::t("Zoom in")).clicked() {
                        self.zoom_in();
                    }
                    if crate::icons::icon_button(ui, crate::icons::MINUS, crate::i18n::t("Zoom out")).clicked() {
                        self.zoom_out();
                    }
                }
                if count > 0 {
                    ui.add_space(crate::theme::spacing::SM);
                    ui.label(format!("/ {count}"));
                    // The page box, drawn here so it is exactly as tall as the buttons (24), with the
                    // controls' 4 px corners and edge. At rest the number is painted in the box's
                    // middle, on the line of "/ N"; a click opens a field over it for typing a page.
                    // (egui's framed field was 26 tall and drew its text 2 px low.)
                    let tokens = crate::theme::tokens(ui);
                    let (frame, boxed) = ui.allocate_exact_size(egui::vec2(32.0, crate::theme::size::SLIM), egui::Sense::click());
                    let field_id = ui.make_persistent_id("pdf-page-field");
                    if boxed.clicked() {
                        ui.memory_mut(|memory| memory.request_focus(field_id));
                    }
                    let editing = ui.memory(|memory| memory.has_focus(field_id));
                    let field = if editing {
                        // The field draws its row 2 px below the centre it is given; lift it so the
                        // number does not move when typing starts.
                        let place = frame.shrink2(egui::vec2(crate::theme::spacing::XS, 0.0)).translate(egui::vec2(0.0, -2.0));
                        ui.put(
                            place,
                            egui::TextEdit::singleline(&mut self.page_input)
                                .id(field_id)
                                .frame(egui::Frame::NONE)
                                .margin(egui::Margin::ZERO)
                                .align(egui::Align2::CENTER_CENTER),
                        )
                    } else {
                        let font = ui.style().text_styles.get(&egui::TextStyle::Body).cloned().unwrap_or_default();
                        ui.painter().text(frame.center(), egui::Align2::CENTER_CENTER, &self.page_input, font, tokens.text_primary);
                        boxed.on_hover_cursor(egui::CursorIcon::Text)
                    };
                    let edge = if editing { tokens.focus_ring } else { tokens.control_border };
                    ui.painter().rect_stroke(frame, crate::theme::radius::MD, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                    field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, count > 1, crate::i18n::t("Page")));
                    if !field.has_focus() {
                        self.page_input = self.current_page.min(count).to_string();
                    } else if ui.input(|input| input.key_pressed(Key::Enter))
                        && let Ok(page) = self.page_input.trim().parse::<usize>()
                    {
                        self.go_to_page(page);
                    }
                    if fits(ui, pair, 0.0) {
                        ui.add_space(crate::theme::spacing::SM);
                        let multiple = count > 1;
                        if crate::icons::icon_button_enabled(ui, crate::icons::CHEVRON_DOWN, crate::i18n::t("Next page"), multiple).clicked() {
                            self.next_page();
                        }
                        if crate::icons::icon_button_enabled(ui, crate::icons::CHEVRON_UP, crate::i18n::t("Previous page"), multiple).clicked() {
                            self.previous_page();
                        }
                    }
                }
                if fits(ui, ICON + crate::theme::spacing::SM + crate::theme::spacing::XS, 0.0) {
                    ui.add_space(crate::theme::spacing::SM);
                    if crate::icons::icon_toggle(ui, crate::icons::CONTRAST, crate::i18n::t("Invert PDF preview colors"), self.invert).clicked() {
                        self.toggle_invert();
                    }
                }
            });
        });
        if self.search_open {
            ui.horizontal(|ui| {
                let search = crate::components::field(
                    ui,
                    crate::i18n::t("Find in PDF"),
                    &mut self.query,
                    crate::components::FieldOptions {
                        search: true,
                        placeholder: Some(crate::i18n::t("in PDF")),
                        width: Some(200.0),
                        focus: std::mem::take(&mut self.search_focus),
                        ..Default::default()
                    },
                );
                if search.changed {
                    self.search();
                }
                if !self.query.trim().is_empty() {
                    if self.matches.is_empty() {
                        ui.label("0");
                    } else {
                        ui.label(format!("{}/{}{}", self.current_match + 1, self.matches.len(), if self.search_limited { "+" } else { "" }));
                        if crate::icons::icon_button(ui, crate::icons::CHEVRON_LEFT, crate::i18n::t("Previous search match")).clicked() {
                            self.next_match(-1);
                        }
                        if crate::icons::icon_button(ui, crate::icons::CHEVRON_RIGHT, crate::i18n::t("Next search match")).clicked() {
                            self.next_match(1);
                        }
                    }
                    if search.submitted {
                        self.next_match(if ui.input(|input| input.modifiers.shift) { -1 } else { 1 });
                    }
                }
            });
        }
    }

    pub fn body(&mut self, ui: &mut Ui, sync_enabled: bool) {
        // The pane draws the rule under its toolbar; a second one here doubled it.

        if let Some(error) = &self.error {
            ui.colored_label(crate::theme::error(ui), error);
            ui.add_space(crate::theme::spacing::XS);
        }
        if self.pages.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(if self.loading {
                    crate::i18n::t("Rendering preview…")
                } else {
                    crate::i18n::t("No PDF yet. Compile the project to see the preview.")
                });
            });
            return;
        }

        if self.show_thumbnails && self.pages.len() > 1 {
            ui.horizontal_top(|ui| {
                self.show_thumbnail_drawer(ui);
                crate::theme::vrule_full(ui);
                self.show_pages(ui, sync_enabled);
            });
        } else {
            self.show_pages(ui, sync_enabled);
        }
    }
    fn show_pages(&mut self, ui: &mut Ui, sync_enabled: bool) {
        if self.fit_width {
            let max_width = self.pages.iter().map(|page| page.x).fold(1.0_f32, f32::max);
            let available = (ui.available_width() - 2.0 * PAGE_SIDE_MARGIN).max(80.0);
            self.zoom = (available / max_width).clamp(0.25, 3.0);
        }
        let ppp = ui.ctx().pixels_per_point();
        // A page's texture may not exceed the GPU's largest side (egui panics on a bigger one); past
        // it the page renders at the largest scale that fits and is drawn stretched, a little soft.
        let largest_page_side = self.pages.iter().map(|page| page.x.max(page.y)).fold(1.0_f32, f32::max);
        let texture_cap = ui.ctx().input(|input| input.max_texture_side) as f32 / largest_page_side;
        let scale_milli = ((self.zoom * ppp).clamp(0.25, 3.0).min(texture_cap) * 1000.0) as u32;
        if scale_milli != self.scale_milli {
            self.scale_milli = scale_milli;
            self.textures.clear();
            self.texture_order.clear();
            self.pending.clear();
        }

        // Pages wider than the pane scroll sideways inside the card. A vertical-only scroll area
        // is clipped by egui only vertically, so a zoomed page spilled past the card's right edge
        // (over the gap and the window's edge), and centring it cut off its left side for good.
        let available_width = ui.available_width();
        let widest_page = self.pages.iter().map(|page| page.x * self.zoom).fold(0.0_f32, f32::max);
        let content_width = available_width.max(widest_page + 2.0 * PAGE_SIDE_MARGIN);
        let mut scroll = ScrollArea::both().id_salt("pdf-preview").auto_shrink([false, false]);
        if let Some(offset) = self.pending_offset.take() {
            scroll = scroll.vertical_scroll_offset(offset);
        }
        if std::mem::take(&mut self.center_after_zoom) {
            scroll = scroll.horizontal_scroll_offset(((content_width - available_width) / 2.0).max(0.0));
        }
        let mut page_rects = Vec::with_capacity(self.pages.len());
        let mut page_ids: Vec<egui::Id> = Vec::with_capacity(self.pages.len());
        let mut runs = HashMap::new();
        self.a11y_set_selection(ui);
        // Keys on a focused page move the reading caret and select text; handled before the pages
        // are drawn, so this frame's accessibility tree already reports the new caret.
        let (last_ids, last_rects) = std::mem::take(&mut self.last_pages);
        if let Some(page) = last_ids.iter().position(|id| ui.memory(|memory| memory.has_focus(*id))) {
            self.keyboard(ui, page, &last_ids, &last_rects);
        }
        // Pages sit on the canvas layer, one step back from the toolbar above them.
        ui.painter().rect_filled(ui.available_rect_before_wrap(), 0.0, crate::theme::tokens(ui).canvas);
        let output = scroll.show(ui, |ui| {
            ui.add_space(crate::theme::spacing::XS);
            for (page_index, page_size) in self.pages.clone().into_iter().enumerate() {
                let display = vec2(page_size.x * self.zoom, page_size.y * self.zoom);
                let row_height = display.y + 22.0;
                let (rect, response) = ui.allocate_exact_size(vec2(content_width, row_height), Sense::hover());
                // From a pixel corner, so the page's texels meet screen pixels exactly.
                let page_rect = Rect::from_min_size(Rect::from_center_size(rect.center(), display).min.round_to_pixels(ppp), display);
                page_rects.push(page_rect);
                let response = ui.interact(page_rect, response.id.with("text"), Sense::click_and_drag());
                page_ids.push(response.id);
                let selection = self.a11y_selection(page_index, response.id);
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_role(egui::Role::Document);
                    node.set_label(crate::i18n::tf(
                        "Page {page} of {count}",
                        &[("page", &(page_index + 1).to_string()), ("count", &self.pages.len().to_string())],
                    ));
                    if let Some(selection) = selection {
                        node.set_text_selection(selection);
                    }
                });
                // The page's text for screen readers: each line a text run inside the page, with
                // each character's place, where it is drawn; the page reports the caret and the
                // selection in them (pages in view, and those near).
                if ui.clip_rect().intersects(rect.expand(250.0))
                    && let Some(text) = self.texts.get(page_index)
                {
                    for (index, line) in text.text_lines().into_iter().enumerate() {
                        let line_id = run_id(response.id, index);
                        runs.insert(line_id.accesskit_id(), (page_index, index));
                        ui.ctx().register_accesskit_parent(line_id, response.id);
                        let bounds = line.bounds;
                        let min = page_to_screen(page_rect, self.zoom, vec2(bounds[0], bounds[1]));
                        let max = page_to_screen(page_rect, self.zoom, vec2(bounds[2], bounds[3]));
                        let (lengths, positions, widths) = text.char_metrics(&line);
                        let zoom = self.zoom;
                        ui.ctx().accesskit_node_builder(line_id, |node| {
                            node.set_role(egui::Role::TextRun);
                            node.set_value(line.text.clone());
                            node.set_character_lengths(lengths);
                            node.set_character_positions(positions.into_iter().map(|x| x * zoom).collect::<Vec<f32>>());
                            node.set_character_widths(widths.into_iter().map(|x| x * zoom).collect::<Vec<f32>>());
                            node.set_bounds(egui::accesskit::Rect { x0: min.x.into(), y0: min.y.into(), x1: max.x.into(), y1: max.y.into() });
                        });
                    }
                }
                let visible = ui.clip_rect().intersects(rect.expand(250.0));
                let scale = self.scale_milli;

                if visible {
                    let shadow = page_rect.translate(vec2(0.0, 2.0)).expand(3.0);
                    let alpha = if ui.visuals().dark_mode { 90 } else { 22 };
                    ui.painter().rect_filled(shadow, 3.0, crate::theme::shadow(alpha));
                    if let Some(texture) = self.textures.get(&(page_index, scale)) {
                        // One texel per screen pixel: the page was rendered at this zoom and
                        // pixel density, so it is drawn at its own pixel size from a pixel corner.
                        // Stretched to the page rectangle instead (a pixel or so larger, from
                        // rounding), every pixel was resampled and the text went soft.
                        // A texture capped by the GPU's size limit is smaller than the page: stretch
                        // that one over the page instead.
                        let texels = texel_rect(page_rect.min, texture.size(), ppp);
                        let exact = (texels.width() - page_rect.width()).abs() <= 2.0;
                        ui.painter().image(
                            texture.id(),
                            if exact { texels } else { page_rect },
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        // While the page renders: a skeleton of text lines on the page, not a label.
                        ui.painter().rect_filled(page_rect, 1.0, crate::theme::pdf_page(ui));
                        paint_page_skeleton(ui, page_rect);
                        if !self.pending.contains(&(page_index, scale)) {
                            self.pending.insert((page_index, scale));
                            let _ =
                                self.tx.send(Command::Render { generation: self.generation, page: page_index, scale_milli: scale, thumbnail: false });
                        }
                    }
                    ui.painter().rect_stroke(page_rect, 1.0, Stroke::new(1.0, crate::theme::pdf_page_border(ui)), StrokeKind::Outside);
                    ui.painter().text(
                        pos2(page_rect.center().x, page_rect.bottom() + 5.0),
                        Align2::CENTER_TOP,
                        (page_index + 1).to_string(),
                        FontId::proportional(crate::theme::text::MICRO),
                        crate::theme::pdf_page_number(ui),
                    );
                    paint_rects(ui, page_rect, self.zoom, &self.search_rects(page_index), crate::theme::pdf_search(ui));
                    paint_rects(ui, page_rect, self.zoom, &self.current_match_rects(page_index), crate::theme::pdf_search_current(ui));
                    paint_rects(ui, page_rect, self.zoom, &self.selection_rects(page_index), crate::theme::pdf_selection(ui));
                    // With keyboard focus: the focus ring around the page, and the reading caret.
                    if ui.memory(|memory| memory.has_focus(response.id)) {
                        let ring = crate::theme::tokens(ui).focus_ring;
                        ui.painter().rect_stroke(page_rect, 1.0, Stroke::new(2.0, ring), StrokeKind::Outside);
                        if let Some(caret) = self.caret_rect(page_index)
                            && self.selection.as_ref().is_some_and(|selection| selection.collapsed)
                        {
                            let top = page_to_screen(page_rect, self.zoom, vec2(caret[0], caret[1]));
                            let bottom = page_to_screen(page_rect, self.zoom, vec2(caret[0], caret[3]));
                            ui.painter().line_segment([top, bottom], Stroke::new(1.5, ring));
                        }
                    }
                    if let Some((page, x, y)) = self.highlight
                        && page as usize == page_index + 1
                    {
                        let position = page_to_screen(page_rect, self.zoom, vec2(x, y));
                        ui.painter().circle_filled(position, 6.0, crate::theme::pdf_sync_fill(ui));
                        ui.painter().circle_stroke(position, 7.0, Stroke::new(1.5, crate::theme::pdf_sync_stroke(ui)));
                    }
                }

                if response.drag_started()
                    && let Some(pointer) = response.interact_pointer_pos()
                    && page_rect.contains(pointer)
                    && let Some(glyph) = self.glyph_at(page_index, screen_to_page(page_rect, self.zoom, pointer))
                {
                    let point = SelectionPoint { page: page_index, glyph };
                    self.selection = Some(PdfSelection { anchor: point, focus: point, collapsed: false });
                    self.selection_drag = true;
                }
                if response.clicked()
                    && let Some(pointer) = response.interact_pointer_pos()
                    && page_rect.contains(pointer)
                {
                    self.selection = None;
                    self.selection_drag = false;
                    if sync_enabled {
                        let local = screen_to_page(page_rect, self.zoom, pointer);
                        self.click = Some((page_index as u32 + 1, local.x, local.y));
                    }
                }
                if self.scroll_to == Some(page_index + 1) {
                    ui.scroll_to_rect(rect, Some(Align::Center));
                    self.scroll_to = None;
                }
            }
            ui.add_space(crate::theme::spacing::SM);
        });
        self.scroll_offset = output.state.clamped_offset().y;
        self.a11y_runs = runs;
        self.last_pages = (page_ids, page_rects.clone());
        if self.selection_drag {
            if let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
                && let Some((page, glyph)) = self.glyph_at_screen(&page_rects, pointer)
                && let Some(selection) = self.selection.as_mut()
            {
                selection.focus = SelectionPoint { page, glyph };
            }
            if ui.input(|input| input.pointer.any_released()) {
                self.selection_drag = false;
            }
        }
        let center = ui.clip_rect().center().y;
        if let Some((index, rect)) = page_rects.iter().enumerate().min_by_key(|(_, rect)| (rect.center().y - center).abs() as i32) {
            self.current_page = index + 1;
            let point = egui::pos2(rect.center().x, center.clamp(rect.top(), rect.bottom()));
            let local = screen_to_page(*rect, self.zoom, point);
            self.view_anchor = Some((index as u32 + 1, local.x, local.y));
        }
    }
}

#[cfg(test)]
#[test]
fn pdf_pages_and_thumbnails_expose_accessible_names() {
    let ctx = crate::fonts::test_context();
    ctx.enable_accesskit();
    let mut pane = PdfPane::new();
    pane.pages = vec![vec2(100.0, 120.0); 2];
    pane.texts = vec![
        PageText::from_glyphs(vec![crate::pdf_text::TextGlyph { text: "Hello".into(), rect: [4.0, 4.0, 40.0, 14.0] }]),
        PageText::from_glyphs(vec![crate::pdf_text::TextGlyph { text: "World".into(), rect: [4.0, 4.0, 40.0, 14.0] }]),
    ];
    pane.show_thumbnails = true;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 700.0));
    let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
        pane.toolbar(ui);
        pane.body(ui, false);
    });
    output.textures_delta.clear();
    let tree = output.platform_output.accesskit_update.unwrap();
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Document && node.label() == Some("Page 1 of 2")));
    assert!(tree.nodes.iter().any(|(_, node)| node.role() == egui::Role::Button && node.label() == Some("Page 1")));
}

#[cfg(test)]
#[test]
fn search_and_selection_use_the_extracted_sample_text() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample/hello/main.pdf");
    let Ok(bytes) = std::fs::read(&path) else { return };
    let pdf = craft_pdf::open_slice(&bytes, None).unwrap();
    let mut pane = PdfPane::new();
    pane.pages = vec![vec2(612.0, 792.0); pdf.pages().len()];
    pane.texts = pdf_text::extract(&pdf);
    pane.query = "TypesetCraft Sample".into();
    pane.search();
    assert!(!pane.matches.is_empty());
    assert_eq!(pane.matches[0].page, 0);
    pane.next_match(1);
    assert_eq!(pane.current_match, 1 % pane.matches.len());

    let page = &pane.texts[0];
    let start = page.text.find("Welcome").unwrap();
    let end = start + "Welcome".len();
    let first = page.starts.partition_point(|offset| *offset <= start) - 1;
    let last = page.starts.partition_point(|offset| *offset < end) - 1;
    pane.selection =
        Some(PdfSelection { anchor: SelectionPoint { page: 0, glyph: first }, focus: SelectionPoint { page: 0, glyph: last }, collapsed: false });
    assert!(pane.selected_text().is_some_and(|text| text.contains("Welcome")));
    assert!(!pane.selection_rects(0).is_empty());
}

#[cfg(test)]
#[test]
fn selection_can_span_pages_and_copy_with_separators() {
    let mut pane = PdfPane::new();
    pane.texts = vec![
        PageText::from_glyphs(vec![
            crate::pdf_text::TextGlyph { text: "one".into(), rect: [0.0, 0.0, 10.0, 10.0] },
            crate::pdf_text::TextGlyph { text: "two".into(), rect: [12.0, 0.0, 22.0, 10.0] },
        ]),
        PageText::from_glyphs(vec![crate::pdf_text::TextGlyph { text: "three".into(), rect: [0.0, 0.0, 15.0, 10.0] }]),
    ];
    pane.selection =
        Some(PdfSelection { anchor: SelectionPoint { page: 0, glyph: 1 }, focus: SelectionPoint { page: 1, glyph: 0 }, collapsed: false });
    assert_eq!(pane.selected_text().as_deref(), Some("two\nthree"));
    assert!(!pane.selection_rects(0).is_empty());
    assert!(!pane.selection_rects(1).is_empty());
}

#[cfg(test)]
#[test]
fn line_rects_merge_and_separate_rows() {
    let rects = merge_rects(vec![[0.0, 0.0, 5.0, 10.0], [6.0, 0.0, 12.0, 10.0], [0.0, 20.0, 5.0, 30.0]]);
    assert_eq!(rects, vec![[0.0, 0.0, 12.0, 10.0], [0.0, 20.0, 5.0, 30.0]]);
}

#[cfg(test)]
#[test]
fn workspace_pdf_view_waits_for_pages_and_clamps_page_after_load() {
    let mut pane = PdfPane::new();
    pane.restore_workspace_view((9, 1.5, false));
    assert_eq!(pane.workspace_view(), (1, 1.5, false));
    pane.pages = vec![vec2(100.0, 100.0); 3];
    pane.restore_workspace_view((9, 1.5, false));
    assert_eq!(pane.workspace_view(), (3, 1.5, false));
    pane.clear();
    assert_eq!(pane.page_count(), 0);
}

#[cfg(test)]
#[test]
fn deferred_workspace_page_keeps_zoom_and_fit_changed_before_load() {
    let ctx = crate::fonts::test_context();
    let mut app = crate::TypesetCraftApp::empty();
    app.pdf.restore_workspace_view((9, 1.5, false));
    app.workspace_pdf_pending = Some(9);
    app.pdf.zoom_in();
    app.pdf.pages = vec![vec2(100.0, 100.0); 3];
    let mut frame = eframe::Frame::_new_kittest();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| eframe::App::ui(&mut app, ui, &mut frame));
    output.textures_delta.clear();
    assert!(app.workspace_pdf_pending.is_none());
    let view = app.pdf.workspace_view();
    assert_eq!(view.0, 3);
    assert!((view.1 - 1.8).abs() < 0.001);
    assert!(!view.2);
}

#[cfg(test)]
#[test]
fn page_navigation_stays_within_the_document() {
    let mut pane = PdfPane::new();
    pane.pages = vec![vec2(100.0, 100.0); 3];
    pane.previous_page();
    assert_eq!(pane.current_page, 1);
    pane.next_page();
    assert_eq!((pane.current_page, pane.scroll_to), (2, Some(2)));
    pane.next_page();
    pane.next_page();
    assert_eq!(pane.current_page, 3);
    pane.previous_page();
    assert_eq!((pane.current_page, pane.scroll_to), (2, Some(2)));
}

#[cfg(test)]
#[test]
fn synctex_near_the_top_stays_near_the_top_at_any_zoom() {
    for zoom in [0.5, 2.0] {
        let page = Rect::from_min_size(pos2(20.0, 30.0), vec2(200.0, 300.0) * zoom);
        let near_top = vec2(40.0, 50.0);
        let screen = page_to_screen(page, zoom, near_top);
        assert!(page.contains(screen) && screen.y < page.center().y);
        assert_eq!(screen_to_page(page, zoom, screen), near_top);
    }
}

// SyncTeX and the preview both measure downwards from the page top.
/// Grey bars where a page's text lines will be: a title, then paragraphs of lines of varied
/// length, inside the page's margins.
fn paint_page_skeleton(ui: &Ui, page: Rect) {
    let fill = crate::theme::pdf_page_text(ui).gamma_multiply(0.12);
    let margin = page.width() * 0.12;
    let line = (page.height() * 0.018).max(2.0);
    let pitch = line * 2.2;
    let mut y = page.top() + page.height() * 0.1;
    let left = page.left() + margin;
    let width = page.width() - 2.0 * margin;
    // The title, centred and short.
    ui.painter().rect_filled(Rect::from_center_size(pos2(page.center().x, y), vec2(width * 0.5, line * 1.6)), line / 2.0, fill);
    y += pitch * 2.5;
    let lengths = [1.0, 0.96, 0.99, 0.62];
    let mut index = 0;
    while y < page.bottom() - page.height() * 0.1 {
        let length = lengths[index % lengths.len()];
        ui.painter().rect_filled(Rect::from_min_size(pos2(left, y), vec2(width * length, line)), line / 2.0, fill);
        y += pitch;
        index += 1;
        if index % lengths.len() == 0 {
            y += pitch;
        }
    }
}

/// Where a page texture of `size` pixels is drawn from `min`: from the pixel corner at or before
/// `min`, exactly `size` pixels large.
fn texel_rect(min: egui::Pos2, size: [usize; 2], pixels_per_point: f32) -> Rect {
    let size = vec2(size[0] as f32, size[1] as f32) / pixels_per_point;
    Rect::from_min_size(min.round_to_pixels(pixels_per_point), size)
}

#[test]
fn a_page_texture_is_drawn_one_texel_per_pixel() {
    for ppp in [1.0, 1.25, 2.0] {
        let rect = texel_rect(pos2(822.4, 80.3), [435, 563], ppp);
        let pixels = rect.size() * ppp;
        assert!((pixels.x - 435.0).abs() < 1e-3 && (pixels.y - 563.0).abs() < 1e-3, "{ppp}: {pixels:?}");
        let corner = rect.min.to_vec2() * ppp;
        assert!((corner.x - corner.x.round()).abs() < 1e-3 && (corner.y - corner.y.round()).abs() < 1e-3, "{ppp}: {corner:?}");
    }
}

fn page_to_screen(page: Rect, zoom: f32, point: Vec2) -> egui::Pos2 {
    page.min + point * zoom
}

fn screen_to_page(page: Rect, zoom: f32, point: egui::Pos2) -> Vec2 {
    (point - page.min) / zoom
}

fn paint_rects(ui: &Ui, page: Rect, zoom: f32, rects: &[[f32; 4]], color: Color32) {
    let painter = ui.painter();
    for [left, top, right, bottom] in rects {
        let min = page.min + vec2(*left, *top) * zoom;
        let max = page.min + vec2(*right, *bottom) * zoom;
        painter.rect_filled(Rect::from_min_max(min, max), 1.0, color);
    }
}

pub(crate) fn fold(text: &str) -> (String, Vec<usize>) {
    let mut folded = String::with_capacity(text.len());
    let mut map = Vec::with_capacity(text.len() + 1);
    for (index, ch) in text.char_indices() {
        if ch == '\n' {
            folded.push(' ');
            map.push(index);
            continue;
        }
        for lower in ch.to_lowercase() {
            folded.push(lower);
            for _ in 0..lower.len_utf8() {
                map.push(index);
            }
        }
    }
    map.push(text.len());
    (folded, map)
}

fn merge_rects(mut rects: Vec<[f32; 4]>) -> Vec<[f32; 4]> {
    rects.retain(|rect| rect.iter().all(|value| value.is_finite()) && rect[2] > rect[0] && rect[3] > rect[1]);
    rects.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])));
    let mut merged: Vec<[f32; 4]> = Vec::with_capacity(rects.len());
    for rect in rects {
        if let Some(last) = merged.last_mut()
            && (rect[1] - last[1]).abs() <= 2.0
            && rect[0] <= last[2] + 2.0
            && rect[2] >= last[0] - 2.0
        {
            last[0] = last[0].min(rect[0]);
            last[1] = last[1].min(rect[1]);
            last[2] = last[2].max(rect[2]);
            last[3] = last[3].max(rect[3]);
            continue;
        }
        merged.push(rect);
    }
    merged
}

fn worker(rx: Receiver<Command>, tx: Sender<Message>) {
    let mut pdf: Option<craft_pdf::syntax::Pdf> = None;
    while let Ok(command) = rx.recv() {
        match command {
            Command::Shutdown => break,
            Command::Load { generation, bytes } => match open_slice(&bytes, None) {
                Ok(document) => {
                    let pages = document
                        .pages()
                        .iter()
                        .map(|page| {
                            let (width, height) = page.render_dimensions();
                            [width.max(1.0), height.max(1.0)]
                        })
                        .collect();
                    // ponytail: text extraction finishes before the first page; move it to a
                    // separate message if very large PDFs make opening slow.
                    let texts = pdf_text::extract(&document);
                    pdf = Some(document);
                    if tx.send(Message::Loaded { generation, pages, texts, error: None }).is_err() {
                        break;
                    }
                }
                Err(error) => {
                    pdf = None;
                    if tx.send(Message::Loaded { generation, pages: Vec::new(), texts: Vec::new(), error: Some(error.to_string()) }).is_err() {
                        break;
                    }
                }
            },
            Command::Render { generation, page, scale_milli, thumbnail } => {
                let Some(document) = &pdf else {
                    let _ = tx.send(Message::Error { generation, message: "no PDF is loaded".into(), thumbnail });
                    continue;
                };
                let Some(page_ref) = document.pages().get(page) else {
                    let _ = tx.send(Message::Error { generation, message: format!("page {} is out of range", page + 1), thumbnail });
                    continue;
                };
                let scale = scale_milli as f32 / 1000.0;
                let options = Options { scale: [scale, scale], background: [255; 4], ..Default::default() };
                match raster::render(page_ref, &RenderCache::new(), &Default::default(), &options) {
                    Ok(raster) => {
                        let rgba = raster.bytes().to_vec();
                        if tx
                            .send(Message::Rendered {
                                generation,
                                page,
                                scale_milli,
                                width: raster.width,
                                height: raster.height,
                                rgba,
                                thumbnail,
                                error: None,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = tx.send(Message::Error { generation, message: format!("could not render page {}: {error}", page + 1), thumbnail });
                    }
                }
            }
        }
    }
}

/// The AccessKit id of line `line`'s text run on the page whose node is `page`.
fn run_id(page: egui::Id, line: usize) -> egui::Id {
    page.with(("line", line))
}

impl PdfPane {
    #[cfg(test)]
    pub(crate) fn selected_text_for_test(&self) -> Option<String> {
        self.selected_text()
    }

    /// The glyph after `point` in reading order, across pages (`None` at the end).
    fn next_glyph(&self, point: SelectionPoint) -> Option<SelectionPoint> {
        let glyphs = self.texts.get(point.page).map_or(0, |page| page.glyphs.len());
        if point.glyph + 1 < glyphs {
            return Some(SelectionPoint { page: point.page, glyph: point.glyph + 1 });
        }
        (point.page + 1..self.texts.len()).find(|page| !self.texts[*page].glyphs.is_empty()).map(|page| SelectionPoint { page, glyph: 0 })
    }

    /// The glyph before `point` in reading order, across pages (`None` at the start).
    fn previous_glyph(&self, point: SelectionPoint) -> Option<SelectionPoint> {
        if point.glyph > 0 {
            return Some(SelectionPoint { page: point.page, glyph: point.glyph - 1 });
        }
        (0..point.page)
            .rev()
            .find(|page| !self.texts[*page].glyphs.is_empty())
            .map(|page| SelectionPoint { page, glyph: self.texts[page].glyphs.len() - 1 })
    }

    /// The glyph on the line above or below `point`, nearest to it across the page (crossing to
    /// the neighbouring page at the first or last line).
    fn vertical_glyph(&self, point: SelectionPoint, down: bool) -> Option<SelectionPoint> {
        let page = self.texts.get(point.page)?;
        let lines = page.text_lines();
        let line = lines.iter().position(|line| line.glyphs.contains(&point.glyph))?;
        let x = page.glyphs.get(point.glyph).map_or(0.0, |glyph| (glyph.rect[0] + glyph.rect[2]) / 2.0);
        let nearest = |page: usize, line: &pdf_text::TextLine| {
            let glyphs = &self.texts[page].glyphs;
            line.glyphs.clone().min_by(|a, b| {
                let distance = |glyph: usize| ((glyphs[glyph].rect[0] + glyphs[glyph].rect[2]) / 2.0 - x).abs();
                distance(*a).total_cmp(&distance(*b))
            })
        };
        let target = if down { line + 1 } else { line.checked_sub(1).unwrap_or(usize::MAX) };
        if let Some(next) = lines.get(target) {
            return nearest(point.page, next).map(|glyph| SelectionPoint { page: point.page, glyph });
        }
        // Past the page's first or last line: the nearest glyph on the next or previous page's
        // first or last line.
        let pages: Vec<usize> = if down { (point.page + 1..self.texts.len()).collect() } else { (0..point.page).rev().collect() };
        let page = pages.into_iter().find(|page| !self.texts[*page].text_lines().is_empty())?;
        let lines = self.texts[page].text_lines();
        let line = if down { lines.first()? } else { lines.last()? };
        nearest(page, line).map(|glyph| SelectionPoint { page, glyph })
    }

    /// The first or last glyph of `point`'s line.
    fn line_edge(&self, point: SelectionPoint, end: bool) -> Option<SelectionPoint> {
        let line = self.texts.get(point.page)?.text_lines().into_iter().find(|line| line.glyphs.contains(&point.glyph))?;
        Some(SelectionPoint { page: point.page, glyph: if end { line.glyphs.end - 1 } else { line.glyphs.start } })
    }

    /// The caret's box (the glyph it stands before) on `page`, in page points.
    fn caret_rect(&self, page: usize) -> Option<[f32; 4]> {
        let selection = self.selection.as_ref()?;
        (selection.focus.page == page).then(|| self.texts.get(page)?.glyphs.get(selection.focus.glyph).map(|glyph| glyph.rect))?
    }

    /// Arrow keys, Home and End move the reading caret on a focused page (Shift selects), Ctrl/⌘
    /// A selects the page, Ctrl/⌘ C copies; the caret stays in view, moving focus between pages.
    fn keyboard(&mut self, ui: &mut Ui, page: usize, page_ids: &[egui::Id], page_rects: &[Rect]) {
        use egui::{Key, Modifiers};
        let first = self.texts.get(page).filter(|text| !text.glyphs.is_empty()).map(|_| SelectionPoint { page, glyph: 0 });
        let caret = self.selection.as_ref().map(|selection| selection.focus).or(first);
        let Some(caret) = caret else { return };
        let shift = ui.input(|input| input.modifiers.shift);
        let mut moved: Option<SelectionPoint> = None;
        for (key, step) in [(Key::ArrowRight, 0), (Key::ArrowLeft, 1), (Key::ArrowDown, 2), (Key::ArrowUp, 3), (Key::End, 4), (Key::Home, 5)] {
            let pressed = ui.input_mut(|input| input.consume_key(Modifiers::NONE, key) || input.consume_key(Modifiers::SHIFT, key));
            if !pressed {
                continue;
            }
            moved = match step {
                0 => self.next_glyph(caret),
                1 => self.previous_glyph(caret),
                2 => self.vertical_glyph(caret, true),
                3 => self.vertical_glyph(caret, false),
                4 => self.line_edge(caret, true),
                _ => self.line_edge(caret, false),
            }
            .or(Some(caret));
        }
        if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::A))
            && let Some(text) = self.texts.get(page).filter(|text| !text.glyphs.is_empty())
        {
            let last = text.glyphs.len() - 1;
            self.selection =
                Some(PdfSelection { anchor: SelectionPoint { page, glyph: 0 }, focus: SelectionPoint { page, glyph: last }, collapsed: false });
        }
        if ui.input(|input| input.events.iter().any(|event| matches!(event, egui::Event::Copy)))
            && let Some(text) = self.selected_text()
        {
            ui.ctx().copy_text(text);
        }
        let Some(point) = moved else { return };
        let anchor = match &self.selection {
            Some(selection) if shift && !selection.collapsed => selection.anchor,
            _ => caret,
        };
        self.selection = Some(if shift {
            PdfSelection { anchor, focus: point, collapsed: false }
        } else {
            PdfSelection { anchor: point, focus: point, collapsed: true }
        });
        if point.page != page
            && let Some(id) = page_ids.get(point.page)
        {
            ui.memory_mut(|memory| memory.request_focus(*id));
        }
        if let (Some(rect), Some(page_rect)) = (self.caret_rect(point.page), page_rects.get(point.page)) {
            let min = page_to_screen(*page_rect, self.zoom, vec2(rect[0], rect[1]));
            let max = page_to_screen(*page_rect, self.zoom, vec2(rect[2], rect[3]));
            ui.scroll_to_rect(Rect::from_min_max(min, max).expand(24.0), None);
        }
        ui.ctx().request_repaint();
    }

    /// The selection (or caret) for the page node `page_id`, as AccessKit positions in its runs.
    fn a11y_selection(&self, page: usize, page_id: egui::Id) -> Option<egui::accesskit::TextSelection> {
        let selection = self.selection.as_ref()?;
        let text = self.texts.get(page)?;
        let lines = text.text_lines();
        let position = |point: SelectionPoint, after: bool| -> Option<egui::accesskit::TextPosition> {
            let glyph = if point.page == page {
                point.glyph
            } else if (point.page, point.glyph) < (page, 0) {
                0
            } else {
                text.glyphs.len().checked_sub(1)?
            };
            let (index, line) = lines.iter().enumerate().find(|(_, line)| line.glyphs.contains(&glyph))?;
            let mut character_index = text.char_of_glyph(line, glyph);
            if after {
                character_index += text.glyphs[glyph].text.chars().count();
            }
            Some(egui::accesskit::TextPosition { node: run_id(page_id, index).accesskit_id(), character_index })
        };
        let (first, last) = selection.ordered();
        if !selection.collapsed && (page < first.page || page > last.page) {
            return None;
        }
        if selection.collapsed {
            let caret = position(selection.focus, false)?;
            return (selection.focus.page == page).then_some(egui::accesskit::TextSelection { anchor: caret, focus: caret });
        }
        let forward = (selection.anchor.page, selection.anchor.glyph) <= (selection.focus.page, selection.focus.glyph);
        Some(egui::accesskit::TextSelection { anchor: position(selection.anchor, !forward)?, focus: position(selection.focus, forward)? })
    }

    /// A screen reader setting the selection (or placing its caret) in a page's text runs.
    fn a11y_set_selection(&mut self, ui: &Ui) {
        let requests: Vec<egui::accesskit::TextSelection> = ui.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::SetTextSelection,
                        data: Some(egui::accesskit::ActionData::SetTextSelection(selection)),
                        ..
                    }) => Some(*selection),
                    _ => None,
                })
                .collect()
        });
        for request in requests {
            let point = |position: egui::accesskit::TextPosition| -> Option<SelectionPoint> {
                let (page, line) = *self.a11y_runs.get(&position.node)?;
                let text = self.texts.get(page)?;
                let line = text.text_lines().into_iter().nth(line)?;
                let byte = line.text.char_indices().nth(position.character_index).map_or(line.text.len(), |(byte, _)| byte);
                Some(SelectionPoint { page, glyph: text.glyph_of_byte(&line, line.start + byte) })
            };
            if let (Some(anchor), Some(focus)) = (point(request.anchor), point(request.focus)) {
                self.selection = Some(PdfSelection { anchor, focus, collapsed: request.anchor == request.focus });
            }
        }
    }
}
