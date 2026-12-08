//! Semantic colours resolved from craft-theme.
//!
//! Syntax, PDF and editor-only colours stay here; every UI surface reads the same craft-theme
//! tokens as the craft-ui components.

use std::sync::LazyLock;

use craft_theme::{Appearance, Contrast, Mode, Rgba, SUITE_DEFAULT, Size, Srgba, TextSize, Tokens as ThemeTokens, builtins, resolve};
use egui::{Color32, Ui};
use typesetcraft_engine::BuildStatus;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Palette {
    pub text: Color32,
    pub command: Color32,
    pub environment: Color32,
    pub comment: Color32,
    pub math: Color32,
    pub punctuation: Color32,
    pub gutter: Color32,
    pub background: Color32,
}

impl Palette {
    pub(crate) fn from_visuals(visuals: &egui::Visuals) -> Self {
        if visuals.dark_mode {
            Self {
                text: Color32::from_rgb(220, 223, 228),
                command: Color32::from_rgb(112, 170, 255),
                environment: Color32::from_rgb(198, 155, 255),
                comment: Color32::from_rgb(128, 160, 128),
                math: Color32::from_rgb(104, 205, 196),
                punctuation: Color32::from_rgb(158, 166, 176),
                gutter: Color32::from_rgb(148, 156, 168),
                background: Tokens::from_visuals(visuals).surface,
            }
        } else {
            Self {
                text: Color32::from_rgb(42, 44, 48),
                command: Color32::from_rgb(23, 82, 176),
                environment: Color32::from_rgb(116, 50, 170),
                comment: Color32::from_rgb(84, 118, 74),
                math: Color32::from_rgb(16, 118, 110),
                punctuation: Color32::from_rgb(105, 110, 118),
                gutter: Color32::from_rgb(105, 110, 118),
                background: Tokens::from_visuals(visuals).surface,
            }
        }
    }
}

pub(crate) fn error(ui: &Ui) -> Color32 {
    tokens(ui).error
}

pub(crate) fn warning(ui: &Ui) -> Color32 {
    tokens(ui).warning
}

pub(crate) fn success(ui: &Ui) -> Color32 {
    tokens(ui).success
}

pub(crate) fn running(ui: &Ui) -> Color32 {
    tokens(ui).warning
}

pub(crate) fn status(ui: &Ui, status: BuildStatus) -> Color32 {
    match status {
        BuildStatus::Succeeded => success(ui),
        BuildStatus::Failed => error(ui),
        BuildStatus::Running | BuildStatus::Cancelling => running(ui),
        _ => ui.visuals().weak_text_color(),
    }
}

pub(crate) fn toast_background(ui: &Ui) -> Color32 {
    tokens(ui).raised
}

/// A drop shadow under pages and cards; `alpha` sets its strength.
pub(crate) fn shadow(alpha: u8) -> Color32 {
    Color32::from_black_alpha(alpha)
}

/// Outlines checkboxes and similar framed controls in `ui` at 3:1 or more; egui's default
/// outline is the border token, which nearly vanishes on light panels.
pub(crate) fn outline_controls(ui: &mut Ui) {
    let tokens = tokens(ui);
    ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, tokens.control_border);
    ui.visuals_mut().widgets.hovered.bg_stroke = egui::Stroke::new(1.0, tokens.text_secondary);
}

pub(crate) fn pdf_page_ctx(ctx: &egui::Context) -> Color32 {
    if ctx.global_style().visuals.dark_mode { Color32::from_rgb(238, 238, 234) } else { Color32::from_rgb(248, 248, 246) }
}

pub(crate) fn pdf_page(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(238, 238, 234) } else { Color32::from_rgb(248, 248, 246) }
}

pub(crate) fn pdf_page_text(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_gray(90) } else { Color32::from_gray(120) }
}

pub(crate) fn pdf_page_number(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_gray(160) } else { Color32::from_gray(100) }
}

pub(crate) fn pdf_page_border(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_gray(100) } else { Color32::from_gray(210) }
}

