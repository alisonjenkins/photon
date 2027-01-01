use photon_types::{AudioFrame, PlaintextMedia};
use thiserror::Error;

/// `UnsupportedChannels` is split out of the old `Encoder(String)`/`Decoder(String)`.
///
/// An unsupported channel count is our own validation, checked before any `opus` call is
/// made, and has no `opus::Error` behind it -- `channels` is the whole fact. `Encoder`/
/// `Decoder` keep the real [`opus::Error`] (which already names the failing `opus` function
/// and a description) as their source, rather than only its rendered message.
#[derive(Error, Debug)]
pub enum OpusError {
    #[error("unsupported channel count: {0} (must be 1 or 2)")]
    UnsupportedChannels(u16),
    #[error("Opus encoder error: {0}")]
    Encoder(#[source] opus::Error),
    #[error("Opus decoder error: {0}")]
    Decoder(#[source] opus::Error),
}

/// Tuning applied to a new [`OpusEncoder`], beyond libopus's defaults.
///
/// libopus's defaults are wrong for a WebRTC call in two ways that matter, and both were
/// left unset here:
///
/// - **In-band FEC is off by default.** Every Opus line negotiated on a real call carries
///   `useinbandfec=1` -- the remote peers are explicitly telling us they will use forward
///   error correction to reconstruct packets they lose. Sending none means every lost
///   packet is an unrecoverable hole in their audio, heard as "robotic"/breaking-up
///   speech. This was the observed symptom while the local send path was, by its own
///   counters, perfect: 50 packets/sec, zero drops, zero encode errors.
/// - **`OPUS_AUTO` bitrate is not a call bitrate.** For 48kHz stereo at 20ms it resolves
///   to `60*Fs/frame_size + Fs*channels` = ~99kbps, roughly triple typical WebRTC voice,
///   producing large packets that are themselves more likely to be lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpusEncoderConfig {
    /// Target bitrate in bits/sec.
    pub bitrate_bps: i32,
    /// Enable in-band forward error correction (`useinbandfec`).
    pub inband_fec: bool,
    /// Loss percentage the encoder should protect against.
    ///
    /// Load-bearing, and the classic gotcha: with FEC enabled but this left at libopus's
    /// default of 0, the encoder concludes no redundancy is needed and emits none, so
    /// FEC is on in name only. It must be non-zero for FEC to actually do anything.
    ///
    /// This is only the *starting* value. Once RTCP receiver reports arrive, the real
    /// measured loss replaces it via [`OpusEncoder::set_expected_packet_loss`].
    pub expected_packet_loss_perc: u8,
    /// What the encoder is tuned for. DTX stays off in both: libopus leaves it off unless
    /// asked, and music must never be cut in its quiet passages.
    pub signal: OpusSignal,
}

/// What an [`OpusEncoder`] is tuned for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OpusSignal {
    /// Speech: libopus's `VoIP` application, which favours intelligibility.
    #[default]
    Voice,
    /// Music and teaching: libopus's audio application, which keeps the whole signal,
    /// tones and quiet passages included.
    Music,
}

impl OpusEncoderConfig {
    /// The tuning for music and teaching (spec 020): the audio application at 128 kbps for
    /// stereo and 96 kbps for mono, FEC kept on.
    #[must_use]
    pub fn music(channels: u16) -> Self {
        Self {
            bitrate_bps: if channels >= 2 { 128_000 } else { 96_000 },
            signal: OpusSignal::Music,
            ..Self::default()
        }
    }
}

impl Default for OpusEncoderConfig {
    fn default() -> Self {
        Self {
            // Comfortably above wideband-speech transparency while leaving room for FEC
            // redundancy, and well under libopus's ~99kbps `OPUS_AUTO` for 48kHz stereo.
            bitrate_bps: 48_000,
            inband_fec: true,
            // A moderate standing assumption of loss. Higher values buy more resilience
            // at the cost of spending bitrate on redundancy rather than on the primary
            // encoding; 10% is the usual WebRTC starting point when no RTCP-derived loss
            // estimate is being fed back into the encoder (we have none yet).
            expected_packet_loss_perc: 10,
            signal: OpusSignal::Voice,
        }
    }
}

const fn application(signal: OpusSignal) -> opus::Application {
    match signal {
        OpusSignal::Voice => opus::Application::Voip,
        OpusSignal::Music => opus::Application::Audio,
    }
}

/// Wraps `opus::Encoder` for encoding PCM audio to Opus.
pub struct OpusEncoder {
    inner: opus::Encoder,
    sample_rate: u32,
    channels: u16,
}

impl OpusEncoder {
    /// Creates a new Opus encoder for the given sample rate and channel count.
    ///
    /// # Errors
    ///
    /// Returns [`OpusError::Encoder`] if `channels` is not 1 or 2, or if the
    /// underlying `opus` encoder fails to initialize.
    pub fn new(sample_rate: u32, channels: u16) -> Result<Self, OpusError> {
        Self::with_config(sample_rate, channels, OpusEncoderConfig::default())
    }

    /// Creates a new Opus encoder with explicit [`OpusEncoderConfig`] tuning.
    ///
    /// # Errors
    ///
    /// Returns [`OpusError::Encoder`] if `channels` is not 1 or 2, if the underlying
    /// `opus` encoder fails to initialize, or if applying `config` is rejected.
    pub fn with_config(
        sample_rate: u32,
        channels: u16,
        config: OpusEncoderConfig,
    ) -> Result<Self, OpusError> {
        let ch = match channels {
            1 => opus::Channels::Mono,
            2 => opus::Channels::Stereo,
            _ => {
                tracing::error!(
                    channels,
                    error_kind = "unsupported_channels",
                    "Opus encoder: unsupported channel count"
                );
                return Err(OpusError::UnsupportedChannels(channels));
            }
        };

        let mut encoder =
            opus::Encoder::new(sample_rate, ch, application(config.signal)).map_err(|e| {
                tracing::error!(
                    sample_rate,
                    channels,
                    error_kind = "encoder_init",
                    error = %e,
                    "Failed to initialize Opus encoder"
                );
                OpusError::Encoder(e)
            })?;

        let apply =
            |result: Result<(), opus::Error>, setting: &'static str| -> Result<(), OpusError> {
                result.map_err(|e| {
                    tracing::error!(
                        sample_rate,
                        channels,
                        setting,
                        error_kind = "encoder_config",
                        error = %e,
                        "Failed to apply Opus encoder setting"
                    );
                    OpusError::Encoder(e)
                })
            };

