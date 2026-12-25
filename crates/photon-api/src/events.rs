//! One-shot events: what the core tells a frontend once, as it happens, rather than as state
//! the frontend shows until it changes.
//!
//! The core holds at most one [`EventSink`] at a time, attached through [`EventsApi`]. An event
//! pushed while none is attached is dropped: a frontend that was not there does not replay what
//! it missed. After each push the core asks the UI for a frame, so a frontend drains what came
//! in when it wakes and never polls for it.

use std::sync::Arc;

use crate::accounts::AccountId;
use crate::app_lock::PinChange;
use crate::server_page::ServerPage;
use crate::session::SessionFailure;
use crate::sounds::SoundId;
use crate::strings::MessageId;
use crate::timeline::NotificationVm;

/// Something the core tells a frontend once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A sign-in or restore just failed. The session view model keeps showing why; this marks
    /// the moment, for a frontend that reacts to it beyond showing the state.
    SignInFailed(SessionFailure),
    /// A room the user is not reading has something new, and the user wants to be told.
    Notify(NotificationVm),
    /// As [`Self::Notify`], for a room of an account that is signed in here and not in use.
    NotifyOther {
        account: AccountId,
        notice: NotificationVm,
    },
    /// Someone signed in to the account, and the user wants to be told: this line says who.
    NewSession(String),
    /// Play `sound` at `volume` percent (0 to 100) of its loudness as made. The core pushed it
    /// only because the user's sound settings and the repeat gap allow it, so a frontend plays
    /// it as given.
    PlaySound { sound: SoundId, volume: u8 },
    /// Show this line briefly.
    Toast(MessageId),
    /// The user asked, from a page the core shows, for one of the frontend's own surfaces.
    Open(Surface),
    /// The user asked, from a page the core shows, for the homeserver's own account page:
    /// [`ServerPageApi::server_page`](crate::server_page::ServerPageApi::server_page) finds it.
    OpenServerPage(ServerPage),
    /// The user asked, from a page the core shows, for the frontend to save its diagnostics:
    /// the frontend holds the recent logs and call details that go in the file.
    SaveDiagnostics,
    /// The user asked, from a page the core shows, to delete the message search's index:
    /// [`SearchApi::clear_search_index`](crate::search::SearchApi::clear_search_index).
    ClearSearchIndex,
    /// The user chose, on a page the core shows, how far back to keep messages on this device:
    /// [`SearchApi::index_messages`](crate::search::SearchApi::index_messages) again.
    ReadOlderMessages,
    /// The user asked, from a page the core shows, to refuse every invite, or to take them again:
    /// [`InviteBlockApi::block_invites`](crate::invite_block::InviteBlockApi::block_invites).
    BlockInvites(bool),
    /// The user chose, on a page the core shows, which pictures show without asking:
    /// [`ShowMediaApi::set_show_media`](crate::show_media::ShowMediaApi::set_show_media).
    ShowMedia(crate::show_media::ShowMedia),
    /// The user asked, away from the window, for the window: open it if it is closed.
    ShowWindow,
    /// The user asked, away from the window, to end the app.
    Quit,
    /// The user asked, from a page the core shows, to copy this text to the clipboard.
    Copy(CopyText),
}

/// Text to put on the clipboard. It can be a secret, such as a stream key, so `Debug` shows
/// only its length.
#[derive(Clone, PartialEq, Eq)]
pub struct CopyText(String);

impl CopyText {
    #[must_use]
    pub const fn new(text: String) -> Self {
        Self(text)
    }

    /// The text itself, for the clipboard and nowhere else.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for CopyText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CopyText(<{} bytes>)", self.0.len())
    }
}

/// A surface a frontend owns and the core can only ask it to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// The card that lists the accounts signed in on this device.
    Accounts,
    /// Setting up or restoring the recovery key.
    Recovery,
    /// The list of the account's sessions.
    Sessions,
    /// The card that signs another device in with a QR code.
    LinkDevice,
    /// The card that confirms signing out.
    SignOut,
    /// The card of ignored people.
    IgnoredPeople,
    /// The card that sets, replaces or removes the PIN that locks Photon.
    Pin(PinChange),
    /// The picker that switches the microphone and camera of the call held.
    DevicePicker,
}

/// Where the core delivers [`Event`]s. The core pushes from whichever thread the change
/// happened on, so a sink only hands the event to the frontend's own thread.
pub trait EventSink: Send + Sync {
    /// Take `event`. Called once per event, in the order the core pushed them.
    fn push(&self, event: Event);
}

/// Attaching the frontend that takes the core's [`Event`]s.
pub trait EventsApi: Sized {
    /// Deliver every later event to `sink`, in place of the sink attached before.
    fn attach_events(&self, sink: Arc<dyn EventSink>);

    /// Deliver no more events; until a sink is attached again they are dropped.
    fn detach_events(&self);
}

#[cfg(test)]
mod tests {
    use super::{CopyText, Event};

    #[test]
    fn a_copy_never_shows_its_text_in_debug() {
        let event = Event::Copy(CopyText::new("secret-stream-key".to_owned()));
        let shown = format!("{event:?}");
        assert!(!shown.contains("secret"), "{shown}");
        assert!(shown.contains("17 bytes"), "{shown}");
    }
}