pub(crate) fn pdf_search(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgba_unmultiplied(255, 214, 0, 85) } else { Color32::from_rgba_unmultiplied(255, 214, 0, 55) }
}

pub(crate) fn pdf_search_current(ui: &Ui) -> Color32 {
    let _ = ui;
    Color32::from_rgba_unmultiplied(255, 170, 0, 120)
}

pub(crate) fn pdf_selection(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgba_unmultiplied(90, 150, 255, 110) } else { Color32::from_rgba_unmultiplied(90, 150, 255, 90) }
}

pub(crate) fn pdf_sync_fill(ui: &Ui) -> Color32 {
    let _ = ui;
    Color32::from_rgba_unmultiplied(255, 196, 0, 120)
}

pub(crate) fn pdf_sync_stroke(ui: &Ui) -> Color32 {
    let _ = ui;
    Color32::from_rgb(230, 160, 0)
}

pub(crate) fn editor_active_line(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgba_unmultiplied(255, 255, 255, 10) } else { Color32::from_rgba_unmultiplied(0, 0, 0, 8) }
}

pub(crate) fn editor_gutter_line(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgba_unmultiplied(255, 255, 255, 28) } else { Color32::from_rgba_unmultiplied(0, 0, 0, 24) }
}

/// Spacing steps for layout rhythm. Values are logical points.
// The whole scale is kept; screens move onto it in docs/UI-PLAN.vi.md P3–P5.
#[allow(dead_code)]
pub(crate) mod spacing {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
}

/// Fixed sizes of the shell, all on the 4 px grid (`UNIT`); DESIGN-SYSTEM.vi.md §Kích thước gives
/// the reasons. Bars keep these heights whatever they hold, so the window has one rhythm.
pub(crate) mod size {
    /// The grid: every gap and size is a multiple of it.
    pub const UNIT: f32 = 4.0;
    /// Menu bar with the project title, History and Layout.
    pub const TOP_BAR: f32 = 32.0;
    /// The editor's open-file tabs.
    pub const TAB_BAR: f32 = 32.0;
    /// Toolbars: the editor's formatting row and the PDF's Compile row.
    pub const TOOLBAR: f32 = 36.0;
    /// The status bar at the bottom.
    pub const STATUS_BAR: f32 = 24.0;
    /// The icon rail: its width, and the square each button sits in.
    pub const RAIL: f32 = 48.0;
    pub const RAIL_BUTTON: f32 = 36.0;
    /// Rows of the file tree, outline and lists.
    pub const ROW: f32 = 28.0;
    /// Default height of buttons and fields.
    pub const CONTROL: f32 = 28.0;
    /// The slim action bar of a toolbar (Compile), and the controls that line up with it.
    pub const SLIM: f32 = 24.0;
    /// The mark beside the name in the About dialog.
    pub const ABOUT_MARK: f32 = 40.0;
    /// A toolbar switch (Code | Reading), two points taller than the bar for its inner padding.
    pub const SWITCH: f32 = 26.0;
    /// The arrow part of a split action.
    pub const SPLIT_ARROW: f32 = 26.0;
    /// Default widths of the side panel and the PDF pane (both resizable).
    pub const SIDE_PANEL: f32 = 248.0;
    pub const PDF_PANE: f32 = 480.0;
    /// Inner padding of panels and toolbars, horizontally.
    pub const PAD: f32 = 8.0;
    /// Outer width of a template card (136 px content plus its margins).
    pub const TEMPLATE_CARD: f32 = 160.0;
    /// Gap between template cards.
    pub const TEMPLATE_GAP: f32 = 12.0;
    /// Read-only template preview inside the New Project wizard.
    pub const TEMPLATE_PREVIEW: f32 = 120.0;
    /// Scroll height of a long source list in a dialog.
    pub const SOURCE_LIST: f32 = 320.0;
}

