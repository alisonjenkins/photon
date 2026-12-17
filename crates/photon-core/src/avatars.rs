//! Which avatar pictures a GUI should hold.

use std::collections::HashSet;

use elementium_client::Media;
use photon_api::rooms::RoomRow;

/// The pictures to hold: every listed room's, every person's in a listed room's call, and
/// every shown message sender's (`senders`), each once, in that order.
#[must_use]
pub fn wanted(rooms: &[RoomRow], senders: impl IntoIterator<Item = Media>) -> Vec<Media> {
    // Room and call pictures are plain room-state media, so the row's mxc URI is enough.
    let listed = rooms
        .iter()
        .filter_map(|room| room.avatar.as_deref())
        .chain(
            rooms
                .iter()
                .flat_map(|room| room.call.iter())
                .filter_map(|person| person.avatar.as_deref()),
        )
        .map(Media::plain);
    let mut seen = HashSet::new();
    listed
        .chain(senders)
        .filter(|media| seen.insert(media.key().to_owned()))
        .collect()
}

/// Where one avatar picture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarState {
    /// Being fetched or decoded.
    Loading,
    Ready,
    /// Could not be fetched or read. The initial stays, and it is not asked for again while
    /// its room is listed.
    Failed,
}

/// Which pictures are held and what became of each, by `mxc://` key. A GUI keeps its own
/// pixels and asks this book what to fetch.
#[derive(Debug, Default, Clone)]
pub struct AvatarBook {
    states: std::collections::HashMap<String, AvatarState>,
}

impl AvatarBook {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Where the picture `key` is, or `None` when it has not been asked for.
    #[must_use]
    pub fn state(&self, key: &str) -> Option<AvatarState> {
        self.states.get(key).copied()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.states.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// Hold exactly `wanted`: pictures no longer wanted are dropped, and those not yet held
    /// are marked loading and returned to be fetched. A failed one is held, so not returned.
    pub fn sync(&mut self, wanted: &[Media]) -> Vec<Media> {
        let keys: HashSet<&str> = wanted.iter().map(Media::key).collect();
        self.states.retain(|key, _| keys.contains(key.as_str()));
        let mut ask = Vec::new();
        for media in wanted {
            if !self.states.contains_key(media.key()) {
                self.states
                    .insert(media.key().to_owned(), AvatarState::Loading);
                ask.push(media.clone());
            }
        }
        ask
    }

    /// The fetch or decode of `key` ended: `ok` when its picture is ready. False when the
    /// picture is no longer loading (it was dropped meanwhile), so the answer is stale.
    pub fn settle(&mut self, key: &str, ok: bool) -> bool {
        match self.states.get_mut(key) {
            Some(state @ AvatarState::Loading) => {
                *state = if ok {
                    AvatarState::Ready
                } else {
                    tracing::warn!(%key, "avatar failed");
                    AvatarState::Failed
                };
                true
            }
            _ => false,
        }
    }
}