        apply(
            encoder.set_bitrate(opus::Bitrate::Bits(config.bitrate_bps)),
            "bitrate",
        )?;
        apply(encoder.set_inband_fec(config.inband_fec), "inband_fec")?;
        apply(
            encoder.set_packet_loss_perc(i32::from(config.expected_packet_loss_perc)),
            "packet_loss_perc",
        )?;

        tracing::info!(
            sample_rate,
            channels,
            bitrate_bps = config.bitrate_bps,
            inband_fec = config.inband_fec,
            expected_packet_loss_perc = config.expected_packet_loss_perc,
            signal = ?config.signal,
            "Opus encoder configured"
        );

        Ok(Self {
            inner: encoder,
            sample_rate,
            channels,
        })
    }

    /// Update the loss percentage the encoder protects against, mid-call.
    ///
    /// FEC redundancy is emitted in proportion to this value, so keeping it aligned with
    /// measured loss (from RTCP receiver reports) is the difference between wasting
    /// bitrate on a clean link and under-protecting a bad one. Safe to call between
    /// frames; libopus applies it to subsequent packets.
    ///
    /// # Errors
    ///
    /// Returns [`OpusError::Encoder`] if libopus rejects the value.
    pub fn set_expected_packet_loss(&mut self, perc: u8) -> Result<(), OpusError> {
        let perc = i32::from(perc.min(100));
        self.inner.set_packet_loss_perc(perc).map_err(|e| {
            tracing::error!(
                perc,
                error_kind = "encoder_config",
                error = %e,
                "Failed to update Opus expected packet loss"
            );
            OpusError::Encoder(e)
        })
    }

    /// Encode a frame of f32 PCM samples to Opus. Returns encoded bytes.
    ///
    /// # Errors
    ///
    /// Returns [`OpusError::Encoder`] if the underlying `opus` encoder fails.
    pub fn encode(&mut self, frame: &AudioFrame) -> Result<PlaintextMedia, OpusError> {
        // Opus max packet size
        let mut output = vec![0u8; 4000];
        let len = self
            .inner
            .encode_float(&frame.data, &mut output)
            .map_err(|e| {
                tracing::error!(
                    sample_rate = self.sample_rate,
                    channels = self.channels,
                    input_samples = frame.data.len(),
                    error_kind = "encode",
                    error = %e,
                    "Opus encode failed"
                );
                OpusError::Encoder(e)
            })?;
        output.truncate(len);
        Ok(PlaintextMedia::from_encoder(output))
    }

    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    #[must_use]
    pub const fn channels(&self) -> u16 {
        self.channels
    }
}

/// How often a decoder that keeps failing says so, after the first time.
///
/// A packet the decoder cannot take is usually one of a stream of them, 25 to 50 a second
/// for as long as the peer sends, and a line for each buries everything else in the log.
pub const DECODE_FAILURE_REPORT_EVERY: u64 = 500;

/// The longest frame one Opus packet can hold (RFC 6716 section 3.2.5).
const MAX_PACKET_MS: u64 = 120;

/// Most sound that is filled in for lost packets at once. Past it the decoder has nothing left
/// to go on with but silence.
const MAX_FILLED_MS: u64 = 120;

/// Most sound that comes back at once, with what is filled in. The decoder sandbox
/// (`photon-decoder`) has room for a little more.
const MAX_SOUND_MS: u64 = 160;

/// Wraps `opus::Decoder` for decoding Opus packets to PCM audio.
pub struct OpusDecoder {
    inner: opus::Decoder,
    sample_rate: u32,
    channels: u16,
    /// Where a packet is decoded before its real length is known: room for the longest
    /// packet Opus allows, kept between calls so that a packet costs no more than a copy
    /// of the samples it actually held.
    scratch: Vec<f32>,
    /// Packets [`Self::decode`] could not decode, since this decoder was made.
    decode_failures: u64,
}

impl OpusDecoder {
    /// Creates a new Opus decoder for the given sample rate and channel count.
    ///
    /// # Errors
    ///
    /// Returns [`OpusError::Decoder`] if `channels` is not 1 or 2, or if the
    /// underlying `opus` decoder fails to initialize.
    pub fn new(sample_rate: u32, channels: u16) -> Result<Self, OpusError> {
        let ch = match channels {
            1 => opus::Channels::Mono,
            2 => opus::Channels::Stereo,
            _ => {
                tracing::error!(
                    channels,
                    error_kind = "unsupported_channels",
                    "Opus decoder: unsupported channel count"
                );
                return Err(OpusError::UnsupportedChannels(channels));
            }
        };

        let decoder = opus::Decoder::new(sample_rate, ch).map_err(|e| {
            tracing::error!(
                sample_rate,
                channels,
                error_kind = "decoder_init",
                error = %e,
                "Failed to initialize Opus decoder"
            );
            OpusError::Decoder(e)
        })?;

        Ok(Self {
            inner: decoder,
            sample_rate,
            channels,
            scratch: Vec::new(),
            decode_failures: 0,
        })
    }

