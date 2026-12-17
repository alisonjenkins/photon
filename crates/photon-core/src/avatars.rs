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
