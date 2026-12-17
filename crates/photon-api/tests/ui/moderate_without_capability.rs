// A GUI cannot make a `CanModerate` for itself: only the core hands one out, on a room row
// where the user may kick and ban. The constructor is only nameable with feature `implementor`.
use photon_api::capabilities::CanModerate;

fn forge() -> CanModerate {
    CanModerate::granted()
}

fn main() {}
