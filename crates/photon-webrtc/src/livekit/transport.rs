//! Dual `PeerConnection` transport for `LiveKit` SFU.
//!
//! `LiveKit` uses two `PeerConnections`:
//! - **Publisher**: Client creates offers, sends local audio/video to the SFU.
//! - **Subscriber**: SFU creates offers, sends remote audio/video to the client.
//!
//! Each PC has its own UDP socket and I/O loop, reusing the str0m engine pattern
//! from `engine.rs`.

use std::convert::Infallible;
use std::net::UdpSocket;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tracing::{Instrument, Span};

use photon_e2ee::{E2eeContext, MediaKind as E2eeMediaKind};
use photon_platform::call_media::{KeyframeRequests, SentSize, TrackKind as PlatformTrack};

use crate::peer_connection::SentVideo;
use photon_types::{MediaTrackKey, SessionDescription, TrackSource};

use crate::e2ee_io::EncryptionPolicy;

use crate::error::SocketRole;
use crate::livekit::media_silence::{Listening, MediaSilence};
use crate::livekit::trust::SfuTrust;
use crate::livekit::upload;
use crate::livekit::upload::Upload;
use crate::livekit::video_router::RemoteVideoRouter;
use crate::livekit::write_wake::{WakeReceipt, WriteWake};
use crate::peer_connection::{
    self, PcEvent, PeerConnectionHandle, PeerConnectionInner, WirePcEvent, lock_pc,
};
use crate::media_socket::MediaSocket;
use crate::relay_paths::{self, RelayPaths, RelayServer};
use crate::socket_reader::SocketReader;
use crate::tcp_paths::{self, TcpPaths};

/// Events from the transport layer to the room.
#[derive(Debug)]
pub enum TransportEvent {
    /// Publisher PC event.
    PublisherEvent(PcEvent),
    /// Subscriber PC event.
    SubscriberEvent(PcEvent),
}

/// Commands to the transport I/O loops.
pub enum TransportCommand {
    /// Write an encoded Opus audio frame to the Publisher PC. Carries
    /// [`photon_types::PlaintextMedia`] so it cannot reach the socket without
    /// passing through encryption first.
    WriteAudio(
        photon_types::MediaTrackKey,
        photon_types::PlaintextMedia,
    ),
    /// See [`crate::engine::IoCommand::LeaveOutAudio`].
    LeaveOutAudio(photon_types::MediaTrackKey, u32),
    /// Write an encoded video frame to the Publisher PC, in the codec named alongside it.
    /// See [`TransportCommand::WriteAudio`] and [`crate::engine::IoCommand::WriteVideo`].
    WriteVideo(
        photon_types::MediaTrackKey,
        photon_types::PlaintextMedia,
        SentVideo,
    ),
    /// Shut down the transport.
    Shutdown,
}

/// Manages the Publisher and Subscriber `PeerConnections` for a `LiveKit` room.
pub struct Transport {
    pub publisher: PeerConnectionHandle,
    pub subscriber: PeerConnectionHandle,
    pub pub_socket: Arc<UdpSocket>,
    pub sub_socket: Arc<UdpSocket>,
    pub cmd_tx: mpsc::Sender<TransportCommand>,
    pub event_rx: Arc<Mutex<mpsc::Receiver<TransportEvent>>>,
    pub e2ee: EncryptionPolicy,
    /// The subscriber I/O loop's command channel, kept only so it can be closed.
    ///
    /// Nothing is ever sent on it -- a subscriber has no media to write. It exists
    /// because a `spawn_blocking` task that never returns is one the tokio runtime can
    /// never shut down, so *something* has to tell that loop its transport is gone.
    /// Dropping this sender does it: the loop sees `Disconnected` and returns.
    sub_cmd_tx: mpsc::Sender<PcCommand>,
    /// Keyframe asks the SFU made of our published video tracks, for the encoders to read.
    pub keyframes: Arc<KeyframeRequests>,
    /// Which received video tracks wait for a keyframe. The subscriber loop sends the
    /// asks; the decode thread reports here the frames its decoders refuse.
    pub keyframe_needs: Arc<crate::keyframe_needs::KeyframeNeeds>,
    /// How long nothing has come on each of the two connections.
    silences: [MediaSilence; 2],
    /// What the publisher's connection carries.
    pub upload: Arc<Upload>,
}

impl Transport {
    /// Create a new dual-PC transport with an E2EE policy.
    /// `senders` names whose each received track is, and `relays` the ones the SFU listed.
    ///
    /// # Errors
    ///
    /// Returns `Err` if either UDP socket fails to bind or its local address
    /// cannot be determined.
    pub fn new_with_e2ee(
        room_id: &str,
        e2ee: EncryptionPolicy,
        senders: Arc<RemoteVideoRouter>,
        relays: Relays,
    ) -> Result<Self, crate::error::WebRtcError> {
        let upload = Arc::new(Upload::default());
        let pub_inner =
            peer_connection::create_sending_connection(format!("{room_id}-pub"), Arc::clone(&upload));
        let Opened { pc: pub_inner, socket: pub_socket, wake } =
            open_connection(pub_inner, SocketRole::Publisher, relays.clone())?;
        let (wake, wake_receipt) = wake.unzip();
        let pub_handle: PeerConnectionHandle = Arc::new(Mutex::new(pub_inner));

        let Opened { pc: mut sub_inner, socket: sub_socket, wake: sub_wake } =
            open_connection(
                peer_connection::create_peer_connection(format!("{room_id}-sub")),
                SocketRole::Subscriber,
                relays,
            )?;
        // The subscriber receives every remote video track, so it is the one that asks
        // their senders for keyframes.
        let keyframe_needs = Arc::new(crate::keyframe_needs::KeyframeNeeds::default());
        sub_inner.keyframe_needs = Some(Arc::clone(&keyframe_needs));
        sub_inner.senders = Some(senders);
        let sub_handle: PeerConnectionHandle = Arc::new(Mutex::new(sub_inner));

        // Transport command/event channels
        let (cmd_tx, cmd_rx) = mpsc::channel::<TransportCommand>(256);
        let (event_tx, event_rx) = mpsc::channel::<TransportEvent>(EVENTS_WAITING);
        let (pub_events, pub_ended) =
            LoopEvents::new(event_tx.clone(), TransportEvent::PublisherEvent);
        let (sub_events, sub_ended) = LoopEvents::new(event_tx, TransportEvent::SubscriberEvent);
        let silences = [&pub_events, &sub_events].map(|events| events.silence.clone());
        let (pub_cmd_tx, pub_cmd_rx) = mpsc::channel::<PcCommand>(256);
        // See `Transport::sub_cmd_tx`: the subscriber's only use for a command channel is
        // learning when to stop.
        let (sub_cmd_tx, sub_cmd_rx) = mpsc::channel::<PcCommand>(1);

        // spawn_blocking doesn't propagate the ambient span on its own, so capture it
        // here and enter it inside each closure to keep the same correlation_id.
        let io_loop_span = Span::current();

        let keyframes = Arc::new(KeyframeRequests::default());

        // Spawn Publisher I/O loop
        let pub_h = pub_handle.clone();
        let pub_s = pub_socket.clone();
        let pub_e2ee = e2ee.clone();
        let pub_span = io_loop_span.clone();
        let pub_keyframes = Arc::clone(&keyframes);
        tokio::task::spawn_blocking(move || {
            let _guard = pub_span.enter();
            pc_io_loop(
                pub_h,
                pub_s,
                Some(pub_cmd_rx),
                pub_events,
                pub_e2ee,
                Some(pub_keyframes),
                wake_receipt,
            );
        });

        // Spawn Subscriber I/O loop
        let sub_h = sub_handle.clone();
        let sub_s = sub_socket.clone();
        let sub_e2ee = e2ee.clone();
        tokio::task::spawn_blocking(move || {
            let _guard = io_loop_span.enter();
            pc_io_loop(
                sub_h,
                sub_s,
                Some(sub_cmd_rx),
                sub_events,
                sub_e2ee,
                None,
                sub_wake.map(|(_, receipt)| receipt),
            );
        });

        // Spawn dispatcher: routes TransportCommands to Publisher
        tokio::spawn(
            transport_dispatch(cmd_rx, pub_cmd_tx, wake, pub_ended, sub_ended)
                .instrument(Span::current()),
        );

        Ok(Self {
            publisher: pub_handle,
            subscriber: sub_handle,
            pub_socket,
            sub_socket,
            cmd_tx,
            event_rx: Arc::new(Mutex::new(event_rx)),
            e2ee,
            sub_cmd_tx,
            keyframes,
            keyframe_needs,
            silences,
            upload,
        })
    }

