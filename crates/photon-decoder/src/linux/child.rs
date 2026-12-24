//! The decoder child: confine, then decode what arrives until the socket closes.
//!
//! Standard input is the socket and standard output the shared buffer, so nothing has to be
//! named on the command line and no descriptor number has to be trusted.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::fs::FileExt as _;
use std::process::ExitCode;

use photon_codec::h264_codec::H264Decoder;
use photon_codec::{AacDecoder, Mp3Decoder, OpusDecoder, Vp8Decoder};
use photon_types::{I420Frame, PlaintextMedia};
use rustix::net::{RecvFlags, SendFlags};

use super::confine::{ConfineError, confine, drop_inherited};
use crate::wire::{
    MAX_SAMPLES, MediaKind, REQUEST_BYTES, Refusal, Reply, Request, SetupStep, TrackCodec,
    picture_bytes,
};

/// Samples a second per channel, and channels, that every track is decoded to.
pub(crate) const SAMPLE_RATE: u32 = 48_000;
pub(crate) const CHANNELS: u16 = 2;

/// Run as a decoder child until Photon closes the socket.
#[must_use]
pub fn run(kind: MediaKind) -> ExitCode {
    let channel = match set_up(kind) {
        Ok((channel, ready)) => channel.reply(ready).map(|()| channel),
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
    match channel.and_then(|channel| serve(kind, &channel)) {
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

    /// Send any bytes at all, which only a child that misbehaves on purpose needs.
    ///
    /// # Errors
    ///
    /// As [`Self::reply`].
    pub fn send(&self, bytes: &[u8]) -> io::Result<()> {
        rustix::net::send(self.socket.as_fd(), bytes, SendFlags::NOSIGNAL)?;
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

type SetUp = Result<(Channel, Reply), (ConfineError, Option<Channel>)>;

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
    });
    match confine(kind) {
        Ok(layers) => Ok((channel, Reply::Ready { layers })),
        Err(error) => Err((error, Some(channel))),
    }
}

/// One track's decoder.
enum Decoder {
    Opus(Box<OpusDecoder>),
    Vp8(Vp8Decoder),
    H264(H264Decoder),
    Aac(Box<AacDecoder>),
    Mp3(Box<Mp3Decoder>),
    /// With the pictures that are out and were not asked for yet.
    H264File(H264Decoder, VecDeque<I420Frame>),
}

/// What one packet decoded to.
enum Decoded {
    Samples(Vec<f32>),
    Picture(I420Frame),
    Nothing,
}

impl Decoder {
    fn new(codec: TrackCodec) -> Result<Self, Refusal> {
        match codec {
            TrackCodec::Opus => OpusDecoder::new(SAMPLE_RATE, CHANNELS)
                .map(|decoder| Self::Opus(Box::new(decoder)))
                .map_err(|_| Refusal::Start),
            TrackCodec::Vp9 => Vp8Decoder::vp9()
                .map(Self::Vp8)
                .map_err(|_| Refusal::Start),
            TrackCodec::Vp8 => Vp8Decoder::new()
                .map(Self::Vp8)
                .map_err(|_| Refusal::Start),
            TrackCodec::H264 => H264Decoder::new()
                .map(Self::H264)
                .map_err(|_| Refusal::Start),
            TrackCodec::Aac => Ok(Self::Aac(Box::default())),
            TrackCodec::Mp3 => Ok(Self::Mp3(Box::default())),
            TrackCodec::H264File => H264Decoder::for_file()
                .map(|decoder| Self::H264File(decoder, VecDeque::new()))
                .map_err(|_| Refusal::Start),
        }
    }

    fn decode(&mut self, packet: &PlaintextMedia) -> Result<Decoded, Refusal> {
        let pictures = match self {
            Self::Opus(decoder) => {
                return decoder
                    .decode(packet, 960)
                    .map(|frame| Decoded::Samples(frame.data))
                    .map_err(|_| Refusal::Packet);
            }
            Self::Aac(decoder) => {
                return decoder
                    .decode(packet)
                    .map(|frame| Decoded::Samples(frame.data))
                    .map_err(|_| Refusal::Packet);
            }
            Self::Mp3(decoder) => {
                return decoder
                    .decode(packet)
                    .map(|frame| Decoded::Samples(frame.data))
                    .map_err(|_| Refusal::Packet);
            }
            Self::H264File(decoder, out) => {
                // Every picture is shown, so none is dropped for a newer one.
                let more = if !packet.as_bytes().is_empty() {
                    decoder.decode(packet)
                } else if out.is_empty() {
                    decoder.remaining()
                } else {
                    Ok(Vec::new())
                };
                out.extend(more.map_err(|_| Refusal::Packet)?);
                return Ok(out.pop_front().map_or(Decoded::Nothing, Decoded::Picture));
            }
            Self::Vp8(decoder) => decoder.decode(packet),
            Self::H264(decoder) => decoder.decode(packet),
        };
        // A slot shows only the newest picture, so an older one is not worth sending.
        pictures
            .map(|mut pictures| pictures.pop().map_or(Decoded::Nothing, Decoded::Picture))
            .map_err(|_| Refusal::Packet)
    }
}

fn serve(kind: MediaKind, channel: &Channel) -> io::Result<()> {
    let mut decoders: HashMap<u32, (TrackCodec, Decoder)> = HashMap::new();
    while let Some(request) = channel.next()? {
        match request {
            Request::Forget { track } => {
                decoders.remove(&track);
            }
            Request::Decode {
                seq,
                track,
                codec,
                len,
            } => {
                let packet = channel.read_packet(len)?;
                let decoded = decode(&mut decoders, track, codec, &packet);
                channel.reply(answer(kind, channel, seq, decoded)?)?;
            }
        }
    }
    Ok(())
}

fn decode(
    decoders: &mut HashMap<u32, (TrackCodec, Decoder)>,
    track: u32,
    codec: TrackCodec,
    packet: &PlaintextMedia,
) -> Result<Decoded, Refusal> {
    // A track that changes codec starts over.
    if decoders.get(&track).is_none_or(|(of, _)| *of != codec) {
        decoders.insert(track, (codec, Decoder::new(codec)?));
    }
    decoders
        .get_mut(&track)
        .ok_or(Refusal::Start)?
        .1
        .decode(packet)
}

/// Put what was decoded in the shared buffer and say what is there.
fn answer(
    kind: MediaKind,
    channel: &Channel,
    seq: u32,
    decoded: Result<Decoded, Refusal>,
) -> io::Result<Reply> {
    let refused = |refusal| Ok(Reply::Refused { seq, refusal });
    match decoded {
        Err(refusal) => refused(refusal),
        Ok(Decoded::Nothing) => Ok(Reply::Nothing { seq }),
        Ok(Decoded::Samples(samples)) => {
            let count = u32::try_from(samples.len()).unwrap_or(u32::MAX);
            if count > MAX_SAMPLES {
                return refused(Refusal::TooLarge);
            }
            let bytes: Vec<u8> = samples
                .iter()
                .flat_map(|sample| sample.to_le_bytes())
                .collect();
            channel.write_output(kind, &bytes)?;
            Ok(Reply::Samples {
                seq,
                samples: count,
            })
        }
        Ok(Decoded::Picture(picture)) => {
            let (width, height) = (picture.width(), picture.height());
            let strides = u32::try_from(picture.y_stride())
                .ok()
                .zip(u32::try_from(picture.uv_stride()).ok());
            let Some((y_stride, uv_stride)) = strides else {
                return refused(Refusal::TooLarge);
            };
            let bytes = picture_bytes(width, height, y_stride, uv_stride, kind.output_room())
                .and_then(|bytes| usize::try_from(bytes).ok());
            let data = picture.into_data();
            let Some(data) = bytes.and_then(|bytes| data.get(..bytes)) else {
                return refused(Refusal::TooLarge);
            };
            channel.write_output(kind, data)?;
            Ok(Reply::Picture {
                seq,
                width,
                height,
                y_stride,
                uv_stride,
            })
        }
    }
}
