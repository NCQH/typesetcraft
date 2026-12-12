//! The component kit (docs/UI-PLAN.vi.md §3): every screen builds from these.
//!
//! Controls come from `craft-ui` (buttons, split button, segmented control, switch, checkbox,
//! fields, badges, progress, spinner, key caps), so they share its states, focus and AccessKit.
//! The few surfaces craft-ui has no component for (card, empty state, skeleton, section title)
//! are drawn here from `theme` tokens. Nothing in a screen sets its own colour, radius or size.

use craft_behavior::{IconId, Value};
use craft_theme::ControlSize;
use craft_theme::variant::Tone as ThemeTone;
use craft_ui::buttons::ButtonOutput;
use craft_ui::contract::{Bind, Entry, Props as _, Show as _};
use craft_ui::style::Variant;
use egui::{Response, Ui};

use crate::theme;

// Buttons return craft-ui's `ButtonOutput`: its `clicked()` follows the framework's click rule, so
// Enter, Space and AccessKit activation count. egui's `Response::clicked()` misses those.

/// What a button does, which sets how loud it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The one main action of a region.
    Primary,
    /// A supporting action.
    Secondary,
    /// A quiet action in a toolbar, list or menu-like row.
    Ghost,
    /// An action that deletes or discards work; always confirmed.
    Danger,
}

impl Kind {
    fn variant(self) -> Variant {
        match self {
            Kind::Primary => Variant::PRIMARY,
            Kind::Secondary => Variant::SECONDARY,
            Kind::Ghost => Variant::GHOST,
            Kind::Danger => Variant::DANGER,
        }
    }
}

/// Control height: `Compact` (24) inside dense toolbars, `Regular` (28) everywhere else.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Density {
    Compact,
    #[default]
    Regular,
}

impl Density {
    fn size(self) -> ControlSize {
        match self {
            Density::Compact => ControlSize::Sm,
            Density::Regular => ControlSize::Md,
        }
    }
}

/// Read-only source snapshot; focus with Tab, scroll with arrows or Page Up/Down.
pub fn source_snapshot(ui: &mut Ui, label: &str, text: &str) {
    section_title(ui, label);
    let id = ui.make_persistent_id(("source-snapshot", label));
    let focused = ui.memory(|memory| memory.has_focus(id));
    if focused {
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
    }
    let viewport = egui::ScrollArea::vertical().id_salt(label).max_height(theme::size::TEMPLATE_PREVIEW).show(ui, |ui| {
        if focused {
            let line_height = ui.text_style_height(&egui::TextStyle::Monospace);
            let delta = ui.input_mut(|input| {
                if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    -line_height
                } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    line_height
                } else if input.consume_key(egui::Modifiers::NONE, egui::Key::PageDown) {
                    -theme::size::TEMPLATE_PREVIEW
                } else if input.consume_key(egui::Modifiers::NONE, egui::Key::PageUp) {
                    theme::size::TEMPLATE_PREVIEW
                } else {
                    0.0
                }
            });
            ui.scroll_with_delta(egui::vec2(0.0, delta));
        }
        ui.add(egui::Label::new(egui::RichText::new(text).monospace()).wrap());
    });
    let response = ui.interact(viewport.inner_rect, id, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, label));
    if response.clicked() {
        response.request_focus();
    }
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect, theme::radius::FLOATING, ui.visuals().selection.stroke, egui::StrokeKind::Inside);
    }
}

/// A text button.
pub fn button(ui: &mut Ui, label: &str, kind: Kind) -> ButtonOutput {
    button_with(ui, label, kind, None, Density::Regular, true)
}

/// The app's mark (`assets/brand/`) in a square of the control height, on the window frame:
/// the top bar.
pub fn brand_mark(ui: &mut Ui) {
    let background = theme::tokens(ui).frame;
    brand_mark_on(ui, background);
}

/// [`brand_mark`] on `background`, the fill behind it (the nib's details are cut in it).
pub fn brand_mark_on(ui: &mut Ui, background: egui::Color32) {
    let side = theme::size::SLIM;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "TypesetCraft"));
    if ui.is_rect_visible(rect) {
        crate::icons::paint_mark(ui.painter(), rect, crate::icons::MarkColors::brand(ui, background));
    }
}

