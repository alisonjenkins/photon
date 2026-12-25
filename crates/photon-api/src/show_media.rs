//! Which pictures show without asking (spec 021 S9).
//!
//! The choice is on the privacy settings page and kept by the homeserver, as Element keeps it.
//! Changing it takes a request, which the core asks the GUI to run with
//! [`Event::ShowMedia`](crate::events::Event::ShowMedia).

use std::collections::HashSet;
use std::sync::Arc;

use photon_text::tr;

use crate::UserId;
use crate::observable::Observable;
use crate::session::{BoxFuture, Session, SignedIn};
use crate::timeline::{Attachment, TimelineRow};

/// Which pictures show without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowMedia {
    Always,
    /// Only the ones in rooms that not just anyone can join.
    Private,
    Never,
}

impl ShowMedia {
    /// Every choice, from the most pictures to none.
    pub const ALL: [Self; 3] = [Self::Always, Self::Private, Self::Never];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Always => tr!("Always"),
            Self::Private => tr!("In private rooms"),
            Self::Never => tr!("Never"),
        }
    }
}

/// Which pictures are covered until the user asks for them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShowMediaVm {
    /// `None` until it is known. Every picture is covered until then, as a fetch cannot be taken
    /// back.
    pub choice: Option<ShowMedia>,
    /// The account's own id, whose pictures are never covered.
    pub me: Option<UserId>,
    /// The keys of the pictures the user asked for.
    pub asked: Arc<HashSet<Arc<str>>>,
}

impl ShowMediaVm {
    /// Whether `row` has a picture to cover. A GUI must not fetch a covered picture.
    /// `public_room` says whether anyone can join the row's room.
    #[must_use]
    pub fn covers(&self, row: &TimelineRow, public_room: bool) -> bool {
        row.attachment
            .as_ref()
            .is_some_and(|sent| self.covers_sent(sent, &row.sender_id, public_room))
    }

    /// The same for `sent`, which `sender` sent, wherever it is listed.
    #[must_use]
    pub fn covers_sent(&self, sent: &Attachment, sender: &UserId, public_room: bool) -> bool {
        let (Attachment::Image { key, .. } | Attachment::Sticker { key, .. }) = sent else {
            return false;
        };
        self.covers_from(sender, public_room) && !self.asked.contains(key)
    }

    /// Whether pictures from `sender` are covered until asked for. This also holds for the
    /// picture of a page that `sender` links to.
    #[must_use]
    pub fn covers_from(&self, sender: &UserId, public_room: bool) -> bool {
        let covered = match self.choice {
            Some(ShowMedia::Always) => false,
            Some(ShowMedia::Private) => public_room,
            Some(ShowMedia::Never) | None => true,
        };
        covered && self.me.as_ref() != Some(sender)
    }
}

/// What the core offers for covering pictures.
pub trait ShowMediaApi: Sized {
    /// Which pictures are covered.
    fn show_media(&self) -> &Observable<ShowMediaVm>;

    /// Read the choice: what this device last knew, or when `ask` is set, what the homeserver
    /// says now. For when someone signed in, as the settings open, and as a room opens while the
    /// choice is not known. The GUI must run the
    /// future.
    fn read_show_media(&self, session: &Session<SignedIn>, ask: bool) -> BoxFuture<()>;

    /// Change the choice, at once on this device. The page says when the homeserver did not take
    /// it. `None` while another change is with the homeserver.
    fn set_show_media(
        &self,
        session: &Session<SignedIn>,
        choice: ShowMedia,
    ) -> Option<BoxFuture<()>>;

    /// Uncover the picture `key` until signing out.
    fn show_picture(&self, key: Arc<str>);
}
