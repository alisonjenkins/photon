//! Saving a copy of the pictures that others send as they come (spec 021 B79).
//!
//! Off until the user turns it on. Nobody presses anything for these, and a file manager opens
//! what it finds to draw a small picture of it, outside Photon's sandbox. So a stranger's file is
//! never written: Photon writes a new one from the pixels it decoded. That cannot be done for a
//! video, so videos are left out. Only what shows without asking is fetched, one at a time, with a
//! limit to each picture and to a day.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_channel::oneshot;
use futures_util::future::{Either, select};
use photon_api::UserId;
use photon_api::settings::Row;
use photon_client::{FetchWatch, ReceivedPicture};
use photon_platform::BoxFuture;
use serde::{Deserialize, Serialize};
use tracing::Instrument as _;

use crate::client_port::{ClientPortError, MessagesPort, RoomsPort};
use crate::download_name::{FALLBACK_NAME, safe_name};
use crate::hidden_words::HiddenWords;
use crate::media::off_thread;
use crate::runtime::unix_now_ms;
use crate::saved_file::write_private;
use crate::settings::{Setting, SettingsService};
use crate::smaller::copied;
use crate::{Core, request_ui_wake};

/// The row that turns it on.
pub const ROW: &str = "keep-received";
/// The folder in Downloads that they go to.
pub const FOLDER: &str = "Photon";

/// The largest picture that is fetched.
const LARGEST: u64 = 50 * 1024 * 1024;
/// The most that is saved in one day.
const DAILY: u64 = 1024 * 1024 * 1024;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// How many pictures may wait to be fetched.
const MOST_WAITING: usize = 200;
/// How many saved messages are remembered.
const MOST_SAVED: usize = 200;

/// The choice, and what was saved already: the homeserver can send a message again after a
/// restart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptReceived {
    on: bool,
    /// Messages sent up to then are left alone.
    after_ms: u64,
    /// The messages after that which were dealt with, and when each was sent.
    done: Vec<(u64, String)>,
}

impl Setting for KeptReceived {
    const KEY: &'static str = "keep_received";
}

impl KeptReceived {
    /// The user turned it on or off at `now_ms`. What was sent before that is not saved.
    fn turn(&mut self, on: bool, now_ms: u64) {
        *self = Self {
            on,
            after_ms: now_ms,
            done: Vec::new(),
        };
    }

    fn wants(&self, picture: &ReceivedPicture) -> bool {
        self.on
            && picture.sent_ms > self.after_ms
            && picture.size.is_none_or(|size| size <= LARGEST)
            && !self.done.iter().any(|(_, event)| *event == picture.event_id)
    }

    /// `picture` is dealt with. Past [`MOST_SAVED`], the oldest are known by their time alone.
    fn finish(&mut self, picture: &ReceivedPicture) {
        self.done.push((picture.sent_ms, picture.event_id.clone()));
        self.done.sort_unstable();
        while self.done.len() > MOST_SAVED {
            let (sent_ms, _) = self.done.remove(0);
            self.after_ms = self.after_ms.max(sent_ms);
        }
    }
}

/// How much was saved since `began_ms`.
#[derive(Debug, Default)]
struct Today {
    began_ms: u64,
    bytes: u64,
}

impl Today {
    /// How large the next picture may be at `now_ms`.
    fn room(&mut self, now_ms: u64) -> u64 {
        if now_ms.saturating_sub(self.began_ms) >= DAY_MS {
            *self = Self {
                began_ms: now_ms,
                bytes: 0,
            };
        }
        DAILY.saturating_sub(self.bytes).min(LARGEST)
    }
}

/// The pictures that wait to be saved.
#[derive(Debug, Default)]
pub struct KeepReceived {
    /// The oldest first.
    waiting: Mutex<std::collections::VecDeque<ReceivedPicture>>,
    today: Mutex<Today>,
    busy: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl KeepReceived {
    /// The account signed out: what waits is not fetched.
    pub fn clear(&self) {
        lock(&self.waiting).clear();
    }
}

/// Lets the next picture go once this one is over, however it ends.
struct Turn(Arc<KeepReceived>);

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Release);
        request_ui_wake();
    }
}

