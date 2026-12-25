//! Recording a short video of the camera or the screen, to send to a chat (spec 021 B80).
//!
//! One recording is made at a time, for the composer it was started in. Once it is finished
//! it is a file for that composer's draft, where it can be looked at, sent or removed like
//! any other. What is recorded is shown on [`preview`] meanwhile.

use std::sync::Arc;
use std::time::Duration;

use crate::drafts::DraftAttachment;
use crate::frames::FrameTarget;
use crate::frames::VideoTrack;
use crate::ids::DraftId;
use crate::ids::stand_ins;
use crate::observable::Observable;
use crate::session::BoxFuture;
use crate::strings::MessageId;

/// The longest a recording can be. It ends by itself then.
pub const LONGEST: Duration = Duration::from_mins(2);

/// Stands in for the user and device of [`preview`]; no Matrix user has this name.
const PREVIEW: &str = "video-recording";

/// The tile on which what is recorded is shown. Its frames come through
/// [`CallApi::show_frames`](crate::calls::CallApi::show_frames), like those of a call.
#[must_use]
pub fn preview() -> FrameTarget {
    let (user, device) = stand_ins(PREVIEW);
    FrameTarget {
        user,
        device,
        track: VideoTrack::Camera,
    }
}

/// Whether `target` is [`preview`], which is nobody's tile in a call.
#[must_use]
pub fn is_preview(target: &FrameTarget) -> bool {
    target.user.as_str() == PREVIEW
}

/// What a video shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilmSource {
    Camera,
    /// A monitor or a window, which the platform asks the user to pick.
    Screen,
}

/// How a recording is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilmingState {
    /// The devices are being opened, or the user picks a screen.
    Starting,
    Recording,
    /// It is as long as it can be, and waits to be kept or discarded. The devices are off.
    Ended,
    /// Its file is being written.
    Finishing,
    /// Nothing was recorded, and why.
    Failed(MessageId),
    /// Nothing was recorded, as the screen could not be captured.
    NoScreen,
}

/// The recording being made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoRecording {
    /// The composer it is for: a room's, or a thread's.
    pub draft: DraftId,
    pub source: FilmSource,
    pub state: FilmingState,
    /// To the second.
    pub length: Duration,
    /// Why it has no sound, if the microphone did not open.
    pub no_sound: Option<MessageId>,
}

/// Records videos to send.
pub trait VideoRecordingApi: Sized {
    /// Whether videos of `source` can be recorded here. Where they cannot, a GUI offers nothing.
    fn records_video(&self, source: FilmSource) -> bool;

    /// The recording being made, if any.
    fn video_recording(&self) -> Arc<Observable<Option<VideoRecording>>>;

    /// Record `source` for the composer `draft`, with the camera and the microphone chosen for
    /// calls, and the camera's background. Any other recording is discarded. The future ends
    /// once the devices are open or refused.
    fn record_video(&self, draft: &DraftId, source: FilmSource) -> BoxFuture<()>;

    /// Let go of the devices, and keep what was recorded. One that has not begun is given up.
    fn stop_video(&self);

    /// Let go of the devices, and give the file with the composer it is for, to attach with
    /// [`DraftsApi::attach`](crate::drafts::DraftsApi::attach). `None` when there is nothing.
    fn finish_video(&self) -> BoxFuture<Option<(DraftId, DraftAttachment)>>;

    /// Let go of the devices, and of what was recorded.
    fn discard_video(&self);
}
