// A GUI crate must not be able to build a session: the only signed-out session it gets is
// the one the core returns, and every transition takes the session it came from. The
// constructors are only nameable with feature `implementor`.
use photon_api::session::{Session, SignedIn, SignedOut};

fn from_nothing() -> Session<SignedOut> {
    Session::signed_out()
}

fn without_the_core(signed_in: Session<SignedIn>) -> Session<SignedOut> {
    signed_in.left()
}

fn main() {}
