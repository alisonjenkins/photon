//! One-shot events: what the core tells a frontend once, as it happens, rather than as state
//! the frontend shows until it changes.
//!
//! The core holds at most one [`EventSink`] at a time, attached through [`EventsApi`]. An event
//! pushed while none is attached is dropped: a frontend that was not there does not replay what
//! it missed. After each push the core asks the UI for a frame, so a frontend drains what came
//! in when it wakes and never polls for it.

use std::sync::Arc;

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
    /// Play `sound` at `volume` percent (0 to 100) of its loudness as made. The core pushed it
    /// only because the user's sound settings and the repeat gap allow it, so a frontend plays
    /// it as given.
    PlaySound { sound: SoundId, volume: u8 },
    /// Show this line briefly.
    Toast(MessageId),
    /// The user asked, from a page the core shows, for one of the frontend's own surfaces.
    Open(Surface),
    /// The user asked, from a page the core shows, for the frontend to save its diagnostics:
    /// the frontend holds the recent logs and call details that go in the file.
    SaveDiagnostics,
}

/// A surface a frontend owns and the core can only ask it to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// Setting up or restoring the recovery key.
    Recovery,
    /// The card that confirms signing out.
    SignOut,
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
