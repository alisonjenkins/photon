//! What a line of search text asks for: plain words, and filters such as `from:bob`,
//! `in:#general`, `has:link`, `before:2026-03-01` or `is:thread`, as in Slack and Discord.
//!
//! Reading never fails: a filter still being typed is left out until it has a value, and one
//! whose value means nothing is reported next to the results of the rest.

use std::ops::Range;

use jiff::tz::TimeZone;
use photon_client::Holds;
use photon_client::SearchWords;

/// The filters, with what each takes, in the order they are offered.
pub const FILTERS: [(Filter, &str); 11] = [
    (Filter::From, "a person"),
    (Filter::In, "a room"),
    (Filter::Has, "link, file, image, video or audio"),
    (Filter::Mentions, "a person"),
    (Filter::Reactions, "whose messages they are to"),
    (Filter::Replies, "whose messages they answer"),
    (Filter::Before, "a date"),
    (Filter::After, "a date"),
    (Filter::On, "a date"),
    (Filter::During, "a month or year"),
    (Filter::Is, "thread or dm"),
];

/// What `has:` takes.
pub const KINDS: [(&str, Holds); 5] = [
    ("link", Holds::Link),
    ("file", Holds::File),
    ("image", Holds::Image),
    ("video", Holds::Video),
    ("audio", Holds::Audio),
];

/// The days that have a name of their own.
pub const NAMED_DATES: [&str; 5] = ["today", "yesterday", "week", "month", "year"];

/// A filter's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    From,
    In,
    Has,
    Mentions,
    /// Reactions to someone's messages, instead of messages.
    Reactions,
    /// Answers to someone's messages.
    Replies,
    Before,
    After,
    On,
    During,
    Is,
}

impl Filter {
    /// The filter as it is typed, colon and all.
    #[must_use]
    pub const fn typed(self) -> &'static str {
        match self {
            Self::From => "from:",
            Self::In => "in:",
            Self::Has => "has:",
            Self::Mentions => "mentions:",
            Self::Reactions => "reactions:",
            Self::Replies => "replies:",
            Self::Before => "before:",
            Self::After => "after:",
            Self::On => "on:",
            Self::During => "during:",
            Self::Is => "is:",
        }
    }

    /// The filter `token` starts with, and its value.
    #[must_use]
    pub fn of(token: &str) -> Option<(Self, &str)> {
        let (name, value) = token.split_once(':')?;
        FILTERS
            .iter()
            .map(|(filter, _)| *filter)
            .find(|filter| filter.typed().trim_end_matches(':').eq_ignore_ascii_case(name))
            .map(|filter| (filter, value))
    }
}

/// One line of search text, read. People and rooms are still the names typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    pub words: Vec<SearchWords>,
    pub from: Vec<String>,
    pub rooms: Vec<String>,
    pub mentions: Vec<String>,
    pub reacted_to: Vec<String>,
    pub replied_to: Vec<String>,
    pub has: Vec<Holds>,
    pub in_thread: bool,
    pub direct: bool,
    /// Sent in this time, in milliseconds since the Unix epoch.
    pub from_ms: Option<u64>,
    pub until_ms: Option<u64>,
    /// Filters whose value means nothing, as typed.
    pub unclear: Vec<String>,
}

impl Asked {
    /// Read `text`, typed at `now_ms` by someone in `zone`.
    #[must_use]
    pub fn read(text: &str, now_ms: u64, zone: &TimeZone) -> Self {
        let mut asked = Self::default();
        let tokens = tokens(text);
        let last = tokens.len().saturating_sub(1);
        for (at, token) in tokens.iter().enumerate() {
            let typing = at == last && token.span.end == text.len() && !token.closed;
            match Filter::of(&token.text) {
                Some((_, "")) => {}
                Some((filter, value)) => {
                    if asked.take(filter, value, now_ms, zone).is_none() {
                        asked.unclear.push(token.text.clone());
                    }
                }
                None => asked.words.push(SearchWords {
                    text: token.text.clone(),
                    unfinished: typing,
                }),
            }
        }
        asked
            .words
            .retain(|words| words.text.contains(char::is_alphanumeric));
        asked
    }

