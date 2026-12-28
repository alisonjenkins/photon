//! Finding a setting by its words (backlog B131).

use crate::settings::{Control, Page, Row};

/// The rows that `typed` finds, page by page and in order; `None` when nothing is typed.
///
/// Each word typed must be in the name of the row's page, or in the row's label, hint, options
/// or buttons, in any case. What a setting is set to does not count.
#[must_use]
pub fn find_settings<'a>(pages: &'a [Page], typed: &str) -> Option<Vec<(&'a Page, Vec<&'a Row>)>> {
    let typed = typed.to_lowercase();
    let words: Vec<&str> = typed.split_whitespace().collect();
    if words.is_empty() {
        return None;
    }
    let found = pages.iter().filter_map(|page| {
        let has = |row: &&Row| {
            let text = words_of(page, row);
            words.iter().all(|word| text.contains(word))
        };
        let rows: Vec<&Row> = page.rows.iter().filter(has).collect();
        (!rows.is_empty()).then_some((page, rows))
    });
    Some(found.collect())
}

/// All the words shown for `row` of `page`, in lower case.
fn words_of(page: &Page, row: &Row) -> String {
    let options = match &row.control {
        Control::Choice { options, .. } => options.as_slice(),
        _ => &[],
    };
    let mut text = page.info.title.to_owned();
    let hint = row.hint.iter();
    let actions = row.actions.iter().map(|action| &action.label);
    for part in std::iter::once(&row.label)
        .chain(hint)
        .chain(options)
        .chain(actions)
    {
        text.push('\n');
        text.push_str(part);
    }
    text.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::PageInfo;

    fn pages() -> Vec<Page> {
        let page = |id, title, rows| Page {
            info: PageInfo {
                id,
                title,
                group: crate::settings::PageGroup::App,
                order: 1,
            },
            rows,
        };
        vec![
            page(
                "account",
                "Account",
                vec![Row::value("user", "Signed in as", "@ada:example.org")],
            ),
            page(
                "sounds",
                "Sounds",
                vec![
                    Row::toggle("mention", "Mentions", true).hint("Plays when you are mentioned."),
                    Row::choice("ring", "Ringtone", ["Bells", "Marimba"], 0),
                    Row::note("test", "Volume").action("play", "Play"),
                ],
            ),
        ]
    }

    fn found(typed: &str) -> Option<Vec<&'static str>> {
        let pages = pages();
        let found = find_settings(&pages, typed)?;
        let rows = found.iter().flat_map(|(_, rows)| rows.iter());
        Some(rows.map(|row| row.id).collect())
    }

    #[test]
    fn a_row_is_found_by_any_word_shown_with_it() {
        assert_eq!(found("ringTONE"), Some(vec!["ring"]));
        assert_eq!(found("marimba"), Some(vec!["ring"]));
        assert_eq!(found("are mentioned"), Some(vec!["mention"]));
        assert_eq!(found("play"), Some(vec!["mention", "test"]));
    }

    #[test]
    fn a_pages_name_finds_all_its_rows_and_more_words_narrow_it() {
        assert_eq!(found(" sound"), Some(vec!["mention", "ring", "test"]));
        assert_eq!(found("sounds volume"), Some(vec!["test"]));
        assert_eq!(found("account volume"), Some(vec![]));
    }

    #[test]
    fn nothing_typed_is_no_search_and_values_are_not_searched() {
        assert_eq!(found("  "), None);
        assert_eq!(found("ada"), Some(vec![]));
    }
}
