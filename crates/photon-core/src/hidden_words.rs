//! Which messages are hidden for a word in them.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use photon_api::EventId;
use photon_api::formatted::Block;
use photon_api::formatted::TextRun;
use photon_api::hidden_words::COVER;
use photon_api::hidden_words::COVERED_QUOTE;
use photon_api::timeline::Attachment;
use photon_api::timeline::RowKind;
use photon_api::timeline::TimelineRow;
use photon_client::TimelineItem;
use photon_text::tr;
use serde::Deserialize;
use serde::Serialize;

use crate::hidden_emoji;
use crate::settings::Setting;

/// The words, as the settings keep them.
#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HiddenWords {
    pub words: Vec<String>,
}

// What someone does not want to read stays out of logs.
impl fmt::Debug for HiddenWords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HiddenWords")
            .field("words", &self.words.len())
            .finish()
    }
}

impl Setting for HiddenWords {
    const KEY: &'static str = "hidden_words";
}

impl HiddenWords {
    /// The words in `text`, which has commas between them; each once.
    pub fn read(text: &str) -> Self {
        let mut words: Vec<String> = Vec::new();
        for word in text.split(',').map(str::trim) {
            let new = !words.iter().any(|kept| lower(kept) == lower(word));
            if !word.is_empty() && new {
                words.push(word.to_owned());
            }
        }
        Self { words }
    }

    /// Whether `text` has one of the words.
    pub fn are_in(&self, text: &str) -> bool {
        let text = lower(text);
        self.words.iter().any(|word| has_word(&text, &lower(word)))
    }
}

/// The covers over the rows of one list.
#[derive(Debug, Default, Clone)]
pub struct Covers {
    words: HiddenWords,
    /// The custom emoji and stickers that show their name.
    emoji: hidden_emoji::Covers,
    /// The messages the user asked to see.
    shown: HashSet<EventId>,
}

impl Covers {
    /// Hide `words` from now on, and say whether that is a change.
    pub fn hide(&mut self, words: &HiddenWords) -> bool {
        let changed = self.words != *words;
        if changed {
            self.words = words.clone();
        }
        changed
    }

    /// Show the names of the emoji and stickers `emoji` says from now on, and say whether that is
    /// a change.
    pub fn cover_emoji(&mut self, emoji: &hidden_emoji::Covers) -> bool {
        let changed = self.emoji != *emoji;
        if changed {
            self.emoji = emoji.clone();
        }
        changed
    }

    /// Show the message `event`, and say whether that is a change.
    pub fn uncover(&mut self, event: &EventId) -> bool {
        self.shown.insert(event.clone())
    }

    /// Where `row` has one of the words.
    pub fn words_in(&self, row: &TimelineRow) -> Words {
        if self.words.words.is_empty() || row.kind != RowKind::Message {
            return Words::default();
        }
        let words: Vec<String> = self.words.words.iter().map(|word| lower(word)).collect();
        let hides = |text: &str| {
            let text = lower(text);
            words.iter().any(|word| has_word(&text, word))
        };
        // The name before it is not part of what they wrote.
        let quote = row.quote.as_deref();
        let quote = quote.map(|quote| quote.split_once(": ").map_or(quote, |(_, said)| said));
        Words {
            quoted: quote.is_some_and(hides),
            // Only what others wrote can be reported, and only that is hidden.
            said: row.acts.report && said(row).iter().any(|text| hides(text)),
        }
    }

    /// Cover those of `rows` that someone else wrote with one of the words in it, and quotes of
    /// such messages. `worded` says which have words, by index, and `items` are what the rows
    /// were built from.
    pub fn cover(
        &self,
        rows: &mut [TimelineRow],
        worded: &[(usize, Words)],
        items: &[TimelineItem],
    ) {
        self.emoji.cover(rows, items);
        let own: HashSet<EventId> = if worded.iter().any(|(_, words)| words.quoted) {
            rows.iter()
                .filter(|row| !row.acts.report)
                .filter_map(|row| row.event_id.clone())
                .collect()
        } else {
            HashSet::new()
        };
        for (at, words) in worded {
            let Some(row) = rows.get_mut(*at) else {
                continue;
            };
            if row.event_id.as_ref().is_some_and(|event| self.shown.contains(event)) {
                continue;
            }
            let seen = |event: &EventId| own.contains(event) || self.shown.contains(event);
            if words.quoted && !row.quoted.as_ref().is_some_and(seen) {
                row.quote = Some(tr(COVERED_QUOTE).into());
                row.acts.uncover = true;
            }
            if words.said {
                row.body = tr(COVER).into();
                row.mentions = Arc::default();
                row.links = Arc::default();
                row.formatted = None;
                row.attachment = None;
                row.poll = None;
                row.planned_call = None;
                row.acts.uncover = true;
            }
        }
    }
}

