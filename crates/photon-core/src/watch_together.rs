//! Keeps this device's player in step with the video shown to the call, served through
//! `WatchTogetherApi` (spec 021 B23).
//!
//! The call says which video is shown and how far everybody is
//! ([`crate::call::watch_together`]). A task of the call reads its message, fetches it once
//! this device watches, and moves the video in hand there.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use futures_channel::mpsc::unbounded;
use futures_util::StreamExt;
use photon_api::EventId;
use photon_api::Observable;
use photon_api::UserId;
use photon_api::media::MediaKey;
use photon_api::timeline::Attachment;
use photon_api::watch_together::SharedFile;
use photon_api::watch_together::TogetherVm;
use photon_client::ItemContent;
use photon_client::Media;

use crate::call::watch_together::WatchStatus;
use crate::call::watch_together::position;
use crate::client_port::CallFiles;
use crate::clip_in_hand::Asked;
use crate::clip_in_hand::ClipInHand;
use crate::clip_in_hand::Standing;
use crate::present::attachment_of;
use crate::request_ui_wake;
use crate::runtime::KeyClock;
use crate::runtime::shared_clock;
use crate::videos::SlottedVideo;
use crate::videos::read_video;

/// How far this device may be from the others before its player is moved. Moving it is seen
/// and heard.
const NEAR: Duration = Duration::from_millis(1_500);

type Hand = Arc<ClipInHand<SlottedVideo>>;

/// The message of the video that is shown, once read.
#[derive(Clone)]
struct Read {
    event_id: String,
    /// `None` when there is no video in it.
    video: Option<(Attachment, Media)>,
}

#[derive(Default)]
struct State {
    /// What is shown, and when it last changed.
    shown: Option<(WatchStatus, Duration)>,
    read: Option<Read>,
    /// The video this put in hand.
    ours: Option<MediaKey>,
    /// Wakes the task that follows.
    changes: Option<UnboundedSender<()>>,
}

impl State {
    fn watched(&self, key: &MediaKey) -> Option<String> {
        let (status, _) = self.shown.as_ref().filter(|(status, _)| status.joined)?;
        let read = self.read.as_ref()?;
        let (_, media) = read.video.as_ref()?;
        (read.event_id == status.showing.event_id && media.key() == key.as_str())
            .then(|| read.event_id.clone())
    }

    fn media_for(&self, key: &str) -> Option<Media> {
        let (_, media) = self.read.as_ref()?.video.as_ref()?;
        (media.key() == key).then(|| media.clone())
    }

    fn wanted(&self, event_id: &str, now: Duration) -> Option<(bool, Duration)> {
        let (status, since) = self.shown.as_ref()?;
        (status.joined && status.showing.event_id == event_id)
            .then(|| (status.showing.playing, position(&status.showing, *since, now)))
    }
}

pub struct TogetherShared {
    vm: Observable<Option<TogetherVm>>,
    state: Mutex<State>,
    clock: Arc<dyn KeyClock + Send + Sync>,
}

impl std::fmt::Debug for TogetherShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TogetherShared").finish_non_exhaustive()
    }
}

impl Default for TogetherShared {
    fn default() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::default(),
            clock: shared_clock(),
        }
    }
}

impl TogetherShared {
    pub const fn vm(&self) -> &Observable<Option<TogetherVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> Duration {
        Duration::from_millis(self.clock.now_ms())
    }

    /// The call says how it stands.
    pub fn see(&self, status: Option<&WatchStatus>) {
        let mut state = self.state();
        if state.shown.as_ref().map(|(shown, _)| shown) == status {
            return;
        }
        let since = state
            .shown
            .take()
            .filter(|(before, _)| status.is_some_and(|status| status.turn == before.turn))
            .map_or_else(|| self.now(), |(_, since)| since);
        state.shown = status.cloned().map(|status| (status, since));
        self.publish(&state);
        if let Some(changes) = &state.changes {
            // Gone with the call it followed.
            let _ = changes.unbounded_send(());
        }
    }

    fn publish(&self, state: &State) {
        let vm = state.shown.as_ref().map(|(status, _)| {
            let read = state
                .read
                .as_ref()
                .filter(|read| read.event_id == status.showing.event_id);
            TogetherVm {
                event: EventId::new(status.showing.event_id.as_str()),
                file: match read.map(|read| &read.video) {
                    None => SharedFile::Reading,
                    Some(None) => SharedFile::Unreadable,
                    Some(Some((attachment, _))) => SharedFile::Ready(attachment.clone()),
                },
                host: UserId::new(status.host.as_str()),
                hosting: status.hosting,
                joined: status.joined,
            }
        });
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
    }