    /// How long nothing has come from the SFU on the more silent of the two connections.
    #[must_use]
    pub fn media_silence(&self) -> Duration {
        let [publisher, subscriber] = &self.silences;
        publisher.lasts().max(subscriber.lasts())
    }

    /// Set the SDP answer on the Publisher PC (received from SFU).
    ///
    /// # Errors
    ///
    /// Returns `Err` if the Publisher PC lock is poisoned or applying the
    /// remote description fails.
    pub fn set_publisher_answer(
        &self,
        answer: &SessionDescription,
    ) -> Result<(), crate::error::WebRtcError> {
        let mut pc = self
            .publisher
            .lock()
            .map_err(|_| crate::error::WebRtcError::LockPoisoned)?;
        peer_connection::set_remote_description(&mut pc, answer)?;
        Ok(())
    }

    /// Set the SDP offer on the Subscriber PC (from SFU) and return the answer.
    ///
    /// Currently unreferenced: `room.rs`'s signal loop applies subscriber offers by
    /// calling `peer_connection::set_remote_description` directly on the subscriber
    /// handle rather than going through this method. Kept in the same shape as that
    /// live call site (see the `set_subscriber_offer` case of X6,
    /// specs/BACKLOG-2026-08-09-errors.md) so the two do not silently drift apart if
    /// this is ever wired back up.
    ///
    /// # Errors
    ///
    /// Returns `Err` if the Subscriber PC lock is poisoned, applying the remote
    /// description fails, or -- see below -- no answer is produced.
    ///
    /// X6: `offer` here always carries `sdp_type: Offer`, and `set_remote_description`'s
    /// `Offer` arm has exactly one return, `Ok(Some(answer))`; it cannot yield `Ok(None)`
    /// the way the Answer arm legitimately can. So `answer.ok_or_else` below is not the
    /// "no pending offer" condition that caused the 2026-08-09 outage -- it would mean an
    /// SFU offer produced no answer at all, which is a genuine fault (subscription can
    /// never complete), correctly modelled as `Err` rather than silently swallowed.
    pub fn set_subscriber_offer(
        &self,
        offer: &SessionDescription,
    ) -> Result<SessionDescription, crate::error::WebRtcError> {
        let mut guard = self
            .subscriber
            .lock()
            .map_err(|_| crate::error::WebRtcError::LockPoisoned)?;
        let answer = peer_connection::set_remote_description(&mut guard, offer)?;
        drop(guard);
        answer.ok_or_else(|| {
            crate::error::WebRtcError::Sdp(crate::error::SubscriberOfferError::NoAnswerProduced)
        })
    }

    /// Send a command to write audio/video or shutdown.
    ///
    /// # Errors
    ///
    /// Returns `Err` if the transport command channel has been closed.
    pub async fn send_command(
        &self,
        cmd: TransportCommand,
    ) -> Result<(), crate::error::WebRtcError> {
        self.cmd_tx
            .send(cmd)
            .await
            .map_err(|_| crate::error::WebRtcError::ChannelClosed("transport command"))
    }

    /// Shut down both `PeerConnections`.
    ///
    /// Both, not just the publisher: the dispatcher only reaches the publisher, and a
    /// subscriber loop left running holds a `spawn_blocking` thread open for good.
    pub async fn shutdown(&self) {
        // Each send only fails if its I/O loop is already gone -- and if it is, that
        // loop never got a chance to run its own `PcCommand::Shutdown` teardown (str0m
        // closing out its ICE/DTLS session cleanly). The SFU is then left holding a
        // PeerConnection this side considers closed, with the same downstream shape as
        // a missed `Leave`: the next call's negotiation can trip over state the server
        // still thinks is live. X9 (specs/BACKLOG-2026-08-09-errors.md): previously
        // discarded with `let _ =` and no log, so this was never observable.
        if self.cmd_tx.send(TransportCommand::Shutdown).await.is_err() {
            tracing::warn!(
                "publisher I/O loop was already gone before shutdown was requested; \
                 its PeerConnection was not told to close cleanly"
            );
        }
        if self.sub_cmd_tx.send(PcCommand::Shutdown).await.is_err() {
            tracing::warn!(
                "subscriber I/O loop was already gone before shutdown was requested; \
                 its PeerConnection was not told to close cleanly"
            );
        }
    }
}

/// A connection to the SFU that has not negotiated yet.
struct Opened {
    pc: PeerConnectionInner,
    socket: Arc<UdpSocket>,
    /// What wakes its I/O loop. Without it the loop still takes what is queued for it, up to
    /// 20 ms late.
    wake: Option<(Arc<WriteWake>, WakeReceipt)>,
}

/// The relays the SFU listed, and whose certificates they may have.
#[derive(Clone, Default)]
pub struct Relays {
    pub servers: Vec<RelayServer>,
    pub trust: SfuTrust,
}

