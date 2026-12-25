//! Watching a video of the chat together in a call (spec 021 B23).
//!
//! Somebody shows a video that was sent in the room of the call, and whoever wants to joins.
//! For those who watch, [`play_video`](crate::videos::VideosApi::play_video) and
//! [`pause_video`](crate::videos::VideosApi::pause_video) then act for everybody.

use crate::calls::Call;
use crate::calls::Joined;
use crate::ids::EventId;
use crate::ids::UserId;
use crate::observable::Observable;
use crate::timeline::Attachment;

/// The video that is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedFile {
    /// Its message is being read.
    Reading,
    /// Always an [`Attachment::Video`].
    Ready(Attachment),
    /// Its message was deleted, or this device cannot read it.
    Unreadable,
}

/// The watching in the running call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TogetherVm {
    pub event: EventId,
    pub file: SharedFile,
    /// Who shows it.
    pub host: UserId,
    /// This device shows it. When it stops, it is over for everybody.
    pub hosting: bool,
    /// This device watches.
    pub joined: bool,
}

/// Shows videos to a call.
pub trait WatchTogetherApi: Sized {
    /// What is shown in the call this device is in.
    fn watching_together(&self) -> &Observable<Option<TogetherVm>>;

    /// Show everybody in the call the video that came with `event`, in the open room, which has
    /// to be the one of the call. It waits at its start until somebody plays it.
    fn show_to_call(&self, call: &Call<Joined>, event: &EventId);

    /// Watch what is shown, or watch it no longer.
    fn watch_together(&self, call: &Call<Joined>, on: bool);
}
