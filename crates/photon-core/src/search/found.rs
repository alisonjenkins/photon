//! A message that matched, as a row: the part of it around the first match, with the words
//! that were looked for lit.

use std::ops::Range;
use std::sync::Arc;

use photon_api::search::HitText;
use photon_client::SearchWords;

/// How many letters of the message a row shows.
const SHOWN: usize = 160;

/// How many of them come before the first match.
const BEFORE: usize = 40;

/// The part of `text` around the first of `asked`, on one line.
#[must_use]
pub fn excerpt(text: &str, asked: &[SearchWords]) -> Arc<[HitText]> {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let lit = matches(&line, asked);
    let first = lit.first().map_or(0, |lit| lit.start);
    let start = start_near(&line, first);
    let end = line
        .get(start..)
        .and_then(|rest| rest.char_indices().nth(SHOWN))
        .map_or(line.len(), |(at, _)| start.saturating_add(at));

    let mut parts = Vec::new();
    let mut push = |range: Range<usize>, matched: bool| {
        if let Some(text) = line.get(range).filter(|text| !text.is_empty()) {
            parts.push(HitText {
                text: Arc::from(text),
                matched,
            });
        }
    };
    let mut at = start;
    for word in lit.into_iter().filter(|word| word.start >= start) {
        if word.start >= end {
            break;
        }
        push(at..word.start, false);
        push(word.start..word.end.min(end), true);
        at = word.end.min(end);
    }
    push(at..end, false);
    if start > 0 {
        parts.insert(0, dots());
    }
    if end < line.len() {
        parts.push(dots());
    }
    parts.into()
}

fn dots() -> HitText {
    HitText {
        text: Arc::from("…"),
        matched: false,
    }
}

/// Where to start so that the letter at `first` shows, at the start of a word.
fn start_near(line: &str, first: usize) -> usize {
    let before = line.get(..first).unwrap_or_default();
    let Some((at, _)) = before.char_indices().rev().nth(BEFORE) else {
        return 0;
    };
    let word = line.get(at..first).and_then(|text| text.find(' '));
    word.map_or(at, |space| at.saturating_add(space).saturating_add(1))
}

/// Where the words of `asked` stand in `line`, in order.
fn matches(line: &str, asked: &[SearchWords]) -> Vec<Range<usize>> {
    let wanted: Vec<(String, bool)> = asked
        .iter()
        .flat_map(|words| {
            let split = split(&words.text);
            let last = split.len().saturating_sub(1);
            split
                .into_iter()
                .enumerate()
                .map(move |(at, range)| (range, at == last && words.unfinished))
                .filter_map(|(range, open)| Some((words.text.get(range)?.to_lowercase(), open)))
                .collect::<Vec<_>>()
        })
        .collect();
    split(line)
        .into_iter()
        .filter(|range| {
            let word = line.get(range.clone()).unwrap_or_default().to_lowercase();
            wanted
                .iter()
                .any(|(want, open)| word == *want || (*open && word.starts_with(want)))
        })
        .collect()
}

/// The words of `text`, split as the index splits them.
fn split(text: &str) -> Vec<Range<usize>> {
    let mut words: Vec<Range<usize>> = Vec::new();
    let mut open = false;
    for (at, letter) in text.char_indices() {
        if !letter.is_alphanumeric() {
            open = false;
            continue;
        }
        let end = at.saturating_add(letter.len_utf8());
        match words.last_mut().filter(|_| open) {
            Some(word) => word.end = end,
            None => words.push(at..end),
        }
        open = true;
    }
    words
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

    /// The excerpt with lit words in brackets.
    fn shown(text: &str, asked: &[SearchWords]) -> String {
        excerpt(text, asked)
            .iter()
            .map(|part| {
                if part.matched {
                    format!("[{}]", part.text)
                } else {
                    part.text.to_string()
                }
            })
            .collect()
    }

    #[test]
    fn whole_words_light_whatever_their_case() {
        assert_eq!(
            shown("Lunch, then a launch", &[words("lunch", false)]),
            "[Lunch], then a launch"
        );
    }

    #[test]
    fn a_word_being_typed_lights_the_words_it_starts() {
        assert_eq!(shown("a big lunch", &[words("lun", true)]), "a big [lunch]");
        assert_eq!(shown("a big lunch", &[words("lun", false)]), "a big lunch");
        assert_eq!(
            shown("a big lunch", &[words("big lun", true)]),
            "a [big] [lunch]"
        );
    }

    #[test]
    fn lines_become_one() {
        assert_eq!(shown("one\n\n two", &[]), "one two");
    }

    #[test]
    fn a_long_message_is_cut_around_the_match() {
        let text = format!("{}needle {}", "hay ".repeat(100), "straw ".repeat(100));
        let shown = shown(&text, &[words("needle", false)]);
        assert!(shown.starts_with("…hay "), "{shown}");
        assert!(shown.contains("hay [needle] straw"), "{shown}");
        assert!(shown.ends_with('…'), "{shown}");
        assert!(shown.chars().count() < SHOWN + 10, "{shown}");
    }

    #[test]
    fn letters_of_several_bytes_are_kept_whole() {
        let text = "é".repeat(300);
        assert_eq!(
            shown(&text, &[]).chars().count(),
            SHOWN + 1,
            "160 letters and the dots"
        );
        assert_eq!(shown("ÉTÉ été", &[words("été", false)]), "[ÉTÉ] [été]");
    }
}