fn open_connection(
    mut pc: PeerConnectionInner,
    role: SocketRole,
    relays: Relays,
) -> Result<Opened, crate::error::SocketSetupError> {
    let bound = MediaSocket::bind(role)
        .inspect_err(|e| tracing::error!(reason = %e, "transport connect failed"))?;
    peer_connection::add_local_candidates(&mut pc, &bound);
    let wake = WriteWake::for_socket(&bound.socket)
        .inspect_err(|error| {
            tracing::warn!(pc_id = %pc.id, %error, "wake unavailable; media may be up to 20 ms late");
        })
        .ok()
        .map(|(wake, receipt)| (Arc::new(wake), receipt));
    pc.wake_source = wake.as_ref().map(|(_, receipt)| receipt.source);
    let ring = wake.as_ref().map(|(wake, _)| Arc::clone(wake));
    let runtime = tokio::runtime::Handle::current();
    pc.tcp_paths = Some(TcpPaths::new(runtime.clone(), ring.clone()));
    if !relays.servers.is_empty() {
        pc.relay_paths = Some(RelayPaths::new(runtime, ring, relays.servers, relays.trust));
    }
    Ok(Opened {
        pc,
        socket: Arc::new(bound.socket),
        wake,
    })
}

/// Look after the ways to the SFU that do not go through the connection's own socket, note
/// whether anything came on any way, and look for the room that the encoders wish for.
fn tend_paths(pc: &mut PeerConnectionInner, listening: &mut Listening, now: Instant) {
    tcp_paths::tend(pc, now);
    relay_paths::tend(pc, now);
    listening.look(now, pc.recv_log_count);
    upload::follow_wish(pc, now);
}

/// What a write is, carrying whatever the rest of the path needs to know about it.
///
/// The video codec travels here rather than being assumed, because two decisions downstream
/// depend on it: the RTP payload type, and how much of the frame E2EE leaves in the clear.
#[derive(Clone, Copy)]
enum WriteKind {
    Audio,
    Video(SentVideo),
}

/// Internal command for the Publisher I/O loop.
enum PcCommand {
    WriteAudio(
        photon_types::MediaTrackKey,
        photon_types::PlaintextMedia,
    ),
    /// See [`crate::engine::IoCommand::LeaveOutAudio`].
    LeaveOutAudio(photon_types::MediaTrackKey, u32),
    WriteVideo(
        photon_types::MediaTrackKey,
        photon_types::PlaintextMedia,
        SentVideo,
    ),
    Shutdown,
}

/// The published video track a receiver's keyframe ask on `mid` is about, if we send video there.
fn keyframe_track(
    send_mids: &std::collections::HashMap<MediaTrackKey, str0m::media::Mid>,
    mid: &str,
) -> Option<PlatformTrack> {
    let (key, _) = send_mids
        .iter()
        .find(|(_, sent_on)| sent_on.to_string() == mid)?;
    match key.source() {
        TrackSource::Camera => Some(PlatformTrack::Camera),
        TrackSource::ScreenShare => Some(PlatformTrack::Screen),
        TrackSource::Microphone | TrackSource::ScreenShareAudio => None,
    }
}

/// Latch `event` if it is a receiver's keyframe ask and there is somewhere to latch it.
fn note_keyframe_event(
    keyframes: Option<&KeyframeRequests>,
    event: &WirePcEvent,
    send_mids: &std::collections::HashMap<MediaTrackKey, str0m::media::Mid>,
) {
    if let (Some(keyframes), WirePcEvent::KeyframeRequested { mid, rid }) = (keyframes, event) {
        note_keyframe_request(keyframes, send_mids, mid, rid.as_deref());
    }
}

/// Latch a receiver's keyframe ask for the encoder of the track and size it names.
fn note_keyframe_request(
    keyframes: &KeyframeRequests,
    send_mids: &std::collections::HashMap<MediaTrackKey, str0m::media::Mid>,
    mid: &str,
    rid: Option<&str>,
) {
    let size = rid.map_or(Some(SentSize::Full), peer_connection::size_of);
    if let (Some(track), Some(size)) = (keyframe_track(send_mids, mid), size) {
        keyframes.request_size(track, size);
    }
}

/// Asks a video track's producer for a keyframe once frames flow again after one was lost.
///
/// The writer takes a frame without waiting, so a frame lost further on (no room in a queue,
/// no frame key yet, a section the far end has not answered) is lost with the producer none
/// the wiser: it goes on sending frames that build on one no receiver has. The ask is latched
/// when the first frame after the loss gets through and is not itself a keyframe, which is
/// when a keyframe can be sent; asking at each loss would have an encoder make keyframes for
/// as long as none can leave.
#[derive(Debug, Default)]
pub(crate) struct KeyframeRecovery {
    keyframes: Option<Arc<KeyframeRequests>>,
    camera_broken: BrokenSizes,
    screen_broken: BrokenSizes,
}

/// The sizes of one track that lost a frame and have not sent one since.
#[derive(Debug, Default)]
struct BrokenSizes {
    full: bool,
    half: bool,
    quarter: bool,
}

impl BrokenSizes {
    const NONE: Self = Self {
        full: false,
        half: false,
        quarter: false,
    };

    const fn of(&mut self, size: SentSize) -> &mut bool {
        match size {
            SentSize::Full => &mut self.full,
            SentSize::Half => &mut self.half,
            SentSize::Quarter => &mut self.quarter,
        }
    }
}

impl KeyframeRecovery {
    /// Latches into `keyframes`; with `None` (a connection that sends nothing) it only counts.
    pub(crate) const fn new(keyframes: Option<Arc<KeyframeRequests>>) -> Self {
        Self {
            keyframes,
            camera_broken: BrokenSizes::NONE,
            screen_broken: BrokenSizes::NONE,
        }
    }

    const fn broken(
        &mut self,
        key: MediaTrackKey,
        size: SentSize,
    ) -> Option<(&mut bool, PlatformTrack)> {
        match key.source() {
            TrackSource::Camera => Some((self.camera_broken.of(size), PlatformTrack::Camera)),
            TrackSource::ScreenShare => Some((self.screen_broken.of(size), PlatformTrack::Screen)),
            TrackSource::Microphone | TrackSource::ScreenShareAudio => None,
        }
    }

    /// Whether `size` of `key` has lost a frame and not yet sent one since.
    pub(crate) const fn is_broken(&mut self, key: MediaTrackKey, size: SentSize) -> bool {
        match self.broken(key, size) {
            Some((broken, _)) => *broken,
            None => false,
        }
    }

    /// A video frame of `size` of `key` was lost after the writer took it.
    pub(crate) const fn lost(&mut self, key: MediaTrackKey, size: SentSize) {
        if let Some((broken, _)) = self.broken(key, size) {
            *broken = true;
        }
    }

