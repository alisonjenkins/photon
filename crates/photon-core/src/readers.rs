//! Who has read up to a message, as its row shows them.

use photon_api::UserId;
use photon_api::readers::ReaderFace;
use photon_api::readers::ReadersRow;
use photon_api::readers::SHOWN_READERS;
use photon_client::Reader;
use photon_text::tr;
use photon_text::trn;

/// How many readers the label names before it counts the rest.
const NAMED: usize = 10;

/// What to call `reader`: their name, or the first part of their id.
fn name(reader: &Reader) -> &str {
    reader
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| {
            let id = reader.user_id.trim_start_matches('@');
            id.split_once(':').map_or(id, |(local, _)| local)
        })
}

/// "Read by Bob", "Read by Bob and Carol", "Read by Bob, Carol and 3 others".
fn label(readers: &[Reader]) -> String {
    let mut said: Vec<String> = readers
        .iter()
        .take(NAMED)
        .map(|reader| name(reader).to_owned())
        .collect();
    match readers.len().saturating_sub(NAMED) {
        0 => {}
        others => said.push(trn!(others, "1 other", "{n} others")),
    }
    let last = said.pop().unwrap_or_default();
    if said.is_empty() {
        tr!("Read by {last}", last = last)
    } else {
        tr!("Read by {names} and {last}", names = said.join(", "), last = last)
    }
}

/// The readers of a row, `None` without any.
#[must_use]
pub fn readers_row(readers: &[Reader]) -> Option<ReadersRow> {
    (!readers.is_empty()).then(|| ReadersRow {
        shown: readers
            .iter()
            .take(SHOWN_READERS)
            .map(|reader| ReaderFace {
                user: UserId::new(reader.user_id.as_str()),
                name: name(reader).into(),
                avatar: reader.avatar.as_ref().map(|media| media.key().into()),
            })
            .collect(),
        more: readers.len().saturating_sub(SHOWN_READERS),
        label: label(readers).into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people(count: usize) -> Vec<Reader> {
        (0..count)
            .map(|index| Reader {
                user_id: format!("@p{index}:example.org"),
                display_name: (index == 0).then(|| "Bob".to_owned()),
                avatar: None,
            })
            .collect()
    }

    #[test]
    fn readers_are_named_and_the_rest_counted() {
        let said = |count| readers_row(&people(count)).map(|row| row.label.to_string());
        assert_eq!(said(0), None);
        assert_eq!(said(1).as_deref(), Some("Read by Bob"));
        assert_eq!(said(2).as_deref(), Some("Read by Bob and p1"));
        let many = said(12).unwrap_or_default();
        assert!(many.ends_with("p8, p9 and 2 others"), "{many}");
    }

    #[test]
    fn a_few_are_drawn_and_the_rest_are_a_number() {
        let row = readers_row(&people(7));
        let drawn = row.map(|row| (row.shown.len(), row.more));
        assert_eq!(drawn, Some((SHOWN_READERS, 2)));
    }
}