/// The type scale (points). Body text, small labels and hints, panel and dialog titles, code.
pub(crate) mod text {
    pub const BODY: f32 = 13.0;
    pub const SMALL: f32 = 12.0;
    pub const TITLE: f32 = 16.0;
    pub const HEADING: f32 = 24.0;
    pub const CODE: f32 = 13.0;
    /// Only for counts inside badges and page numbers under PDF thumbnails.
    pub const MICRO: f32 = 10.0;
}

/// A 1 px rule across the available width, in the hairline colour; replaces egui's separator
/// between shell regions, which also added uneven space around itself.
/// A vertical hairline the full height of the row, between side-by-side panes.
pub(crate) fn vrule_full(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(spacing::SM + 1.0, ui.available_height()), egui::Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), egui::Stroke::new(1.0, tokens(ui).separator));
}

/// A short vertical hairline between toolbar groups.
pub(crate) fn vrule(ui: &mut Ui) {
    let height = size::TOOLBAR / 2.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(spacing::SM + 1.0, height), egui::Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), egui::Stroke::new(1.0, tokens(ui).separator));
}

pub(crate) fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0, tokens(ui).separator));
}

/// White at `alpha`: a mask pixel, tinted to the text colour when drawn (Visual's formulas).
pub(crate) fn ink(alpha: u8) -> Color32 {
    Color32::from_white_alpha(alpha)
}

/// A horizontal hairline inside a dialog or popup.
pub(crate) fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0, tokens(ui).divider));
}

/// A vertical hairline `height` tall inside a dialog or popup.
pub(crate) fn vdivider(ui: &mut Ui, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, height), egui::Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), egui::Stroke::new(1.0, tokens(ui).divider));
}

/// Corner radii for controls and surfaces.
pub(crate) mod radius {
    /// Small things: badges, checkboxes, swatches.
    pub const SM: f32 = 4.0;
    /// Controls: fields, selects, icon buttons, tabs, rows (Overleaf's 4 px). Buttons with a label
    /// and toolbar switches are pills: half their height.
    pub const MD: f32 = 4.0;
    /// Containers: cards, tables.
    pub const CONTAINER: f32 = 8.0;
    /// The shell's panes (rail and file panel, editor, PDF): rounded cards `size::UNIT` apart on
    /// the frame, as a code editor's floating panes.
    pub const PANE: f32 = 6.0;
    /// Floating surfaces: menus, popups, tooltips, toasts.
    pub const FLOATING: f32 = 8.0;
    /// Dialogs.
    pub const DIALOG: f32 = 12.0;
    /// Pills (status badges): larger than anything that takes it is tall.
    pub const PILL: f32 = 99.0;
}

/// Durations of state changes, in seconds. egui skips them when its animation time is zero.
pub(crate) mod motion {
    /// Hover, press and selection colour changes.
    pub const FAST: f32 = 0.1;
    /// Opening folders, menus and popups.
    pub const MEDIUM: f32 = 0.12;
    /// Showing and hiding panels.
    #[allow(dead_code)]
    pub const PANEL: f32 = 0.16;
}

/// The two shadows of the design: one for floating surfaces, one for dialogs. Nothing else casts
/// a shadow.
pub(crate) mod elevation {
    use egui::Shadow;

    pub(crate) fn floating(dark: bool) -> Shadow {
        Shadow { offset: [0, 4], blur: 12, spread: 0, color: super::shadow(if dark { 90 } else { 28 }) }
    }

    pub(crate) fn dialog(dark: bool) -> Shadow {
        Shadow { offset: [0, 12], blur: 32, spread: 0, color: super::shadow(if dark { 120 } else { 40 }) }
    }
}