/// The mark at `side` px beside the name, as the horizontal wordmark sets it: "Typeset" bold,
/// "Craft" regular. Text, not the SVG's own `<text>`, so it uses the bundled Inter.
pub fn wordmark(ui: &mut Ui, side: f32, background: egui::Color32) {
    let tokens = theme::tokens(ui);
    ui.horizontal(|ui| {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "TypesetCraft"));
        crate::icons::paint_mark(ui.painter(), rect, crate::icons::MarkColors::brand(ui, background));
        ui.spacing_mut().item_spacing.x = 0.0;
        // The heading style is already semibold; "Craft" takes the regular face at its size.
        let size = egui::TextStyle::Heading.resolve(ui.style()).size;
        ui.label(egui::RichText::new("Typeset").text_style(egui::TextStyle::Heading).color(tokens.text_primary));
        ui.label(egui::RichText::new("Craft").font(egui::FontId::proportional(size)).color(tokens.text_primary));
    });
}

/// A small choice chip (a completion suggestion): painted here, not by craft-ui, because its
/// caller moves real keyboard focus between chips by their egui id. Shares the item states.
pub fn chip(ui: &mut Ui, label: &str) -> Response {
    let tokens = theme::tokens(ui);
    let galley = egui::WidgetText::from(label).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
    let size = egui::vec2(galley.size().x + 2.0 * theme::spacing::SM, theme::size::CONTROL - theme::spacing::XS);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let fill = if response.is_pointer_button_down_on() {
            tokens.pressed
        } else if response.hovered() || response.has_focus() {
            tokens.hover
        } else {
            tokens.surface
        };
        ui.painter().rect(rect, theme::radius::MD, fill, egui::Stroke::new(1.0, tokens.separator), egui::StrokeKind::Inside);
        let at = egui::pos2(rect.left() + theme::spacing::SM, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, tokens.text_primary);
        if response.has_focus() {
            ui.painter().rect_stroke(rect, theme::radius::MD, egui::Stroke::new(2.0, tokens.focus_ring), egui::StrokeKind::Inside);
        }
    }
    response
}

/// A shortcut as this platform writes it: `chord("S")` is `Ctrl+S`, or `⌘S` on macOS.
pub fn chord(keys: &str) -> String {
    if cfg!(target_os = "macos") { format!("⌘{}", keys.replace("Shift+", "⇧")) } else { format!("Ctrl+{keys}") }
}

/// One menu row: a mark column (check or radio dot), the label, and the shortcut at the end.
/// Rows share the item states of lists; a disabled row stays readable. Returns the row's response.
fn menu_row(ui: &mut Ui, label: &str, shortcut: Option<&str>, mark: Option<bool>, radio: bool, enabled: bool) -> Response {
    let tokens = theme::tokens(ui);
    let width = ui.available_width().max(200.0);
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, theme::size::CONTROL), sense);
    let role = match (mark, radio) {
        (Some(_), true) => egui::Role::MenuItemRadio,
        (Some(_), false) => egui::Role::MenuItemCheckBox,
        _ => egui::Role::MenuItem,
    };
    response.widget_info(|| match mark {
        Some(on) => egui::WidgetInfo::selected(role, enabled, on, label),
        None => egui::WidgetInfo::labeled(role, enabled, label),
    });
    if ui.is_rect_visible(rect) {
        let hovered = enabled && (response.hovered() || response.has_focus());
        let fill = if response.is_pointer_button_down_on() {
            tokens.pressed
        } else if hovered {
            tokens.hover
        } else {
            egui::Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, theme::radius::SM, fill);
        let color = if enabled { tokens.text_primary } else { tokens.text_muted };
        let mark_x = rect.left() + theme::spacing::SM;
        if mark == Some(true) {
            let icon = egui::Rect::from_min_size(egui::pos2(mark_x, rect.center().y - 7.0), egui::vec2(14.0, 14.0));
            if radio {
                ui.painter().circle_filled(icon.center(), 3.0, color);
            } else {
                crate::widgets::paint_symbol(ui, crate::icons::CHECK, icon, color);
            }
        }
        let text_x = mark_x + 14.0 + theme::spacing::SM;
        let galley = egui::WidgetText::from(label).into_galley(ui, Some(egui::TextWrapMode::Truncate), rect.right() - text_x, egui::TextStyle::Body);
        ui.painter().galley(egui::pos2(text_x, rect.center().y - galley.size().y / 2.0), galley, color);
        if let Some(shortcut) = shortcut {
            let keys = egui::WidgetText::from(egui::RichText::new(shortcut).small()).into_galley(ui, None, f32::INFINITY, egui::TextStyle::Small);
            let at = egui::pos2(rect.right() - theme::spacing::SM - keys.size().x, rect.center().y - keys.size().y / 2.0);
            ui.painter().galley(at, keys, tokens.text_secondary);
        }
    }
    response
}

