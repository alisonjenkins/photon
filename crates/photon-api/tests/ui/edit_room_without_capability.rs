// A GUI cannot make a `CanEditRoom` for itself: only the core hands one out, on a room row
// where the user may change the name and topic. The constructor is only nameable with feature
// `implementor`.
use photon_api::capabilities::CanEditRoom;

fn forge() -> CanEditRoom {
    CanEditRoom::granted()
}

fn main() {}