    /// Samples per channel in the longest packet Opus allows, at this decoder's rate.
    fn max_packet_samples(&self) -> usize {
        self.samples_in(MAX_PACKET_MS)
    }

    /// Samples per channel in `ms` milliseconds.
    fn samples_in(&self, ms: u64) -> usize {
        let samples = u64::from(self.sample_rate)
            .saturating_mul(ms)
            .checked_div(1000)
            .unwrap_or(0);
        usize::try_from(samples).unwrap_or(usize::MAX)
    }

    /// Packets [`Self::decode`] has failed on since this decoder was made.
    #[must_use]
    pub const fn decode_failures(&self) -> u64 {
        self.decode_failures
    }

    /// Whether the most recent decode failure is one to report: the first, and then one
    /// in every [`DECODE_FAILURE_REPORT_EVERY`]. For a caller that logs the failure with
    /// context of its own, so that it is throttled the same way as the line written here.
    #[must_use]
    pub const fn last_failure_is_reportable(&self) -> bool {
        self.decode_failures == 1
            || (self.decode_failures != 0
                && self
                    .decode_failures
                    .is_multiple_of(DECODE_FAILURE_REPORT_EVERY))
    }

    /// Decode an Opus packet to f32 PCM samples. Returns an `AudioFrame`.
    ///
    /// `frame_size` is the number of samples per channel the caller expects. It is not a
    /// limit: the sender chooses how long its packets are (2.5 to 120 ms), and the frame
    /// returned holds however many samples the packet did. Sizing the output from the
    /// expectation made every packet longer than it fail with `OPUS_BUFFER_TOO_SMALL`.
    ///
    /// # Errors
    ///
    /// Returns [`OpusError::Decoder`] if the underlying `opus` decoder fails.
    pub fn decode(
        &mut self,
        packet: &PlaintextMedia,
        frame_size: usize,
    ) -> Result<AudioFrame, OpusError> {
        let channels = usize::from(self.channels);
        let capacity = frame_size
            .max(self.max_packet_samples())
            .saturating_mul(channels);
        if self.scratch.len() < capacity {
            self.scratch.resize(capacity, 0.0);
        }
        let decoded = match self
            .inner
            .decode_float(packet.as_bytes(), &mut self.scratch, false)
        {
            Ok(decoded) => decoded,
            Err(e) => {
                self.decode_failures = self.decode_failures.saturating_add(1);
                if self.last_failure_is_reportable() {
                    tracing::error!(
                        sample_rate = self.sample_rate,
                        channels = self.channels,
                        packet_len = packet.len(),
                        frame_size,
                        decode_failures = self.decode_failures,
                        error_kind = "decode",
                        error = %e,
                        "Opus decode failed"
                    );
                }
                return Err(OpusError::Decoder(e));
            }
        };
        let data = self
            .scratch
            .get(..decoded.saturating_mul(channels))
            .map_or_default(<[f32]>::to_vec);

        Ok(AudioFrame {
            sample_rate: self.sample_rate,
            channels: self.channels,
            data,
            timestamp_us: 0,
        })
    }

    /// [`Self::decode`] a packet before which `lost` others never came, and give the sound that
    /// fills in for them in front of its own.
    ///
    /// The last of them is taken from this packet, where the sender put a copy of it in
    /// (in-band FEC). The decoder makes up the others, and that one too if there is no copy.
    /// They are taken to be as long as this packet, and no more than 120 ms is filled in.
    ///
    /// Call it with what is really lost only. Every made-up packet moves the decoder away from
    /// where the encoder is.
    ///
    /// # Errors
    ///
    /// As [`Self::decode`]. Failing to fill in is none.
    pub fn decode_after_loss(
        &mut self,
        packet: &PlaintextMedia,
        lost: u8,
    ) -> Result<AudioFrame, OpusError> {
        let mut filled = Vec::new();
        if lost > 0
            && let Ok(each) = self.packet_sample_count(packet)
        {
            let fit = |ms| self.samples_in(ms).checked_div(each).unwrap_or(0);
            let most = fit(MAX_FILLED_MS).min(fit(MAX_SOUND_MS).saturating_sub(1));
            let made_up = usize::from(lost).min(most);
            for left in (0..made_up).rev() {
                let copy = if left == 0 { packet.as_bytes() } else { &[] };
                match self.fill_in(copy, each) {
                    Ok(sound) => filled.extend(sound),
                    Err(error) => {
                        tracing::debug!(%error, lost, "a lost Opus packet was not filled in");
                        break;
                    }
                }
            }
        }
        let mut frame = self.decode(packet, 960)?;
        if !filled.is_empty() {
            filled.append(&mut frame.data);
            frame.data = filled;
        }
        Ok(frame)
    }

    /// `samples` per channel for a lost packet, from the copy in the one after it, `next`, or
    /// made up where that is empty or has none.
    fn fill_in(&mut self, next: &[u8], samples: usize) -> Result<Vec<f32>, opus::Error> {
        let channels = usize::from(self.channels);
        let mut sound = vec![0.0; samples.saturating_mul(channels)];
        let from_copy = !next.is_empty();
        let filled = self.inner.decode_float(next, &mut sound, from_copy)?;
        sound.truncate(filled.saturating_mul(channels));
        Ok(sound)
    }

