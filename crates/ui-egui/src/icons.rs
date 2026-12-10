//! Semantic icons for the UI: Material Symbols registered as a craft-ui app icon set.
//!
//! The constants are icon names, not font glyphs. Buttons and rows show them through `craft-ui`;
//! there is no icon font to install.

use craft_behavior::IconId;
use craft_ui::buttons::{ButtonOutput, IconButton};
use craft_ui::contract::{Props as _, Show as _};
use egui::Ui;

// Files and documents.
pub const FILE: &str = "ms_description";
pub const FOLDER: &str = "ms_folder";
pub const FOLDER_OPEN: &str = "ms_folder_open";
pub const FILE_TEX: &str = "ms_description";
pub const FILE_TYP: &str = "ms_description";
pub const FILE_BIB: &str = "ms_menu_book";
pub const FILE_IMAGE: &str = "ms_image";
pub const TEMPLATE: &str = "ms_article";

// Actions and navigation.
pub const BUILD: &str = "ms_play_arrow";
/// The build log and its problems: a page of lines, as on Overleaf's logs button.
pub const LOG: &str = "ms_article";
pub const HISTORY: &str = "ms_history";
pub const LAYOUT: &str = "ms_space_dashboard";
pub const EXPORT: &str = "ms_download";
pub const UPLOAD: &str = "ms_upload";
pub const SEARCH: &str = "ms_search";
pub const SETTINGS: &str = "ms_settings";
pub const HELP: &str = "ms_help";
pub const PLUS: &str = "ms_add";
/// Zoom out: the horizontal bar of `add`.
pub const MINUS: &str = "ms_remove";
pub const CHEVRON_LEFT: &str = "ms_chevron_left";
pub const CHEVRON_RIGHT: &str = "ms_chevron_right";
pub const CHEVRON_UP: &str = "ms_expand_less";
pub const CHEVRON_DOWN: &str = "ms_expand_more";
pub const CLOSE: &str = "ms_close";
pub const TRASH: &str = "ms_delete";
pub const REFRESH: &str = "ms_refresh";
pub const BOOK: &str = "ms_menu_book";
pub const ARCHIVE: &str = "ms_inventory_2";
pub const TAG: &str = "ms_label";
pub const SYNC_TO_PDF: &str = "ms_arrow_forward";
pub const SYNC_TO_CODE: &str = "ms_arrow_back";

// Editor formatting.
pub const CODE: &str = "ms_code";
pub const BOLD: &str = "ms_format_bold";
pub const ITALIC: &str = "ms_format_italic";
pub const MATH: &str = "ms_functions";
pub const CITE: &str = "ms_menu_book";
pub const LINK: &str = "ms_link";
pub const MORE: &str = "ms_more_horiz";
pub const UNDO: &str = "ms_undo";
pub const REDO: &str = "ms_redo";
pub const CONTRAST: &str = "ms_contrast";
pub const LIST: &str = "ms_format_list_bulleted";
pub const LIST_NUMBERED: &str = "ms_format_list_numbered";
pub const TABLE: &str = "ms_table_chart";
pub const FONT_SYMBOL: &str = "ms_special_character";
pub const CROSS_REFERENCE: &str = "ms_bookmark";
/// Dashboard Favorites: the same bookmark glyph, named for its meaning here.
pub const FAVORITE: &str = "ms_bookmark";

// Status.
pub const CHECK: &str = "ms_check";
pub const ERROR: &str = "ms_error";
pub const INFO: &str = "ms_info";