/// A menu command.
pub fn menu_item(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    menu_row(ui, label, None, None, false, enabled)
}

/// A menu command with its shortcut shown at the end (`chord("S")`).
pub fn menu_item_key(ui: &mut Ui, label: &str, shortcut: &str, enabled: bool) -> Response {
    menu_row(ui, label, Some(shortcut), None, false, enabled)
}

/// A menu toggle with a check mark; flips `on` when picked. Returns whether it changed.
pub fn menu_check(ui: &mut Ui, on: &mut bool, label: &str) -> bool {
    let picked = menu_row(ui, label, None, Some(*on), false, true).clicked();
    if picked {
        *on = !*on;
    }
    picked
}

/// One choice of a group in a menu, marked with a dot when it is the current one.
pub fn menu_radio(ui: &mut Ui, label: &str, selected: bool) -> Response {
    menu_row(ui, label, None, Some(selected), true, true)
}

/// A hairline between groups of a menu.
pub fn menu_separator(ui: &mut Ui) {
    ui.add_space(theme::spacing::XS);
    theme::divider(ui);
    ui.add_space(theme::spacing::XS);
}

/// A small heading over a group of menu rows.
pub fn menu_heading(ui: &mut Ui, text: &str) {
    // Starts where a row's text does, so the heading lines up with what it heads.
    ui.add_space(theme::spacing::XS);
    ui.horizontal(|ui| {
        ui.add_space(theme::size::PAD);
        ui.label(egui::RichText::new(text).small().color(theme::tokens(ui).text_secondary));
    });
}

/// The menu a kit or icon button opens. egui's `Popup::menu` toggles on egui's own click, which
/// misses keyboard and AccessKit activation of craft-ui buttons; this toggles on theirs too.
pub fn menu_for(button: &ButtonOutput) -> egui::Popup<'_> {
    let toggle = (button.clicked() && !button.response.clicked()).then_some(egui::SetOpenCommand::Toggle);
    let popup = egui::Popup::menu(&button.response);
    if toggle.is_some() { popup.open_memory(toggle) } else { popup }
}

/// A regular button with a leading icon.
pub fn button_icon(ui: &mut Ui, label: &str, kind: Kind, icon: &'static str) -> ButtonOutput {
    button_with(ui, label, kind, Some(icon), Density::Regular, true)
}

/// A button with every option: a leading icon, the density and whether it is enabled.
pub fn button_with(ui: &mut Ui, label: &str, kind: Kind, icon: Option<&'static str>, density: Density, enabled: bool) -> ButtonOutput {
    // A primary or danger action that cannot run yet is drawn as a quiet one: a disabled solid
    // fill read too dark in the dark theme, and an action that cannot be taken should not lead.
    let kind = if !enabled && matches!(kind, Kind::Primary | Kind::Danger) { Kind::Secondary } else { kind };
    let mut button = craft_ui::buttons::Button::new(label.to_owned()).variant(kind.variant()).size(density.size()).enabled(enabled);
    if let Some(icon) = icon {
        button = button.icon(IconId::new(icon));
    }
    button.show(ui)
}

/// A quiet toolbar button that opens a menu: its label, then a chevron icon (the zoom percent, the
/// heading level). `room_for` keeps one width while the label changes ("400%").
pub fn menu_button(ui: &mut Ui, label: &str, room_for: Option<&str>) -> ButtonOutput {
    let mut button = craft_ui::buttons::Button::new(label.to_owned())
        .variant(Kind::Ghost.variant())
        .size(Density::Compact.size())
        .trailing_icon(IconId::new(crate::icons::CHEVRON_DOWN));
    if let Some(room) = room_for {
        button = button.room_for(room.to_owned());
    }
    button.show(ui)
}