    /// A video frame of `size` of `key` went on. After a loss, one that is not a keyframe latches an
    /// ask for one; `keyframe` is only read then.
    pub(crate) fn sent(&mut self, key: MediaTrackKey, size: SentSize, keyframe: bool) {
        let Some((broken, track)) = self.broken(key, size) else {
            return;
        };
        if !std::mem::take(broken) || keyframe {
            return;
        }
        tracing::info!(
            ?track,
            ?size,
            "video frames were lost before they were sent; asking the producer for a keyframe"
        );
        if let Some(keyframes) = &self.keyframes {
            keyframes.request_size(track, size);
        }
    }
}

/// How many events may wait for the room's media thread.
const EVENTS_WAITING: usize = 512;

/// Where one I/O loop's events go: straight to the room's media thread, as each thread
/// between the two would be woken for every packet of sound.
struct LoopEvents {
    tx: mpsc::Sender<TransportEvent>,
    /// Which of the two connections the loop runs.
    side: fn(PcEvent) -> TransportEvent,
    /// How long nothing has come on the connection.
    silence: MediaSilence,
    /// Never sent on. Its end tells the dispatcher that the loop ended.
    _running: mpsc::Sender<Infallible>,
}

impl LoopEvents {
    /// The events of the connection `side` names, sent on `tx`, and a channel that closes when
    /// the loop holding them ends.
    fn new(
        tx: mpsc::Sender<TransportEvent>,
        side: fn(PcEvent) -> TransportEvent,
    ) -> (Self, mpsc::Receiver<Infallible>) {
        let (running, ended) = mpsc::channel(1);
        let events = Self {
            tx,
            side,
            silence: MediaSilence::default(),
            _running: running,
        };
        (events, ended)
    }

    /// Hand `event` over without waiting. `false` if it was lost: the queue is full, or the
    /// room is gone.
    fn send(&self, event: PcEvent) -> bool {
        self.tx.try_send((self.side)(event)).is_ok()
    }
}

/// Blocking I/O loop for a single `PeerConnection`.
// `handle`/`socket`/`events`/`e2ee` must be owned: this function runs for the
// lifetime of a dedicated `spawn_blocking` thread (see call sites in `new_with_e2ee`),
// which requires `'static` captures, so references are not viable here.
// `significant_drop_tightening` proposes dropping the connection's lock inside the loop
// over the polled events, each of which is handled under it.
#[allow(clippy::needless_pass_by_value, clippy::significant_drop_tightening)]
fn pc_io_loop(
    handle: PeerConnectionHandle,
    socket: Arc<UdpSocket>,
    mut cmd_rx: Option<mpsc::Receiver<PcCommand>>,
    events: LoopEvents,
    e2ee: EncryptionPolicy,
    keyframes: Option<Arc<KeyframeRequests>>,
    wake: Option<WakeReceipt>,
) {
    let mut listening = Listening::new(events.silence.clone(), Instant::now());
    let mut recv_buf = vec![0u8; 2000];
    let mut reader = SocketReader::new(&socket);
    // The loop that sends has frames to send on time, and receives little.
    let gather = if keyframes.is_none() { GATHER } else { Duration::ZERO };
    tracing::info!(
        e2ee_active = e2ee.as_context().is_some(),
        "PC I/O loop starting"
    );
    let mut inbound_audio_count: u64 = 0;
    let mut audio_publish = PublishCounters::default();
    let mut video_publish = PublishCounters::default();
    let mut recovery = KeyframeRecovery::new(keyframes.clone());
    // See `engine::io_loop`'s `dropped_events` -- same invisible-loss blind spot on the
    // LiveKit subscriber path's own event channel to `room.rs`.
    let mut dropped_events: u64 = 0;
    let mut diagnostics_reporter = {
        let pc = lock_pc(&handle);
        crate::engine::DiagnosticsReporter::new(
            pc.id.clone(),
            std::sync::Arc::clone(&pc.diagnostics),
            std::time::Instant::now(),
        )
    };

    loop {
        // Process commands (only Publisher has commands)
        if let Some(ref mut rx) = cmd_rx {
            if let Some(wake) = &wake {
                wake.taking_frames();
            }
            loop {
                match rx.try_recv() {
                    Ok(PcCommand::WriteAudio(key, data)) => {
                        write_encrypted_or_drop(
                            &handle,
                            e2ee.as_context(),
                            key,
                            data,
                            WriteKind::Audio,
                            &mut audio_publish,
                            &mut recovery,
                        );
                    }
                    Ok(PcCommand::LeaveOutAudio(key, frames)) => {
                        peer_connection::leave_out_audio(&mut lock_pc(&handle), key, frames);
                    }
                    Ok(PcCommand::WriteVideo(key, data, video)) => {
                        write_encrypted_or_drop(
                            &handle,
                            e2ee.as_context(),
                            key,
                            data,
                            WriteKind::Video(video),
                            &mut video_publish,
                            &mut recovery,
                        );
                    }
                    Ok(PcCommand::Shutdown) => {
                        tracing::info!("Transport PC I/O loop shutting down");
                        return;
                    }
                    Err(mpsc::error::TryRecvError::Empty) => break,
                    Err(mpsc::error::TryRecvError::Disconnected) => return,
                }
            }
        }

        // Poll str0m
        let deadline = {
            let mut pc = lock_pc(&handle);
            tend_paths(&mut pc, &mut listening, Instant::now());
            match peer_connection::poll_once(&mut pc, &socket, &mut recv_buf) {
                Ok((produced, deadline)) => {
                    for event in produced {
                        note_keyframe_event(keyframes.as_deref(), &event, &pc.send_mids);
                        if let Some(event) = log_and_decrypt_event(
                            &mut pc,
                            event,
                            e2ee.as_context(),
                            &mut inbound_audio_count,
                        ) && !events.send(event)
                        {
                            dropped_events = dropped_events.saturating_add(1);
                            tracing::warn!(
                                dropped_events,
                                "PcEvent dropped: the queue to room.rs is full"
                            );
                        }
                    }
                    deadline
                }
                Err(e) => {
                    tracing::error!(reason = %e, "poll_once failed");
                    return;
                }
            }
        };

        diagnostics_reporter.tick(Instant::now());

        let wait = deadline
            .saturating_duration_since(Instant::now())
            .clamp(Duration::from_millis(1), Duration::from_millis(20));

        if !receive_phase(&handle, &mut reader, &mut recv_buf, wait, gather) {
            return;
        }
    }
}

/// How long the loop that receives everybody's sound and pictures lets datagrams gather
/// after the first.
///
/// Handling each on its own wakes this thread, the media thread and the decoders for every
/// one, each time with cold caches, and costs more processor time than it saves; gathered,
/// a call of five wakes the processor about a third less often. The wait is no longer than
/// the one it replaced: the media thread used to look for events every 5 ms.
const GATHER: Duration = Duration::from_millis(5);

