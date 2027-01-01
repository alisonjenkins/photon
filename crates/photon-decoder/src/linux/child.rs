//! The decoder child: confine, then decode what arrives until the socket closes.
//!
//! Standard input is the socket and standard output the shared buffer, so nothing has to be
//! named on the command line and no descriptor number has to be trusted.

use std::collections::HashMap;
#[cfg(target_os = "android")]
use std::convert::Infallible;
use std::fs::File;
use std::io::{self, IoSlice};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::os::unix::fs::FileExt as _;
use std::process::ExitCode;
use std::sync::Arc;

#[cfg(target_os = "linux")]
use photon_codec::VideoDecoder;
#[cfg(target_os = "linux")]
use photon_codec::vaapi::Display;
#[cfg(target_os = "linux")]
use photon_codec::vaapi::h264_decode::H264Decoder as CardDecoder;
#[cfg(target_os = "linux")]
use photon_codec::vaapi::status::Status;
use photon_types::PlaintextMedia;
#[cfg(target_os = "linux")]
use photon_types::dmabuf::{DmaBufLease, DmaBufPlane, LeaseKey};
use photon_types::dmabuf::MAX_PLANES;
use rustix::net::{RecvFlags, SendAncillaryBuffer, SendAncillaryMessage, SendFlags};

#[cfg(target_os = "linux")]
use super::card;
use super::confine::{ConfineError, confine, drop_inherited};
#[cfg(target_os = "linux")]
use super::lent::is_plain;
#[cfg(target_os = "linux")]
use super::trap;
#[cfg(target_os = "linux")]
use crate::decode::newest;
use crate::decode::{Decoded, SoftwareDecoder, answer};
#[cfg(target_os = "linux")]
use crate::wire::LentPlane;
use crate::wire::{
    LentPicture, MediaKind, REQUEST_BYTES, Refusal, Reply, Request, SetupStep, TrackCodec,
};

/// There is no graphics card's decoder on Android, so nothing is ever one of these.
#[cfg(target_os = "android")]
type Display = Infallible;

/// Run as a decoder child until Photon closes the socket.
pub fn run(kind: MediaKind) -> ExitCode {
    let channel = match set_up(kind) {
        Ok((channel, ready, card)) => channel.reply(ready).map(|()| (channel, card)),
        Err((error, channel)) => {
            if let Some(channel) = channel {
                // Nobody is left to tell if this fails too; the exit code still says it.
                let _ = channel.reply(Reply::SetupFailed {
                    step: error.step,
                    errno: errno_of(&error.source),
                });
            }
            return ExitCode::from(3);
        }
    };
    match channel.and_then(|(channel, card)| serve(kind, &channel, card.as_ref())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(4),
    }
}

fn errno_of(error: &io::Error) -> u32 {
    error
        .raw_os_error()
        .and_then(|errno| u32::try_from(errno).ok())
        .unwrap_or(0)
}

/// Both ends of the conversation with Photon.
pub struct Channel {
    socket: OwnedFd,
    buffer: File,
}

impl Channel {
    /// Take over standard input and output, which then lead nowhere, so a library that
    /// prints cannot write into the shared buffer.
    ///
    /// # Errors
    ///
    /// The system's error if the descriptors cannot be duplicated.
    pub fn from_standard_streams() -> io::Result<Self> {
        let socket = rustix::stdio::stdin().try_clone_to_owned()?;
        let buffer = File::from(rustix::stdio::stdout().try_clone_to_owned()?);
        rustix::stdio::dup2_stdin(rustix::stdio::stderr())?;
        rustix::stdio::dup2_stdout(rustix::stdio::stderr())?;
        Ok(Self { socket, buffer })
    }

    /// # Errors
    ///
    /// The system's error, when Photon is gone.
    pub fn reply(&self, reply: Reply) -> io::Result<()> {
        self.send(&reply.to_bytes())
    }

    /// From now on, say on this channel which forbidden call ends the child.
    ///
    /// # Errors
    ///
    /// The system's error if the signal handler cannot be installed.
    #[cfg(target_os = "linux")]
    pub fn report_forbidden_calls(&self) -> io::Result<()> {
        trap::report_on(self.socket.as_fd())
    }

    /// Send any bytes at all, which only a child that misbehaves on purpose needs.
    ///
    /// # Errors
    ///
    /// As [`Self::reply`].
    pub fn send(&self, bytes: &[u8]) -> io::Result<()> {
        rustix::net::send(self.socket.as_fd(), bytes, SendFlags::NOSIGNAL)?;
        Ok(())
    }