/// What a split button reports: the main part ran, or an entry was picked from its menu.
pub struct Split<T> {
    pub activated: bool,
    pub chosen: Option<T>,
}

/// A primary button with a menu of alternatives on its arrow (Compile ▾).
pub fn split_button<T: Value>(ui: &mut Ui, label: &str, entries: &[Entry<T>], enabled: bool) -> Split<T> {
    let output = craft_ui::buttons::SplitButton::new(label.to_owned(), entries).variant(Variant::PRIMARY).enabled(enabled).show(ui);
    Split { activated: output.activated, chosen: output.chosen }
}

/// One choice out of two to four, all visible (Code/Reading, severity filters). Returns whether
/// the choice changed.
pub fn segmented<T: Value>(ui: &mut Ui, label: &str, value: &mut T, entries: &[Entry<T>]) -> bool {
    let before = value.clone();
    // A track around the segments, so the choices read as one control.
    let tokens = theme::tokens(ui);
    // In a row, so the track hugs its segments even inside a vertical layout.
    ui.horizontal(|ui| {
        egui::Frame::new()
            .stroke(egui::Stroke::new(1.0, tokens.separator))
            .corner_radius(theme::radius::MD)
            .inner_margin(egui::Margin::same(2))
            .show(ui, |ui| craft_ui::choice::Segmented::new(label.to_owned(), Bind::bound(value), entries).show(ui));
    });
    *value != before
}

/// An on/off setting that applies at once. Returns whether it changed.
pub fn switch(ui: &mut Ui, label: &str, on: &mut bool) -> bool {
    let before = *on;
    craft_ui::choice::Switch::new(Bind::bound(on)).label(label.to_owned()).show(ui);
    *on != before
}

/// A switch without visible text, for a row whose title names it; `name` is what a screen reader
/// says. Returns whether it changed.
pub fn switch_named(ui: &mut Ui, name: &str, on: &mut bool) -> bool {
    let before = *on;
    let output = craft_ui::choice::Switch::new(Bind::bound(on)).show(ui);
    let name = name.to_owned();
    ui.ctx().accesskit_node_builder(output.response.id, |node| node.set_label(name));
    *on != before
}

/// A choice inside a form or a list that is confirmed later. Returns whether it changed.
pub fn checkbox(ui: &mut Ui, label: &str, on: &mut bool) -> bool {
    let before = *on;
    craft_ui::choice::Checkbox::new(Bind::bound(on)).label(label.to_owned()).show(ui);
    *on != before
}

/// A single-line text field named `label` (its accessible name; the visible label is the row's).
pub fn text_field(ui: &mut Ui, label: &str, value: &mut String) -> Response {
    field(ui, label, value, FieldOptions::default()).response
}

/// How [`field`] looks and behaves. Every field draws the same box in both themes: a visible
/// border at rest, the focus ring when focused.
#[derive(Clone, Copy, Debug, Default)]
pub struct FieldOptions<'a> {
    /// The search form: magnifier, clear button, Escape clears.
    pub search: bool,
    /// Muted text shown while the field is empty.
    pub placeholder: Option<&'a str>,
    /// Take the width the row leaves instead of a field length.
    pub fill: bool,
    /// Exactly this wide, leaving the rest of the row to the controls after it.
    pub width: Option<f32>,
    /// Take the keyboard focus in this pass.
    pub focus: bool,
    /// Width in characters, for a short field (a page number).
    pub chars: Option<u16>,
    /// Monospace text (paths, keys, URLs).
    pub mono: bool,
}

/// What a field reports.
pub struct Field {
    pub response: Response,
    /// Enter was pressed in the field this pass.
    pub submitted: bool,
    /// The text changed this pass.
    pub changed: bool,
}

