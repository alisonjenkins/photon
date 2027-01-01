//! The decoder child's work where all decoding is in software: decode what arrives until
//! Photon closes the line.

use std::collections::HashMap;
use std::io;

use photon_types::PlaintextMedia;

use crate::decode::{SoftwareDecoder, answer};
use crate::wire::{MediaKind, Refusal, Reply, Request, TrackCodec};

/// The child's end of the line to Photon.
pub trait Line {
    /// The next request, or `None` once Photon has closed the line.
    fn next(&self) -> io::Result<Option<Request>>;

    /// The `len` bytes that Photon put in the shared buffer.
    fn packet(&self, len: u32) -> io::Result<Vec<u8>>;

    /// Write `bytes` where Photon looks for what a packet of `kind` decoded to.
    fn write_output(&self, kind: MediaKind, bytes: &[u8]) -> io::Result<()>;

    fn reply(&self, reply: Reply) -> io::Result<()>;
}

pub fn serve(kind: MediaKind, line: &impl Line) -> io::Result<()> {
    let mut decoders: HashMap<u32, (TrackCodec, SoftwareDecoder)> = HashMap::new();
    while let Some(request) = line.next()? {
        match request {
            Request::Forget { track } => {
                decoders.remove(&track);
            }
            // Nothing is lent here.
            Request::Return { .. } => {}
            Request::Decode {
                seq,
                track,
                codec,
                len,
                lend: _,
                lost,
            } => {
                // Photon decrypts before it sends; see `SandboxedDecoders`.
                let packet = PlaintextMedia::from_decrypted(line.packet(len)?);
                let decoded = decoder(&mut decoders, track, codec)
                    .and_then(|decoder| decoder.decode(&packet, lost));
                let reply = answer(kind, seq, decoded, |bytes| line.write_output(kind, bytes))?;
                line.reply(reply)?;
            }
        }
    }
    Ok(())
}

/// The track's decoder. A track that changes codec starts over.
fn decoder(
    decoders: &mut HashMap<u32, (TrackCodec, SoftwareDecoder)>,
    track: u32,
    codec: TrackCodec,
) -> Result<&mut SoftwareDecoder, Refusal> {
    if decoders.get(&track).is_none_or(|(of, _)| *of != codec) {
        decoders.insert(track, (codec, SoftwareDecoder::new(codec)?));
    }
    decoders
        .get_mut(&track)
        .map(|(_, decoder)| decoder)
        .ok_or(Refusal::Start)
}
