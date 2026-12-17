// A GUI cannot make a `CanRedact` for itself: only the core hands one out, on a row the user
// may delete. The constructor is only nameable with feature `implementor`.
use photon_api::capabilities::CanRedact;

fn forge() -> CanRedact {
    CanRedact::granted()
}

fn main() {}
