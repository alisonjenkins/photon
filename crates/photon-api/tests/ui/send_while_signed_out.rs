// Sending needs a signed-in session: a GUI that holds only a signed-out one cannot send.
use photon_api::session::{Session, SignedOut};
use photon_api::timeline::{OutgoingMessage, TimelineApi};

fn send_signed_out<T: TimelineApi>(timeline: &T, session: &Session<SignedOut>) {
    drop(timeline.send(session, OutgoingMessage::default()));
}

fn main() {}