    /// Nothing is asked for.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self
            == Self {
                unclear: self.unclear.clone(),
                ..Self::default()
            }
    }

    fn take(
        &mut self,
        filter: Filter,
        value: &str,
        now_ms: u64,
        zone: &TimeZone,
    ) -> Option<()> {
        match filter {
            Filter::From => self.from.push(value.to_owned()),
            Filter::In => self.rooms.push(value.to_owned()),
            Filter::Mentions => self.mentions.push(value.to_owned()),
            Filter::Reactions => self.reacted_to.push(value.to_owned()),
            Filter::Replies => self.replied_to.push(value.to_owned()),
            Filter::Has => self.has.push(kind(value)?),
            Filter::Is => match value.to_ascii_lowercase().as_str() {
                "thread" => self.in_thread = true,
                "dm" => self.direct = true,
                _ => return None,
            },
            Filter::Before => self.until(date(value, now_ms, zone)?.start),
            Filter::After => self.since(date(value, now_ms, zone)?.end),
            Filter::On | Filter::During => {
                let time = date(value, now_ms, zone)?;
                self.since(time.start);
                self.until(time.end);
            }
        }
        Some(())
    }

    fn since(&mut self, at: u64) {
        self.from_ms = Some(self.from_ms.map_or(at, |now| now.max(at)));
    }

    fn until(&mut self, at: u64) {
        self.until_ms = Some(self.until_ms.map_or(at, |now| now.min(at)));
    }
}

/// `images` and `image` are the same thing, as is Slack's `pic`.
fn kind(value: &str) -> Option<Holds> {
    let value = value.to_ascii_lowercase();
    let one = value.strip_suffix('s').unwrap_or(&value);
    let one = match one {
        "pic" | "picture" | "photo" => "image",
        "attachment" => "file",
        "sound" => "audio",
        "url" => "link",
        one => one,
    };
    KINDS
        .iter()
        .find(|(name, _)| *name == one)
        .map(|(_, kind)| *kind)
}

/// The time `value` means: a day, a month or a year. Days are those of `zone`, as the timeline
/// shows them.
fn date(value: &str, now_ms: u64, zone: &TimeZone) -> Option<Range<u64>> {
    use jiff::ToSpan as _;

    let today = jiff::Timestamp::from_millisecond(i64::try_from(now_ms).ok()?)
        .ok()?
        .to_zoned_datetime(zone.clone())
        .date();
    let day = |at: jiff::civil::Date| Some((at, at.tomorrow().ok()?));
    let (start, end) = match value.to_ascii_lowercase().as_str() {
        "today" => day(today)?,
        "yesterday" => day(today.yesterday().ok()?)?,
        "week" => (today.checked_sub(6.days()).ok()?, today.tomorrow().ok()?),
        "month" => {
            let first = today.first_of_month();
            (first, first.checked_add(1.month()).ok()?)
        }
        "year" => {
            let first = today.first_of_year();
            (first, first.checked_add(1.year()).ok()?)
        }
        other => written(other)?,
    };
    Some(unix_ms(start, zone)?..unix_ms(end, zone)?)
}

/// `2026`, `2026-03` or `2026-03-01`.
fn written(value: &str) -> Option<(jiff::civil::Date, jiff::civil::Date)> {
    use jiff::ToSpan as _;

    let mut parts = value.split('-');
    let year = parts.next().filter(|year| year.len() == 4)?.parse().ok()?;
    let month = parts.next().map(str::parse).transpose().ok()?;
    let day = parts.next().map(str::parse).transpose().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let start = jiff::civil::Date::new(year, month.unwrap_or(1), day.unwrap_or(1)).ok()?;
    let long = match (month, day) {
        (None, _) => 1.year(),
        (Some(_), None) => 1.month(),
        (Some(_), Some(_)) => 1.day(),
    };
    Some((start, start.checked_add(long).ok()?))
}

fn unix_ms(date: jiff::civil::Date, zone: &TimeZone) -> Option<u64> {
    let start = date.to_zoned_datetime(zone.clone()).ok()?;
    u64::try_from(start.timestamp().as_millisecond()).ok()
}

/// One word, quoted phrase or filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// Without its quotes.
    pub text: String,
    /// Where it stands in the line, quotes included.
    pub span: Range<usize>,
    /// It ends with a closing quote, so nothing more is being typed in it.
    closed: bool,
}

