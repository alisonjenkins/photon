//! The fonts of the app: Inter for its words, which it brings along, and colour emoji.

use std::mem;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::PoisonError;

use iced::advanced::graphics::text::cosmic_text::Fallback;
use iced::advanced::graphics::text::cosmic_text::FontSystem;
use iced::advanced::graphics::text::cosmic_text::PlatformFallback;
use iced::advanced::graphics::text::cosmic_text::fontdb::Database;
use iced::advanced::graphics::text::cosmic_text::fontdb::FaceInfo;
use iced::advanced::graphics::text::cosmic_text::fontdb::Source;
use iced::advanced::graphics::text::font_system;
use unicode_script::Script;

/// Inter 4.1, cut down with fonttools' `pyftsubset`: without its alternate letters, its hinting
/// and the few emoji it draws as outlines (☀ ♥ ❤ ⬜). Its licence is beside the files.
const INTER: &[&[u8]] = &[
    include_bytes!("../fonts/Inter-Regular.ttf"),
    include_bytes!("../fonts/Inter-Bold.ttf"),
    // The browser fetches the app, so it does with fewer.
    #[cfg(not(target_arch = "wasm32"))]
    include_bytes!("../fonts/Inter-BoldItalic.ttf"),
    #[cfg(not(target_arch = "wasm32"))]
    include_bytes!("../fonts/Inter-Italic.ttf"),
    #[cfg(not(target_arch = "wasm32"))]
    include_bytes!("../fonts/Inter-SemiBold.ttf"),
];

/// Draw words in Inter and emoji in colour from now on. Call it before anything is drawn.
///
/// `emoji` is a font to draw emoji with in place of the system's own.
pub fn set_up(emoji: Option<Arc<Vec<u8>>>) {
    let mut shared = font_system().write().unwrap_or_else(PoisonError::into_inner);
    let empty = FontSystem::new_with_locale_and_db(String::new(), Database::new());
    let (locale, mut fonts) = mem::replace(shared.raw(), empty).into_locale_and_db();
    // The font library looks in no folder of its own on Android.
    #[cfg(target_os = "android")]
    fonts.load_fonts_dir("/system/fonts");
    // An Inter of the system's own would win, and draw some emoji as outlines.
    let replaced = |name: &str| {
        name == "Inter" || (emoji.is_some() && name.starts_with("Noto Color Emoji"))
    };
    let own = |face: &FaceInfo| face.families.iter().any(|(name, _)| replaced(name));
    loop {
        let found = fonts.faces().find(|face| own(face)).map(|face| face.id);
        let Some(id) = found else { break };
        fonts.remove_face(id);
    }
    for face in INTER {
        fonts.load_font_source(Source::Binary(Arc::new(*face)));
    }
    if let Some(emoji) = emoji {
        fonts.load_font_source(Source::Binary(emoji));
    }
    fonts.set_sans_serif_family("Inter");
    *shared.raw() = FontSystem::new_with_locale_and_db_and_fallback(locale, fonts, EmojiFirst);
    drop(shared);
}

/// The platform's fonts for what Inter lacks, those of emoji first: others, such as
/// `DejaVu Sans`, draw some emoji as black outlines.
struct EmojiFirst;

static IN_ORDER: LazyLock<Vec<&str>> =
    LazyLock::new(|| emoji_first(PlatformFallback.common_fallback()));

/// `names` with the emoji fonts moved to the front. A platform that names none, as the browser,
/// has the one its build brings along.
fn emoji_first<'a>(names: &[&'a str]) -> Vec<&'a str> {
    let (mut first, others): (Vec<_>, Vec<_>) =
        names.iter().copied().partition(|name| name.contains("Emoji"));
    if first.is_empty() {
        first.push("Noto Color Emoji");
    }
    first.extend(others);
    first
}

impl Fallback for EmojiFirst {
    fn common_fallback(&self) -> &[&'static str] {
        &IN_ORDER
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        PlatformFallback.forbidden_fallback()
    }

    fn script_fallback(&self, script: Script, locale: &str) -> &[&'static str] {
        PlatformFallback.script_fallback(script, locale)
    }
}

#[cfg(test)]
mod tests {
    use super::emoji_first;

    #[test]
    fn emoji_fonts_come_before_those_with_outlines() {
        let names = ["DejaVu Sans", "Noto Color Emoji", "FreeSans"];
        let first = ["Noto Color Emoji", "DejaVu Sans", "FreeSans"];
        assert_eq!(emoji_first(&names), first);
        assert_eq!(emoji_first(&[]), ["Noto Color Emoji"]);
    }
}