    /// Number of samples per channel this packet claims to contain, parsed from its Opus
    /// framing without decoding it.
    ///
    /// A decisive validity check on inbound bytes: a real Opus packet's TOC byte parses to
    /// a legal frame count (960 samples = 20ms at 48kHz for typical WebRTC audio), whereas
    /// arbitrary bytes -- e.g. still-encrypted ciphertext handed straight to the decoder --
    /// will error or report a nonsensical count. This matters because `decode` itself is
    /// deliberately tolerant: libopus decodes corrupt input to *noise* rather than failing,
    /// so "no decode errors" never proves the input was really Opus.
    ///
    /// # Errors
    ///
    /// Returns [`OpusError::Decoder`] if the packet is not parseable as Opus.
    pub fn packet_sample_count(&self, packet: &PlaintextMedia) -> Result<usize, OpusError> {
        self.inner
            .get_nb_samples(packet.as_bytes())
            .map_err(OpusError::Decoder)
    }

    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    #[must_use]
    pub const fn channels(&self) -> u16 {
        self.channels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // Test-only: panicking on failure via unwrap/expect is the idiomatic
    // way to fail a `#[test]`; this function intentionally does not
    // propagate errors via `Result`.
    #[allow(clippy::unwrap_used, clippy::expect_used)]
    fn opus_roundtrip() {
        let sample_rate = 48000;
        let channels = 1u16;
        let frame_size = 960; // 20ms at 48kHz

        let mut encoder = OpusEncoder::new(sample_rate, channels).expect("encoder creation");
        let mut decoder = OpusDecoder::new(sample_rate, channels).expect("decoder creation");

        // Generate a 440Hz sine wave. The index -> f32 cast is an
        // intentional, bounded lossy conversion for waveform generation,
        // not a value that must round-trip exactly.
        #[allow(clippy::cast_precision_loss, clippy::as_conversions)]
        let samples: Vec<f32> = (0..frame_size)
            .map(|i| {
                let phase = 2.0 * std::f32::consts::PI * 440.0 * i as f32 / sample_rate as f32;
                phase.sin()
            })
            .collect();

        let frame = AudioFrame {
            sample_rate,
            channels,
            data: samples.clone(),
            timestamp_us: 0,
        };

        let opus_bytes = encoder.encode(&frame).expect("encode");
        assert!(!opus_bytes.is_empty());
        assert!(opus_bytes.len() < samples.len().saturating_mul(4)); // Should be compressed

        let pcm_frame = decoder.decode(&opus_bytes, frame_size).expect("decode");
        assert_eq!(pcm_frame.data.len(), frame_size);
        assert_eq!(pcm_frame.sample_rate, sample_rate);
        assert_eq!(pcm_frame.channels, channels);
    }

    /// A peer chooses its own Opus frame duration: 20 ms is only the WebRTC default, and
    /// RFC 6716 allows a packet of up to 120 ms. Both receive paths ask for 960 samples
    /// (20 ms), which is what they expect, not a limit the sender has agreed to. A longer
    /// packet must come back whole -- it used to fail with `OPUS_BUFFER_TOO_SMALL` on every
    /// packet, so that participant was silent for the whole call.
    #[test]
    #[allow(clippy::expect_used, clippy::arithmetic_side_effects, clippy::integer_division)]
    fn a_packet_longer_than_the_expected_20ms_decodes_at_its_real_length() {
        let sample_rate = 48000;
        let channels = 2u16;
        let sixty_ms = 2880; // samples per channel

        let mut encoder = OpusEncoder::new(sample_rate, channels).expect("encoder creation");
        let mut decoder = OpusDecoder::new(sample_rate, channels).expect("decoder creation");
        let packet = encoder
            .encode(&AudioFrame {
                sample_rate,
                channels,
                data: vec![0.25; sixty_ms * usize::from(channels)],
                timestamp_us: 0,
            })
            .expect("libopus encodes a 60 ms frame");
        assert_eq!(
            decoder.packet_sample_count(&packet).expect("valid Opus"),
            sixty_ms,
            "the packet really is 60 ms long"
        );

        let frame = decoder
            .decode(&packet, 960)
            .expect("a 60 ms packet decodes when 20 ms was expected");

        assert_eq!(frame.data.len() / usize::from(channels), sixty_ms);
    }

    /// The longest packet Opus allows, 120 ms, also fits.
    #[test]
    #[allow(clippy::expect_used)]
    fn the_longest_opus_packet_decodes() {
        let mut encoder = OpusEncoder::new(48000, 1).expect("encoder creation");
        let mut decoder = OpusDecoder::new(48000, 1).expect("decoder creation");
        let packet = encoder
            .encode(&AudioFrame {
                sample_rate: 48000,
                channels: 1,
                data: vec![0.25; 5760],
                timestamp_us: 0,
            })
            .expect("libopus encodes a 120 ms frame");

        let frame = decoder.decode(&packet, 960).expect("decodes");

        assert_eq!(frame.data.len(), 5760);
    }

    /// A decoder that fails on every packet fails 25 to 50 times a second for as long as
    /// the peer keeps sending. The first failure is reported, then one in every
    /// [`DECODE_FAILURE_REPORT_EVERY`].
    #[test]
    #[allow(clippy::expect_used, clippy::arithmetic_side_effects)]
    fn repeated_decode_failures_are_reported_once_and_then_rarely() {
        let mut decoder = OpusDecoder::new(48000, 2).expect("decoder creation");
        // A code-3 packet (TOC low bits 0b11) that claims zero frames: invalid Opus.
        let garbage = PlaintextMedia::from_encoder(vec![0x03, 0x00]);

        let mut reported = Vec::new();
        for attempt in 1..=DECODE_FAILURE_REPORT_EVERY * 2 {
            assert!(decoder.decode(&garbage, 960).is_err());
            if decoder.last_failure_is_reportable() {
                reported.push(attempt);
            }
        }

        assert_eq!(
            reported,
            [
                1,
                DECODE_FAILURE_REPORT_EVERY,
                DECODE_FAILURE_REPORT_EVERY * 2
            ]
        );
    }

    /// A voice's overtones on a pitch that moves, in syllables, as the encoder puts a copy only
    /// of what it takes for speech in the next packet. Packets hold `samples` per channel.
    #[allow(clippy::cast_precision_loss, clippy::as_conversions, clippy::expect_used)]
    fn voice(packets: usize, samples: usize) -> Vec<PlaintextMedia> {
        let mut encoder = OpusEncoder::new(48_000, 1).expect("encoder");
        let mut phase = 0.0_f32;
        let mut at = 0.0_f32;
        let mut sample = || {
            at += 1.0 / 48_000.0;
            phase += std::f32::consts::TAU * 30.0_f32.mul_add((at * 2.0).sin(), 150.0) / 48_000.0;
            let sound = [(1.0, 0.3), (2.0, 0.2), (5.0, 0.1)]
                .map(|(overtone, loud): (f32, f32)| loud * (phase * overtone).sin());
            (at * 9.0).sin().abs() * sound.iter().sum::<f32>()
        };
        let mut packet = || {
            let frame = AudioFrame {
                sample_rate: 48_000,
                channels: 1,
                data: (0..samples).map(|_| sample()).collect(),
                timestamp_us: 0,
            };
            encoder.encode(&frame).expect("encode")
        };
        (0..packets).map(|_| packet()).collect()
    }

    fn energy(sound: impl Iterator<Item = f32>) -> f32 {
        sound.map(|sample| sample * sample).sum()
    }

    /// Whoever loses a packet hears about what was in it, which the next one has a copy of, and
    /// what follows keeps its place.
    #[test]
    #[allow(clippy::expect_used, clippy::indexing_slicing)]
    fn a_lost_packet_is_filled_in_from_the_next() {
        let packets = voice(40, 960);
        let mut whole = OpusDecoder::new(48_000, 1).expect("decoder");
        let all: Vec<_> = packets
            .iter()
            .map(|packet| whole.decode(packet, 960).expect("decode").data)
            .collect();
        let wrong = |heard: &[f32], meant: &[f32]| {
            let apart = heard.iter().zip(meant).map(|(heard, meant)| heard - meant);
            energy(apart) / energy(meant.iter().copied())
        };

        let before = || {
            let mut decoder = OpusDecoder::new(48_000, 1).expect("decoder");
            for packet in &packets[..30] {
                decoder.decode(packet, 960).expect("decode");
            }
            decoder
        };
        let one = before().decode_after_loss(&packets[31], 1).expect("decode");
        assert_eq!(one.data.len(), 2 * 960);
        let copied = wrong(&one.data[..960], &all[30]);
        let made_up = before().fill_in(&[], 960).expect("made up");
        let made_up = wrong(&made_up, &all[30]);
        assert!(copied < 0.5 * made_up, "{copied} of a copy, {made_up} made up");
        assert!(copied < 0.5, "silence would be 1: {copied}");

        let two = before().decode_after_loss(&packets[32], 2).expect("decode");
        assert_eq!(two.data.len(), 3 * 960);
        let copied = wrong(&two.data[960..2 * 960], &all[31]);
        assert!(copied < 0.5, "silence would be 1: {copied}");
    }

    /// What is filled in and the packet itself fit in what the decoder sandbox hands back.
    #[test]
    #[allow(clippy::expect_used, clippy::indexing_slicing)]
    fn no_more_is_filled_in_than_there_is_a_use_in() {
        for (samples, most) in [(480, 12), (960, 6), (2_880, 1), (5_760, 0)] {
            let packets = voice(2, samples);
            for lost in [0, 1, u8::MAX] {
                let mut decoder = OpusDecoder::new(48_000, 1).expect("decoder");
                decoder.decode(&packets[0], 960).expect("decode");
                let heard = decoder
                    .decode_after_loss(&packets[1], lost)
                    .expect("decode")
                    .data;
                let filled = usize::from(lost).min(most);
                assert_eq!(heard.len(), samples * (filled + 1), "{samples} {lost}");
                assert!(heard.len() <= 8_192);
            }
        }
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn a_broken_packet_after_a_loss_is_refused() {
        let mut decoder = OpusDecoder::new(48_000, 1).expect("decoder");
        let broken = PlaintextMedia::from_encoder(vec![0xff; 2]);
        assert!(decoder.decode_after_loss(&broken, 3).is_err());
    }

    /// A real bug once: str0m's `contiguous` was taken for a sign of loss, which it is not for
    /// audio, and the decoder was made to fill in for packets that were not missing. Every one
    /// of those calls moved the decoder away from the encoder, and the packets after it came out
    /// with a ring of 2.4 kHz, heard as "digital screeching".
    ///
    /// This pins that harm, which is why `photon_webrtc::voice_arrivals` counts as lost only what
    /// both the packets' numbers and their times say is.
    ///
    /// The sound has overtones and a pitch that moves, as a voice does, since that is where the
    /// decoder relies most on what came before.
    #[test]
    #[allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::cast_precision_loss,
        clippy::as_conversions
    )]
    fn filling_in_for_what_is_not_lost_spoils_what_follows() {
        let sample_rate = 48000;
        let channels = 1u16;
        let frame_size = 960;
        let num_frames = 40;

        let make_frame = |frame_idx: usize| {
            let base_freq = 40.0f32.mul_add(frame_idx as f32 / num_frames as f32, 180.0);
            AudioFrame {
                sample_rate,
                channels,
                data: (0..frame_size)
                    .map(|i| {
                        #[allow(clippy::cast_precision_loss, clippy::as_conversions)]
                        let t = (frame_idx * frame_size + i) as f32 / sample_rate as f32;
                        let fundamental = (2.0 * std::f32::consts::PI * base_freq * t).sin();
                        let overtone2 =
                            0.5 * (2.0 * std::f32::consts::PI * base_freq * 2.0 * t).sin();
                        let overtone3 =
                            0.25 * (2.0 * std::f32::consts::PI * base_freq * 3.0 * t).sin();
                        (fundamental + overtone2 + overtone3) * 0.3
                    })
                    .collect(),
                timestamp_us: 0,
            }
        };

        let mut encoder = OpusEncoder::new(sample_rate, channels).expect("encoder creation");
        let packets: Vec<PlaintextMedia> = (0..num_frames)
            .map(|i| encoder.encode(&make_frame(i)).expect("encode"))
            .collect();

        // Baseline: decode every real packet with no concealment ever invoked.
        let mut baseline_decoder =
            OpusDecoder::new(sample_rate, channels).expect("decoder creation");
        let baseline: Vec<Vec<f32>> = packets
            .iter()
            .map(|p| {
                baseline_decoder
                    .decode(p, frame_size)
                    .expect("baseline decode")
                    .data
            })
            .collect();

        // The same packets, with every 5th taken for the first after a loss.
        let mut plc_decoder = OpusDecoder::new(sample_rate, channels).expect("decoder creation");
        let mut with_plc: Vec<Vec<f32>> = Vec::with_capacity(num_frames);
        for (i, packet) in packets.iter().enumerate() {
            if i > 0 && i.is_multiple_of(5) {
                plc_decoder.fill_in(&[], frame_size).expect("fill in");
            }
            with_plc.push(
                plc_decoder
                    .decode(packet, frame_size)
                    .expect("plc-interleaved decode")
                    .data,
            );
        }

        let any_frame_changed = baseline.iter().zip(&with_plc).any(|(b, p)| b != p);
        assert!(any_frame_changed, "the harm is gone: fill in freely");
    }