/// A text field from the kit. Use it for every text input outside the source editor.
pub fn field(ui: &mut Ui, label: &str, value: &mut String, options: FieldOptions) -> Field {
    use craft_ui::contract::Sizing;
    if let Some(width) = options.width {
        let size = egui::vec2(width, theme::size::CONTROL);
        let options = FieldOptions { width: None, fill: true, ..options };
        return ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| field(ui, label, value, options)).inner;
    }
    let before = value.clone();
    let mut field = if options.search {
        craft_ui::text::TextField::search(label.to_owned(), Bind::bound(value))
    } else {
        craft_ui::text::TextField::new(label.to_owned(), Bind::bound(value))
    }
    .submits();
    if let Some(placeholder) = options.placeholder {
        field = field.placeholder(placeholder.to_owned());
    }
    if options.fill {
        field = field.sizing(Sizing::FillWidth);
    }
    if options.focus {
        field = field.request_focus(craft_ui::runtime::focus::FocusRequest::Take);
    }
    if let Some(chars) = options.chars {
        field = field.width_chars(chars);
    }
    if options.mono {
        field = field.mono();
    }
    let output = field.show(ui);
    Field { response: output.response, submitted: output.submitted, changed: *value != before }
}

/// A dropdown choice among `entries`. The box is as wide as its widest entry and at least a field
/// length, so dropdowns in a column line up. Returns whether the choice changed.
pub fn select<T: Value>(ui: &mut Ui, label: &str, value: &mut T, entries: &[Entry<T>]) -> bool {
    select_with(ui, label, value, entries, false)
}

/// [`select`] that fills the width its column offers when `fill` is set (the control column of a
/// settings row), so a column of selects and fields shares both edges.
pub fn select_with<T: Value>(ui: &mut Ui, label: &str, value: &mut T, entries: &[Entry<T>], fill: bool) -> bool {
    let before = value.clone();
    let mut select = craft_ui::pickers::Select::new(label.to_owned(), Bind::bound(value), entries);
    if fill {
        select = select.sizing(craft_ui::contract::Sizing::FillWidth);
    }
    select.show(ui);
    *value != before
}

/// A check box without visible text, for a table row whose content names it; `name` is what a
/// screen reader says. Returns whether it changed.
pub fn check(ui: &mut Ui, name: &str, on: &mut bool) -> bool {
    let before = *on;
    let output = craft_ui::choice::Checkbox::new(Bind::bound(on)).show(ui);
    let name = name.to_owned();
    ui.ctx().accesskit_node_builder(output.response.id, |node| node.set_label(name));
    *on != before
}

/// The meaning of a badge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Good,
    Warn,
    Bad,
}

/// A small soft label: a status word, a tag, the `main` mark. A pill, as Overleaf draws its
/// status chips; its colours are the suite's soft tone, with a faint edge in the ink so a neutral
/// one still reads.
pub fn badge(ui: &mut Ui, text: &str, tone: Tone) -> Response {
    let tone = match tone {
        Tone::Neutral => ThemeTone::Neutral,
        Tone::Accent => ThemeTone::Accent,
        Tone::Good => ThemeTone::Good,
        Tone::Warn => ThemeTone::Warn,
        Tone::Bad => ThemeTone::Bad,
    };
    let (fill, ink) = theme::tone_colors(ui.visuals().dark_mode, tone);
    let frame = egui::Frame::new()
        .fill(fill)
        // A neutral badge (`main`, counts) keeps only the faint hairline, so it reads as a quiet
        // label and not as an outlined button; tones keep a faint edge in their ink.
        .stroke(egui::Stroke::new(1.0, if tone == ThemeTone::Neutral { theme::tokens(ui).separator } else { ink.gamma_multiply(0.35) }))
        // Rounder than any badge is tall: egui clamps it to a pill.
        .corner_radius(theme::radius::PILL)
        .inner_margin(egui::Margin::symmetric(7, 1));
    let response = frame
        .show(ui, |ui| {
            ui.add(egui::Label::new(egui::RichText::new(text).text_style(egui::TextStyle::Small).color(ink)).selectable(false));
        })
        .response;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    response
}

/// A count (problems, matches); `99+` past 99.
pub fn count_badge(ui: &mut Ui, count: u32) -> Response {
    let text = if count > 99 { "99+".to_owned() } else { count.to_string() };
    badge(ui, &text, Tone::Neutral)
}

/// Progress of a known fraction, or an indeterminate bar with `None`.
pub fn progress(ui: &mut Ui, fraction: Option<f32>) -> Response {
    match fraction {
        Some(fraction) => craft_ui::display::Progress::new(fraction).show(ui),
        None => craft_ui::display::Progress::indeterminate().show(ui),
    }
}

/// A small busy indicator for work without a known end.
pub fn spinner(ui: &mut Ui) -> Response {
    craft_ui::display::Spinner::new().show(ui)
}

