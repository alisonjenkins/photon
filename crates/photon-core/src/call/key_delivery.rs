//! Sends the call's frame keys beside the call's own loop.
//!
//! In a call of many people one leave means a new key for all of them, and a homeserver can take
//! long over it. The loop only says who needs which key and hears later how it went, so a mute, a
//! leave or somebody else's key never waits for a homeserver. Sends run side by side, for the
//! same reason: one that hangs must not hold up the next key.

use std::sync::Arc;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt as _;
use photon_matrixrtc::keys::{KeySend, Recipient};
use photon_matrixrtc::to_device::{ToDeviceError, ToDevicePort};
use tracing::Instrument as _;

use super::keys::{KeyClock, Timed};

/// A key send that is over, and who missed the key.
#[derive(Debug)]
pub struct KeySent {
    pub send: KeySend,
    pub outcome: Result<Vec<Recipient>, ToDeviceError>,
}

/// The call loop's ends of the lines to what sends its keys.
#[derive(Debug)]
pub struct KeyLines {
    /// Takes the keys to send.
    pub queue: UnboundedSender<KeySend>,
    /// Says how each went.
    pub sent: UnboundedReceiver<KeySent>,
}

/// The lines, and what sends the keys put on them until the call lets go of them. It has to be
/// polled beside the call.
pub fn start<T: ToDevicePort>(
    port: Arc<T>,
    clock: Arc<dyn KeyClock>,
) -> (KeyLines, impl Future<Output = ()>) {
    let (queue, queued) = unbounded();
    let (tell, sent) = unbounded();
    let sending = async move {
        queued
            .for_each_concurrent(None, |send| async {
                let sent = deliver(&*port, &*clock, send).await;
                // The call may be over by now, and wants to hear nothing more.
                let _ = tell.unbounded_send(sent);
            })
            .await;
    };
    (KeyLines { queue, sent }, sending)
}

/// Sends one key to everyone it is for, and gives it up when the homeserver does not answer.
pub async fn deliver<T: ToDevicePort>(port: &T, clock: &dyn KeyClock, send: KeySend) -> KeySent {
    let outcome = Timed::new(port, clock)
        .send_batch(send.batch.clone())
        .instrument(send.span.clone())
        .await;
    KeySent { send, outcome }
}