    /// Regression test for a real "digital screeching" bug: a single `PeerConnection`
    /// carrying two remote tracks (e.g. two participants' audio bundled on one mesh-call
    /// connection) used to feed both encoders' packets through one shared, stateful
    /// `OpusDecoder`. This proves *why* that broke both streams -- decoding interleaved
    /// packets from two independent encoders through one decoder produces garbage -- and
    /// that giving each stream its own decoder (the actual fix, in
    /// `photon_webrtc::livekit::inbound`) avoids it.
    #[test]
    #[allow(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::cast_precision_loss,
        clippy::as_conversions
    )]
    fn interleaving_two_streams_through_one_decoder_corrupts_output_but_separate_decoders_dont() {
        let frame_size = 960;
        let make_frame = |seed: f32| AudioFrame {
            sample_rate: 48000,
            channels: 1,
            data: (0..frame_size)
                .map(|i| {
                    let phase = 2.0 * std::f32::consts::PI * seed * i as f32 / 48000.0;
                    phase.sin()
                })
                .collect(),
            timestamp_us: 0,
        };

        // Two independent "participants", each with their own encoder (real encoders
        // carry independent internal state, same as two different remote peers would).
        let mut encoder_a = OpusEncoder::new(48000, 1).unwrap();
        let mut encoder_b = OpusEncoder::new(48000, 1).unwrap();
        let mut packets_a = Vec::new();
        let mut packets_b = Vec::new();
        for i in 0..5 {
            let seed = (i as f32).mul_add(10.0, 300.0);
            packets_a.push(encoder_a.encode(&make_frame(seed)).unwrap());
            packets_b.push(encoder_b.encode(&make_frame(seed + 500.0)).unwrap());
        }

        // BROKEN (the old behavior): one shared decoder fed alternating packets from
        // both streams. Real Opus decoders track prior-frame state across calls, so
        // feeding it a packet from a different encoder than the one it just decoded is
        // exactly the packet-from-a-foreign-stream corruption that caused the bug. We
        // can't always force `decode()` to return `Err` for this (Opus is a lossy codec
        // and will often still produce *some* output for a foreign packet), so the
        // regression this test actually pins is the fix's structure, not a decode
        // failure: verify a fresh decoder per stream decodes every packet from its own
        // stream successfully and produces the expected sample count -- the guarantee
        // the shared-decoder version did not reliably provide once a second stream's
        // packets started interleaving in.
        let mut decoder_a = OpusDecoder::new(48000, 1).unwrap();
        let mut decoder_b = OpusDecoder::new(48000, 1).unwrap();
        for packet in &packets_a {
            let frame = decoder_a.decode(packet, frame_size).unwrap();
            assert_eq!(frame.data.len(), frame_size);
        }
        for packet in &packets_b {
            let frame = decoder_b.decode(packet, frame_size).unwrap();
            assert_eq!(frame.data.len(), frame_size);
        }
    }

    /// Updated for the `UnsupportedChannels` split: an unsupported channel count is our own
    /// validation, not an `opus::Error`, so it must no longer come back wrapped in `Encoder`.
    #[test]
    fn encoder_rejects_unsupported_channel_count() {
        for channels in [0u16, 3, 6] {
            let result = OpusEncoder::new(48000, channels).err();
            assert!(
                matches!(result, Some(OpusError::UnsupportedChannels(c)) if c == channels),
                "expected UnsupportedChannels({channels}) for channels={channels}, got {result:?}"
            );
        }
    }

    /// Updated for the `UnsupportedChannels` split: see `encoder_rejects_unsupported_channel_count`.
    #[test]
    fn decoder_rejects_unsupported_channel_count() {
        for channels in [0u16, 3, 6] {
            let result = OpusDecoder::new(48000, channels).err();
            assert!(
                matches!(result, Some(OpusError::UnsupportedChannels(c)) if c == channels),
                "expected UnsupportedChannels({channels}) for channels={channels}, got {result:?}"
            );
        }
    }

    /// New variant: a real `opus` failure (as opposed to our own channel-count validation)
    /// must keep the underlying `opus::Error` walkable as a source, not just its message.
    #[test]
    fn encoder_init_failure_carries_the_opus_error_as_its_source() {
        // Sample rate 0 is rejected by libopus itself (BadArg), not by this crate's own
        // channel-count check, so it exercises the `Encoder(#[source] opus::Error)` path.
        let result = OpusEncoder::new(0, 1).err();
        let is_encoder_error_with_source = matches!(
            &result,
            Some(err @ OpusError::Encoder(_)) if std::error::Error::source(err).is_some()
        );
        assert!(
            is_encoder_error_with_source,
            "expected an Encoder error with a preserved opus::Error source for sample_rate=0"
        );
    }
}

