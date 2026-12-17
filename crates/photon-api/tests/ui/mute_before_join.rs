// A microphone is muted in a joined call: an idle call has none to mute.
use photon_api::calls::{Call, CallApi, Idle};

fn mute_idle<T: CallApi>(calls: &T, call: &Call<Idle>) {
    calls.set_microphone_muted(call, true);
}

fn main() {}