/// `line` split at its spaces, except those between quotes.
#[must_use]
pub fn tokens(line: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut open: Option<Token> = None;
    let mut quoted = false;
    for (at, letter) in line.char_indices() {
        if letter.is_whitespace() && !quoted {
            tokens.extend(open.take());
            continue;
        }
        let end = at.saturating_add(letter.len_utf8());
        let token = open.get_or_insert_with(|| Token {
            text: String::new(),
            span: at..end,
            closed: false,
        });
        token.span.end = end;
        if letter == '"' {
            quoted = !quoted;
            token.closed = !quoted;
        } else {
            token.text.push(letter);
            token.closed = false;
        }
    }
    tokens.extend(open);
    tokens
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    /// 2026-03-15 12:00 UTC.
    const NOW: u64 = 1_773_576_000_000;
    const DAY: u64 = 86_400_000;
    /// 2026-03-15 00:00 UTC.
    const TODAY: u64 = 1_773_532_800_000;

    fn read(text: &str) -> Asked {
        Asked::read(text, NOW, &TimeZone::UTC)
    }

    fn words(asked: &Asked) -> Vec<(&str, bool)> {
        asked
            .words
            .iter()
            .map(|words| (words.text.as_str(), words.unfinished))
            .collect()
    }

    #[test]
    fn only_the_word_being_typed_is_unfinished() {
        assert_eq!(words(&read("big lun")), [("big", false), ("lun", true)]);
        assert_eq!(words(&read("big lunch ")), [("big", false), ("lunch", false)]);
    }

    #[test]
    fn quotes_keep_words_together() {
        assert_eq!(
            words(&read("\"big lunch\" today ")),
            [("big lunch", false), ("today", false)]
        );
        assert_eq!(words(&read("\"big lunch\"")), [("big lunch", false)]);
        assert_eq!(words(&read("\"big lun")), [("big lun", true)]);
    }

    #[test]
    fn filters_are_read_apart_from_words() {
        let asked = read("lunch from:bob FROM:\"Ann Lee\" in:#food has:images is:thread is:dm ");
        assert_eq!(words(&asked), [("lunch", false)]);
        assert_eq!(asked.from, ["bob", "Ann Lee"]);
        assert_eq!(asked.rooms, ["#food"]);
        assert_eq!(asked.has, [Holds::Image]);
        assert!(asked.in_thread && asked.direct);
        assert!(asked.unclear.is_empty());
    }

    #[test]
    fn a_colon_alone_makes_no_filter() {
        let asked = read("https://example.org note:this ");
        assert_eq!(
            words(&asked),
            [("https://example.org", false), ("note:this", false)]
        );
    }

    #[test]
    fn a_filter_without_a_value_yet_asks_nothing() {
        assert!(read("from:").is_empty());
        assert!(read("from:").unclear.is_empty());
        assert!(read("  ").is_empty());
        assert!(read("?!").is_empty());
    }

    #[test]
    fn a_value_that_means_nothing_is_reported() {
        let asked = read("has:banana before:soon is:odd lunch");
        assert_eq!(asked.unclear, ["has:banana", "before:soon", "is:odd"]);
        assert_eq!(words(&asked), [("lunch", true)]);
    }

    fn time(text: &str) -> (Option<u64>, Option<u64>) {
        let asked = read(text);
        assert!(asked.unclear.is_empty(), "{text} is unclear");
        (asked.from_ms, asked.until_ms)
    }

    #[test]
    fn dates_leave_out_the_day_named_except_on_it() {
        assert_eq!(time("before:2026-03-15"), (None, Some(TODAY)));
        assert_eq!(time("after:2026-03-14"), (Some(TODAY), None));
        assert_eq!(time("on:2026-03-15"), (Some(TODAY), Some(TODAY + DAY)));
        assert_eq!(time("on:today"), time("on:2026-03-15"));
        assert_eq!(time("on:yesterday"), (Some(TODAY - DAY), Some(TODAY)));
        assert_eq!(time("during:week"), (Some(TODAY - 6 * DAY), Some(TODAY + DAY)));
    }

    #[test]
    fn a_day_is_one_where_the_reader_is() {
        let kolkata = TimeZone::get("Asia/Kolkata").unwrap_or_else(|_| panic!("no zones"));
        let asked = Asked::read("on:today", NOW, &kolkata);
        let midnight = TODAY - 330 * 60_000;
        assert_eq!(
            (asked.from_ms, asked.until_ms),
            (Some(midnight), Some(midnight + DAY))
        );
    }

    #[test]
    fn a_month_and_a_year_are_whole() {
        let march = (Some(TODAY - 14 * DAY), Some(TODAY + 17 * DAY));
        assert_eq!(time("during:2026-03"), march);
        assert_eq!(time("during:month"), march);
        assert_eq!(time("during:2026"), time("during:year"));
        assert_eq!(time("during:2026").0, Some(TODAY - 73 * DAY));
    }

    #[test]
    fn two_dates_narrow_each_other() {
        assert_eq!(
            time("after:2026-03-01 after:2026-03-14 before:2026-04-01 before:today"),
            (Some(TODAY), Some(TODAY))
        );
    }

    #[test]
    fn dates_that_do_not_exist_are_unclear() {
        for date in ["2026-02-30", "26-01-01", "2026-1-1-1", "1960", "9999-12-31"] {
            assert_eq!(read(&format!("on:{date}")).unclear.len(), 1, "{date}");
        }
    }
}
