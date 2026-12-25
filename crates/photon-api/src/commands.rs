//! Commands typed in the composer: a message that starts with `/` (spec 021 M15).
//!
//! `/me`, `/plain`, `/shrug` and `/silent` change how the message goes, which
//! [`DraftsApi::outgoing`](crate::drafts::DraftsApi::outgoing) sees to. The rest act on the room,
//! which the GUI does as [`CommandsApi::read_command`] says, instead of sending.
//!
//! A message that starts with `!` is for a bot. It is sent like any other; the commands bots have
//! named in the room are only offered.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::RoomId;
use crate::UserId;
use crate::ids::DraftId;
use crate::moderation::ModerationStep;
use crate::session::BoxFuture;

/// A command Photon knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Ban,
    Invite,
    Join,
    Leave,
    Me,
    Plain,
    /// Write an invitation to the game being played.
    Play,
    Remove,
    Shrug,
    /// Send without notifying anyone.
    Silent,
    Unban,
}

impl Command {
    /// Every command, in the order they are offered.
    pub const ALL: [Self; 11] = [
        Self::Me,
        Self::Shrug,
        Self::Plain,
        Self::Silent,
        Self::Play,
        Self::Invite,
        Self::Join,
        Self::Leave,
        Self::Remove,
        Self::Ban,
        Self::Unban,
    ];

    /// What it goes by, without the `/`: its own name first, then what other apps call it.
    #[must_use]
    pub const fn names(self) -> &'static [&'static str] {
        match self {
            Self::Ban => &["ban"],
            Self::Invite => &["invite"],
            Self::Join => &["join"],
            Self::Leave => &["leave", "part"],
            Self::Me => &["me"],
            Self::Plain => &["plain"],
            Self::Play => &["play"],
            Self::Remove => &["remove", "kick"],
            Self::Shrug => &["shrug"],
            Self::Silent => &["silent", "notice"],
            Self::Unban => &["unban"],
        }
    }

    /// How it is written, with what goes after it.
    #[must_use]
    pub fn usage(self) -> &'static str {
        match self {
            Self::Ban => tr!("/ban @person"),
            Self::Invite => tr!("/invite @person"),
            Self::Join => tr!("/join #room:server"),
            Self::Leave => "/leave",
            Self::Me => tr!("/me action"),
            Self::Plain => tr!("/plain message"),
            Self::Play => "/play",
            Self::Remove => tr!("/remove @person"),
            Self::Shrug => tr!("/shrug message"),
            Self::Silent => tr!("/silent message"),
            Self::Unban => tr!("/unban @person"),
        }
    }

    /// What it does.
    #[must_use]
    pub fn about(self) -> &'static str {
        match self {
            Self::Ban => tr!("Ban someone from this room"),
            Self::Invite => tr!("Invite someone to this room"),
            Self::Join => tr!("Join a room by its address"),
            Self::Leave => tr!("Leave this room"),
            Self::Me => tr!("Say what you are doing"),
            Self::Plain => tr!("Send without formatting"),
            Self::Play => tr!("Ask people to join the game you are playing"),
            Self::Remove => tr!("Remove someone from this room"),
            Self::Shrug => tr!("Add ¯\\_(ツ)_/¯ to your message"),
            Self::Silent => tr!("Send without notifying anyone"),
            Self::Unban => tr!("Lift someone's ban from this room"),
        }
    }

    /// Whether it only changes how the message goes.
    #[must_use]
    pub const fn writes(self) -> bool {
        matches!(self, Self::Me | Self::Plain | Self::Shrug | Self::Silent)
    }
}

/// What a command asks of the GUI. Each opens the card its button opens, which asks before
/// anything that cannot be undone; only an invite to the room goes at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandAct {
    Invite(UserId),
    /// Look up the room at this address.
    Join(String),
    Leave(RoomId),
    /// Ask to do this to someone in the open room.
    Moderate(ModerationStep, UserId),
    /// Put the invitation [`CommandsApi::play_invite`] makes with these words in the draft, for
    /// the user to send.
    Play(String),
}