/// How many datagrams the loop takes in at once after they gathered: more than a full gigabit
/// link brings in twice [`GATHER`].
const GATHERED_AT_MOST: u32 = 1100;

/// Wait for inbound UDP and feed it to the connection. Returns `false` when the connection
/// is no longer alive and the loop should end.
///
/// The waits are the long steps of the loop, so they happen with the connection unlocked (see
/// `wait_for_datagram`); only feeding the result in needs the lock.
///
/// Once something came, the loop goes on for `gather` before its events are looked at. It
/// sleeps through that if the socket can be left alone for so long, and otherwise takes each
/// datagram as it comes.
fn receive_phase(
    handle: &PeerConnectionHandle,
    reader: &mut SocketReader<'_>,
    recv_buf: &mut [u8],
    wait: Duration,
    gather: Duration,
) -> bool {
    // What gathered is taken in whole, or the socket would fill up a little more each time.
    let most = if gather.is_zero() {
        peer_connection::SHORT_BACKLOG
    } else {
        GATHERED_AT_MOST
    };
    let mut wait = wait;
    let mut first_came: Option<Instant> = None;
    loop {
        let received = peer_connection::wait_for_datagram(reader, recv_buf, wait);
        if first_came.is_none()
            && !gather.is_zero()
            && gather <= reader.longest_pause()
            && matches!(received, Ok(Ok(_)))
        {
            first_came = Some(Instant::now());
            std::thread::sleep(gather);
        }
        let mut pc = lock_pc(handle);
        if !pc.alive {
            tracing::info!(pc_id = %pc.id, "Transport PC no longer alive");
            return false;
        }
        match received.and_then(|received| {
            peer_connection::feed_received(&mut pc, reader.socket(), recv_buf, received)
        }) {
            Ok(true) => peer_connection::drain_backlog(&mut pc, reader, recv_buf, most),
            Ok(false) => return true,
            Err(e) => {
                tracing::debug!(reason = %e, "receiving failed");
                return true;
            }
        }
        drop(pc);
        let gathered = first_came.get_or_insert_with(Instant::now).elapsed();
        wait = gather.saturating_sub(gathered);
        if wait.is_zero() {
            return true;
        }
    }
}

/// What happened to the frames we tried to publish, per media kind.
///
/// Every stage between "the encoder produced a frame" and "str0m accepted it" can fail
/// silently and independently: encryption drops a frame when no key is set, and the write
/// fails when no mid or payload type has been negotiated yet. Each was a `debug!` on the
/// individual frame, which at 50 frames a second is unreadable when it fires and
/// indistinguishable from success when it does not. Counting them makes "the far end
/// hears nothing" a question with an answer.
#[derive(Default)]
struct PublishCounters {
    offered: u64,
    encrypt_dropped: u64,
    written: u64,
    write_failed: u64,
    last_failure: Option<String>,
}

impl PublishCounters {
    /// Report every this many offered frames -- one second of audio, ~2s of video.
    const REPORT_EVERY: u64 = 50;

    fn report(&self, kind: &str) {
        if self.written == 0 {
            tracing::warn!(
                kind,
                offered = self.offered,
                encrypt_dropped = self.encrypt_dropped,
                write_failed = self.write_failed,
                last_failure = self.last_failure.as_deref().unwrap_or("none"),
                "publishing produced no frames on the wire"
            );
        } else {
            tracing::debug!(
                kind,
                offered = self.offered,
                written = self.written,
                encrypt_dropped = self.encrypt_dropped,
                write_failed = self.write_failed,
                last_failure = self.last_failure.as_deref().unwrap_or("none"),
                "publishing"
            );
        }
    }
}

/// Encrypt an outbound audio/video frame (if E2EE is active, via the shared
/// [`crate::e2ee_io::encrypt_or_drop`]) and write it to the peer connection. A video frame
/// that does not get there is told to `recovery`, so its producer is asked for a keyframe.
fn write_encrypted_or_drop(
    handle: &PeerConnectionHandle,
    e2ee: Option<&E2eeContext>,
    key: photon_types::MediaTrackKey,
    data: photon_types::PlaintextMedia,
    what: WriteKind,
    counters: &mut PublishCounters,
    recovery: &mut KeyframeRecovery,
) {
    let label = match what {
        WriteKind::Audio => "audio",
        WriteKind::Video(_) => "video",
    };
    counters.offered = counters.offered.saturating_add(1);

    let kind = match what {
        WriteKind::Audio => E2eeMediaKind::Audio,
        WriteKind::Video(SentVideo { codec, size }) => {
            let Some(kind) = crate::e2ee_io::video_media_kind(codec) else {
                counters.encrypt_dropped = counters.encrypt_dropped.saturating_add(1);
                counters.last_failure = Some(format!(
                    "{} has no E2EE framing a peer could undo",
                    codec.sdp_name()
                ));
                recovery.lost(key, size);
                return;
            };
            kind
        }
    };

    let video_track = match what {
        WriteKind::Audio => None,
        WriteKind::Video(SentVideo { codec, size }) => Some((
            lock_pc(handle).diagnostics.outbound(key),
            crate::video_pipeline::is_keyframe(codec, data.as_bytes()),
            data.as_bytes().len(),
            size,
        )),
    };
    let Some(data) = crate::e2ee_io::encrypt_or_drop(e2ee, data, kind, label) else {
        if let Some((track, _, _, size)) = &video_track {
            track.record_encrypt_failure();
            recovery.lost(key, *size);
        }
        counters.encrypt_dropped = counters.encrypt_dropped.saturating_add(1);
        counters.last_failure = Some("e2ee encryption failed".to_owned());
        if counters
            .offered
            .is_multiple_of(PublishCounters::REPORT_EVERY)
        {
            counters.report(label);
        }
        return;
    };

    let result = {
        let mut pc = lock_pc(handle);
        match what {
            WriteKind::Audio => peer_connection::write_audio(&mut pc, key, &data),
            WriteKind::Video(video) => peer_connection::write_video(&mut pc, key, &data, video),
        }
    };
    if let Some((track, keyframe, bytes, size)) = &video_track {
        if result.is_ok() {
            track.record_frame_written(std::time::Instant::now(), *keyframe, *bytes);
            recovery.sent(key, *size, *keyframe);
        } else {
            track.record_write_failure();
            recovery.lost(key, *size);
        }
    }
    match result {
        Ok(()) => counters.written = counters.written.saturating_add(1),
        Err(e) => {
            counters.write_failed = counters.write_failed.saturating_add(1);
            counters.last_failure = Some(e.to_string());
        }
    }

    if counters
        .offered
        .is_multiple_of(PublishCounters::REPORT_EVERY)
    {
        counters.report(label);
    }
}