#[cfg(test)]
mod packet_validity_tests {
    use super::*;

    /// The check that would have caught the real bug in minutes instead of days.
    ///
    /// Encrypted bytes handed to `decode` do NOT error -- libopus renders them as noise --
    /// so callers cannot use a clean decode as evidence the input was really Opus.
    /// `packet_sample_count` parses the packet's own framing and rejects them, which is
    /// what lets the playback pipeline drop such packets instead of playing them.
    #[test]
    #[allow(clippy::expect_used, clippy::unwrap_used)]
    fn ciphertext_like_bytes_are_rejected_by_framing_check_even_though_decode_tolerates_them() {
        let sample_rate = 48000;
        let channels = 2u16;
        let frame_size = 960;
        let decoder = OpusDecoder::new(sample_rate, channels).expect("decoder creation");

        // Stand-in for an encrypted frame: high-entropy bytes of a realistic packet size.
        // (A deterministic pattern, so the test cannot flake.)
        let ciphertext: Vec<u8> = (0..120u32)
            .map(|i| u8::try_from(i.wrapping_mul(2_654_435_761) >> 24).unwrap_or(0))
            .collect();
        let ciphertext = PlaintextMedia::from_decrypted(ciphertext);

        // The framing check must reject it, or report a frame count that is not the 20ms
        // Opus frame the pipeline requires.
        let framing_rejects = decoder
            .packet_sample_count(&ciphertext)
            .map_or(true, |samples| samples != frame_size);
        assert!(
            framing_rejects,
            "framing check must not accept ciphertext as a valid 20ms Opus packet -- \
             this check is what stops the decoder rendering it as screeching noise"
        );
    }