/// Google Material Symbols (Outlined, weight 400, 24 px; Apache-2.0, see ATTRIBUTION.md), the
/// icon family Overleaf uses, registered beside the craft-ui catalog under an `ms_` prefix so
/// their names never clash with it.
static MATERIAL: craft_ui::primitives::AppIcons = craft_ui::primitives::AppIcons::new(
    "material-symbols",
    None,
    &[
        ("ms_add", include_bytes!("../icons/material/add.svg")),
        ("ms_arrow_back", include_bytes!("../icons/material/arrow_back.svg")),
        ("ms_arrow_forward", include_bytes!("../icons/material/arrow_forward.svg")),
        ("ms_article", include_bytes!("../icons/material/article.svg")),
        ("ms_bookmark", include_bytes!("../icons/material/bookmark.svg")),
        ("ms_check", include_bytes!("../icons/material/check.svg")),
        ("ms_chevron_left", include_bytes!("../icons/material/chevron_left.svg")),
        ("ms_chevron_right", include_bytes!("../icons/material/chevron_right.svg")),
        ("ms_close", include_bytes!("../icons/material/close.svg")),
        ("ms_code", include_bytes!("../icons/material/code.svg")),
        ("ms_contrast", include_bytes!("../icons/material/contrast.svg")),
        ("ms_delete", include_bytes!("../icons/material/delete.svg")),
        ("ms_description", include_bytes!("../icons/material/description.svg")),
        ("ms_download", include_bytes!("../icons/material/download.svg")),
        ("ms_error", include_bytes!("../icons/material/error.svg")),
        ("ms_expand_less", include_bytes!("../icons/material/expand_less.svg")),
        ("ms_expand_more", include_bytes!("../icons/material/expand_more.svg")),
        ("ms_folder", include_bytes!("../icons/material/folder.svg")),
        ("ms_folder_open", include_bytes!("../icons/material/folder_open.svg")),
        ("ms_format_bold", include_bytes!("../icons/material/format_bold.svg")),
        ("ms_format_italic", include_bytes!("../icons/material/format_italic.svg")),
        ("ms_format_list_bulleted", include_bytes!("../icons/material/format_list_bulleted.svg")),
        ("ms_format_list_numbered", include_bytes!("../icons/material/format_list_numbered.svg")),
        ("ms_functions", include_bytes!("../icons/material/functions.svg")),
        ("ms_grid_view", include_bytes!("../icons/material/grid_view.svg")),
        ("ms_help", include_bytes!("../icons/material/help.svg")),
        ("ms_history", include_bytes!("../icons/material/history.svg")),
        ("ms_image", include_bytes!("../icons/material/image.svg")),
        ("ms_info", include_bytes!("../icons/material/info.svg")),
        ("ms_inventory_2", include_bytes!("../icons/material/inventory_2.svg")),
        ("ms_label", include_bytes!("../icons/material/label.svg")),
        ("ms_link", include_bytes!("../icons/material/link.svg")),
        ("ms_menu_book", include_bytes!("../icons/material/menu_book.svg")),
        ("ms_more_horiz", include_bytes!("../icons/material/more_horiz.svg")),
        ("ms_play_arrow", include_bytes!("../icons/material/play_arrow.svg")),
        ("ms_redo", include_bytes!("../icons/material/redo.svg")),
        ("ms_refresh", include_bytes!("../icons/material/refresh.svg")),
        ("ms_remove", include_bytes!("../icons/material/remove.svg")),
        ("ms_search", include_bytes!("../icons/material/search.svg")),
        ("ms_settings", include_bytes!("../icons/material/settings.svg")),
        ("ms_space_dashboard", include_bytes!("../icons/material/space_dashboard.svg")),
        ("ms_special_character", include_bytes!("../icons/material/special_character.svg")),
        ("ms_table_chart", include_bytes!("../icons/material/table_chart.svg")),
        ("ms_undo", include_bytes!("../icons/material/undo.svg")),
        ("ms_upload", include_bytes!("../icons/material/upload.svg")),
    ],
);

/// Registers the Material Symbols set; call once at startup, before the first frame.
pub fn install() {
    craft_ui::primitives::register_app_icons(&MATERIAL);
}

/// A 24x24 icon-only button with a tooltip and an AccessKit label.
///
/// `label` is the accessible name and the tooltip text; it must describe the action, not the icon.
pub fn icon_button(ui: &mut Ui, icon: &'static str, label: &str) -> ButtonOutput {
    IconButton::new(IconId::new(icon)).label(label.to_owned()).tooltip(label.to_owned()).show(ui)
}

/// An icon button that stays lit while `on` (Invert colours): the kit's on look, the same size
/// as every other icon button.
pub fn icon_toggle(ui: &mut Ui, icon: &'static str, label: &str, on: bool) -> ButtonOutput {
    IconButton::new(IconId::new(icon)).label(label.to_owned()).tooltip(label.to_owned()).selected(on).show(ui)
}

/// [`icon_button`] with an enabled state.
pub fn icon_button_enabled(ui: &mut Ui, icon: &'static str, label: &str, enabled: bool) -> ButtonOutput {
    IconButton::new(IconId::new(icon)).label(label.to_owned()).tooltip(label.to_owned()).enabled(enabled).show(ui)
}

// The TypesetCraft mark (`assets/brand/`): a "T" inside a pair of braces whose left arm ends in a
// fountain-pen nib. Drawn here as vectors from the SVG's own coordinates, so it is sharp at every
// size and follows the theme: the files' fixed colours (black/white "T", white nib details) would
// vanish on one of the two themes.

