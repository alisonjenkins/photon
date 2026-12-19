// A GUI cannot make a `CanEdit` for itself: only the core hands one out, on a row the user
// may edit. The constructor is only nameable with feature `implementor`.
use photon_api::capabilities::CanEdit;

fn forge() -> CanEdit {
    CanEdit::granted()
}

fn main() {}
