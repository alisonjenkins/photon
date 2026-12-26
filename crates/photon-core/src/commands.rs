//! Commands typed in the composer (spec 021 M15).

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::commands::Command;
use photon_api::commands::CommandAct;
use photon_api::commands::CommandRead;
use photon_api::commands::CommandSuggestions;
use photon_api::commands::Offer;
use photon_api::drafts::MentionSpan;
use photon_api::drafts::MentionTarget;
use photon_api::games::store_link;
use photon_api::moderation::ModerationStep;
use photon_api::timeline::MessageStyle;
use photon_api::timeline::OutgoingMessage;
use photon_platform::games::Game;

use crate::timeline::parse_user_id;

const SHRUG: &str = "\u{af}\\_(\u{30c4})_/\u{af}";

/// The word after the `/` that starts `body`, and where what follows it starts. `None` for text
/// that only looks like a command, such as `/usr/bin` or `// a comment`.
fn split(body: &str) -> Option<(&str, usize)> {
    let rest = body.strip_prefix('/')?;
    let word = rest.split(char::is_whitespace).next()?;
    if word.is_empty() || !word.chars().all(char::is_alphabetic) {
        return None;
    }
    let after = rest.get(word.len()..)?;
    let gap = after.len().saturating_sub(after.trim_start().len());
    Some((word, word.len().saturating_add(gap).saturating_add(1)))
}

fn named(word: &str) -> Option<Command> {
    Command::ALL.into_iter().find(|command| {
        command
            .names()
            .iter()
            .any(|name| name.eq_ignore_ascii_case(word))
    })
}

const fn needs_moderator(command: Command) -> bool {
    matches!(command, Command::Ban | Command::Remove | Command::Unban)
}

/// What to do with `message`, the draft of `room`, instead of sending it. `moderates` says the
/// account may remove and ban people there.
pub fn read(message: &OutgoingMessage, room: &RoomId, moderates: bool) -> Option<CommandRead> {
    let (word, at) = split(&message.body)?;
    let Some(command) = named(word) else {
        return Some(CommandRead::Unknown(format!("/{word}")));
    };
    let rest = message.body.get(at..).unwrap_or_default();
    if needs_moderator(command) && !moderates {
        return Some(CommandRead::NotAllowed(command));
    }
    let someone = || person(rest, at, &message.mentions);
    let act = match command {
        Command::Shrug => return None,
        Command::Me | Command::Plain | Command::Silent => {
            return rest.is_empty().then_some(CommandRead::Incomplete(command));
        }
        Command::Leave => Some(CommandAct::Leave(room.clone())),
        Command::Join => (!rest.is_empty()).then(|| CommandAct::Join(rest.to_owned())),
        Command::Invite => someone().map(CommandAct::Invite),
        Command::Play => Some(CommandAct::Play(rest.to_owned())),
        Command::Ban => someone().map(|user| CommandAct::Moderate(ModerationStep::Ban, user)),
        Command::Remove => someone().map(|user| CommandAct::Moderate(ModerationStep::Remove, user)),
        Command::Unban => someone().map(|user| CommandAct::Moderate(ModerationStep::Unban, user)),
    };
    Some(act.map_or(CommandRead::Incomplete(command), CommandRead::Act))
}