/// Semantic surface, text and state colours for the shell and editor.
///
/// Raw colours live here so components never carry their own palette.
#[derive(Clone, Copy)]
pub(crate) struct Tokens {
    /// Layer 1, the window frame: window background, top bar, rail, status bar and the gaps
    /// between panes.
    pub frame: Color32,
    /// The icon rail's card: halfway between `frame` and `surface`, so it reads as the start of
    /// the file panel's card it joins, one step quieter.
    pub rail: Color32,
    /// Layer 2, where content sits: the side panel, the editor, the PDF pane's toolbar, cards and
    /// the dashboard table.
    pub surface: Color32,
    /// Layer 3, behind documents: the area around PDF pages. Equal to `surface` in dark mode,
    /// where the pages themselves stand out.
    pub canvas: Color32,
    /// Layer 4, floating above everything: menus, dialogs, popups and toasts.
    pub raised: Color32,
    /// Hairlines between regions and around cards; seen on every layer but never loud.
    pub separator: Color32,
    /// Hairlines inside a raised layer (dialogs, popups): `separator` is the raised fill itself in
    /// dark mode, so a rule there needs the suite's divider.
    pub divider: Color32,
    /// The edge of a control that must be seen to be used (fields, checkboxes, outlined
    /// segments): 3:1 or more on every layer.
    pub control_border: Color32,
    /// Item states shared by rail items, tabs and rows: under the pointer, held down, chosen.
    /// Translucent, so they work on every layer.
    pub hover: Color32,
    pub pressed: Color32,
    pub selected: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    /// The accent fill under the pointer and held down (the Compile bar's parts).
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    pub on_accent: Color32,
    /// Accent-coloured marks on panels: selected icons, selection bars, links.
    pub accent_text: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub focus_ring: Color32,
    /// The TypesetCraft blue of the mark's braces and nib (`assets/brand/`): the files' `#0084FF`
    /// in light mode, lifted in dark mode to hold 3:1 on the app's grey layers.
    pub brand: Color32,
    /// The fill craft-ui's `DialogHost` gives a dialog (the suite's panel surface): what sits
    /// behind content drawn inside one.
    pub dialog: Color32,
}

/// `#0084FF` from the logo files: 3.2:1 on the light frame, 3.7:1 on white.
const BRAND: Color32 = Color32::from_rgb(0x00, 0x84, 0xFF);
/// The same hue lightened for dark mode: `#0084FF` is 2.75:1 on the dark frame and 1.8:1 on the
/// raised layer (the About dialog); this is 3.1:1 there and 4.6:1 on the frame. The files' own dark
/// wordmark keeps `#0084FF` because it sits on near-black `#18181B`.
const BRAND_DARK: Color32 = Color32::from_rgb(0x60, 0xB7, 0xFF);

impl Tokens {
    pub(crate) fn from_visuals(visuals: &egui::Visuals) -> Self {
        let dark = visuals.dark_mode;
        let theme = resolved(dark);
        let frame = rgba(if dark { theme.color.surface.background } else { theme.color.surface.panel });
        let surface = rgba(if dark { theme.color.surface.canvas } else { theme.color.surface.sunken });
        Self {
            frame,
            rail: frame.lerp_to_gamma(surface, 0.5),
            surface,
            canvas: rgba(theme.color.surface.canvas),
            // Light menus are white like the surface; the window stroke and shadow lift them.
            raised: rgba(if dark { theme.color.surface.raised } else { theme.color.surface.sunken }),
            separator: rgba(if dark { theme.color.surface.panel } else { theme.color.line.border }),
            divider: rgba(theme.color.line.divider),
            // Faint text is under 3:1 on dark raised menus; muted holds it there.
            control_border: rgba(if dark { theme.color.text.muted } else { theme.color.text.faint }),
            // The same item states craft-ui's own controls use, so a selected row and a selected
            // segment look alike; the accent appears only as the selection bar.
            hover: rgba(theme.color.state.hover),
            pressed: rgba(theme.color.state.pressed),
            selected: rgba(theme.color.state.selected),
            text_primary: rgba(theme.color.text.normal),
            text_secondary: rgba(theme.color.text.muted),
            text_muted: rgba(theme.color.text.faint),
            accent: rgba(theme.color.accent.strong),
            accent_hover: rgba(theme.color.accent.strong_hover),
            accent_pressed: rgba(theme.color.accent.strong_pressed),
            on_accent: rgba(theme.color.text.on_strong),
            accent_text: rgba(theme.color.accent.text),
            success: rgba(theme.color.status.good.fg),
            warning: rgba(theme.color.status.warn.fg),
            error: rgba(theme.color.status.bad.fg),
            focus_ring: rgba(theme.color.line.focus),
            brand: if dark { BRAND_DARK } else { BRAND },
            dialog: rgba(theme.color.surface.panel),
        }
    }
}