    /// The message the video `key` came with, while this device watches it with the others.
    pub fn watched(&self, key: &MediaKey) -> Option<String> {
        self.state().watched(key)
    }

    /// The video this put in hand is watched with others: another room may open over it.
    pub fn keeps(&self) -> bool {
        let state = self.state();
        state.ours.is_some() && state.shown.as_ref().is_some_and(|(status, _)| status.joined)
    }

    /// What the video that is shown needs to be fetched.
    pub fn media_for(&self, key: &str) -> Option<Media> {
        self.state().media_for(key)
    }

    /// Follows what is shown in the call that starts now, with the player of `hand`.
    pub fn follow(self: &Arc<Self>, files: Arc<dyn CallFiles>, hand: Hand) -> Following {
        let (tell, changed) = unbounded();
        self.state().changes = Some(tell);
        Following {
            shared: Arc::clone(self),
            files,
            hand,
            changed,
        }
    }

    /// How the video that is watched is to stand now: whether it plays, and how far it is.
    fn wanted(&self, event_id: &str) -> Option<(bool, Duration)> {
        let now = self.now();
        self.state().wanted(event_id, now)
    }
}

/// Follows one call; see [`TogetherShared::follow`].
pub struct Following {
    shared: Arc<TogetherShared>,
    files: Arc<dyn CallFiles>,
    hand: Hand,
    changed: UnboundedReceiver<()>,
}

impl Following {
    /// Runs until another call is followed.
    pub async fn run(mut self) {
        while self.changed.next().await.is_some() {
            self.catch_up().await;
        }
    }

    async fn catch_up(&self) {
        let shown = self.shared.state().shown.clone();
        let Some((status, _)) = shown else {
            self.let_go();
            return;
        };
        let video = self.read(status.showing.event_id.clone()).await;
        match video {
            Some((_, media)) if status.joined => {
                self.play(&status.showing.event_id, media).await;
            }
            _ => self.let_go(),
        }
    }

    /// The video of the message `event_id`, if it has one.
    async fn read(&self, event_id: String) -> Option<(Attachment, Media)> {
        let read = self.shared.state().read.clone();
        if let Some(read) = read.filter(|read| read.event_id == event_id) {
            return read.video;
        }
        let video = match self.files.file_of(event_id.clone()).await {
            Ok(file) => file.and_then(|file| match &file.content {
                ItemContent::Video { media, .. } => {
                    Some((attachment_of(&file.content)?, media.clone()))
                }
                _ => None,
            }),
            Err(error) => {
                tracing::warn!(%error, "the video shown to the call could not be read");
                None
            }
        };
        let mut state = self.shared.state();
        state.read = Some(Read {
            event_id,
            video: video.clone(),
        });
        self.shared.publish(&state);
        drop(state);
        video
    }

    /// Puts the player where the others are.
    async fn play(&self, event_id: &str, media: Media) {
        let key = MediaKey::new(media.key());
        let Some((playing, at)) = self.shared.wanted(event_id) else {
            return;
        };
        self.shared.state().ours = Some(key.clone());
        match self.hand.standing(&key) {
            // What is on its way comes here again, or cannot be played.
            Standing::Loading | Standing::Failed => {}
            Standing::Here { playing: plays, at: here, length } => {
                if !playing {
                    self.hand.pause_at(&key, at);
                } else if at < length && !(plays && here.abs_diff(at) < NEAR) {
                    // It is here, so it plays at once.
                    let _ = ClipInHand::ask(&self.hand, &key, Some(at));
                }
            }
            Standing::Elsewhere => {
                let Asked::Fetch(turn) = ClipInHand::ask(&self.hand, &key, Some(at)) else {
                    return;
                };
                let clip = read_video(self.files.fetch(media)).await;
                // The others went on meanwhile, or this device stopped watching.
                match self.shared.wanted(event_id) {
                    Some((true, at)) => {
                        ClipInHand::fetched_at(&self.hand, turn, clip, at);
                    }
                    Some((false, at)) => self.hand.fetched_paused(turn, clip, at),
                    None => self.let_go(),
                }
            }
        }
    }

    /// Stops the video this put in hand.
    fn let_go(&self) {
        let ours = self.shared.state().ours.take();
        if let Some(ours) = ours {
            self.hand.stop_only(&ours);
        }
    }
}