/// The app icon as shipped: the white tile, for the window and taskbar.
pub const APP_ICON_SVG: &[u8] = include_bytes!("../../../assets/brand/TypesetCraft-AppIcon.svg");

/// The colours of one painting of the mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkColors {
    /// The "T".
    pub ink: egui::Color32,
    /// The braces and the nib.
    pub accent: egui::Color32,
    /// The nib's slit, breather hole and outline: the colour behind the mark, so the nib reads as
    /// cut out of the brace it sits on.
    pub cut: egui::Color32,
}

impl MarkColors {
    /// The full-colour mark on `background`: the "T" in the text colour, braces and nib in the
    /// brand blue (`theme::Tokens::brand`).
    pub(crate) fn brand(ui: &Ui, background: egui::Color32) -> Self {
        let tokens = crate::theme::tokens(ui);
        Self { ink: tokens.text_primary, accent: tokens.brand, cut: background }
    }

    /// The monochrome mark (`TypesetCraft-Icon-Monochrome.svg`) in `tint` on `background`.
    // Unused until the title bar (or a muted footer) takes it.
    #[allow(dead_code)]
    pub fn mono(tint: egui::Color32, background: egui::Color32) -> Self {
        Self { ink: tint, accent: tint, cut: background }
    }
}

/// The part of the SVG's 256-unit viewBox the mark fills, with a hair of room for the strokes:
/// the tile's own margin is left out so the mark fills a small slot (a title bar, a sidebar).
const MARK_BOX: (f32, f32, f32) = (50.0, 50.0, 156.0);

/// Paints the mark into the square of side `rect.height()` at the left of `rect` (the whole of
/// `rect` when it is square). For the app icon in the title bar and the dashboard header.
pub fn paint_mark(painter: &egui::Painter, rect: egui::Rect, colors: MarkColors) {
    use egui::{Pos2, Shape, Stroke, pos2, vec2};
    let side = rect.width().min(rect.height());
    let square = egui::Rect::from_min_size(pos2(rect.left(), rect.center().y - side / 2.0), vec2(side, side));
    let (ox, oy, extent) = MARK_BOX;
    let scale = side / extent;
    let at = |x: f32, y: f32| pos2(square.left() + (x - ox) * scale, square.top() + (y - oy) * scale);

    // The "T": the bar and the stem.
    painter.rect_filled(egui::Rect::from_min_max(at(56.0, 54.0), at(200.0, 82.0)), 0.0, colors.ink);
    painter.rect_filled(egui::Rect::from_min_max(at(114.0, 82.0), at(142.0, 202.0)), 0.0, colors.ink);

    // The braces: the SVG paths, flattened. Each step is (control 1, control 2, end) of a cubic;
    // a straight `V` is a cubic with its controls on the line.
    type Cubic = [(f32, f32); 3];
    let flatten = |start: (f32, f32), steps: &[Cubic]| -> Vec<Pos2> {
        let mut points = vec![at(start.0, start.1)];
        let mut from = start;
        for [c1, c2, to] in steps {
            for i in 1..=12 {
                let t = i as f32 / 12.0;
                let u = 1.0 - t;
                let x = u * u * u * from.0 + 3.0 * u * u * t * c1.0 + 3.0 * u * t * t * c2.0 + t * t * t * to.0;
                let y = u * u * u * from.1 + 3.0 * u * u * t * c1.1 + 3.0 * u * t * t * c2.1 + t * t * t * to.1;
                points.push(at(x, y));
            }
            from = *to;
        }
        points
    };
    let line = |a: (f32, f32), b: (f32, f32)| -> Cubic { [a, b, b] };
    let right = flatten(
        (164.0, 102.0),
        &[
            [(176.0, 102.0), (180.0, 108.0), (180.0, 120.0)],
            line((180.0, 120.0), (180.0, 132.0)),
            [(180.0, 140.0), (185.0, 144.0), (192.0, 146.0)],
            [(185.0, 148.0), (180.0, 152.0), (180.0, 160.0)],
            line((180.0, 160.0), (180.0, 172.0)),
            [(180.0, 184.0), (176.0, 190.0), (164.0, 190.0)],
        ],
    );
    let left = flatten(
        (92.0, 102.0),
        &[
            [(80.0, 102.0), (76.0, 108.0), (76.0, 120.0)],
            line((76.0, 120.0), (76.0, 132.0)),
            [(76.0, 140.0), (71.0, 144.0), (64.0, 146.0)],
            [(71.0, 148.0), (76.0, 152.0), (76.0, 160.0)],
            line((76.0, 160.0), (76.0, 170.0)),
            [(76.0, 184.0), (84.0, 190.0), (100.0, 190.0)],
            [(112.0, 190.0), (120.0, 182.0), (128.0, 168.0)],
        ],
    );
    let width = 13.0 * scale;
    for brace in [right, left] {
        // Round caps, as `stroke-linecap="round"`.
        for end in [brace[0], brace[brace.len() - 1]] {
            painter.circle_filled(end, width / 2.0, colors.accent);
        }
        painter.add(Shape::line(brace, Stroke::new(width, colors.accent)));
    }

    // The nib: `translate(136, 146) rotate(32)`.
    let (sin, cos) = 32.0_f32.to_radians().sin_cos();
    let nib = |x: f32, y: f32| at(136.0 + x * cos - y * sin, 146.0 + x * sin + y * cos);
    let outline = [(0.0, -34.0), (18.0, 10.0), (10.0, 26.0), (-10.0, 26.0), (-18.0, 10.0)].map(|(x, y)| nib(x, y)).to_vec();
    painter.add(Shape::convex_polygon(outline.clone(), colors.accent, Stroke::NONE));
    painter.add(Shape::closed_line(outline, Stroke::new(4.0 * scale, colors.cut)));
    painter.circle_filled(nib(0.0, -2.0), 4.5 * scale, colors.cut);
    let slit = Stroke::new(3.0 * scale, colors.cut);
    painter.line_segment([nib(0.0, -34.0), nib(0.0, -6.0)], slit);
    for end in [nib(0.0, -34.0), nib(0.0, -6.0)] {
        painter.circle_filled(end, 1.5 * scale, colors.cut);
    }
}