/// A key cap for a shortcut, as written for this platform (`Ctrl+S`).
pub fn kbd(ui: &mut Ui, chord: &str) -> Response {
    // A key cap: the frame layer's fill, a control edge and a slightly heavier bottom edge, so it
    // reads as a key and not as a label (craft-ui's Kbd drew plain text).
    let tokens = theme::tokens(ui);
    let galley = egui::WidgetText::from(egui::RichText::new(chord).text_style(egui::TextStyle::Small)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Small,
    );
    let size = egui::vec2(galley.size().x + 2.0 * theme::spacing::SM - 2.0, galley.size().y + theme::spacing::XS);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, chord));
    if ui.is_rect_visible(rect) {
        let edge = tokens.control_border.gamma_multiply(0.6);
        ui.painter().rect(rect, theme::radius::SM, tokens.frame, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        ui.painter().hline(rect.x_range().shrink(theme::radius::SM), rect.bottom() - 0.5, egui::Stroke::new(1.0, tokens.control_border));
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, tokens.text_secondary);
    }
    response
}

/// A panel or dialog section title.
pub fn section_title(ui: &mut Ui, text: &str) -> Response {
    ui.label(egui::RichText::new(text).text_style(crate::fonts::title()).color(theme::tokens(ui).text_primary))
}

/// A container on the `surface` layer: corner `CONTAINER`, a hairline edge, no shadow.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let tokens = theme::tokens(ui);
    egui::Frame::new()
        .fill(tokens.surface)
        .stroke(egui::Stroke::new(1.0, tokens.separator))
        .corner_radius(theme::radius::CONTAINER)
        .inner_margin(egui::Margin::same(theme::spacing::MD as i8))
        .show(ui, add)
}

/// One problem from a build: a severity badge, where it is, the message and the compiler's detail.
/// The whole card is one focusable button whose name reads all of it. `id` must be stable.
pub fn problem_card(ui: &mut Ui, id: egui::Id, severity: &str, tone: Tone, place: Option<&str>, message: &str, detail: Option<&str>) -> Response {
    let tokens = theme::tokens(ui);
    let card = card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            badge(ui, severity, tone);
            if let Some(place) = place {
                ui.add(egui::Label::new(egui::RichText::new(place).small().color(tokens.text_secondary)).truncate());
            }
        });
        ui.label(egui::RichText::new(message).color(tokens.text_primary));
        if let Some(detail) = detail {
            ui.label(egui::RichText::new(detail).text_style(crate::fonts::code_small()).color(tokens.text_secondary));
        }
    });
    let rect = card.response.rect;
    let response = ui.interact(rect, id, egui::Sense::click());
    let name = match place {
        Some(place) => format!("{severity}: {message} ({place})"),
        None => format!("{severity}: {message}"),
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    if response.has_focus() {
        ui.painter().rect_stroke(rect, theme::radius::CONTAINER, egui::Stroke::new(2.0, tokens.focus_ring), egui::StrokeKind::Inside);
    } else if response.hovered() {
        // A quiet cue that the card is clickable; focus keeps the strong ring.
        ui.painter().rect_stroke(
            rect,
            theme::radius::CONTAINER,
            egui::Stroke::new(1.0, tokens.control_border.gamma_multiply(0.5)),
            egui::StrokeKind::Inside,
        );
    }
    response
}

/// What to show where a list or view has nothing yet: an icon, one sentence, and optionally the
/// action that fills it. Returns whether the action was pressed.
pub fn empty_state(ui: &mut Ui, icon: &'static str, title: &str, body: &str, action: Option<&str>) -> bool {
    let actions: Vec<(&str, Kind)> = action.map(|label| (label, Kind::Primary)).into_iter().collect();
    empty_state_with(ui, icon, title, body, &actions).is_some()
}