/// Log throttled diagnostics for inbound audio events (every 100th frame), then delegate to
/// [`crate::keyframe_needs::decrypt_inbound`], which decrypts and asks the sender for a
/// keyframe when a video frame calls for one. Split out from `pc_io_loop` to keep that
/// function under clippy's line-count limit.
fn log_and_decrypt_event(
    pc: &mut peer_connection::PeerConnectionInner,
    event: crate::peer_connection::WirePcEvent,
    e2ee: Option<&E2eeContext>,
    inbound_audio_count: &mut u64,
) -> Option<PcEvent> {
    if let PcEvent::AudioData { ref mid, ref data, .. } = event {
        // Counted on arrival, before decryption, as inbound video is: a frame that then
        // fails to decrypt was still received, and the gap is what says so.
        pc.diagnostics.inbound_audio(mid).record_received();
        *inbound_audio_count = inbound_audio_count.saturating_add(1);
        if inbound_audio_count.is_multiple_of(100) {
            tracing::debug!(
                count = *inbound_audio_count,
                encrypted_len = data.len(),
                e2ee_active = e2ee.is_some(),
                "Inbound audio RTP payload received"
            );
        }
    }
    let decrypted = crate::keyframe_needs::decrypt_inbound(pc, event, e2ee, Instant::now());
    if let Some(PcEvent::AudioData { ref data, .. }) = decrypted
        && inbound_audio_count.is_multiple_of(100)
    {
        tracing::debug!(
            count = *inbound_audio_count,
            decrypted_len = data.len(),
            "Inbound audio payload after E2EE step"
        );
    }
    decrypted
}

/// Async dispatcher: routes `TransportCommands` to the Publisher.
async fn transport_dispatch(
    mut cmd_rx: mpsc::Receiver<TransportCommand>,
    pub_cmd_tx: mpsc::Sender<PcCommand>,
    wake: Option<Arc<WriteWake>>,
    mut pub_ended: mpsc::Receiver<Infallible>,
    mut sub_ended: mpsc::Receiver<Infallible>,
) {
    // Reported once: a gone publisher stays gone, and the failure repeats per frame.
    let mut publisher_gone_reported = false;
    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(TransportCommand::WriteAudio(key, data)) => {
                        // A failed send means the publisher task has gone: every frame from
                        // here on is discarded, and the far end simply stops receiving. That
                        // is a permanent condition being reported once rather than a
                        // per-frame log, because if it happens it happens fifty times a
                        // second and the first one has already said everything.
                        let sent = pub_cmd_tx.send(PcCommand::WriteAudio(key, data)).await;
                        ring(wake.as_deref());
                        if sent.is_err() && !publisher_gone_reported
                        {
                            publisher_gone_reported = true;
                            tracing::error!(
                                track = %key,
                                "the publisher task is gone; outbound media is being discarded"
                            );
                        }
                    }
                    Some(TransportCommand::LeaveOutAudio(key, frames)) => {
                        // The frame that follows wakes the publisher, and says if it is gone.
                        let _ = pub_cmd_tx.send(PcCommand::LeaveOutAudio(key, frames)).await;
                    }
                    Some(TransportCommand::WriteVideo(key, data, video)) => {
                        let sent = pub_cmd_tx.send(PcCommand::WriteVideo(key, data, video)).await;
                        ring(wake.as_deref());
                        if sent.is_err() && !publisher_gone_reported
                        {
                            publisher_gone_reported = true;
                            tracing::error!(
                                track = %key,
                                "the publisher task is gone; outbound media is being discarded"
                            );
                        }
                    }
                    Some(TransportCommand::Shutdown) => {
                        // Distinct from `Transport::shutdown`'s own send, which only
                        // proves the dispatcher (this task) received the request -- not
                        // that the publisher I/O loop, one hop further, got told. If
                        // that loop already died (its own `poll_once` failure is logged
                        // at its source in `pc_io_loop`), this confirms the shutdown
                        // path never reached it either, rather than leaving both silent.
                        if pub_cmd_tx.send(PcCommand::Shutdown).await.is_err() {
                            tracing::warn!(
                                "publisher I/O loop already gone; shutdown could not be \
                                 forwarded to it"
                            );
                        }
                        break;
                    }
                    None => break,
                }
            }
            // An I/O loop has ended, which only happens when the transport is being torn
            // down or a connection failed for good. Ending here ends the publisher's too.
            _ = pub_ended.recv() => break,
            _ = sub_ended.recv() => break,
        }
    }
    tracing::info!("Transport dispatch ended");
}

