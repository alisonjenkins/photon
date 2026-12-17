//! Constitution IV: a call key never reaches a log, at any level, through the whole exchange:
//! our key on join, a rotation, a key from a peer, and a key event that is refused.
//!
//! The subscriber here is unfiltered and has no redaction layer, so what it captures is what the
//! code itself emits. It is the process's global subscriber, so this is the only test in this file.
#![cfg(feature = "fake")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, ROOM, run_for, wait_for};

use std::fmt::Write as _;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use elementium_matrixrtc::keys::{CallKey, EVENT_TYPE, Recipient, key_content};
use elementium_matrixrtc::to_device::ReceivedToDevice;
use elementium_platform::call_media::ParticipantId;
use photon_core::call::owner::fake::FakeCallHarness;
use tracing_subscriber::fmt::MakeWriter;

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Sink {
    fn text(&self) -> String {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

impl io::Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl MakeWriter<'_> for Sink {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        self.clone()
    }
}

fn peer(user: &str, device: &str) -> ParticipantId {
    ParticipantId {
        user_id: format!("@{user}:example.test"),
        device_id: device.to_owned(),
    }
}

/// Every spelling of `bytes` a careless log line could use.
fn spellings(bytes: &[u8]) -> Vec<String> {
    // Unpadded base64 is a prefix of the padded form, so one check covers both.
    let unpadded = CallKey::from_bytes(bytes.to_vec())
        .expose_base64()
        .to_string();
    let hex = bytes.iter().fold(String::new(), |mut acc, b| {
        let _ = write!(acc, "{b:02x}");
        acc
    });
    vec![
        unpadded,
        hex,
        format!("{bytes:?}"),
        // The leading bytes are enough to catch a partial dump.
        bytes
            .iter()
            .take(6)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", "),
    ]
}

#[test]
fn no_key_bytes_reach_the_logs_through_join_rotation_receive_and_refusal() {
    let sink = Sink::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(sink.clone())
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .finish();
    tracing::subscriber::set_global_default(subscriber).expect("first subscriber in this process");

    let stays = peer("peer", "PEERDEVICE");
    let leaves = peer("gone", "GONEDEVICE");
    let harness = FakeCallHarness::new(vec![stays.clone(), leaves]);
    let _call = Call::connected(&harness);
    assert!(wait_for(|| harness.sent().len() == 2));

    harness.set_participants(vec![stays.clone()]);
    assert!(wait_for(|| harness.frame_keys().len() == 2));

    let theirs = CallKey::from_bytes(vec![0x5A, 0xC3, 0x99, 0x17, 0xE4, 0x0B, 0x6D, 0x21]);
    let content = key_content(
        ROOM,
        &Recipient::new(&stays.user_id, &stays.device_id),
        7,
        &theirs,
    );
    assert!(harness.deliver(ReceivedToDevice {
        event_type: EVENT_TYPE.to_owned(),
        user_id: stays.user_id.clone(),
        device_id: stays.device_id.clone(),
        content,
    }));
    assert!(wait_for(|| harness.frame_keys().len() == 3));

    let refused = CallKey::from_bytes(vec![0xD1, 0x42, 0x8E, 0x70, 0x33, 0xAA, 0x5F, 0x04]);
    let bad = key_content(
        ROOM,
        &Recipient::new("@other:example.test", "OTHERDEVICE"),
        9,
        &refused,
    );
    assert!(harness.deliver(ReceivedToDevice {
        event_type: EVENT_TYPE.to_owned(),
        user_id: stays.user_id.clone(),
        device_id: stays.device_id,
        content: bad,
    }));
    // The owner has to read the refused event; give it a moment, then look at the logs.
    run_for(Duration::from_millis(400));

    let logs = sink.text();
    assert!(
        logs.contains("call key"),
        "the exchange logged nothing, so this proves nothing: {logs}"
    );
    let mut keys: Vec<Vec<u8>> = harness
        .frame_keys()
        .into_iter()
        .map(|installed| installed.bytes)
        .collect();
    keys.push(theirs.expose_bytes().to_vec());
    keys.push(refused.expose_bytes().to_vec());
    for key in &keys {
        for spelling in spellings(key) {
            assert!(!logs.contains(&spelling), "a key leaked as {spelling:?}");
        }
    }
}
