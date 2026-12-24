//! Finding a shortcut by its words or its keys (backlog B134).

use crate::keymap::{HelpRow, HelpSection};

/// The lines of the shortcuts card that `typed` finds, section by section and in order: all of
/// them when nothing is typed.
///
/// Each word typed must be in what a line does, in its keys or in the name of its section, in
/// any case.
#[must_use]
pub fn find_shortcuts<'a>(
    help: &'a [HelpSection],
    typed: &str,
) -> Vec<(&'a HelpSection, Vec<&'a HelpRow>)> {
    let typed = typed.to_lowercase();
    let words: Vec<&str> = typed.split_whitespace().collect();
    help.iter()
        .filter_map(|section| {
            let has = |row: &&HelpRow| {
                let text = format!("{}\n{}\n{}", section.title, row.description, row.keys);
                let text = text.to_lowercase();
                words.iter().all(|word| text.contains(word))
            };
            let rows: Vec<&HelpRow> = section.rows.iter().filter(has).collect();
            (!rows.is_empty()).then_some((section, rows))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::ActionGroup;

    fn found(typed: &str) -> Vec<&'static str> {
        let section = |group, title, rows: &[(&str, &'static str)]| HelpSection {
            group,
            title,
            rows: rows
                .iter()
                .map(|(keys, description)| HelpRow {
                    keys: (*keys).to_owned(),
                    description,
                })
                .collect(),
        };
        let help = [
            section(
                ActionGroup::Navigation,
                "Navigation",
                &[("Ctrl+K", "Find a room"), ("Alt+\u{2191}", "Previous room")],
            ),
            section(
                ActionGroup::Calls,
                "Calls",
                &[("Ctrl+Shift+M", "Mute or unmute")],
            ),
        ];
        find_shortcuts(&help, typed)
            .iter()
            .flat_map(|(_, rows)| rows.iter())
            .map(|row| row.description)
            .collect()
    }

    #[test]
    fn a_shortcut_is_found_by_what_it_does_its_keys_or_its_section() {
        assert_eq!(found("MUTE"), ["Mute or unmute"]);
        assert_eq!(found("ctrl+shift+m"), ["Mute or unmute"]);
        assert_eq!(found("navig"), ["Find a room", "Previous room"]);
    }

    #[test]
    fn every_word_must_match_and_nothing_typed_finds_all() {
        assert_eq!(found("room find"), ["Find a room"]);
        assert!(found("room mute").is_empty());
        assert_eq!(found("  ").len(), 3);
    }
}
