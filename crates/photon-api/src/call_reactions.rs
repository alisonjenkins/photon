//! Raised hands and emoji reactions in a call (spec 021 C5), as Element Call sends them.
//!
//! A hand stays up until its owner lowers it or leaves the call. An emoji shows on its
//! sender's tile for a few seconds, and says nothing in the room's timeline.

use photon_text::tr;
use std::sync::Arc;

use crate::calls::{Call, Joined};
use crate::session::{BoxFuture, Session, SignedIn};
use crate::{Observable, UserId};

/// One emoji a user can send in a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallEmoji {
    pub emoji: &'static str,
    /// The name Element Call knows it by, for the sound it plays.
    pub name: &'static str,
}

const fn emoji(emoji: &'static str, name: &'static str) -> CallEmoji {
    CallEmoji { emoji, name }
}

/// The emoji a GUI offers, in this order: Element Call's own set.
pub const CALL_EMOJI: [CallEmoji; 17] = [
    emoji("\u{1f44d}", "thumbsup"),
    emoji("\u{1f389}", "party"),
    emoji("\u{1f44f}", "clapping"),
    emoji("\u{1f436}", "dog"),
    emoji("\u{1f431}", "cat"),
    emoji("\u{1f4a1}", "lightbulb"),
    emoji("\u{1f997}", "crickets"),
    emoji("\u{1f44e}", "thumbsdown"),
    emoji("\u{1f635}\u{200d}\u{1f4ab}", "dizzy"),
    emoji("\u{1f44c}", "ok"),
    emoji("\u{1f970}", "heart"),
    emoji("\u{1f604}", "laugh"),
    emoji("\u{1f98c}", "deer"),
    emoji("\u{1f918}", "rock"),
    emoji("\u{1f44b}", "wave"),
    emoji("\u{1f941}", "drum"),
    emoji("\u{1f6ce}\u{fe0f}", "bell"),
];

/// An emoji someone sent that shows now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownReaction {
    pub user: UserId,
    pub emoji: Arc<str>,
}

/// What did not reach the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionFailure {
    HandNotRaised,
    HandNotLowered,
    EmojiNotSent,
}

impl std::fmt::Display for ReactionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::HandNotRaised => tr!("Your hand was not raised. Try again."),
            Self::HandNotLowered => tr!("Your hand is still up. Try again."),
            Self::EmojiNotSent => tr!("Your reaction was not sent. Try again."),
        })
    }
}

/// The hands that are up and the emoji that show in the running call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallReactionsVm {
    /// Who has a hand up, this account included, the first to raise it first.
    pub hands: Arc<[UserId]>,
    /// This account's hand is up.
    pub own_hand: bool,
    /// At most one for each person.
    pub shown: Arc<[ShownReaction]>,
    /// Whose emoji the user chose not to see.
    pub hidden: Arc<[UserId]>,
    /// Why the last press did nothing, until the next one.
    pub failure: Option<ReactionFailure>,
}

impl CallReactionsVm {
    /// The place of `user` in the line of raised hands, from 1; `None` while theirs is down.
    #[must_use]
    pub fn place(&self, user: &UserId) -> Option<usize> {
        self.hands
            .iter()
            .position(|hand| hand == user)
            .map(|before| before.saturating_add(1))
    }

    /// The emoji that shows for `user` now.
    #[must_use]
    pub fn reaction(&self, user: &UserId) -> Option<&Arc<str>> {
        self.shown
            .iter()
            .find(|shown| &shown.user == user)
            .map(|shown| &shown.emoji)
    }

    /// Whether the user chose not to see the emoji of `user`.
    #[must_use]
    pub fn hides(&self, user: &UserId) -> bool {
        self.hidden.contains(user)
    }
}

/// What the core offers for hands and emoji in a call.
pub trait CallReactionsApi: Sized {
    fn call_reactions(&self) -> &Observable<CallReactionsVm>;

    /// Take in what the others in the call sent since the last time. Never blocks.
    ///
    /// Returns a future when there is something to wait for, which the GUI runs to its end: it
    /// looks up the hands that were up before this device joined, and takes each emoji away
    /// again.
    fn poll_call_reactions(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Raise this account's hand in the call, or lower it. The hand moves once the homeserver
    /// took it.
    fn raise_hand(
        &self,
        session: &Session<SignedIn>,
        call: &Call<Joined>,
        raised: bool,
    ) -> BoxFuture<()>;

    /// Show `emoji` on this account's tile for everyone in the call. Nothing is sent while the
    /// last one still shows.
    fn react_in_call(
        &self,
        session: &Session<SignedIn>,
        call: &Call<Joined>,
        emoji: CallEmoji,
    ) -> BoxFuture<()>;

    /// Hide the emoji that `user` sends, in this call and later ones, or show them again. Only
    /// this user sees a difference, and a raised hand shows either way.
    fn hide_call_reactions(&self, user: &UserId, hidden: bool);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_has_a_place_in_line_and_a_lowered_one_has_none() {
        let user = |id: &str| UserId::new(id);
        let vm = CallReactionsVm {
            hands: Arc::from([user("@bob:e.org"), user("@ana:e.org")]),
            shown: Arc::from([ShownReaction {
                user: user("@ana:e.org"),
                emoji: Arc::from("\u{1f44d}"),
            }]),
            ..CallReactionsVm::default()
        };
        assert_eq!(vm.place(&user("@bob:e.org")), Some(1));
        assert_eq!(vm.place(&user("@ana:e.org")), Some(2));
        assert_eq!(vm.place(&user("@cat:e.org")), None);
        assert_eq!(vm.reaction(&user("@bob:e.org")), None);
        assert_eq!(
            vm.reaction(&user("@ana:e.org")).map(|emoji| &**emoji),
            Some("\u{1f44d}")
        );
    }

    #[test]
    fn every_emoji_is_offered_once() {
        for (at, one) in CALL_EMOJI.iter().enumerate() {
            assert!(!one.emoji.is_empty() && !one.name.is_empty());
            let again = CALL_EMOJI
                .iter()
                .skip(at.saturating_add(1))
                .any(|other| other.emoji == one.emoji || other.name == one.name);
            assert!(!again, "{} is offered twice", one.name);
        }
    }
}
