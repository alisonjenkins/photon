//! The keys a suggestion list takes from the composer while it is open.
//!
//! A list such as the @mention picker opens above the composer while the caret stays in the
//! field. The field then hands it Up, Down, Tab, Enter and Escape as a [`SuggestionKey`],
//! whichever list it is, and the shell passes the key to the list that is open.

use iced::keyboard::Key;
use iced::keyboard::Modifiers;
use iced::keyboard::key::Named;

/// What a key pressed in the composer does to the open suggestion list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionKey {
    /// Tab or Enter: put the highlighted suggestion in the text.
    Accept,
    /// Escape: close the list and leave the text as it is.
    Dismiss,
    /// Down: highlight the next suggestion.
    Next,
    /// Up: highlight the one before.
    Previous,
}

/// What `key` does to an open list. A key held with a modifier, and any other key, stays the
/// composer's: Shift+Enter still breaks the line and Shift+Tab still moves the focus back.
#[must_use]
pub const fn suggestion_key(key: &Key, modifiers: Modifiers) -> Option<SuggestionKey> {
    if !modifiers.is_empty() {
        return None;
    }
    match key {
        Key::Named(Named::Tab | Named::Enter) => Some(SuggestionKey::Accept),
        Key::Named(Named::Escape) => Some(SuggestionKey::Dismiss),
        Key::Named(Named::ArrowDown) => Some(SuggestionKey::Next),
        Key::Named(Named::ArrowUp) => Some(SuggestionKey::Previous),
        Key::Named(_) | Key::Character(_) | Key::Unidentified => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_bare_keys_act_on_a_list() {
        for (key, wanted) in [
            (Named::Tab, Some(SuggestionKey::Accept)),
            (Named::Enter, Some(SuggestionKey::Accept)),
            (Named::Escape, Some(SuggestionKey::Dismiss)),
            (Named::ArrowDown, Some(SuggestionKey::Next)),
            (Named::ArrowUp, Some(SuggestionKey::Previous)),
            (Named::Space, None),
        ] {
            let key = Key::Named(key);
            assert_eq!(suggestion_key(&key, Modifiers::empty()), wanted, "{key:?}");
            assert_eq!(
                suggestion_key(&key, Modifiers::SHIFT),
                None,
                "Shift+{key:?}"
            );
        }
        let letter = Key::Character("a".into());
        assert_eq!(suggestion_key(&letter, Modifiers::empty()), None);
    }
}
