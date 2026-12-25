//! What could be typed next in the search: the filters and what each takes, and the searches
//! that were of use before.

use std::sync::Arc;

use photon_api::search::Suggestion;

use super::Person;
use super::asked::FILTERS;
use super::asked::Filter;
use super::asked::KINDS;
use super::asked::NAMED_DATES;
use super::asked::tokens;

/// The most people or rooms offered at once.
const OFFERED: usize = 6;

/// What a suggestion can name.
#[derive(Debug, Clone, Copy)]
pub struct Known<'a> {
    pub people: &'a [Person],
    pub rooms: &'a [Arc<str>],
    /// The searches kept, newest first.
    pub recent: &'a [Arc<str>],
}

/// What could follow `text`, best first.
#[must_use]
pub fn suggest(text: &str, known: Known<'_>) -> Arc<[Suggestion]> {
    if text.trim().is_empty() {
        let recent = known.recent.iter().map(|text| Suggestion {
            label: Arc::clone(text),
            hint: Arc::from("Recent"),
            text: Arc::clone(text),
        });
        return recent.chain(filters("", "")).collect();
    }
    let tokens = tokens(text);
    let Some(last) = tokens.last().filter(|last| last.span.end == text.len()) else {
        return Arc::from([]);
    };
    let before = text.get(..last.span.start).unwrap_or_default();
    match Filter::of(&last.text) {
        Some((filter, value)) => values(filter, value, known)
            .into_iter()
            .map(|(value, hint)| Suggestion {
                label: Arc::from(format!("{}{value}", filter.typed())),
                hint: Arc::from(hint),
                text: Arc::from(format!("{before}{}{} ", filter.typed(), quoted(&value))),
            })
            .collect(),
        None => filters(before, &last.text).collect(),
    }
}

/// The filters whose name starts with `typed`, after `before`.
fn filters<'a>(before: &'a str, typed: &'a str) -> impl Iterator<Item = Suggestion> + 'a {
    let typed = typed.to_lowercase();
    FILTERS
        .iter()
        .filter(move |(filter, _)| filter.typed().starts_with(&typed))
        .map(move |(filter, takes)| Suggestion {
            label: Arc::from(filter.typed()),
            hint: Arc::from(*takes),
            text: Arc::from(format!("{before}{}", filter.typed())),
        })
}

/// What `filter` takes that goes on from `typed`, with a word on what each is.
fn values(filter: Filter, typed: &str, known: Known<'_>) -> Vec<(String, String)> {
    let typed = typed.trim_start_matches(['@', '#']).to_lowercase();
    let starts = |value: &str| value.starts_with(&typed);
    let plain = |value: &&str| ((*value).to_owned(), String::new());
    match filter {
        Filter::From | Filter::Mentions | Filter::Reactions | Filter::Replies => {
            let me = starts("me").then(|| ("me".to_owned(), "You".to_owned()));
            let people = known
                .people
                .iter()
                .filter(|person| person.matches(&typed))
                .map(|person| (person.name.to_string(), person.id.to_string()));
            me.into_iter().chain(people).take(OFFERED).collect()
        }
        Filter::In => known
            .rooms
            .iter()
            .filter(|room| room.to_lowercase().contains(&typed))
            .take(OFFERED)
            .map(|room| (room.to_string(), String::new()))
            .collect(),
        Filter::Has => KINDS
            .iter()
            .map(|(name, _)| name)
            .filter(|name| starts(name))
            .map(plain)
            .collect(),
        Filter::Is => ["thread", "dm"]
            .iter()
            .filter(|name| starts(name))
            .map(plain)
            .collect(),
        Filter::Before | Filter::After | Filter::On | Filter::During => NAMED_DATES
            .iter()
            .filter(|name| starts(name))
            .map(plain)
            .collect(),
    }
}

fn quoted(value: &str) -> String {
    if value.contains(char::is_whitespace) {
        // A quote cannot stand inside quotes, and names are compared without them.
        format!("\"{}\"", value.replace('"', ""))
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str) -> Vec<String> {
        let people = [
            Person::new("@ann:x.org", "Ann Lee"),
            Person::new("@bob:x.org", "Bob"),
        ];
        let rooms = [Arc::from("General"), Arc::from("Food and drink")];
        let recent = [Arc::from("lunch from:bob")];
        suggest(
            text,
            Known {
                people: &people,
                rooms: &rooms,
                recent: &recent,
            },
        )
        .iter()
        .map(|suggestion| suggestion.text.to_string())
        .collect()
    }

    #[test]
    fn an_empty_field_offers_recent_searches_and_then_every_filter() {
        let offered = texts("");
        assert_eq!(offered.len(), FILTERS.len() + 1);
        assert!(offered.starts_with(&["lunch from:bob".to_owned(), "from:".to_owned()]));
    }

    #[test]
    fn a_word_offers_the_filters_it_starts() {
        assert_eq!(texts("lunch Be"), ["lunch before:"]);
        assert!(texts("lunch").is_empty());
        assert!(texts("lunch ").is_empty());
    }

    #[test]
    fn a_filter_offers_what_it_takes() {
        assert_eq!(
            texts("x from:"),
            ["x from:me ", "x from:\"Ann Lee\" ", "x from:Bob "]
        );
        assert_eq!(texts("from:@bo"), ["from:Bob "]);
        assert_eq!(texts("in:foo"), ["in:\"Food and drink\" "]);
        assert_eq!(texts("has:im"), ["has:image "]);
        assert_eq!(texts("is:"), ["is:thread ", "is:dm "]);
        assert_eq!(texts("on:y"), ["on:yesterday ", "on:year "]);
    }
}