/// Wake the publisher loop for a frame just queued (see [`WriteWake`]).
fn ring(wake: Option<&WriteWake>) {
    if let Some(wake) = wake {
        wake.ring();
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod subscriber_offer_error_tests {
    use crate::error::{SubscriberOfferError, WebRtcError};

    /// `set_subscriber_offer` cannot genuinely reach `NoAnswerProduced` through real
    /// `peer_connection::set_remote_description` calls -- its `Offer` arm always returns
    /// `Ok(Some(answer))` (see the X6 note on `SubscriberOfferError` in `error.rs`), so
    /// there is no live path to drive this test through. Constructed directly instead,
    /// same rationale as `SignalError::SchemeRewriteRejected` in `signaling.rs`: this
    /// pins the variant and its `#[from]` conversion into `WebRtcError::Sdp`, not a
    /// message.
    #[test]
    fn no_answer_produced_converts_into_the_sdp_variant() {
        let err = WebRtcError::from(SubscriberOfferError::NoAnswerProduced);
        assert!(
            matches!(
                err,
                WebRtcError::Sdp(SubscriberOfferError::NoAnswerProduced)
            ),
            "{err:?}"
        );
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod publish_loop_tests {
    use super::{
        KeyframeRecovery, KeyframeRequests, LoopEvents, PcCommand, PlatformTrack, PublishCounters,
        TransportEvent, WriteKind, log_and_decrypt_event, note_keyframe_request, pc_io_loop,
        write_encrypted_or_drop,
    };
    use crate::e2ee_io::EncryptionPolicy;
    use crate::peer_connection::{PcEvent, PeerConnectionHandle, create_peer_connection};
    use photon_codec::VideoCodec;
    use photon_platform::call_media::SentSize;
    use photon_types::{MediaTrackKey, PlaintextMedia, WireMedia};
    use std::collections::HashMap;
    use std::net::UdpSocket;
    use std::sync::{Arc, Mutex};
    use str0m::media::Mid;
    use tokio::sync::mpsc;

    fn handle() -> PeerConnectionHandle {
        Arc::new(Mutex::new(create_peer_connection("pc-test".to_owned())))
    }

    fn video_write_failures(handle: &PeerConnectionHandle) -> u64 {
        handle
            .lock()
            .expect("pc lock")
            .diagnostics
            .outbound(MediaTrackKey::camera())
            .snapshot()
            .write_failures
    }

    /// No m-line is negotiated, so the write has nowhere to go: it is offered, refused by the
    /// connection, and counted as a failed write rather than dropped without trace.
    #[test]
    fn a_write_the_connection_refuses_is_counted_as_offered_and_failed() {
        let handle = handle();
        let mut counters = PublishCounters::default();

        write_encrypted_or_drop(
            &handle,
            None,
            MediaTrackKey::camera(),
            PlaintextMedia::from_encoder(vec![0x10; 32]),
            WriteKind::Video(VideoCodec::Vp8.into()),
            &mut counters,
            &mut KeyframeRecovery::default(),
        );

        assert_eq!(counters.offered, 1);
        assert_eq!(counters.write_failed, 1);
        assert_eq!(counters.written, 0);
        assert_eq!(counters.encrypt_dropped, 0);
        assert!(counters.last_failure.is_some());
        assert_eq!(video_write_failures(&handle), 1);
    }

    #[test]
    fn an_audio_write_the_connection_refuses_is_counted_too() {
        let handle = handle();
        let mut counters = PublishCounters::default();

        write_encrypted_or_drop(
            &handle,
            None,
            MediaTrackKey::camera(),
            PlaintextMedia::from_encoder(vec![0x10; 8]),
            WriteKind::Audio,
            &mut counters,
            &mut KeyframeRecovery::default(),
        );

        assert_eq!((counters.offered, counters.write_failed), (1, 1));
    }

    #[test]
    fn inbound_audio_is_counted_and_passed_through_without_e2ee() {
        let handle = handle();
        let mut pc = handle.lock().expect("pc lock");
        let mut count = 0_u64;
        let event = PcEvent::AudioData {
            mid: "aud".to_owned(),
            data: WireMedia::from_network(vec![1, 2, 3]),
            arrival: crate::voice_arrivals::Arrival::default(),
        };

        let out = log_and_decrypt_event(&mut pc, event, None, &mut count)
            .expect("unencrypted audio passes through");
        drop(pc);

        assert_eq!(count, 1);
        let received = handle
            .lock()
            .expect("pc lock")
            .diagnostics
            .inbound_audio("aud")
            .snapshot()
            .frames_received;
        assert_eq!(received, 1, "the call diagnostics count the frame as received");
        assert!(
            matches!(&out, PcEvent::AudioData { mid, .. } if mid == "aud"),
            "{out:?}"
        );
    }

    /// `pc_io_loop` owns the publisher connection: it must work through its commands and end
    /// only on `Shutdown`. A body that returns at once would drop every queued frame.
    #[test]
    fn the_publisher_loop_works_through_its_commands_and_ends_on_shutdown() {
        let handle = handle();
        let socket = Arc::new(UdpSocket::bind("127.0.0.1:0").expect("loopback bind"));
        let (cmd_tx, cmd_rx) = mpsc::channel::<PcCommand>(4);
        let (event_tx, _event_rx) = mpsc::channel(4);
        let (events, mut ended) = LoopEvents::new(event_tx, TransportEvent::PublisherEvent);
        cmd_tx
            .try_send(PcCommand::WriteVideo(
                MediaTrackKey::camera(),
                PlaintextMedia::from_encoder(vec![0x10; 32]),
                VideoCodec::Vp8.into(),
            ))
            .expect("queue has room");
        cmd_tx
            .try_send(PcCommand::Shutdown)
            .expect("queue has room");

        pc_io_loop(
            Arc::clone(&handle),
            socket,
            Some(cmd_rx),
            events,
            EncryptionPolicy::default(),
            None,
            None,
        );

        assert_eq!(video_write_failures(&handle), 1);
        assert_eq!(
            ended.try_recv(),
            Err(mpsc::error::TryRecvError::Disconnected),
            "the dispatcher is told that the loop ended"
        );
    }

    /// Publishing waited seconds for the connection because the io loop held its lock for the
    /// whole of every idle wait for a datagram and, the mutex being unfair, took it straight
    /// back. Anyone else who needed the connection -- an offer, an applied answer -- was
    /// starved. With the wait done unlocked, a locker gets in within a poll or two.
    #[test]
    fn an_idle_io_loop_leaves_the_connection_free_for_other_users() {
        let handle = handle();
        let socket = Arc::new(UdpSocket::bind("127.0.0.1:0").expect("loopback bind"));
        let (cmd_tx, cmd_rx) = mpsc::channel::<PcCommand>(4);
        let (event_tx, _event_rx) = mpsc::channel(4);
        let (events, _ended) = LoopEvents::new(event_tx, TransportEvent::PublisherEvent);
        let io = {
            let handle = Arc::clone(&handle);
            std::thread::spawn(move || {
                pc_io_loop(
                    handle,
                    socket,
                    Some(cmd_rx),
                    events,
                    EncryptionPolicy::default(),
                    None,
                    None,
                );
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(100));

        let mut worst = std::time::Duration::ZERO;
        for _ in 0..25 {
            let asked = std::time::Instant::now();
            drop(handle.lock().expect("pc lock"));
            worst = worst.max(asked.elapsed());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        cmd_tx
            .try_send(PcCommand::Shutdown)
            .expect("queue has room");
        io.join().expect("io loop ends");

        assert!(
            worst < std::time::Duration::from_millis(200),
            "the connection was unavailable for {worst:?} while the io loop sat idle"
        );
    }

    /// A frame queued while the loop waits on its socket is taken at once, not when the wait
    /// times out: the wake ends the wait, and is discarded rather than handed over as media.
    #[test]
    fn a_wake_ends_the_loops_wait_without_reaching_the_connection() {
        use super::receive_phase;
        use crate::livekit::write_wake::WriteWake;
        use crate::socket_reader::SocketReader;
        use std::time::{Duration, Instant};

        let socket = UdpSocket::bind("0.0.0.0:0").expect("bind");
        let (wake, receipt) = WriteWake::for_socket(&socket).expect("wake");
        let handle = handle();
        handle.lock().expect("pc lock").wake_source = Some(receipt.source);
        let mut recv_buf = vec![0u8; 2000];

        wake.ring();
        let started = Instant::now();
        assert!(receive_phase(
            &handle,
            &mut SocketReader::new(&socket),
            &mut recv_buf,
            Duration::from_secs(10),
            Duration::ZERO,
        ));

        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the wake ended the wait, which took {:?}",
            started.elapsed()
        );
        assert_eq!(
            handle.lock().expect("pc lock").recv_log_count,
            0,
            "the wake was not fed to the connection"
        );
    }

    /// What comes shortly after the first datagram is fed in with it, before the loop looks at
    /// the events: the first alone would wake everything behind the loop, and so would the next.
    #[test]
    fn datagrams_that_come_close_together_are_fed_in_together() {
        use super::receive_phase;
        use crate::socket_reader::SocketReader;
        use std::time::Duration;

        /// Enough of an RTP packet to be taken for one.
        const RTP: [u8; 16] = [0x80, 111, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];

        for gather in [Duration::from_millis(5), Duration::from_millis(400)] {
            let socket = UdpSocket::bind("127.0.0.1:0").expect("bind");
            let mut reader = SocketReader::new(&socket);
            // The first is slept through where the kernel allows it; the second never is.
            let sfu = UdpSocket::bind("127.0.0.1:0").expect("bind");
            sfu.connect(socket.local_addr().expect("address")).expect("connect");
            let handle = handle();
            let mut recv_buf = vec![0u8; 2000];
            let later = gather / 4;
            sfu.send(&RTP).expect("send");
            let sender = std::thread::spawn(move || {
                for _ in 0..100 {
                    sfu.send(&RTP).expect("send");
                }
                std::thread::sleep(later);
                sfu.send(&RTP).expect("send");
            });
            let wait = Duration::from_secs(10);
            assert!(receive_phase(&handle, &mut reader, &mut recv_buf, wait, gather));
            sender.join().expect("sent");
            let fed = handle.lock().expect("pc lock").recv_log_count;
            // A busy machine may send late in the shorter time.
            if gather > Duration::from_millis(100) {
                assert_eq!(fed, 102);
            } else {
                assert!(fed > 1, "only the first was fed in");
            }
        }
    }

    /// A frame lost after the writer took it leaves the frames behind it undecodable. The
    /// producer is asked for a keyframe when the next frame gets through, once, and for the
    /// track that lost it.
    #[test]
    fn a_keyframe_is_asked_for_when_video_flows_again_after_a_loss() {
        let requests = Arc::new(KeyframeRequests::default());
        let mut recovery = KeyframeRecovery::new(Some(Arc::clone(&requests)));
        let screen = MediaTrackKey::screen_share();

        recovery.sent(screen, SentSize::Full, false);
        assert!(!requests.take(PlatformTrack::Screen), "nothing was lost");

        recovery.lost(screen, SentSize::Full);
        recovery.lost(screen, SentSize::Full);
        assert!(
            !requests.take(PlatformTrack::Screen),
            "no ask while nothing can be sent"
        );
        recovery.sent(screen, SentSize::Full, false);
        assert!(requests.take(PlatformTrack::Screen));
        assert!(
            !requests.take(PlatformTrack::Camera),
            "the camera lost nothing"
        );
        recovery.sent(screen, SentSize::Full, false);
        assert!(!requests.take(PlatformTrack::Screen), "asked once per loss");
    }

    /// When the first frame through after a loss is a keyframe, receivers can start on it.
    #[test]
    fn a_keyframe_after_a_loss_needs_no_ask() {
        let requests = Arc::new(KeyframeRequests::default());
        let mut recovery = KeyframeRecovery::new(Some(Arc::clone(&requests)));
        recovery.lost(MediaTrackKey::camera(), SentSize::Full);
        recovery.sent(MediaTrackKey::camera(), SentSize::Full, true);
        recovery.sent(MediaTrackKey::camera(), SentSize::Full, false);
        assert!(!requests.take(PlatformTrack::Camera));

        recovery.lost(MediaTrackKey::microphone(), SentSize::Full);
        recovery.sent(MediaTrackKey::microphone(), SentSize::Full, false);
        assert!(
            !recovery.is_broken(MediaTrackKey::microphone(), SentSize::Full),
            "audio has no keyframes"
        );
    }

    /// The share's first keyframe is written before the far end has answered its section,
    /// and the write fails. That loss is recorded, so the frame that does get through asks.
    #[test]
    fn a_video_frame_the_connection_refuses_is_recorded_as_lost() {
        let handle = handle();
        let mut counters = PublishCounters::default();
        let mut recovery = KeyframeRecovery::default();
        let screen = MediaTrackKey::screen_share();
        write_encrypted_or_drop(
            &handle,
            None,
            screen,
            PlaintextMedia::from_encoder(vec![0, 0, 0, 1, 0x65, 0x88]),
            WriteKind::Video(VideoCodec::H264.into()),
            &mut counters,
            &mut recovery,
        );
        assert_eq!(counters.write_failed, 1, "the track has no section yet");
        assert!(recovery.is_broken(screen, SentSize::Full));
        assert!(!recovery.is_broken(MediaTrackKey::camera(), SentSize::Full));
    }

    #[test]
    fn a_keyframe_ask_on_a_video_mid_latches_that_track_only() {
        let send_mids = HashMap::from([
            (MediaTrackKey::microphone(), Mid::from("0")),
            (MediaTrackKey::camera(), Mid::from("1")),
            (MediaTrackKey::screen_share(), Mid::from("2")),
        ]);
        let requests = KeyframeRequests::default();

        note_keyframe_request(&requests, &send_mids, "2", None);
        assert!(requests.take(PlatformTrack::Screen));
        assert!(!requests.take(PlatformTrack::Camera));

        note_keyframe_request(&requests, &send_mids, "0", None);
        note_keyframe_request(&requests, &send_mids, "9", None);
        assert!(
            !requests.take(PlatformTrack::Camera),
            "audio and unknown mids ask for nothing"
        );
    }

    /// A receiver of one size cannot start on a keyframe of another.
    #[test]
    fn a_keyframe_ask_that_names_a_size_latches_that_size_only() {
        let send_mids = HashMap::from([(MediaTrackKey::camera(), Mid::from("1"))]);
        let requests = KeyframeRequests::default();

        note_keyframe_request(&requests, &send_mids, "1", Some("h"));
        assert!(!requests.take(PlatformTrack::Camera));
        assert!(!requests.take_size(PlatformTrack::Camera, SentSize::Quarter));
        assert!(requests.take_size(PlatformTrack::Camera, SentSize::Half));

        note_keyframe_request(&requests, &send_mids, "1", Some("x"));
        assert!(!requests.take(PlatformTrack::Camera), "no size has that name");
    }

    /// A loss in one size asks for a keyframe of that size.
    #[test]
    fn a_loss_in_one_size_leaves_the_others_alone() {
        let requests = Arc::new(KeyframeRequests::default());
        let mut recovery = KeyframeRecovery::new(Some(Arc::clone(&requests)));
        let camera = MediaTrackKey::camera();
        recovery.lost(camera, SentSize::Quarter);
        recovery.sent(camera, SentSize::Full, false);
        assert!(!requests.take(PlatformTrack::Camera));
        recovery.sent(camera, SentSize::Quarter, false);
        assert!(!requests.take(PlatformTrack::Camera));
        assert!(requests.take_size(PlatformTrack::Camera, SentSize::Quarter));
    }
}
