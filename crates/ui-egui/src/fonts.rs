//! Typography: Inter for the interface, JetBrains Mono for code, and the named text styles every
//! label uses. Sizes come from `theme::text`; nothing else sets a font size.

use egui::{FontData, FontDefinitions, FontFamily, FontId, RichText, TextStyle};

use crate::theme::text;

const REGULAR: &str = "Inter-Regular";
const MEDIUM: &str = "Inter-Medium";
pub(crate) const SEMIBOLD: &str = "Inter-SemiBold";
const MONO: &str = "JetBrainsMono-Regular";
const MONO_BOLD: &str = "JetBrainsMono-Bold";

/// Page titles ("All projects").
pub(crate) const HEADING: TextStyle = TextStyle::Heading;
/// Dialog and panel titles.
pub(crate) fn title() -> TextStyle {
    TextStyle::Name("Title".into())
}
/// Buttons, tabs, field labels and column headers.
pub(crate) fn label() -> TextStyle {
    TextStyle::Name("Label".into())
}
/// Code in dialogs and the raw log, one step smaller than the editor.
pub(crate) fn code_small() -> TextStyle {
    TextStyle::Name("CodeSmall".into())
}

pub(crate) fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let faces: [(&str, &'static [u8]); 5] = [
        (REGULAR, include_bytes!("../assets/fonts/Inter-Regular.otf")),
        (MEDIUM, include_bytes!("../assets/fonts/Inter-Medium.otf")),
        (SEMIBOLD, include_bytes!("../assets/fonts/Inter-SemiBold.otf")),
        (MONO, include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")),
        (MONO_BOLD, include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf")),
    ];
    for (name, bytes) in faces {
        fonts.font_data.insert(name.into(), FontData::from_static(bytes).into());
    }
    // JetBrains Mono follows Inter for the symbols Inter lacks (▾, ▸), so they come from our own
    // files on every machine; egui's bundled faces stay behind both.
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, REGULAR.into());
    proportional.insert(1, MONO.into());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, MONO.into());
    for (family, face) in [(MEDIUM, MEDIUM), (SEMIBOLD, SEMIBOLD), (MONO_BOLD, MONO_BOLD)] {
        let fallbacks: &[&str] = if face == MONO_BOLD { &[MONO] } else { &[REGULAR, MONO] };
        let mut stack = vec![face.into()];
        stack.extend(fallbacks.iter().map(|name| (*name).into()));
        fonts.families.insert(FontFamily::Name(family.into()), stack);
    }
    ctx.set_fonts(fonts);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let mut style = (*ctx.style_of(theme)).clone();
        let semibold = FontFamily::Name(SEMIBOLD.into());
        let medium = FontFamily::Name(MEDIUM.into());
        style.text_styles = [
            (TextStyle::Heading, FontId::new(text::HEADING, semibold.clone())),
            (title(), FontId::new(text::TITLE, semibold)),
            (TextStyle::Body, FontId::proportional(text::BODY)),
            (label(), FontId::new(text::BODY, medium.clone())),
            (TextStyle::Button, FontId::new(text::BODY, medium)),
            (TextStyle::Small, FontId::proportional(text::SMALL)),
            (TextStyle::Monospace, FontId::monospace(text::CODE)),
            (code_small(), FontId::monospace(text::SMALL)),
        ]
        .into();
        ctx.set_style_of(theme, style);
    }
}

/// A context set up like the app's (craft-ui runtime, fonts, text styles), for headless tests.
#[cfg(test)]
pub(crate) fn test_context() -> egui::Context {
    let ctx = egui::Context::default();
    let spec = craft_ui::runtime::InstallSpec::new(craft_host::target::ShellInfo::default(), std::sync::Arc::new(craft_window::system::NoWindows))
        .app_id("ai.storyteller.typesetcraft.test");
    if let Err(error) = craft_ui::install(&ctx, spec) {
        eprintln!("test craft-ui runtime: {error}");
    }
    install(&ctx);
    ctx
}

/// Runs craft-ui's per-frame input step, as the app's `raw_input_hook` does; without it, key and
/// AccessKit activation of craft-ui controls never arrives in headless tests.
#[cfg(test)]
pub(crate) fn craft_input(ctx: &egui::Context) {
    let mode = if ctx.global_style().visuals.dark_mode { craft_theme::Mode::Dark } else { craft_theme::Mode::Light };
    craft_ui::shell::embed::before_input(ctx, |_| craft_ui::runtime::frame::FrameInput::new(crate::theme::root_env(mode)));
}

/// Semibold body text: a heading inside a panel or a name that leads a row.
/// The SemiBold family, for bold text laid out by hand (Visual mode).
pub(crate) fn semibold_family() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

pub(crate) fn semibold(text: impl Into<String>) -> RichText {
    RichText::new(text).family(FontFamily::Name(SEMIBOLD.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_style_uses_the_type_scale() {
        let ctx = test_context();
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let style = ctx.style_of(egui::Theme::Dark);
        let sizes: Vec<f32> = style.text_styles.values().map(|font| font.size).collect();
        for size in sizes {
            assert!([text::SMALL, text::BODY, text::TITLE, text::HEADING, text::CODE].contains(&size), "{size}");
        }
        for name in [title(), label(), code_small(), TextStyle::Button, TextStyle::Monospace] {
            assert!(style.text_styles.contains_key(&name), "{name:?}");
        }
        // Vietnamese and the interface symbols render from the bundled faces, on any machine.
        ctx.fonts_mut(|fonts| {
            for family in [FontFamily::Proportional, FontFamily::Monospace, FontFamily::Name(MEDIUM.into()), FontFamily::Name(SEMIBOLD.into())] {
                assert!("Tiếng Việt ạ ữ ▾ ▸ ↑ ↓ … › • ✓".chars().all(|c| fonts.has_glyph(&FontId::new(13.0, family.clone()), c)), "{family:?}");
            }
        });
    }
}