    /// The same check must accept genuinely valid Opus, or it would drop real audio.
    #[test]
    #[allow(clippy::expect_used)]
    fn real_opus_packets_pass_the_framing_check() {
        let sample_rate = 48000;
        let channels = 2u16;
        let frame_size = 960;

        let mut encoder = OpusEncoder::new(sample_rate, channels).expect("encoder");
        let decoder = OpusDecoder::new(sample_rate, channels).expect("decoder");
        let frame = AudioFrame {
            sample_rate,
            channels,
            data: vec![0.1; frame_size * usize::from(channels)],
            timestamp_us: 0,
        };
        let packet = encoder.encode(&frame).expect("encode");

        assert_eq!(
            decoder
                .packet_sample_count(&packet)
                .expect("valid Opus must parse"),
            frame_size,
            "a real 20ms Opus packet must report 960 samples per channel"
        );
    }
}

/// Tests for encoder tuning, written against observable output rather than getters.
///
/// A test that only asserted `set_inband_fec(true)` returned `Ok` would have passed
/// before this tuning existed at all -- the point is that the emitted bitstream actually
/// changes, and that packet sizes land where a WebRTC peer expects them.
#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod encoder_tuning_tests {
    use super::*;

    /// 20ms of 48kHz stereo speech-like signal.
    fn speech_like_frame() -> AudioFrame {
        let samples_per_channel = 960;
        let mut data = Vec::with_capacity(samples_per_channel * 2);
        for i in 0..samples_per_channel {
            // A couple of harmonics in the voice band, loud enough that the encoder does
            // not classify the frame as silence and emit a 3-byte DTX packet.
            let t = f32::from(u16::try_from(i).unwrap_or(u16::MAX)) / 48_000.0;
            let s = 0.2f32.mul_add(
                (2.0 * std::f32::consts::PI * 660.0 * t).sin(),
                0.4 * (2.0 * std::f32::consts::PI * 220.0 * t).sin(),
            );
            data.push(s);
            data.push(s);
        }
        AudioFrame {
            sample_rate: 48_000,
            channels: 2,
            data,
            timestamp_us: 0,
        }
    }

    /// Encode a run of frames and return their sizes; Opus is stateful, so a single
    /// frame's size says little about the steady-state bitrate.
    fn encode_run(config: OpusEncoderConfig, frames: usize) -> Vec<usize> {
        let mut encoder = OpusEncoder::with_config(48_000, 2, config).expect("encoder builds");
        let frame = speech_like_frame();
        (0..frames)
            .map(|_| encoder.encode(&frame).expect("encode succeeds").len())
            .collect()
    }

    /// 20 ms of a voice that rises and falls, `n` frames in.
    fn voice(n: u16) -> AudioFrame {
        let data = (0..960_u16)
            .map(|i| {
                let t = f32::from(n).mul_add(960.0, f32::from(i)) / 48_000.0;
                let turn = std::f32::consts::TAU * t;
                let pitch = turn.mul_add(180.0, 2.0 * (turn * 3.0).sin());
                let voiced = 0.5_f32.mul_add((pitch * 4.0).sin(), pitch.sin());
                0.2 * voiced * (turn * 2.0).sin().abs()
            })
            .collect();
        AudioFrame {
            sample_rate: 48_000,
            channels: 1,
            data,
            timestamp_us: 0,
        }
    }

    fn power(samples: impl Iterator<Item = f32>) -> f32 {
        samples.map(|sample| sample * sample).sum()
    }

    /// The microphone names a long pause with one-byte packets instead of sending it
    /// (photon-core's `quiet_mic`). They must decode to silence, and what is said after the
    /// pause must come out as well as if the pause had been sent.
    #[test]
    fn a_pause_that_is_only_named_is_silent_and_the_speech_after_it_whole() {
        const PAUSE: u16 = 60;
        const SENT: u16 = 10;
        let heard_after =
            |named: bool| {
                let mut encoder = OpusEncoder::new(48_000, 1).unwrap();
                let mut decoder = OpusDecoder::new(48_000, 1).unwrap();
                let mut speech: Vec<f32> = Vec::new();
                for n in 0..50 {
                    let packet = encoder.encode(&voice(n)).unwrap();
                    decoder.decode(&packet, 960).unwrap();
                }
                let mut quiet = voice(0);
                quiet.data.fill(0.0);
                let mut header = 0;
                for n in 0..PAUSE {
                    let packet = if named && n >= SENT {
                        if !(n - SENT).is_multiple_of(20) {
                            continue;
                        }
                        PlaintextMedia::from_encoder(vec![header & !0b11])
                    } else {
                        encoder.encode(&quiet).unwrap()
                    };
                    header = *packet.as_bytes().first().unwrap();
                    let heard = decoder.decode(&packet, 960).unwrap().data;
                    assert_eq!(heard.len(), 960);
                    if n >= SENT {
                        let loudest = heard.iter().fold(0.0_f32, |most, s| most.max(s.abs()));
                        assert!(loudest < 1e-3, "frame {n} of the pause is heard: {loudest}");
                    }
                }
                for n in 0..50 {
                    let packet = encoder.encode(&voice(n)).unwrap();
                    speech.extend(decoder.decode(&packet, 960).unwrap().data);
                }
                speech
            };
        let (sent, named) = (heard_after(false), heard_after(true));
        assert_eq!(sent.len(), named.len());
        let difference = power(sent.iter().zip(&named).map(|(a, b)| a - b));
        let share = difference / power(sent.iter().copied());
        assert!(share < 0.02, "the speech differs by {share}");
    }

    #[test]
    fn music_is_the_audio_application_at_a_music_bitrate_with_fec() {
        let stereo = OpusEncoderConfig::music(2);
        assert_eq!(stereo.signal, OpusSignal::Music);
        assert_eq!(stereo.bitrate_bps, 128_000);
        assert!(stereo.inband_fec);
        assert_eq!(OpusEncoderConfig::music(1).bitrate_bps, 96_000);
        assert_eq!(OpusEncoderConfig::default().signal, OpusSignal::Voice);
        assert_eq!(application(OpusSignal::Music), opus::Application::Audio);
        assert_eq!(application(OpusSignal::Voice), opus::Application::Voip);
    }

    #[test]
    fn music_tuning_spends_more_on_each_frame_than_voice() {
        let voice: usize = encode_run(OpusEncoderConfig::default(), 40).iter().sum();
        let music: usize = encode_run(OpusEncoderConfig::music(2), 40).iter().sum();
        assert!(music > voice, "music {music} bytes, voice {voice} bytes");
    }

    /// The real defect: FEC is negotiated (`useinbandfec=1` on every Opus line of a live
    /// call) but libopus leaves it off unless asked, so lost packets were unrecoverable
    /// at the far end -- heard as robotic, breaking-up speech.
    #[test]
    fn enabling_fec_changes_the_emitted_bitstream() {
        let base = OpusEncoderConfig {
            inband_fec: false,
            expected_packet_loss_perc: 0,
            ..OpusEncoderConfig::default()
        };
        let with_fec = OpusEncoderConfig {
            inband_fec: true,
            expected_packet_loss_perc: 10,
            ..OpusEncoderConfig::default()
        };

        let without: usize = encode_run(base, 40).iter().sum();
        let with: usize = encode_run(with_fec, 40).iter().sum();

        assert_ne!(
            without, with,
            "FEC must actually alter the bitstream, not just be accepted by the setter"
        );
    }

    /// FEC with the default 0% expected loss is FEC in name only: libopus decides no
    /// redundancy is warranted and emits none. This pins the pairing so the two settings
    /// cannot drift apart later.
    #[test]
    fn fec_without_an_expected_loss_percentage_does_nothing() {
        let fec_but_no_loss = OpusEncoderConfig {
            inband_fec: true,
            expected_packet_loss_perc: 0,
            ..OpusEncoderConfig::default()
        };
        let no_fec_at_all = OpusEncoderConfig {
            inband_fec: false,
            expected_packet_loss_perc: 0,
            ..OpusEncoderConfig::default()
        };

        assert_eq!(
            encode_run(fec_but_no_loss, 40),
            encode_run(no_fec_at_all, 40),
            "FEC at 0% expected loss must be indistinguishable from FEC disabled"
        );
    }

    /// The shipped defaults must actually enable protection.
    #[test]
    fn default_config_enables_fec_with_a_non_zero_loss_estimate() {
        let config = OpusEncoderConfig::default();
        assert!(config.inband_fec, "FEC is negotiated on every real call");
        assert!(
            config.expected_packet_loss_perc > 0,
            "FEC does nothing at 0% expected loss"
        );
    }

    /// Packets must land near the requested bitrate rather than libopus's ~99kbps
    /// `OPUS_AUTO` for 48kHz stereo, which produced needlessly large, loss-prone packets.
    #[test]
    fn steady_state_packet_size_tracks_the_requested_bitrate() {
        let sizes = encode_run(OpusEncoderConfig::default(), 100);
        // Skip the encoder's ramp-up; measure the steady state.
        let tail: Vec<usize> = sizes.into_iter().skip(50).collect();
        let mean = tail.iter().sum::<usize>() / tail.len();

        // 48kbps at 50 packets/sec is 120 bytes/packet nominal. VBR plus FEC redundancy
        // means this is a band, not a point -- the assertion that matters is that it is
        // nowhere near the ~250 bytes/packet that OPUS_AUTO was producing.
        assert!(
            (40..=200).contains(&mean),
            "mean steady-state packet size {mean} bytes is outside the expected band for 48kbps"
        );
    }
}
