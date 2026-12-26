//! Commands that bots name in their messages, such as `!help` (backlog B70).
//!
//! Matrix has no agreed way for a bot to say what it understands, but nearly all of them list
//! their commands in a notice, the kind of message bots send. So a command is read out of the
//! words of notices: pressing one writes it in the composer, and typing `!` offers those named
//! in the room. Nothing is ever sent for the user.

use std::sync::Arc;
use std::sync::LazyLock;

use photon_api::commands::BotCommand;
use photon_api::commands::CommandSuggestions;
use photon_api::commands::Offer;
use photon_api::formatted::Block;
use photon_api::formatted::FormattedBody;
use photon_api::formatted::RunLink;
use photon_api::formatted::Table;
use photon_api::formatted::TextRun;
use photon_api::links::COMMAND_SCHEME;
use photon_api::links::LinkSpan;
use photon_api::timeline::TimelineRow;
use regex::Regex;

/// The most commands offered at once.
const MOST_OFFERED: usize = 8;

/// `!`, a name, and what stands on both sides of them.
static COMMAND: LazyLock<Regex> = LazyLock::new(|| {
    #[allow(clippy::expect_used, reason = "a fixed pattern, covered by the tests")]
    Regex::new(r#"(?:^|[\s("'`])(![A-Za-z][A-Za-z0-9_-]{0,31})"#)
        .expect("the command pattern compiles")
});

/// Where the commands in `text` are. A room's id, `!abc:example.org`, is not one.
fn places(text: &str) -> impl Iterator<Item = (usize, usize)> {
    COMMAND.captures_iter(text).filter_map(move |found| {
        let command = found.get(1)?;
        let mut after = text.get(command.end()..)?.chars();
        let ends = match after.next() {
            None => true,
            Some(':' | '.') => after.next().is_none_or(|next| !next.is_alphanumeric()),
            Some(next) => !next.is_alphanumeric() && !matches!(next, '_' | '-' | '/' | '='),
        };
        ends.then(|| (command.start(), command.end()))
    })
}

/// The command `code` writes out, up to where it leaves something to fill in: `!rss add` of
/// `!rss add <address>`.
fn whole(code: &str) -> Option<&str> {
    let (start, end) = places(code).next()?;
    if start != 0 {
        return None;
    }
    let mut last = end;
    let mut at = end;
    for word in code.get(end..)?.split_inclusive(char::is_whitespace) {
        at = at.saturating_add(word.len());
        let bare = word.trim_end();
        if !bare.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            break;
        }
        if !bare.is_empty() {
            last = at.saturating_sub(word.len().saturating_sub(bare.len()));
        }
    }
    code.get(..last)
}

fn href(command: &str) -> Arc<str> {
    format!("{COMMAND_SCHEME}{command}").into()
}

/// The command a link made here writes.
#[must_use]
pub fn written_by(href: &str) -> Option<&str> {
    href.strip_prefix(COMMAND_SCHEME)
}

/// `links`, found in `body`, and the commands beside them, in order.
pub fn add_links(body: &str, mut links: Vec<LinkSpan>) -> Vec<LinkSpan> {
    for (start, end) in places(body) {
        let free = links.iter().all(|link| end <= link.start || start >= link.end);
        if let Some(command) = body.get(start..end).filter(|_| free) {
            links.push(LinkSpan {
                start,
                end,
                href: href(command),
                name: None,
            });
        }
    }
    links.sort_by_key(|link| link.start);
    links
}

/// Make the commands in `body` links.
pub fn mark(body: &mut FormattedBody) {
    let mut any = false;
    body.for_each_run(&mut |run| any |= run.link.is_none() && places(&run.text).next().is_some());
    if any {
        body.blocks = blocks(&body.blocks);
    }
}

/// The core nests blocks at most [`FormattedBody::MAX_DEPTH`] deep, which bounds this.
fn blocks(from: &[Block]) -> Arc<[Block]> {
    from.iter()
        .map(|block| match block {
            Block::Paragraph(text) => Block::Paragraph(runs(text)),
            Block::Heading { level, text } => Block::Heading {
                level: *level,
                text: runs(text),
            },
            Block::Quote(quoted) => Block::Quote(blocks(quoted)),
            Block::List { start, items } => Block::List {
                start: *start,
                items: items.iter().map(|item| blocks(item)).collect(),
            },
            Block::Table(table) => Block::Table(Table {
                rows: table
                    .rows
                    .iter()
                    .map(|row| row.iter().map(|cell| runs(cell)).collect())
                    .collect(),
            }),
            Block::Code(_) | Block::Rule => block.clone(),
        })
        .collect()
}