/// The app icon for the window and taskbar, rasterised from [`APP_ICON_SVG`] at `size` px.
/// `None` when the file cannot be drawn (the window then keeps the platform's default).
pub fn window_icon(size: u32) -> Option<egui::IconData> {
    use craft_svg::tree::{self, usvg};
    let options = usvg::Options::default();
    let parsed = tree::parse(APP_ICON_SVG, &tree::Limits::default(), &options).ok()?;
    let scale = size as f32 / parsed.size().width().max(parsed.size().height());
    let budget = u64::from(size) * u64::from(size) * 4 * 8;
    let pixmap = tree::draw::render(&parsed, usvg::Transform::from_scale(scale, scale), size, size, 0, budget).ok()?;
    Some(egui::IconData { rgba: pixmap.take_demultiplied(), width: size, height: size })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &[&str] = &[
        FILE,
        LOG,
        FOLDER,
        FOLDER_OPEN,
        FILE_TEX,
        FILE_TYP,
        FILE_BIB,
        FILE_IMAGE,
        BUILD,
        HISTORY,
        LAYOUT,
        EXPORT,
        SEARCH,
        SETTINGS,
        HELP,
        PLUS,
        MINUS,
        CHEVRON_LEFT,
        CHEVRON_RIGHT,
        CHEVRON_UP,
        CHEVRON_DOWN,
        CLOSE,
        TRASH,
        REFRESH,
        BOOK,
        ARCHIVE,
        TAG,
        TEMPLATE,
        SYNC_TO_PDF,
        SYNC_TO_CODE,
        UPLOAD,
        LINK,
        MORE,
        UNDO,
        REDO,
        CONTRAST,
        CODE,
        BOLD,
        ITALIC,
        MATH,
        CITE,
        LIST,
        LIST_NUMBERED,
        TABLE,
        FONT_SYMBOL,
        CROSS_REFERENCE,
        CHECK,
        ERROR,
        INFO,
    ];

    #[test]
    fn every_icon_exists_in_the_craft_ui_set() {
        install();
        for name in ALL {
            assert!(craft_ui::primitives::has_icon(&IconId::new(name)), "{name} is not a craft-ui icon");
        }
    }

    #[test]
    fn window_icon_draws_the_white_tile() {
        let icon = window_icon(64).expect("the app icon SVG draws");
        assert_eq!((icon.width, icon.height, icon.rgba.len()), (64, 64, 64 * 64 * 4));
        let pixel = |x: usize, y: usize| &icon.rgba[(y * 64 + x) * 4..][..4];
        // Rounded corners are transparent; the tile is white; the bar of the "T" is ink.
        assert_eq!(pixel(0, 0)[3], 0);
        assert_eq!(pixel(32, 8), [255, 255, 255, 255]);
        assert!(pixel(32, 17)[..3].iter().all(|&c| c < 40), "T bar: {:?}", pixel(32, 17));
    }

    #[test]
    fn icons_are_non_empty() {
        assert!(ALL.iter().all(|icon| !icon.is_empty()));
    }
}
