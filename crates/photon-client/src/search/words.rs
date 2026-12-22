//! What is typed, as a query in the index's own language.
//!
//! The index splits text at everything that is not a letter or a digit and lowercases it, so
//! the words asked for are split the same way. Nothing of what was typed reaches the query
//! except letters and digits, so it cannot mean anything else there.

use super::SearchQuery;
use super::SearchWords;

/// The index leaves out words longer than this many bytes.
const LONGEST_WORD: usize = 39;

/// A letter that sorts after nearly every other, which ends the range of words that start with
/// what was typed. It has to be a letter, or the index would cut it off.
const LAST_LETTER: char = '\u{323AF}';

/// `query` for the index, or `None` when nothing can match it.
pub(super) fn index_query(query: &SearchQuery) -> Option<String> {
    let mut asked = String::new();
    for words in &query.words {
        push_words(&mut asked, words)?;
    }
    let senders: Vec<&str> = query
        .senders
        .iter()
        .map(String::as_str)
        .filter(|sender| !sender.contains(['"', '\\']))
        .collect();
    if senders.is_empty() && !query.senders.is_empty() {
        return None;
    }
    if !senders.is_empty() {
        let any = senders
            .iter()
            .map(|sender| format!("sender:\"{sender}\""))
            .collect::<Vec<_>>()
            .join(" OR ");
        push(&mut asked, &format!("+({any})"));
    }
    if query.from_ms.is_some() || query.until_ms.is_some() {
        let from = query.from_ms.map_or_else(|| Some("*".to_owned()), rfc3339);
        let until = query.until_ms.map_or_else(|| Some("*".to_owned()), rfc3339);
        push(&mut asked, &format!("+date:[{} TO {}}}", from?, until?));
    }
    if asked.is_empty() {
        asked.push('*');
    }
    Some(asked)
}

fn push(asked: &mut String, clause: &str) {
    if !asked.is_empty() {
        asked.push(' ');
    }
    asked.push_str(clause);
}

fn push_words(asked: &mut String, words: &SearchWords) -> Option<()> {
    let lowered = words.text.to_lowercase();
    let split: Vec<&str> = lowered
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    // Punctuation alone is in no message's words, so it asks for nothing.
    let Some(last) = split.last() else {
        return Some(());
    };
    if split.iter().any(|word| word.len() > LONGEST_WORD) {
        return None;
    }
    let clause = match (split.len(), words.unfinished) {
        (1, true) => format!("+body:[{last} TO {last}{LAST_LETTER}]"),
        (_, unfinished) => {
            let mut clause = format!("+body:\"{}\"", split.join(" "));
            if unfinished {
                clause.push('*');
            }
            clause
        }
    };
    push(asked, &clause);
    Some(())
}

/// `unix_ms` as the index reads a date; `None` past the year 9999.
fn rfc3339(unix_ms: u64) -> Option<String> {
    let at = jiff::Timestamp::from_millisecond(i64::try_from(unix_ms).ok()?).ok()?;
    Some(at.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str, unfinished: bool) -> SearchWords {
        SearchWords {
            text: text.to_owned(),
            unfinished,
        }
    }

    fn asked(words: Vec<SearchWords>) -> Option<String> {
        index_query(&SearchQuery {
            words,
            ..SearchQuery::default()
        })
    }

    #[test]
    fn every_word_is_asked_for() {
        assert_eq!(
            asked(vec![words("Lunch", false), words("today", false)]).as_deref(),
            Some("+body:\"lunch\" +body:\"today\"")
        );
    }

    #[test]
    fn the_last_word_may_go_on() {
        assert_eq!(
            asked(vec![words("lun", true)]).as_deref(),
            Some("+body:[lun TO lun\u{323AF}]")
        );
        assert_eq!(
            asked(vec![words("big lun", true)]).as_deref(),
            Some("+body:\"big lun\"*")
        );
    }

    #[test]
    fn what_is_typed_cannot_be_a_query_of_its_own() {
        assert_eq!(
            asked(vec![words("a\" OR sender:\"@x", false)]).as_deref(),
            Some("+body:\"a or sender x\"")
        );
        assert_eq!(asked(vec![words("*:[]", true)]).as_deref(), Some("*"));
    }

    #[test]
    fn a_word_the_index_leaves_out_finds_nothing() {
        assert_eq!(asked(vec![words(&"a".repeat(40), false)]), None);
        assert!(asked(vec![words(&"a".repeat(39), false)]).is_some());
    }

    #[test]
    fn senders_and_dates_are_asked_of_the_index() {
        let query = SearchQuery {
            senders: vec!["@a:x.org".to_owned(), "@b:x.org".to_owned()],
            from_ms: Some(1_768_467_900_000),
            ..SearchQuery::default()
        };
        assert_eq!(
            index_query(&query).as_deref(),
            Some(
                "+(sender:\"@a:x.org\" OR sender:\"@b:x.org\") \
                 +date:[2026-01-15T09:05:00Z TO *}"
            )
        );
    }

    #[test]
    fn a_sender_that_could_break_out_is_nobody() {
        let query = SearchQuery {
            senders: vec!["@a\" OR *".to_owned()],
            ..SearchQuery::default()
        };
        assert_eq!(index_query(&query), None);
    }

    #[test]
    fn what_was_typed_is_not_printed() {
        assert!(!format!("{:?}", words("secret", false)).contains("secret"));
    }
}
