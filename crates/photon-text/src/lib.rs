//! Photon's own texts in the language of whoever uses it.
//!
//! A text is written in English where it is used and looked up by that English, so code reads
//! as before and a text nobody has translated yet still shows:
//!
//! ```
//! use photon_text::{tr, trn};
//!
//! let room = "Garden";
//! assert_eq!(tr!("Leave room"), "Leave room");
//! assert_eq!(tr!("Leave {room}?", room = room), "Leave Garden?");
//! assert_eq!(trn!(3_u32, "One reply", "{n} replies"), "3 replies");
//! ```
//!
//! The translations are gettext files, `po/<language>.po`, which translation tools can open.
//! Never glue a sentence together from translated parts: other languages order words
//! differently. Use a whole sentence with named places.
//!
//! [`speak`] picks the language once, before the first text is looked up. It holds until
//! Photon ends, so no text can be left in the language from before.

mod catalogue;
mod language;
mod po;

pub use catalogue::Catalogue;
pub use language::Language;

use std::fmt::Display;
use std::sync::OnceLock;

/// The texts in use. Empty means English, as tests and tools have it.
static SPOKEN: OnceLock<Catalogue> = OnceLock::new();

/// Use `language` for every text from now on. Only the first call counts: `false` when a
/// language was chosen before.
pub fn speak(language: Language) -> bool {
    SPOKEN.set(language.catalogue()).is_ok()
}

/// The translation of the English `text`; `None` when there is none, or English is spoken.
#[must_use]
pub fn find(text: &str) -> Option<&'static str> {
    SPOKEN.get()?.find(text)
}

/// The English `text` in the user's language, or as it is when nobody has translated it.
///
/// For a text kept in a constant or a table; [`tr!`](macro@tr) reads better elsewhere.
#[must_use]
pub fn tr(text: &'static str) -> &'static str {
    find(text).unwrap_or(text)
}

/// The English `text` in the user's language where `context` shows it: for a text that is one
/// word in English and two in others, such as "Invite" on a button and as the name of a thing.
/// The same words name the context in the `.po` file (`msgctxt`).
#[must_use]
pub fn tr_in(context: &str, text: &'static str) -> &'static str {
    SPOKEN
        .get()
        .and_then(|texts| texts.find_in(context, text))
        .unwrap_or(text)
}

/// The text for `n` things: see [`trn!`]. The place `{n}` is still to be filled.
#[must_use]
pub fn plural(n: u64, one: &'static str, many: &'static str) -> &'static str {
    SPOKEN
        .get()
        .and_then(|texts| texts.find_plural(n, one))
        .unwrap_or(if n == 1 { one } else { many })
}

/// `text` with each `{name}` replaced by the value of that name. What a value holds is never
/// looked at for places, and a place without a value stays as it is written.
#[must_use]
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        filled.push_str(before);
        let place = after.split_once('}').and_then(|(name, after)| {
            let (_, value) = values.iter().find(|(known, _)| *known == name)?;
            Some((value, after))
        });
        if let Some((value, after)) = place {
            filled.push_str(&value.to_string());
            rest = after;
        } else {
            filled.push('{');
            rest = after;
        }
    }
    filled.push_str(rest);
    filled
}

/// `number`, as Rust writes it, with the decimal mark of the language: "2.4 MB" is "2,4 MB" in
/// German.
#[must_use]
pub fn decimal(number: &str) -> String {
    let mark = SPOKEN.get().map_or('.', Catalogue::decimal_mark);
    number.replace('.', mark.encode_utf8(&mut [0; 4]))
}

/// What stands between every three digits of a large number.
#[must_use]
pub fn thousands_mark() -> char {
    match SPOKEN.get().map_or('.', Catalogue::decimal_mark) {
        '.' => ',',
        _ => '.',
    }
}

/// A text in the user's language, from its English.
///
/// `tr!("Leave room")` is a `&'static str`. With values, `tr!("Leave {room}?", room = name)`
/// is a `String`; a place without a value, or a value without a place, does not build. A place
/// is only a name: shape a number before it goes in.
#[macro_export]
macro_rules! tr {
    ($text:literal) => {
        $crate::tr($text)
    };
    ($text:literal, $($name:ident = $value:expr),+ $(,)?) => {
        // `concat!` so that clippy takes the places for ours, not for a forgotten `format!`.
        match $crate::find(concat!($text)) {
            Some(text) => $crate::fill(text, &[$((stringify!($name), &$value)),+]),
            None => format!($text, $($name = $value),+),
        }
    };
}

/// A text about a number of things, in the form the user's language has for that number.
///
/// `trn!(count, "One reply", "{n} replies")`: `{n}` is the number, and more values can follow
/// as in [`tr!`](macro@tr).
#[macro_export]
macro_rules! trn {
    ($n:expr, $one:literal, $many:literal $(, $name:ident = $value:expr)* $(,)?) => {{
        let n = $n;
        let text = $crate::plural(u64::try_from(n).unwrap_or(u64::MAX), concat!($one), concat!($many));
        $crate::fill(text, &[("n", &n) $(, (stringify!($name), &$value))*])
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_filled_by_name_in_the_order_of_the_text() {
        let filled = fill("{b}, dann {a}", &[("a", &1), ("b", &"zwei")]);
        assert_eq!(filled, "zwei, dann 1");
    }

    #[test]
    fn a_value_with_braces_in_it_is_only_text() {
        let filled = fill(
            "{room} in {space}",
            &[("room", &"{space}"), ("space", &"Home")],
        );
        assert_eq!(filled, "{space} in Home");
    }

    #[test]
    fn a_brace_that_is_no_place_stays() {
        assert_eq!(fill("{ and {who} }{", &[("n", &1)]), "{ and {who} }{");
        assert_eq!(fill("{{n}", &[("n", &1)]), "{1");
    }

    #[test]
    fn with_no_language_chosen_every_text_is_the_english_one() {
        assert_eq!(tr!("Settings"), "Settings");
        assert_eq!(tr!("Fetch {n} MB", n = 5), "Fetch 5 MB");
        assert_eq!(trn!(1_usize, "One reply", "{n} replies"), "One reply");
        assert_eq!(trn!(0_usize, "One reply", "{n} replies"), "0 replies");
        assert_eq!(
            trn!(
                2,
                "One reply in {room}",
                "{n} replies in {room}",
                room = "Garden"
            ),
            "2 replies in Garden"
        );
        assert_eq!(decimal("2.4 MB"), "2.4 MB");
        assert_eq!(thousands_mark(), ',');
    }
}