impl<P: RoomsPort + MessagesPort> Core<P> {
    /// Save the next of the pictures that came since the last call, if the user wants
    /// that.
    pub(crate) fn keep_received(&self) {
        let shared = &self.keep_received;
        let kept = self.settings.value::<KeptReceived>().unwrap_or_default();
        let mut waiting = lock(&shared.waiting);
        while let Some(picture) = self.port.poll_received() {
            if kept.wants(&picture) {
                waiting.push_back(picture);
            }
        }
        let extra = waiting.len().saturating_sub(MOST_WAITING);
        if extra > 0 {
            tracing::warn!(extra, "too many pictures at once; some are not saved");
            waiting.drain(..extra);
        }
        let shows = self.show_media.vm().snapshot();
        // Until it is known what may show, they wait.
        if waiting.is_empty() || shows.choice.is_none() || shared.busy.load(Ordering::Acquire) {
            return;
        }
        let Some(folder) = self.media.downloads() else {
            waiting.clear();
            return;
        };
        let words = self.settings.value::<HiddenWords>().unwrap_or_default();
        let next = std::iter::from_fn(|| waiting.pop_front()).find(|picture| {
            let said = std::iter::once(picture.name.as_str()).chain(picture.caption.as_deref());
            kept.wants(picture)
                && !shows.covers_from(&UserId::new(picture.sender.as_str()), picture.public_room)
                && !words.hide_any(said)
        });
        drop(waiting);
        let Some(picture) = next else {
            return;
        };
        let most = lock(&shared.today).room(unix_now_ms());
        if most == 0 || picture.size.is_some_and(|size| size > most) {
            tracing::info!("a picture is not saved: enough was saved today");
            request_ui_wake();
            return;
        }
        shared.busy.store(true, Ordering::Release);
        let turn = Turn(Arc::clone(shared));
        let (watch, too_large) = limit(most);
        let fetch = self.port.fetch_media_watched(picture.media.clone(), watch);
        let settings = Arc::clone(&self.settings);
        self.calls.spawn(Box::pin(
            async move {
                let folder = folder.join(FOLDER);
                if let Some(bytes) = save(&folder, &picture, fetch, too_large, most).await {
                    let mut today = lock(&turn.0.today);
                    today.bytes = today.bytes.saturating_add(bytes);
                }
                // Read again: the user may have changed their mind meanwhile.
                let mut kept = settings.value::<KeptReceived>().unwrap_or_default();
                kept.finish(&picture);
                if let Err(error) = settings.set(&kept) {
                    tracing::warn!(%error, "which pictures are saved is not kept for the next start");
                }
                drop(turn);
            }
            .instrument(tracing::info_span!("media.keep_received")),
        ));
    }
}

/// What watches a picture arrive, and hears once it is past `most` bytes.
fn limit(most: u64) -> (FetchWatch, oneshot::Receiver<()>) {
    let (stop, stopped) = oneshot::channel();
    let stop = Mutex::new(Some(stop));
    let watch = move |read: u64, size: Option<u64>| {
        if read.max(size.unwrap_or_default()) > most
            && let Some(stop) = lock(&stop).take()
        {
            let _ = stop.send(());
        }
    };
    (Arc::new(watch), stopped)
}