/// A tone's soft fill and the ink that reads on it (badges), from the suite theme.
pub(crate) fn tone_colors(dark: bool, tone: craft_theme::variant::Tone) -> (Color32, Color32) {
    let theme = resolved(dark);
    (rgba(tone.soft_fill(theme)), rgba(tone.on_soft(theme)))
}

fn rgba(value: Rgba) -> Color32 {
    Color32::from(Srgba::from(value))
}

/// The suite theme, resolved once per appearance.
/// The craft-ui root for `mode`: the suite theme with 4 px controls, and the edge of
/// fields, selects and check boxes
/// pinned to the same text tokens as `control_border` (faint in light, muted in dark). The
/// theme's own control edge measured 1.9:1 (light) and 2.7:1 (dark) against field fills, under
/// the 3:1 a control's boundary needs; these hold 3:1 (see the contrast test below).
pub(crate) fn root_env(mode: Mode) -> craft_ui::runtime::env::RootEnv {
    use craft_theme::ColorToken;
    static DEF: LazyLock<std::sync::Arc<craft_theme::ThemeDef>> = LazyLock::new(|| {
        let mut def = builtins().iter().find(|theme| theme.id.as_str() == SUITE_DEFAULT).unwrap_or(&builtins()[0]).clone();
        def.pins.light.refs.insert(ColorToken::LineControlEdge, ColorToken::TextFaint);
        def.pins.dark.refs.insert(ColorToken::LineControlEdge, ColorToken::TextMuted);
        // A destructive button is a strong red with white text, as Primary is a strong blue: the
        // suite's step-9 red is a pastel that takes dark text and reads as a warning tag.
        for pins in [&mut def.pins.light, &mut def.pins.dark] {
            pins.colors.insert(ColorToken::StatusBadSolid, Rgba::rgb(0xC5, 0x36, 0x2C));
            pins.colors.insert(ColorToken::StatusBadSolidHover, Rgba::rgb(0xAE, 0x2E, 0x25));
            pins.colors.insert(ColorToken::StatusBadSolidPressed, Rgba::rgb(0x96, 0x27, 0x1F));
            pins.colors.insert(ColorToken::TextOnStatus, Rgba::rgb(0xFF, 0xFF, 0xFF));
        }
        // Shapes as Overleaf draws them: buttons with a label stay pills (the suite's own), and
        // every other control (fields, selects, icon buttons, tabs, rows) takes 4 px: the suite's
        // 3 px control radius plus one.
        let mut shape = def.shape.unwrap_or(craft_theme::ShapeSeed {
            radius: None,
            radius_offset: None,
            button_radius: None,
            edge: None,
            knob: None,
            wells: None,
            grip: None,
            locator: None,
        });
        shape.radius_offset = Some(craft_theme::RadiusOffset { control: radius::MD - 3.0, surface: 0.0, window: 0.0 });
        def.shape = Some(shape);
        std::sync::Arc::new(def)
    });
    craft_ui::runtime::env::RootEnv::default().library_theme(DEF.clone()).mode(mode)
}

fn resolved(dark: bool) -> &'static ThemeTokens {
    static DARK: LazyLock<ThemeTokens> = LazyLock::new(|| resolve_theme(Mode::Dark));
    static LIGHT: LazyLock<ThemeTokens> = LazyLock::new(|| resolve_theme(Mode::Light));
    if dark { &DARK } else { &LIGHT }
}

fn resolve_theme(mode: Mode) -> ThemeTokens {
    let theme = builtins().iter().find(|theme| theme.id.as_str() == SUITE_DEFAULT).unwrap_or(&builtins()[0]);
    let appearance = Appearance { mode, contrast: Contrast::Standard, size: Size::Compact, text_size: TextSize::Small, reduced_motion: true };
    resolve(theme, appearance, None).tokens
}