    /// Lend Photon `picture`, which is in `buffers`.
    ///
    /// # Errors
    ///
    /// As [`Self::reply`].
    pub fn lend(
        &self,
        seq: u32,
        picture: LentPicture,
        buffers: &[BorrowedFd<'_>],
    ) -> io::Result<()> {
        let bytes = Reply::Lent { seq, picture }.to_bytes();
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_PLANES))];
        let mut attached = SendAncillaryBuffer::new(&mut space);
        if !attached.push(SendAncillaryMessage::ScmRights(buffers)) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let bytes = [IoSlice::new(&bytes)];
        rustix::net::sendmsg(&self.socket, &bytes, &mut attached, SendFlags::NOSIGNAL)?;
        Ok(())
    }

    /// The next request, or `None` once Photon has closed the socket.
    ///
    /// # Errors
    ///
    /// The system's error, or [`io::ErrorKind::InvalidData`] for bytes that are no request.
    pub fn next(&self) -> io::Result<Option<Request>> {
        let mut bytes = [0; REQUEST_BYTES];
        let got = loop {
            match rustix::net::recv(self.socket.as_fd(), &mut bytes, RecvFlags::empty()) {
                Err(rustix::io::Errno::INTR) => {}
                result => break result?.0,
            }
        };
        if got == 0 {
            return Ok(None);
        }
        Request::from_bytes(bytes.get(..got).unwrap_or_default())
            .map(Some)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    fn read_packet(&self, len: u32) -> io::Result<PlaintextMedia> {
        let len = usize::try_from(len).map_err(io::Error::other)?;
        let mut packet = vec![0; len];
        self.buffer.read_exact_at(&mut packet, 0)?;
        // Photon decrypts before it sends; see `SandboxedDecoders`.
        Ok(PlaintextMedia::from_decrypted(packet))
    }

    /// Write `bytes` where Photon looks for what a packet of `kind` decoded to.
    ///
    /// # Errors
    ///
    /// The system's error; the buffer cannot grow.
    pub fn write_output(&self, kind: MediaKind, bytes: &[u8]) -> io::Result<()> {
        self.buffer
            .write_all_at(bytes, u64::from(kind.packet_room()))
    }
}

type SetUp = Result<(Channel, Reply, Option<Arc<Display>>), (ConfineError, Option<Channel>)>;

fn set_up(kind: MediaKind) -> SetUp {
    drop_inherited().map_err(|error| (error, Channel::from_standard_streams().ok()))?;
    let channel = Channel::from_standard_streams().map_err(|source| {
        let step = SetupStep::Descriptors;
        (ConfineError { step, source }, None)
    })?;
    // Seen in `top`; a child is otherwise called "exe". Only a label, so a failure is nothing.
    let _ = rustix::thread::set_name(match kind {
        MediaKind::Audio => c"photon-audio",
        MediaKind::Video => c"photon-video",
        MediaKind::VideoOnCard => c"photon-card",
    });
    let card = match kind {
        MediaKind::Audio | MediaKind::Video => None,
        #[cfg(target_os = "android")]
        MediaKind::VideoOnCard => {
            let step = SetupStep::Syscalls;
            let source = io::ErrorKind::Unsupported.into();
            return Err((ConfineError { step, source }, Some(channel)));
        }
        #[cfg(target_os = "linux")]
        MediaKind::VideoOnCard => match open_card(&channel) {
            Ok(card) => Some(card),
            Err(error) => return Err((error, Some(channel))),
        },
    };
    match confine(kind) {
        Ok(layers) => Ok((channel, Reply::Ready { layers }, card)),
        Err(error) => Err((error, Some(channel))),
    }
}

#[cfg(target_os = "linux")]
fn open_card(channel: &Channel) -> Result<Arc<Display>, ConfineError> {
    channel
        .report_forbidden_calls()
        .map_err(|source| ConfineError {
            step: SetupStep::Syscalls,
            source,
        })?;
    card::open()
}

/// One track's decoder.
enum Decoder {
    Software(SoftwareDecoder),
    #[cfg(target_os = "linux")]
    OnCard(Box<CardDecoder>),
}

/// What one packet decoded to.
enum Outcome {
    Copied(Decoded),
    #[cfg(target_os = "linux")]
    Lent(DmaBufLease),
}

impl Decoder {
    /// With a `card`, only what the card decodes.
    fn new(codec: TrackCodec, card: Option<&Arc<Display>>) -> Result<Self, Refusal> {
        let Some(card) = card else {
            return SoftwareDecoder::new(codec).map(Self::Software);
        };
        #[cfg(target_os = "android")]
        match Arc::unwrap_or_clone(Arc::clone(card)) {}
        #[cfg(target_os = "linux")]
        if codec != TrackCodec::H264 {
            return Err(Refusal::Start);
        }
        #[cfg(target_os = "linux")]
        CardDecoder::on(Arc::clone(card))
            .map(|decoder| Self::OnCard(Box::new(decoder)))
            .map_err(|_| Refusal::Start)
    }

