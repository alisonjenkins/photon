//! A decoder child that an attacker controls answers with any bytes at all. Photon must not
//! crash, and whatever it takes for a picture or for sound must be one.
#![no_main]

use std::sync::Arc;
use std::time::Duration;

use libfuzzer_sys::fuzz_target;
use photon_decoder::host::{DecoderHost, Output};
use photon_decoder::link::{ChildEnd, DecoderLink, DecoderSandbox, LinkError, SpawnError, Started};
use photon_decoder::wire::{
    Layers, MAX_SAMPLES, MAX_SIDE, MediaKind, REPLY_BYTES, Reply, Request, TrackCodec,
};

/// Every child reads its answers from the same script.
struct Hostile(Vec<u8>);

impl DecoderSandbox for Hostile {
    fn spawn(&self, kind: MediaKind) -> Result<Started, SpawnError> {
        Ok(Started {
            link: Box::new(Line {
                kind,
                script: self.0.clone(),
                read: 0,
            }),
            layers: Layers::SYSCALLS,
        })
    }
}

struct Line {
    kind: MediaKind,
    script: Vec<u8>,
    read: usize,
}

impl DecoderLink for Line {
    fn send(&mut self, _: Request, _: &[u8]) -> Result<(), LinkError> {
        Ok(())
    }

    fn receive(&mut self, _: Duration) -> Result<Reply, LinkError> {
        let rest = &self.script[self.read.min(self.script.len())..];
        let message = &rest[..rest.len().min(REPLY_BYTES)];
        self.read += REPLY_BYTES;
        let reply = Reply::from_bytes(message)?;
        assert_eq!(reply.to_bytes(), message, "what parses is what is written");
        Ok(reply)
    }

    fn output(&mut self, len: u32) -> Result<Vec<u8>, LinkError> {
        assert!(
            len <= self.kind.output_room(),
            "read past the shared buffer"
        );
        // The samples are the script too, so that some are not numbers.
        let mut bytes = vec![0; len as usize];
        for (to, from) in bytes.iter_mut().zip(&self.script) {
            *to = *from;
        }
        Ok(bytes)
    }

    fn end(&mut self) -> ChildEnd {
        ChildEnd::Unknown
    }
}

fuzz_target!(|script: &[u8]| {
    for (kind, codec) in [
        (MediaKind::Audio, TrackCodec::Opus),
        (MediaKind::Video, TrackCodec::Vp8),
        (MediaKind::VideoOnCard, TrackCodec::H264),
    ] {
        let host = DecoderHost::new(Arc::new(Hostile(script.to_vec())), kind);
        let mut track = host.track(codec);
        for _ in 0..4 {
            match track.decode(b"packet") {
                Ok(Output::Picture(picture)) => {
                    assert_ne!(kind, MediaKind::Audio);
                    assert!((1..=MAX_SIDE).contains(&picture.width()));
                    assert!((1..=MAX_SIDE).contains(&picture.height()));
                }
                Ok(Output::Lent(_)) => panic!("no buffer came with it"),
                Ok(Output::Samples(samples)) => {
                    assert_eq!(kind, MediaKind::Audio);
                    assert!(samples.len() <= MAX_SAMPLES as usize);
                    assert!(samples.iter().all(|sample| sample.is_finite()));
                }
                Ok(Output::Nothing) | Err(_) => {}
            }
        }
    }
});
