//! Screen share, OBS and WHIP (step 13).
//!
//! The core publishes the local share as part of [`crate::calls::CallVm`], because the call
//! task is the one owner of what is shared: [`crate::calls::CallVm::local_share`] while a
//! share is live, [`crate::calls::CallVm::share_prompt`] while the user has something to see
//! about a share that is not live. A GUI shows both through
//! [`crate::frontend::ScreenShareView`].
//!
//! Neither view-model carries a stream key, a URL or anything built from one: the OBS page
//! that shows those stays with the platform that serves it.

use std::sync::Arc;

/// What the core offers for this area. Methods arrive with the lane that moves the area.
pub trait ShareApi {}

/// Which picture the local share sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedVideo {
    Monitor {
        name: Arc<str>,
    },
    Window {
        title: Arc<str>,
    },
    /// A stream another app sends already encoded, such as OBS over WHIP.
    Stream {
        name: Arc<str>,
    },
}

/// What audio goes with the local share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedAudio {
    /// Only this application's audio.
    Application { name: Arc<str> },
    /// Everything the desktop plays.
    SystemMix,
    /// The audio the streaming app sends with its picture.
    Stream { name: Arc<str> },
    /// No audio goes with the share.
    None,
}

/// The local share while it is live: what the user is told goes out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareVm {
    pub video: SharedVideo,
    pub audio: SharedAudio,
    /// "Follow active tab" is on: the share's audio moves to whichever stream of the same
    /// application is playing.
    pub follow_active_tab: bool,
    /// The stream is decoded and encoded again because the call refused its codec.
    pub transcoded: bool,
}

/// What the user is shown about a share that is not live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharePromptVm {
    /// A stream share was asked for; the streaming app has not sent a picture yet.
    WaitingForStream,
    /// The last start of a share did not happen. The cause is in the core's log, never here.
    StartFailed,
}