/// Apply the app-level spacing and focus treatment once after the theme is chosen.
pub(crate) fn install(ctx: &egui::Context) {
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let mut style = (*ctx.style_of(theme)).clone();
        let tokens = Tokens::from_visuals(&style.visuals);
        let dark = style.visuals.dark_mode;
        style.spacing.item_spacing = egui::vec2(spacing::SM, spacing::XS);
        style.spacing.button_padding = egui::vec2(spacing::SM, spacing::XS);
        // Controls are 28 high on the shared rhythm (§2.4 of docs/UI-PLAN.vi.md).
        style.spacing.interact_size.y = size::CONTROL;
        style.animation_time = motion::MEDIUM;
        // Scroll bars stay out of the way: hidden at rest, faint near the pointer.
        style.spacing.scroll.dormant_handle_opacity = 0.0;
        style.spacing.scroll.active_handle_opacity = 0.35;
        style.spacing.scroll.interact_handle_opacity = 0.6;
        // No fade at the scroll edges: egui paints it as a square band of the background colour,
        // which spills past a rounded card's bottom corners (`radius::PANE`) as a half-tone square.
        // The panes follow a code editor's, which do not fade either.
        style.spacing.scroll.fade.strength = 0.0;
        style.visuals.window_corner_radius = egui::CornerRadius::same(radius::DIALOG as u8);
        style.visuals.menu_corner_radius = egui::CornerRadius::same(radius::FLOATING as u8);
        style.visuals.window_shadow = elevation::dialog(dark);
        style.visuals.popup_shadow = elevation::floating(dark);
        for widget in [
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
            &mut style.visuals.widgets.open,
        ] {
            widget.corner_radius = egui::CornerRadius::same(radius::MD as u8);
        }
        style.visuals.panel_fill = tokens.frame;
        // egui's default weak text is the body colour at 60% alpha, under 2:1 on our dark panels;
        // hints, paths and status text use the secondary token instead (over 4.5:1 everywhere).
        style.visuals.weak_text_color = Some(tokens.text_secondary);
        // Plain labels read as body text, not egui's dimmed default grey.
        style.visuals.widgets.noninteractive.fg_stroke.color = tokens.text_primary;
        // Menus, popups and dialogs float on the raised layer with a hairline edge.
        style.visuals.window_fill = tokens.raised;
        style.visuals.window_stroke = egui::Stroke::new(1.0, tokens.separator);
        style.visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, tokens.separator);
        style.visuals.selection.bg_fill = tokens.accent.gamma_multiply(0.35);
        style.visuals.selection.stroke = egui::Stroke::new(1.0, tokens.focus_ring);
        style.visuals.widgets.active.bg_stroke = egui::Stroke::new(2.0, tokens.focus_ring);
        style.visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, tokens.control_border);
        ctx.set_style_of(theme, style);
    }
}

pub(crate) fn tokens(ui: &Ui) -> Tokens {
    Tokens::from_visuals(ui.visuals())
}