/// Fetch `picture` and write a copy of it to `folder`; how many bytes that has. `None` when it is not saved.
async fn save(
    folder: &Path,
    picture: &ReceivedPicture,
    fetch: BoxFuture<'static, Result<Vec<u8>, ClientPortError>>,
    too_large: oneshot::Receiver<()>,
    most: u64,
) -> Option<u64> {
    let too_large = async move {
        // The watch goes away with the fetch that has it; only a word from it counts.
        if too_large.await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    let bytes = match select(fetch, std::pin::pin!(too_large)).await {
        Either::Left((Ok(bytes), _)) => bytes,
        Either::Left((Err(error), _)) => {
            tracing::warn!(%error, "a picture to save was not fetched");
            return None;
        }
        Either::Right(_) => {
            tracing::info!("a picture is too large to save");
            return None;
        }
    };
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > most {
        tracing::info!("a picture is too large to save");
        return None;
    }
    let folder = folder.to_owned();
    let picture = picture.clone();
    let written = off_thread(move || {
        let copy = copied(&bytes)?;
        let name = name_of(&picture, &copy.bytes);
        Some(write_private(&folder, &name, &copy.bytes).map(|_| copy.bytes.len()))
    });
    match written.await.flatten()? {
        Ok(size) => u64::try_from(size).ok(),
        Err(error) => {
            tracing::warn!(%error, "a picture was not saved");
            None
        }
    }
}

/// The day it was sent, then the sender's name for it, ending as `copy` needs: many pictures are
/// called the same.
fn name_of(picture: &ReceivedPicture, copy: &[u8]) -> String {
    let name = safe_name(&picture.name);
    let stem = name.rsplit_once('.').map_or(&*name, |(stem, _)| stem);
    let stem = if stem.is_empty() { FALLBACK_NAME } else { stem };
    let ending = if copy.starts_with(b"\x89PNG") { "png" } else { "jpg" };
    let day = i64::try_from(picture.sent_ms)
        .ok()
        .and_then(|sent| jiff::Timestamp::from_millisecond(sent).ok())
        .map(|sent| sent.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%Y-%m-%d ").to_string())
        .unwrap_or_default();
    format!("{day}{stem}.{ending}")
}

/// The row of the privacy page.
pub fn row(settings: &SettingsService) -> Row {
    let kept = settings.value::<KeptReceived>().unwrap_or_default();
    Row::toggle(ROW, "Save pictures others send", kept.on).hint(
        "A copy of each new picture goes to the folder Photon in Downloads. Photon makes the copy \
         itself, so a harmful file never gets there. Pictures that stay covered, moving ones and \
         videos are not saved. The copies are not encrypted, and stay when the message is \
         deleted.",
    )
}

/// Turn it `on` or off.
pub fn turn(settings: &SettingsService, on: bool) {
    let mut kept = settings.value::<KeptReceived>().unwrap_or_default();
    kept.turn(on, unix_now_ms());
    if let Err(error) = settings.set(&kept) {
        tracing::warn!(%error, "whether to save pictures is not kept for the next start");
    }
}

#[cfg(test)]
mod tests {
    use photon_client::Media;

    use super::*;

    fn picture(event: &str, sent_ms: u64, name: &str) -> ReceivedPicture {
        ReceivedPicture {
            event_id: event.to_owned(),
            sender: "@bob:example.org".to_owned(),
            sent_ms,
            public_room: false,
            name: name.to_owned(),
            caption: None,
            size: None,
            media: Media::plain("mxc://example.org/a"),
        }
    }

    #[test]
    fn a_message_is_dealt_with_once_however_many_came_since() {
        let mut kept = KeptReceived::default();
        kept.turn(true, 10);
        assert!(!kept.wants(&picture("$old", 10, "a.png")));
        for at in 11..=511 {
            let sent = picture(&format!("${at}"), at, "a.png");
            assert!(kept.wants(&sent));
            kept.finish(&sent);
        }
        assert_eq!(kept.done.len(), MOST_SAVED);
        for at in 11..=511 {
            assert!(!kept.wants(&picture(&format!("${at}"), at, "a.png")));
        }
        assert!(kept.wants(&picture("$new", 512, "a.png")));
    }

    #[test]
    fn a_day_has_an_end_to_what_is_saved() {
        let mut today = Today::default();
        assert_eq!(today.room(DAY_MS), LARGEST);
        today.bytes = DAILY - 5;
        assert_eq!(today.room(DAY_MS + 1), 5);
        assert_eq!(today.room(2 * DAY_MS), LARGEST);
    }

    #[test]
    fn the_copy_has_a_name_that_says_what_it_is() {
        let name = |name: &str, copy: &[u8]| name_of(&picture("$a", 0, name), copy).split_off(11);
        let (png, jpeg): (&[u8], &[u8]) = (b"\x89PNG\r\n", b"\xff\xd8");
        assert_eq!(name("cat.webp", png), "cat.png");
        assert_eq!(name("cat.webp", jpeg), "cat.jpg");
        assert_eq!(name("../run.sh", jpeg), "run.jpg");
        assert_eq!(name(".png", png), "file.png");
    }
}
