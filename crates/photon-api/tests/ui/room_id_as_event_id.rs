// A room id is not an event id: deleting a message by passing the room's id is refused.
use photon_api::RoomId;
use photon_api::capabilities::CanRedact;
use photon_api::session::{Session, SignedIn};
use photon_api::timeline::TimelineApi;

fn redact_room<T: TimelineApi>(
    timeline: &T,
    session: &Session<SignedIn>,
    room: &RoomId,
    cap: &CanRedact,
) {
    drop(timeline.redact(session, room, cap, ""));
}

fn main() {}