pub(crate) fn tokens_ctx(ctx: &egui::Context) -> Tokens {
    Tokens::from_visuals(&ctx.global_style().visuals)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(value: u8) -> f32 {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    }

    fn luminance(color: Color32) -> f32 {
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    /// `top` (premultiplied) composited over the opaque `bottom`.
    fn over(top: Color32, bottom: Color32) -> Color32 {
        let keep = 1.0 - f32::from(top.a()) / 255.0;
        let channel = |t: u8, b: u8| (f32::from(t) + f32::from(b) * keep).round().min(255.0) as u8;
        Color32::from_rgb(channel(top.r(), bottom.r()), channel(top.g(), bottom.g()), channel(top.b(), bottom.b()))
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn syntax_colours_meet_contrast_on_their_background() {
        for dark in [true, false] {
            let visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
            let palette = Palette::from_visuals(&visuals);
            for (name, color) in [
                ("text", palette.text),
                ("command", palette.command),
                ("environment", palette.environment),
                ("comment", palette.comment),
                ("math", palette.math),
                ("gutter", palette.gutter),
            ] {
                assert!(
                    contrast(color, palette.background) >= 4.5,
                    "{name} on {} background: {:.2}",
                    if dark { "dark" } else { "light" },
                    contrast(color, palette.background)
                );
            }
        }
    }

    #[test]
    fn tokens_meet_contrast_on_every_layer() {
        for dark in [true, false] {
            let visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
            let tokens = Tokens::from_visuals(&visuals);
            let mode = if dark { "dark" } else { "light" };
            for (name, background) in
                [("frame", tokens.frame), ("rail", tokens.rail), ("surface", tokens.surface), ("canvas", tokens.canvas), ("raised", tokens.raised)]
            {
                let primary = contrast(tokens.text_primary, background);
                assert!(primary >= 4.5, "primary text on {name} ({mode}): {primary:.2}");
                // Secondary text also serves as egui's weak text (small hints, status), so it needs the
                // full 4.5:1 for small text.
                let secondary = contrast(tokens.text_secondary, background);
                assert!(secondary >= 4.5, "secondary text on {name} ({mode}): {secondary:.2}");
                let control = contrast(tokens.control_border, background);
                assert!(control >= 3.0, "control border on {name} ({mode}): {control:.2}");
            }
            // Separators are decorative but must still show where two regions meet.
            for (name, background) in [("frame", tokens.frame), ("surface", tokens.surface)] {
                let separator = contrast(tokens.separator, background);
                assert!(separator >= 1.15, "separator on {name} ({mode}): {separator:.2}");
            }
            // Each layer is a visible step from the frame it sits in.
            for (name, layer) in [("surface", tokens.surface), ("raised", tokens.raised)] {
                let step = contrast(layer, tokens.frame);
                assert!(step >= 1.1, "{name} against frame ({mode}): {step:.2}");
            }
            // Toasts and popups put status text on the raised layer.
            for (name, color) in [("success", tokens.success), ("warning", tokens.warning), ("error", tokens.error)] {
                let ratio = contrast(color, tokens.raised);
                assert!(ratio >= 4.5, "{name} on raised ({mode}): {ratio:.2}");
            }
            // What the item widgets draw on each state: a selected item uses primary text and the
            // accent bar/icon.
            for (name, background) in [("frame", tokens.frame), ("surface", tokens.surface)] {
                let selected = over(tokens.selected, background);
                let text = contrast(tokens.text_primary, selected);
                assert!(text >= 4.5, "text on selected {name} ({mode}): {text:.2}");
                let accent = contrast(tokens.accent_text, selected);
                assert!(accent >= 3.0, "accent icon and bar on selected {name} ({mode}): {accent:.2}");
                // Under the pointer, item text brightens to primary (`widgets::text_color`). Hover can
                // last, so it keeps 4.5:1; pressed lasts only while the button is held and keeps 3:1.
                for (state, fill, minimum) in [("hover", tokens.hover, 4.5), ("pressed", tokens.pressed, 3.0)] {
                    let text = contrast(tokens.text_primary, over(fill, background));
                    assert!(text >= minimum, "text on {state} {name} ({mode}): {text:.2}");
                }
                let step = contrast(over(tokens.selected, background), background);
                assert!(step >= 1.1, "selected fill on {name} ({mode}): {step:.2}");
            }
            let on_accent = contrast(tokens.on_accent, tokens.accent);
            assert!(on_accent >= 4.5, "on-accent on accent ({mode}): {on_accent:.2}");
            // The logo's blue is a graphic: 3:1 on every layer it is drawn on.
            for (name, background) in [("frame", tokens.frame), ("surface", tokens.surface), ("raised", tokens.raised), ("dialog", tokens.dialog)] {
                let brand = contrast(tokens.brand, background);
                assert!(brand >= 3.0, "brand blue on {name} ({mode}): {brand:.2}");
            }
        }
    }
}