/// A draft that is not to be sent as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandRead {
    Act(CommandAct),
    /// It does not say who, where or what.
    Incomplete(Command),
    /// This account may not do that in this room.
    /// No game runs that others could be asked to join.
    NoGame,
    NotAllowed(Command),
    /// It starts as a command does, with this word. The user is asked whether it is a message.
    Unknown(String),
}

impl CommandRead {
    /// Why the draft was neither sent nor done; `None` when it says what to do.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        match self {
            Self::Act(_) => None,
            Self::Incomplete(command) => Some(tr!("Write it as {usage}", usage = command.usage())),
            Self::NoGame => {
                Some(tr!("No game started with Steam is running on this computer.").to_owned())
            }
            Self::NotAllowed(command) => Some(tr!(
                "You are not allowed to use /{command} in this room.",
                command = command.names().first().copied().unwrap_or_default()
            )),
            Self::Unknown(word) => Some(tr!("{word} is not a command.", word = word)),
        }
    }
}

/// A command a bot has named in the room.
#[derive(Clone, PartialEq, Eq)]
pub struct BotCommand {
    /// What to write, such as `!help`.
    pub text: Arc<str>,
    /// Who named it.
    pub about: Arc<str>,
}

// It is part of a message, which stays out of logs.
impl fmt::Debug for BotCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BotCommand")
    }
}

/// A command to offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    /// One of Photon's own.
    Photon(Command),
    Bot(BotCommand),
}

impl Offer {
    /// How it is written, with what goes after it.
    #[must_use]
    pub fn usage(&self) -> &str {
        match self {
            Self::Photon(command) => command.usage(),
            Self::Bot(command) => &command.text,
        }
    }

    /// What it does, or who named it.
    #[must_use]
    pub fn about(&self) -> &str {
        match self {
            Self::Photon(command) => command.about(),
            Self::Bot(command) => &command.about,
        }
    }
}

/// The commands to offer for the word being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSuggestions {
    /// A pick goes over the text from its start to this byte.
    pub end: usize,
    /// Never empty.
    pub results: Vec<Offer>,
}

impl CommandSuggestions {
    /// What to put over the text up to [`Self::end`] for the result at `index`.
    #[must_use]
    pub fn pick(&self, index: usize) -> Option<String> {
        Some(match self.results.get(index)? {
            Offer::Photon(command) => format!("/{} ", command.names().first()?),
            Offer::Bot(command) => format!("{} ", command.text),
        })
    }
}

/// Reading commands in drafts.
pub trait CommandsApi: Sized {
    /// An invitation to the game that runs on this computer now, with `words` of the user's own,
    /// and a link to the game. `None` when no game runs, or Photon cannot tell.
    fn play_invite(&self, words: &str) -> BoxFuture<Option<String>>;

    /// What Enter does with draft `id` instead of sending it. `None` for a message, and for the
    /// commands [`DraftsApi::outgoing`](crate::drafts::DraftsApi::outgoing) turns into one.
    fn read_command(&self, id: &DraftId) -> Option<CommandRead>;

    /// The commands usable in the room of draft `id` that start with the word being typed, with
    /// the caret at byte `caret`: Photon's after a `/`, and those bots have named in the open
    /// room's messages after a `!`.
    fn suggest_commands(&self, id: &DraftId, caret: usize) -> Option<CommandSuggestions>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_one_commands_and_its_usage_starts_with_it() {
        let mut names = std::collections::HashSet::new();
        for command in Command::ALL {
            for name in command.names() {
                assert!(names.insert(name), "{name} is two commands");
            }
            let name = command.names().first().copied().unwrap_or_default();
            assert!(command.usage().starts_with(&format!("/{name}")));
        }
    }
}
