//! Interface translations through craft-i18n.
//!
//! English source text is the lookup key. A catalog row translates it; a missing row falls back to
//! English, so the interface never fails on a missing translation. Catalogs live in `i18n/` and are
//! embedded by `build.rs`.

use std::cell::Cell;
use std::sync::LazyLock;

use craft_i18n::{I18n, Lang};

include!(concat!(env!("OUT_DIR"), "/craft_i18n.rs"));

static I18N: LazyLock<I18n> = LazyLock::new(|| {
    let (i18n, problems) = I18n::new(CRAFT_I18N, CRAFT_I18N_OFFERED);
    for problem in problems {
        eprintln!("translation catalog: {problem}");
    }
    i18n
});

thread_local! {
    static CURRENT: Cell<Lang> = const { Cell::new(Lang::EN) };
    static CHOSEN: Cell<bool> = const { Cell::new(false) };
}

/// `source` in the current language.
pub(crate) fn t(source: &'static str) -> &'static str {
    I18N.t(CURRENT.get(), source)
}

/// `source` in the current language, with its `{name}` placeholders filled from `args`.
pub(crate) fn tf(source: &'static str, args: &[(&str, &str)]) -> String {
    craft_i18n::fmt(t(source), args)
}

/// The languages the interface offers, with their names in themselves.
pub(crate) fn languages() -> Vec<(String, String)> {
    I18N.languages().into_iter().map(|lang| (I18N.code(lang).to_owned(), I18N.name(lang).to_owned())).collect()
}

/// Uses the first system locale tag (`LC_ALL`, `LC_MESSAGES`, `LANG`) the catalogs offer; English
/// otherwise. Call once at startup, before the first frame.
pub(crate) fn use_system_language() {
    for name in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        let Ok(value) = std::env::var(name) else { continue };
        if let Some(lang) = I18N.match_tag(&value) {
            CURRENT.set(lang);
            CHOSEN.set(false);
            return;
        }
    }
}

/// Switches the current language by code (`en`, `vi`). Returns false for an unknown code.
pub(crate) fn set_language(code: &str) -> bool {
    let Some(lang) = I18N.from_code(code) else { return false };
    CURRENT.set(lang);
    CHOSEN.set(true);
    true
}

/// The current language code.
pub(crate) fn language() -> &'static str {
    I18N.code(CURRENT.get())
}

/// The language the user chose, or `None` while following the system locale.
pub(crate) fn chosen_language() -> Option<&'static str> {
    CHOSEN.get().then(language)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_parse_and_translate() {
        assert!(I18N.check_all().is_empty());
        assert!(set_language("vi"));
        assert_eq!(t("Cancel"), "Huỷ");
        assert_eq!(tf("Ln {line}, Col {column}", &[("line", "3"), ("column", "7")]), "Dòng 3, Cột 7");
        assert!(set_language("en"));
        assert_eq!(tf("Page {page} of {count}", &[("page", "2"), ("count", "9")]), "Page 2 of 9");
        assert_eq!(t("Cancel"), "Cancel");
    }
}