    #[cfg_attr(
        target_os = "android",
        allow(unused_variables, reason = "only a card lends")
    )]
    fn decode(&mut self, packet: &PlaintextMedia, lend: bool) -> Result<Outcome, Refusal> {
        match self {
            Self::Software(decoder) => decoder.decode(packet).map(Outcome::Copied),
            #[cfg(target_os = "linux")]
            Self::OnCard(decoder) if lend => {
                decode_to_lend(decoder, packet).map_err(|_| Refusal::Packet)
            }
            #[cfg(target_os = "linux")]
            Self::OnCard(decoder) => {
                newest(VideoDecoder::decode(decoder.as_mut(), packet)).map(Outcome::Copied)
            }
        }
    }
}

/// Lend the newest picture, or copy it out when Photon would not take it or still has as many
/// as the decoder can spare.
#[cfg(target_os = "linux")]
fn decode_to_lend(decoder: &mut CardDecoder, packet: &PlaintextMedia) -> Result<Outcome, Status> {
    let mut pictures = decoder.decode_packet_on_gpu(packet.as_bytes())?;
    let Some(newest) = pictures.len().checked_sub(1) else {
        return Ok(Outcome::Copied(Decoded::Nothing));
    };
    match pictures.lease(newest) {
        Ok(lease) if is_plain(lease.layout().modifier) => Ok(Outcome::Lent(lease)),
        _ => pictures
            .read_back(newest)
            .map(|picture| Outcome::Copied(Decoded::Picture(picture))),
    }
}

fn serve(kind: MediaKind, channel: &Channel, card: Option<&Arc<Display>>) -> io::Result<()> {
    let mut decoders: HashMap<u32, (TrackCodec, Decoder)> = HashMap::new();
    // Pictures Photon has, by track. Dropping one frees its surface for the next.
    #[cfg(target_os = "linux")]
    let mut lent: HashMap<u32, Vec<DmaBufLease>> = HashMap::new();
    while let Some(request) = channel.next()? {
        match request {
            Request::Forget { track } => {
                decoders.remove(&track);
                #[cfg(target_os = "linux")]
                lent.remove(&track);
            }
            // Nothing was lent, so nothing comes back.
            #[cfg(target_os = "android")]
            Request::Return { .. } => {}
            #[cfg(target_os = "linux")]
            Request::Return {
                track,
                generation,
                surface,
            } => {
                let key = LeaseKey {
                    generation: generation.into(),
                    surface,
                };
                if let Some(lent) = lent.get_mut(&track) {
                    lent.retain(|lease| lease.key() != key);
                }
            }
            Request::Decode {
                seq,
                track,
                codec,
                len,
                lend,
            } => {
                let packet = channel.read_packet(len)?;
                let reply = |decoded| {
                    let write = |bytes: &[u8]| channel.write_output(kind, bytes);
                    channel.reply(answer(kind, seq, decoded, write)?)
                };
                let decoded = decode(&mut decoders, card, (track, codec), (&packet, lend));
                match decoded {
                    #[cfg(target_os = "linux")]
                    Ok(Outcome::Lent(lease)) => {
                        let Some(picture) = description(&lease) else {
                            let refusal = Refusal::Packet;
                            channel.reply(Reply::Refused { seq, refusal })?;
                            continue;
                        };
                        let buffers: Vec<_> =
                            (0..MAX_PLANES).map_while(|at| lease.fd(at)).collect();
                        channel.lend(seq, picture, &buffers)?;
                        lent.entry(track).or_default().push(lease);
                    }
                    Ok(Outcome::Copied(decoded)) => reply(Ok(decoded))?,
                    Err(refusal) => reply(Err(refusal))?,
                }
            }
        }
    }
    Ok(())
}

fn decode(
    decoders: &mut HashMap<u32, (TrackCodec, Decoder)>,
    card: Option<&Arc<Display>>,
    (track, codec): (u32, TrackCodec),
    (packet, lend): (&PlaintextMedia, bool),
) -> Result<Outcome, Refusal> {
    // A track that changes codec starts over.
    if decoders.get(&track).is_none_or(|(of, _)| *of != codec) {
        decoders.insert(track, (codec, Decoder::new(codec, card)?));
    }
    decoders
        .get_mut(&track)
        .ok_or(Refusal::Start)?
        .1
        .decode(packet, lend)
}

/// What Photon needs to know of a picture it is lent, or `None` if it cannot be said.
#[cfg(target_os = "linux")]
fn description(lease: &DmaBufLease) -> Option<LentPicture> {
    let layout = lease.layout();
    let &[y, uv] = lease.planes() else {
        return None;
    };
    let plane = |plane: DmaBufPlane| {
        Some(LentPlane {
            object: u32::try_from(plane.object).ok()?,
            offset: plane.offset,
            pitch: plane.pitch,
        })
    };
    Some(LentPicture {
        width: layout.width,
        height: layout.height,
        modifier: layout.modifier,
        planes: [plane(y)?, plane(uv)?],
        generation: u32::try_from(lease.key().generation).ok()?,
        surface: lease.key().surface,
    })
}