fn runs(from: &[TextRun]) -> Arc<[TextRun]> {
    let mut done = Vec::with_capacity(from.len());
    for run in from {
        if run.link.is_some() || run.emoticon.is_some() {
            done.push(run.clone());
            continue;
        }
        let mut add = |piece: Option<&str>, linked: bool| {
            if let Some(piece) = piece.filter(|piece| !piece.is_empty()) {
                done.push(TextRun {
                    text: piece.into(),
                    link: linked.then(|| RunLink::Address(href(piece))),
                    ..run.clone()
                });
            }
        };
        if let Some(command) = run.style.code.then(|| whole(&run.text)).flatten() {
            add(Some(command), true);
            add(run.text.get(command.len()..), false);
            continue;
        }
        let mut at = 0;
        for (start, end) in places(&run.text) {
            add(run.text.get(at..start), false);
            add(run.text.get(start..end), true);
            at = end;
        }
        add(run.text.get(at..), false);
    }
    done.into()
}

/// The commands `rows` name that start with what is typed up to `caret` of `text`, those of the
/// newest messages first. `None` once one is written out, so that Enter sends it.
pub fn suggest<'a>(
    text: &str,
    caret: usize,
    rows: impl DoubleEndedIterator<Item = &'a TimelineRow>,
) -> Option<CommandSuggestions> {
    let typed = text.get(..caret).filter(|typed| typed.starts_with('!'))?;
    if text.contains('\n') {
        return None;
    }
    let mut found: Vec<BotCommand> = Vec::new();
    for row in rows.rev() {
        let mut offer = |href: &str| {
            let Some(command) = written_by(href) else {
                return;
            };
            if starts(command, typed) && !found.iter().any(|one| *one.text == *command) {
                found.push(BotCommand {
                    text: command.into(),
                    about: format!("Named by {}", row.sender).into(),
                });
            }
        };
        match &row.formatted {
            Some(body) => body.for_each_run(&mut |run| {
                if let Some(RunLink::Address(href)) = &run.link
                    && run.spoiler.is_none()
                {
                    offer(href);
                }
            }),
            None => row.links.iter().for_each(|link| offer(&link.href)),
        }
    }
    if found.iter().any(|one| one.text.eq_ignore_ascii_case(typed.trim_end())) {
        return None;
    }
    found.truncate(MOST_OFFERED);
    // What follows the caret stays, but for the rest of its word.
    let word = text.get(caret..)?.find(char::is_whitespace);
    let end = word.map_or(text.len(), |word| caret.saturating_add(word));
    let spaced = text.get(end..).is_some_and(|rest| rest.starts_with(' '));
    (!found.is_empty()).then(|| CommandSuggestions {
        end: end.saturating_add(usize::from(spaced)),
        results: found.into_iter().map(Offer::Bot).collect(),
    })
}

fn starts(command: &str, typed: &str) -> bool {
    command
        .get(..typed.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(typed))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn found(text: &str) -> Vec<&str> {
        places(text)
            .filter_map(|(start, end)| text.get(start..end))
            .collect()
    }

    #[test]
    fn a_command_stands_on_its_own_and_is_no_room_or_exclamation() {
        assert_eq!(
            found("!help: shows this. Try !rss, (!roll-dice) or \"!Ping\"."),
            ["!help", "!rss", "!roll-dice", "!Ping"]
        );
        for text in [
            "wow!yes",
            "!abc:example.org",
            "! no",
            "!!twice",
            "!5",
            "stop!",
            "a != b",
            "!important.css",
            "!a/b",
            "!über",
        ] {
            assert!(found(text).is_empty(), "{text}");
        }
        assert!(found(&format!("!{}", "a".repeat(40))).is_empty());
    }

    #[test]
    fn code_gives_the_whole_command_up_to_what_is_to_be_filled_in() {
        for (code, command) in [
            ("!help", Some("!help")),
            ("!rss add <address>", Some("!rss add")),
            ("!rss add  now ", Some("!rss add  now")),
            ("!remind [when] me", Some("!remind")),
            ("say !help", None),
            ("ls -l", None),
        ] {
            assert_eq!(whole(code), command, "{code}");
        }
    }

    #[test]
    fn a_command_inside_an_address_stays_part_of_it() {
        let body = "see https://a.org/#!x and !help";
        let links = add_links(body, crate::links::link_spans(body));
        let hrefs: Vec<&str> = links.iter().map(|link| &*link.href).collect();
        assert_eq!(hrefs, ["https://a.org/#!x", "command:!help"]);
    }

    #[test]
    fn formatted_commands_are_links_and_the_words_around_them_stay() {
        let html = "<ul><li><code>!rss add &lt;url&gt;</code> or !list</li></ul>\
                    <p><a href=\"https://a.org\">!help</a></p><pre><code>!no</code></pre>";
        let mut body = crate::formatted::parse(html, false, "").expect("formatted");
        mark(&mut body);
        let mut read = Vec::new();
        body.for_each_run(&mut |run| {
            let href = match &run.link {
                Some(RunLink::Address(href)) => href.to_string(),
                _ => String::new(),
            };
            read.push((run.text.to_string(), href));
        });
        let run = |text: &str, href: &str| (text.to_owned(), href.to_owned());
        assert_eq!(
            read,
            [
                run("!rss add", "command:!rss add"),
                run(" <url>", ""),
                run(" or ", ""),
                run("!list", "command:!list"),
                run("!help", "https://a.org"),
            ]
        );
    }
}