/// [`empty_state`] with several actions in one centred row; returns the index of the one pressed.
pub fn empty_state_with(ui: &mut Ui, icon: &'static str, title: &str, body: &str, actions: &[(&str, Kind)]) -> Option<usize> {
    let tokens = theme::tokens(ui);
    let mut pressed = None;
    ui.vertical_centered(|ui| {
        ui.add_space(theme::spacing::XL);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(theme::spacing::XXL, theme::spacing::XXL), egui::Sense::hover());
        crate::widgets::paint_symbol(ui, icon, rect, tokens.text_muted);
        ui.add_space(theme::spacing::SM);
        ui.label(egui::RichText::new(title).text_style(crate::fonts::title()).color(tokens.text_primary));
        ui.label(egui::RichText::new(body).color(tokens.text_secondary));
        if !actions.is_empty() {
            ui.add_space(theme::spacing::MD);
            // `vertical_centered` centres a child of known width: the row keeps last frame's width.
            let width_id = ui.scope_id().with("empty-state-actions");
            let width = ui.data(|data| data.get_temp::<f32>(width_id)).unwrap_or(200.0);
            let row = ui.allocate_ui_with_layout(egui::vec2(width, theme::size::CONTROL), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                for (index, (label, kind)) in actions.iter().enumerate() {
                    if button(ui, label, *kind).clicked() {
                        pressed = Some(index);
                    }
                }
            });
            let used = row.response.rect.width();
            if (used - width).abs() > 0.5 {
                ui.data_mut(|data| data.insert_temp(width_id, used));
                ui.ctx().request_repaint();
            }
        }
        ui.add_space(theme::spacing::XL);
    });
    pressed
}

/// A placeholder block where content is still loading (a PDF page, a thumbnail).
pub fn skeleton(ui: &mut Ui, size: egui::Vec2) -> Response {
    let tokens = theme::tokens(ui);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, theme::radius::SM, tokens.hover);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, crate::i18n::t("Loading")));
    response
}

/// The main call to action.
pub fn primary_button(ui: &mut Ui, text: &str) -> ButtonOutput {
    button(ui, text, Kind::Primary)
}

/// How a dialog's confirming action is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    Primary,
    /// For actions that delete or discard work.
    Danger,
}

/// A dialog footer: the dismissing action on the left, the confirming one on the right, as the
/// design system's button order asks. Returns the (cancel, confirm) responses.
pub fn dialog_footer(ui: &mut Ui, cancel: &str, confirm: &str, emphasis: Confirm, enabled: bool) -> (ButtonOutput, ButtonOutput) {
    ui.horizontal(|ui| {
        let cancel = secondary_button(ui, cancel);
        let confirm = ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let kind = if emphasis == Confirm::Danger { Kind::Danger } else { Kind::Primary };
                button_with(ui, confirm, kind, None, Density::Regular, enabled)
            })
            .inner;
        (cancel, confirm)
    })
    .inner
}

/// An action that deletes or discards work.
pub fn danger_button(ui: &mut Ui, text: &str) -> ButtonOutput {
    button(ui, text, Kind::Danger)
}

/// A supporting action.
pub fn secondary_button(ui: &mut Ui, text: &str) -> ButtonOutput {
    button(ui, text, Kind::Secondary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kit_buttons_report_keyboard_and_accesskit_activation() {
        crate::icons::install();
        let ctx = crate::fonts::test_context();
        ctx.enable_accesskit();
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        let mut clicks = Vec::new();
        let frame = |events: Vec<egui::Event>, clicks: &mut Vec<&'static str>| {
            crate::fonts::craft_input(&ctx);
            let mut output = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                if button(ui, "Save", Kind::Primary).clicked() {
                    clicks.push("button");
                }
                if crate::icons::icon_button(ui, crate::icons::SEARCH, "Search").clicked() {
                    clicks.push("icon");
                }
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap()
        };
        frame(vec![], &mut clicks);
        // Tab to the first button, then Enter.
        frame(vec![key(egui::Key::Tab)], &mut clicks);
        frame(vec![key(egui::Key::Enter)], &mut clicks);
        frame(vec![], &mut clicks);
        assert!(clicks.contains(&"button"), "{clicks:?}");
        // A screen reader's click on the icon button.
        let tree = frame(vec![], &mut clicks);
        let search =
            tree.nodes.iter().find_map(|(id, node)| (node.role() == egui::Role::Button && node.label() == Some("Search")).then_some(*id)).unwrap();
        let click = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_node: search,
            target_tree: egui::accesskit::TreeId::ROOT,
            data: None,
        });
        frame(vec![click], &mut clicks);
        frame(vec![], &mut clicks);
        assert!(clicks.contains(&"icon"), "{clicks:?}");
    }
}