/// Where a message has one of the hidden words.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Words {
    /// In the message it quotes.
    quoted: bool,
    /// In what someone else wrote.
    said: bool,
}

impl Words {
    pub const fn any(self) -> bool {
        self.quoted || self.said
    }
}

/// What the sender wrote in `row`, as it is drawn. The body of a file also says what it is, in
/// Photon's words.
fn said(row: &TimelineRow) -> Vec<Cow<'_, str>> {
    let mut said: Vec<Cow<'_, str>> = Vec::new();
    match &row.attachment {
        None => said.push((&*row.body).into()),
        Some(Attachment::Voice { .. }) => {}
        Some(Attachment::Image { name, .. } | Attachment::Sticker { name, .. }) => {
            said.push((&**name).into());
        }
        Some(
            Attachment::Video { name, caption, .. }
            | Attachment::Audio { name, caption, .. }
            | Attachment::File { name, caption, .. },
        ) => {
            said.push((&**name).into());
            said.extend(caption.as_deref().map(Cow::from));
        }
    }
    if let Some(formatted) = &row.formatted {
        said_in(&formatted.blocks, &mut said);
    }
    if let Some(poll) = &row.poll {
        said.push((&*poll.question).into());
        said.extend(poll.answers.iter().map(|answer| Cow::from(&*answer.text)));
    }
    said.extend(row.planned_call.as_ref().map(|call| Cow::from(&*call.title)));
    said
}

/// Adds the text of `blocks` to `said`, each paragraph in one piece: a word may be formatted in
/// part.
fn said_in<'a>(blocks: &'a [Block], said: &mut Vec<Cow<'a, str>>) {
    for block in blocks {
        match block {
            Block::Paragraph(text) | Block::Heading { text, .. } => said_in_runs(text, said),
            Block::Table(table) => {
                let cells = table.rows.iter().flat_map(|row| row.iter());
                cells.for_each(|cell| said_in_runs(cell, said));
            }
            Block::Code(code) => said.push((&*code.code).into()),
            Block::Quote(blocks) => said_in(blocks, said),
            Block::List { items, .. } => items.iter().for_each(|item| said_in(item, said)),
            Block::Rule => {}
        }
    }
}

fn said_in_runs<'a>(runs: &'a [TextRun], said: &mut Vec<Cow<'a, str>>) {
    said.push(runs.iter().map(|run| &*run.text).collect::<String>().into());
    let reasons = runs.iter().filter_map(|run| run.spoiler.as_ref()?.reason.as_deref());
    said.extend(reasons.map(Cow::from));
}

fn lower(text: &str) -> String {
    text.to_lowercase()
}

/// Whether `text` has `word` in it as a word of its own. Scripts written without spaces have no
/// such words to tell apart, so there any place counts.
fn has_word(text: &str, word: &str) -> bool {
    let joined = |inside: Option<char>, outside: Option<char>| {
        let part = |letter: Option<char>| letter.is_some_and(|it| it.is_alphanumeric() && !is_unspaced(it));
        part(inside) && part(outside)
    };
    text.match_indices(word).any(|(at, found)| {
        let before = text.get(..at).and_then(|text| text.chars().next_back());
        let end = at.saturating_add(found.len());
        let after = text.get(end..).and_then(|text| text.chars().next());
        !joined(word.chars().next(), before) && !joined(word.chars().next_back(), after)
    })
}

/// Whether `letter` is of a script written without spaces: Thai, Lao, Burmese, Khmer, Chinese and
/// Japanese.
const fn is_unspaced(letter: char) -> bool {
    matches!(
        letter,
        '\u{e00}'..='\u{eff}'
            | '\u{1000}'..='\u{109f}'
            | '\u{1780}'..='\u{17ff}'
            | '\u{3040}'..='\u{30ff}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{20000}'..='\u{3ffff}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_found_whole_and_in_any_case() {
        let cases = [
            ("the FINALE was good", "finale", true),
            ("finale!", "Finale", true),
            ("the finales", "finale", false),
            ("semifinale", "finale", false),
            ("semifinale, then the finale", "finale", true),
            ("who won the red wedding?", "red wedding", true),
            ("#spoiler ahead", "#spoiler", true),
            ("\u{c9}COLE", "\u{e9}cole", true),
            ("今日は試合だ", "試合", true),
            ("", "finale", false),
        ];
        for (text, word, expected) in cases {
            assert_eq!(has_word(&lower(text), &lower(word)), expected, "{text} {word}");
        }
    }

    #[test]
    fn typed_words_are_told_apart_and_kept_once() {
        let words = HiddenWords::read(" spider , ,Red wedding,SPIDER,");
        assert_eq!(words.words, ["spider", "Red wedding"]);
        assert!(!format!("{words:?}").contains("spider"));
        assert_eq!(HiddenWords::read(" , "), HiddenWords::default());
    }
}