/// The message that asks people to join `game`, with `words` of the user's own.
pub fn invitation(game: &Game, words: &str) -> String {
    let ask = format!("Come and play {} with me!", game.name);
    [ask.as_str(), words.trim(), &store_link(game.app)]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The one person `rest`, which starts at byte `at`, names: by a mention or by their whole id.
/// More text after them is not understood, so it is not ignored either.
fn person(rest: &str, at: usize, mentions: &[MentionSpan]) -> Option<UserId> {
    let end = at.saturating_add(rest.len());
    let mentioned = mentions
        .iter()
        .find(|span| span.start == at && span.end == end)
        .and_then(|span| match &span.target {
            MentionTarget::User(user) => Some(user.clone()),
            MentionTarget::Room
            | MentionTarget::Group(_)
            | MentionTarget::OtherRoom(_)
            | MentionTarget::Emoji(_) => None,
        });
    mentioned.or_else(|| {
        (!rest.contains(char::is_whitespace))
            .then(|| parse_user_id(rest))
            .flatten()
    })
}

/// `message` as its `/me`, `/plain`, `/shrug` or `/silent` says to send it. `//me` sends `/me` itself.
pub fn written(mut message: OutgoingMessage) -> OutgoingMessage {
    if let Some(escaped) = message.body.strip_prefix('/')
        && split(escaped).is_some_and(|(word, _)| named(word).is_some())
    {
        cut(&mut message, 1);
        return message;
    }
    let Some((command, at)) =
        split(&message.body).and_then(|(word, at)| Some((named(word)?, at)))
    else {
        return message;
    };
    match command {
        Command::Me => message.style = MessageStyle::Action,
        // Markdown would take the backslash out of the shrug.
        Command::Plain | Command::Shrug => message.style = MessageStyle::Plain,
        Command::Silent => message.style = MessageStyle::Silent,
        _ => return message,
    }
    cut(&mut message, at);
    if command == Command::Shrug {
        if !message.body.is_empty() {
            message.body.push(' ');
        }
        message.body.push_str(SHRUG);
    }
    message
}

/// Take the first `len` bytes off the body, and move the mentions with it.
fn cut(message: &mut OutgoingMessage, len: usize) {
    message.body = message.body.get(len..).unwrap_or_default().to_owned();
    message.mentions.retain(|span| span.start >= len);
    for span in &mut message.mentions {
        span.start = span.start.saturating_sub(len);
        span.end = span.end.saturating_sub(len);
    }
}

/// The commands that start with the word of `text` the caret is in, if that word is a command's.
pub fn suggest(text: &str, caret: usize, moderates: bool) -> Option<CommandSuggestions> {
    let typed = text.get(..caret)?.strip_prefix('/')?;
    if !typed.chars().all(char::is_alphabetic) {
        return None;
    }
    let typed = typed.to_lowercase();
    let results: Vec<Offer> = Command::ALL
        .into_iter()
        .filter(|command| moderates || !needs_moderator(*command))
        .filter(|command| command.names().iter().any(|name| name.starts_with(&typed)))
        .map(Offer::Photon)
        .collect();
    let word = text.find(char::is_whitespace).unwrap_or(text.len());
    // A pick brings its own space.
    let spaced = text.get(word..).is_some_and(|rest| rest.starts_with(' '));
    (!results.is_empty()).then_some(CommandSuggestions {
        end: word.saturating_add(usize::from(spaced)),
        results,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn room() -> RoomId {
        RoomId::new("!room:example.org")
    }

    fn read_text(text: &str) -> Option<CommandRead> {
        read(&OutgoingMessage::text(text), &room(), true)
    }

    #[test]
    fn an_invitation_names_the_game_and_links_to_it() {
        let game = Game {
            name: "Celeste".to_owned(),
            app: 504_230,
        };
        assert_eq!(
            invitation(&game, ""),
            "Come and play Celeste with me! https://store.steampowered.com/app/504230"
        );
        assert_eq!(
            invitation(&game, "At nine."),
            "Come and play Celeste with me! At nine. https://store.steampowered.com/app/504230"
        );
    }

    fn bob() -> UserId {
        UserId::new("@bob:example.org")
    }

    #[test]
    fn text_that_only_looks_like_a_command_is_a_message() {
        for text in ["hello", "/", "/ me", "/usr/bin", "//me", "// note", "/1", "a /leave"] {
            assert_eq!(read_text(text), None, "{text}");
        }
        assert_eq!(
            read_text("/dance now"),
            Some(CommandRead::Unknown("/dance".to_owned()))
        );
    }

    #[test]
    fn commands_say_what_to_do_or_what_is_missing() {
        let act = |act| Some(CommandRead::Act(act));
        assert_eq!(read_text("/leave"), act(CommandAct::Leave(room())));
        assert_eq!(read_text("/play"), act(CommandAct::Play(String::new())));
        assert_eq!(
            read_text("/play at *nine*"),
            act(CommandAct::Play("at *nine*".to_owned()))
        );
        assert_eq!(read_text("/PART"), act(CommandAct::Leave(room())));
        assert_eq!(
            read_text("/join  #a:b.c"),
            act(CommandAct::Join("#a:b.c".to_owned()))
        );
        assert_eq!(
            read_text("/invite @bob:example.org"),
            act(CommandAct::Invite(bob()))
        );
        for (text, step) in [
            ("/kick @bob:example.org", ModerationStep::Remove),
            ("/ban @bob:example.org", ModerationStep::Ban),
            ("/unban @bob:example.org", ModerationStep::Unban),
        ] {
            assert_eq!(read_text(text), act(CommandAct::Moderate(step, bob())));
        }
        for (text, command) in [
            ("/join", Command::Join),
            ("/ban", Command::Ban),
            ("/ban bob", Command::Ban),
            ("/ban @bob:example.org @al:example.org", Command::Ban),
            ("/me ", Command::Me),
            ("/silent", Command::Silent),
        ] {
            assert_eq!(
                read_text(text),
                Some(CommandRead::Incomplete(command)),
                "{text}"
            );
        }
        assert_eq!(read_text("/me waves"), None);
    }

    #[test]
    fn someone_mentioned_is_who_a_command_is_about() {
        let mut message = OutgoingMessage::text("/ban Bob B");
        message.mentions = vec![MentionSpan {
            start: 5,
            end: 10,
            target: MentionTarget::User(bob()),
        }];
        assert_eq!(
            read(&message, &room(), true),
            Some(CommandRead::Act(CommandAct::Moderate(
                ModerationStep::Ban,
                bob()
            )))
        );
        assert_eq!(
            read(&message, &room(), false),
            Some(CommandRead::NotAllowed(Command::Ban))
        );
    }

    #[test]
    fn a_written_command_goes_as_it_says() {
        let sent = |text: &str| {
            let message = written(OutgoingMessage::text(text));
            (message.body, message.style)
        };
        let is = |body: &str, style| (body.to_owned(), style);
        assert_eq!(sent("/me waves"), is("waves", MessageStyle::Action));
        assert_eq!(sent("/plain *a*"), is("*a*", MessageStyle::Plain));
        assert_eq!(sent("/silent *a*"), is("*a*", MessageStyle::Silent));
        assert_eq!(sent("/shrug"), is(SHRUG, MessageStyle::Plain));
        assert_eq!(
            sent("/shrug why"),
            is(&format!("why {SHRUG}"), MessageStyle::Plain)
        );
        assert_eq!(sent("//me x"), is("/me x", MessageStyle::Markdown));
        for as_is in ["// note", "/dance", "hi"] {
            assert_eq!(sent(as_is), is(as_is, MessageStyle::Markdown));
        }

        let mut message = OutgoingMessage::text("/me hugs Bob");
        message.mentions = vec![MentionSpan {
            start: 9,
            end: 12,
            target: MentionTarget::User(bob()),
        }];
        let message = written(message);
        let span = message.mentions.first().expect("the mention stays");
        assert_eq!(message.body.get(span.start..span.end), Some("Bob"));
    }

    #[test]
    fn the_word_typed_offers_what_starts_with_it_and_is_allowed() {
        let offered = |text: &str, caret, moderates| {
            suggest(text, caret, moderates).map(|list| (list.results, list.end))
        };
        let own = |command| vec![Offer::Photon(command)];
        assert_eq!(
            offered("/", 1, true),
            Some((Command::ALL.map(Offer::Photon).to_vec(), 1)),
            "a bare slash offers everything"
        );
        assert_eq!(offered("/UN", 3, true), Some((own(Command::Unban), 3)));
        assert_eq!(offered("/un", 3, false), None);
        assert_eq!(offered("/ki", 3, true), Some((own(Command::Remove), 3)));
        assert_eq!(offered("/m x", 2, true), Some((own(Command::Me), 3)));
        for (text, caret) in [("/me x", 4), ("hi", 2), (" /m", 3), ("/m", 0), ("//", 2)] {
            assert_eq!(offered(text, caret, true), None, "{text} at {caret}");
        }
    }
}
