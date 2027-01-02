//! `WebCallMedia` in headless Chromium against a scripted SFU. Run with
//! `cargo test -p photon-browser --target wasm32-unknown-unknown --test call_media`.
//!
//! The SFU is two `RTCPeerConnection`s in the same page driven by this file: one offers media
//! to the client (the subscriber side), one answers the client's publishes. Signalling goes
//! over an in-page channel through `SignalDialer`; there is no `LiveKit` server. Media is
//! synthetic (a canvas and an oscillator, from `e2ee_loopback_helpers.js`). Nothing here
//! calls `getUserMedia` or `getDisplayMedia`.
#![cfg(target_arch = "wasm32")]
// Test code. Futures hold `JsValue`s and are `!Send` by nature: the browser runs one thread.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::future_not_send,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::doc_markdown,
    clippy::arithmetic_side_effects,
    clippy::option_if_let_else,
    clippy::missing_const_for_fn,
    clippy::indexing_slicing
)]

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use photon_platform::BoxFuture;
use photon_platform::call_media::{
    CallMediaBackend, CallState, ConnectError, MediaSession, ParticipantId, ResumeState, SessionError,
    SfuGrant, TrackKind, UnsupportedReason,
};
use photon_types::VideoPicture;
use photon_browser::call_media::{
    Candidate, Dialed, Joining, SignalDialer, SignalEvent, SignalLink, Target, TrackProvider, WebCallMedia,
    WebMediaError, parse_candidate, trickle_request,
};
use photon_browser::e2ee::E2eeOptions;
use futures_channel::mpsc;
use js_sys::{Promise, Reflect};
use livekit_protocol as lk;
use prost::Message as _;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{
    MediaStream, MediaStreamTrack, RtcConfiguration, RtcIceCandidateInit, RtcOfferOptions, RtcPeerConnection,
    RtcPeerConnectionIceEvent, RtcRtpTransceiverDirection, RtcRtpTransceiverInit, RtcSdpType,
    RtcSessionDescriptionInit, RtcTrackEvent,
};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(module = "/tests/e2ee_loopback_helpers.js")]
extern "C" {
    #[wasm_bindgen(js_name = makeMedia)]
    fn make_media() -> JsValue;
    #[wasm_bindgen(js_name = stopMedia)]
    fn stop_media(media: &JsValue);
    #[wasm_bindgen(js_name = mediaStream)]
    fn media_stream(media: &JsValue) -> MediaStream;
    fn sleep(ms: u32) -> Promise;
}

const WAIT_MS: u32 = 20_000;
const POLL_MS: u32 = 250;

async fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let mut waited = 0;
    while !done() {
        assert!(waited < WAIT_MS, "timed out waiting for {what}");
        JsFuture::from(sleep(POLL_MS)).await.unwrap();
        waited += POLL_MS;
    }
}

fn video_track(media: &JsValue) -> MediaStreamTrack {
    media_stream(media)
        .get_video_tracks()
        .get(0)
        .dyn_into()
        .unwrap()
}

fn description(kind: RtcSdpType, sdp: &str) -> RtcSessionDescriptionInit {
    let init = RtcSessionDescriptionInit::new(kind);
    init.set_sdp(sdp);
    init
}

fn sdp_of(description: &JsValue) -> String {
    Reflect::get(description, &"sdp".into())
        .unwrap()
        .as_string()
        .unwrap()
}

/// Rewrite every stream id in `sdp` to `stream_id`, as `LiveKit` names them (`PA_x|TR_y`).
fn with_stream_id(sdp: &str, stream_id: &str) -> String {
    sdp.lines()
        .map(|line| {
            let rest = line
                .strip_prefix("a=msid:")
                .or_else(|| line.split_once(" msid:").map(|(_, r)| r));
            match rest {
                Some(rest) => {
                    let track = rest.split_whitespace().nth(1).unwrap_or("");
                    let head = line.split("msid:").next().unwrap_or("");
                    format!("{head}msid:{stream_id} {track}")
                }
                None => line.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join("\r\n")
        + "\r\n"
}

// ---------------------------------------------------------------------------------------
// The scripted SFU
// ---------------------------------------------------------------------------------------

struct FakeSfu {
    /// To each connection the client made, the newest last.
    events: RefCell<Vec<mpsc::UnboundedSender<SignalEvent>>>,
    /// Sends media to the client.
    to_client: RtcPeerConnection,
    /// Receives what the client publishes.
    from_client: RtcPeerConnection,
    seen: RefCell<Vec<lk::signal_request::Message>>,
    received_track_ids: RefCell<Vec<String>>,
    queued_ice: RefCell<Vec<(Target, Candidate)>>,
    ready: RefCell<[bool; 2]>,
    handlers: RefCell<Vec<Box<dyn Any>>>,
}

/// Offer only codecs whose mime type is `only`, and the RTX or RED entries that ride with them.
fn prefer_only(transceiver: &web_sys::RtcRtpTransceiver, only: &str) {
    let class = Reflect::get(&js_sys::global(), &"RTCRtpSender".into()).unwrap();
    let get: js_sys::Function = Reflect::get(&class, &"getCapabilities".into())
        .unwrap()
        .dyn_into()
        .unwrap();
    let capabilities = get.call1(&class, &"video".into()).unwrap();
    let codecs: js_sys::Array = Reflect::get(&capabilities, &"codecs".into())
        .unwrap()
        .dyn_into()
        .unwrap();
    let chosen: js_sys::Array = codecs
        .iter()
        .filter(|codec| {
            Reflect::get(codec, &"mimeType".into())
                .unwrap()
                .as_string()
                .is_some_and(|m| m.eq_ignore_ascii_case(only))
        })
        .collect();
    assert!(chosen.length() > 0, "this browser cannot send {only}");
    let set: js_sys::Function = Reflect::get(transceiver, &"setCodecPreferences".into())
        .unwrap()
        .dyn_into()
        .unwrap();
    set.call1(transceiver, &chosen).unwrap();
}

fn new_pc() -> RtcPeerConnection {
    RtcPeerConnection::new_with_configuration(&RtcConfiguration::new()).unwrap()
}

impl FakeSfu {
    fn tell(&self, event: SignalEvent) {
        let events = self.events.borrow();
        // The client may be gone.
        events.last().unwrap().unbounded_send(event).ok();
    }

    fn push(&self, message: lk::signal_response::Message) {
        let bytes = lk::SignalResponse {
            message: Some(message),
        }
        .encode_to_vec();
        self.tell(SignalEvent::Message(bytes));
    }

    fn push_candidate(&self, target: Target, raw: &web_sys::RtcIceCandidate) {
        let candidate = Candidate {
            candidate: raw.candidate(),
            sdp_mid: raw.sdp_mid(),
            sdp_m_line_index: raw.sdp_m_line_index(),
            username_fragment: None,
        };
        if candidate.candidate.is_empty() {
            return;
        }
        let Ok(lk::signal_request::Message::Trickle(trickle)) = trickle_request(target, &candidate)
        else {
            return;
        };
        self.push(lk::signal_response::Message::Trickle(trickle));
    }

    fn pc_of(&self, target: Target) -> &RtcPeerConnection {
        match target {
            Target::Subscriber => &self.to_client,
            Target::Publisher => &self.from_client,
        }
    }

    fn slot_of(target: Target) -> usize {
        usize::from(target == Target::Publisher)
    }

    async fn add_or_queue(&self, target: Target, candidate: Candidate) {
        if !self.ready.borrow()[Self::slot_of(target)] {
            self.queued_ice.borrow_mut().push((target, candidate));
            return;
        }
        let init = RtcIceCandidateInit::new(&candidate.candidate);
        init.set_sdp_mid(candidate.sdp_mid.as_deref());
        init.set_sdp_m_line_index(candidate.sdp_m_line_index);
        let promise = self
            .pc_of(target)
            .add_ice_candidate_with_opt_rtc_ice_candidate_init(Some(&init));
        // A candidate the connection refuses is not this fake's concern.
        let _ = JsFuture::from(promise).await;
    }

    async fn became_ready(&self, target: Target) {
        self.ready.borrow_mut()[Self::slot_of(target)] = true;
        let queued: Vec<_> = std::mem::take(&mut *self.queued_ice.borrow_mut());
        for (t, candidate) in queued {
            self.add_or_queue(t, candidate).await;
        }
    }

    async fn handle(self: &Rc<Self>, message: lk::signal_request::Message) {
        use lk::signal_request::Message;
        self.seen.borrow_mut().push(message.clone());
        match message {
            Message::Answer(answer) => {
                JsFuture::from(
                    self.to_client
                        .set_remote_description(&description(RtcSdpType::Answer, &answer.sdp)),
                )
                .await
                .unwrap();
                self.became_ready(Target::Subscriber).await;
            }
            Message::Offer(offer) => {
                JsFuture::from(
                    self.from_client
                        .set_remote_description(&description(RtcSdpType::Offer, &offer.sdp)),
                )
                .await
                .unwrap();
                let answer = JsFuture::from(self.from_client.create_answer())
                    .await
                    .unwrap();
                let sdp = sdp_of(&answer);
                JsFuture::from(
                    self.from_client
                        .set_local_description(&answer.unchecked_into()),
                )
                .await
                .unwrap();
                self.push(lk::signal_response::Message::Answer(
                    lk::SessionDescription {
                        r#type: "answer".into(),
                        sdp,
                        ..Default::default()
                    },
                ));
                self.became_ready(Target::Publisher).await;
            }
            Message::Trickle(trickle) => {
                if let Ok(Some(candidate)) = parse_candidate(&trickle.candidate_init) {
                    self.add_or_queue(Target::from_lk(trickle.target), candidate)
                        .await;
                }
            }
            Message::AddTrack(add) => {
                let sid = format!("TR_pub_{}", self.seen.borrow().len());
                self.push(lk::signal_response::Message::TrackPublished(
                    lk::TrackPublishedResponse {
                        cid: add.cid,
                        track: Some(lk::TrackInfo {
                            sid,
                            ..Default::default()
                        }),
                    },
                ));
            }
            _ => {}
        }
    }

    /// Offer `track` to the client as `stream_id`, the way the SFU forwards another
    /// participant's media.
    async fn offer_media(&self, track: &MediaStreamTrack, stream_id: &str, only: Option<&str>) {
        let init = RtcRtpTransceiverInit::new();
        init.set_direction(RtcRtpTransceiverDirection::Sendonly);
        let stream = MediaStream::new().unwrap();
        stream.add_track(track);
        init.set_streams(&js_sys::Array::of1(&stream));
        let transceiver = self
            .to_client
            .add_transceiver_with_media_stream_track_and_init(track, &init);
        if let Some(only) = only {
            prefer_only(&transceiver, only);
        }
        self.offer(stream_id, false).await;
    }

    /// Offer what is sent to the client, all of it as `stream_id`.
    async fn offer(&self, stream_id: &str, new_path: bool) {
        let options = RtcOfferOptions::new();
        options.set_ice_restart(new_path);
        let offer = self.to_client.create_offer_with_rtc_offer_options(&options);
        let offer = JsFuture::from(offer).await.unwrap();
        let sdp = sdp_of(&offer);
        // The page keeps the original description; only the text the client sees is renamed.
        JsFuture::from(
            self.to_client
                .set_local_description(&offer.unchecked_into()),
        )
        .await
        .unwrap();
        self.push(lk::signal_response::Message::Offer(
            lk::SessionDescription {
                r#type: "offer".into(),
                sdp: with_stream_id(&sdp, stream_id),
                ..Default::default()
            },
        ));
    }

    /// The signalling connection closes, as it does when the network goes away.
    fn hang_up(&self) {
        self.tell(SignalEvent::Closed {
            code: 1006,
            reason: String::new(),
        });
    }

    /// The ICE user names of the offers the client made, in order.
    fn offered_paths(&self) -> Vec<String> {
        let seen = self.seen.borrow();
        let offers = seen.iter().filter_map(|m| match m {
            lk::signal_request::Message::Offer(offer) => Some(&offer.sdp),
            _ => None,
        });
        offers
            .map(|sdp| {
                let ufrag = sdp.lines().find_map(|line| line.strip_prefix("a=ice-ufrag:"));
                ufrag.unwrap().to_owned()
            })
            .collect()
    }

    fn has_seen(&self, test: impl Fn(&lk::signal_request::Message) -> bool) -> bool {
        self.seen.borrow().iter().any(test)
    }

    fn count_offers(&self) -> usize {
        self.seen
            .borrow()
            .iter()
            .filter(|m| matches!(m, lk::signal_request::Message::Offer(_)))
            .count()
    }
}

struct ScriptedLink {
    requests: mpsc::UnboundedSender<Vec<u8>>,
    closed: Rc<RefCell<bool>>,
}

impl SignalLink for ScriptedLink {
    fn send(&self, bytes: &[u8]) -> Result<(), WebMediaError> {
        if *self.closed.borrow() {
            return Err(WebMediaError::SignalClosed);
        }
        self.requests
            .unbounded_send(bytes.to_vec())
            .map_err(|_| WebMediaError::SignalClosed)
    }

    fn close(&self) {
        *self.closed.borrow_mut() = true;
    }
}

struct ScriptedDialer {
    sfu: Rc<FakeSfu>,
    requests: RefCell<Option<mpsc::UnboundedReceiver<Vec<u8>>>>,
    requests_tx: mpsc::UnboundedSender<Vec<u8>>,
    events: RefCell<Option<mpsc::UnboundedReceiver<SignalEvent>>>,
    closed: Rc<RefCell<bool>>,
    /// What to send right after the connection opens.
    greeting: RefCell<Option<lk::signal_response::Message>>,
    /// What to answer when the session is asked for again; nothing when `None`.
    takes_back: RefCell<Option<lk::signal_response::Message>>,
    /// The token and participant of each time it was asked for again.
    asked_again: RefCell<Vec<(String, String)>>,
    /// Connections for a session asked for again that were let go of before they were answered.
    given_up: Rc<Cell<u32>>,
}

/// Counts the connections that are dropped.
struct CountedLink {
    link: ScriptedLink,
    dropped: Rc<Cell<u32>>,
}

impl SignalLink for CountedLink {
    fn send(&self, bytes: &[u8]) -> Result<(), WebMediaError> {
        self.link.send(bytes)
    }

    fn close(&self) {
        self.link.close();
    }
}

impl Drop for CountedLink {
    fn drop(&mut self) {
        self.dropped.set(self.dropped.get() + 1);
    }
}

fn serve(sfu: &Rc<FakeSfu>, mut requests: mpsc::UnboundedReceiver<Vec<u8>>) {
    let sfu = Rc::clone(sfu);
    spawn_local(async move {
        use futures_util::StreamExt;
        while let Some(bytes) = requests.next().await {
            let request = lk::SignalRequest::decode(bytes.as_slice()).unwrap();
            if let Some(message) = request.message {
                sfu.handle(message).await;
            }
        }
    });
}

impl ScriptedDialer {
    fn dial_again(&self, token: &str, sid: &str) -> Dialed {
        let asked = (token.to_owned(), sid.to_owned());
        self.asked_again.borrow_mut().push(asked);
        let (events_tx, events) = mpsc::unbounded();
        let (requests, requests_rx) = mpsc::unbounded();
        serve(&self.sfu, requests_rx);
        self.sfu.events.borrow_mut().push(events_tx);
        if let Some(answer) = self.takes_back.borrow_mut().take() {
            self.sfu.push(answer);
        }
        Dialed {
            link: Rc::new(CountedLink {
                link: ScriptedLink {
                    requests,
                    closed: Rc::default(),
                },
                dropped: Rc::clone(&self.given_up),
            }),
            events,
        }
    }
}

impl SignalDialer for ScriptedDialer {
    fn dial<'a>(
        &'a self,
        grant: &'a SfuGrant,
        joining: Joining<'a>,
    ) -> BoxFuture<'a, Result<Dialed, ConnectError>> {
        Box::pin(async move {
            if let Joining::Again(sid) = joining {
                return Ok(self.dial_again(&grant.token, sid));
            }
            serve(&self.sfu, self.requests.borrow_mut().take().unwrap());
            if let Some(greeting) = self.greeting.borrow_mut().take() {
                self.sfu.push(greeting);
            }
            Ok(Dialed {
                link: Rc::new(ScriptedLink {
                    requests: self.requests_tx.clone(),
                    closed: Rc::clone(&self.closed),
                }),
                events: self.events.borrow_mut().take().unwrap(),
            })
        })
    }
}

fn participant(
    sid: &str,
    identity: &str,
    tracks: &[(&str, lk::TrackSource)],
) -> lk::ParticipantInfo {
    lk::ParticipantInfo {
        sid: sid.into(),
        identity: identity.into(),
        state: lk::participant_info::State::Active.into(),
        tracks: tracks
            .iter()
            .map(|(sid, source)| lk::TrackInfo {
                sid: (*sid).into(),
                source: (*source).into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

fn join(others: Vec<lk::ParticipantInfo>) -> lk::signal_response::Message {
    lk::signal_response::Message::Join(lk::JoinResponse {
        participant: Some(participant("PA_me", "@me:example.org:MYDEVICE", &[])),
        other_participants: others,
        subscriber_primary: true,
        ..Default::default()
    })
}

fn scripted(greeting: Option<lk::signal_response::Message>) -> (Rc<FakeSfu>, Rc<ScriptedDialer>) {
    let (events_tx, events_rx) = mpsc::unbounded();
    let (requests_tx, requests_rx) = mpsc::unbounded();
    let sfu = Rc::new(FakeSfu {
        events: RefCell::new(vec![events_tx]),
        to_client: new_pc(),
        from_client: new_pc(),
        seen: RefCell::new(Vec::new()),
        received_track_ids: RefCell::new(Vec::new()),
        queued_ice: RefCell::new(Vec::new()),
        ready: RefCell::new([false; 2]),
        handlers: RefCell::new(Vec::new()),
    });
    for (target, pc) in [
        (Target::Subscriber, &sfu.to_client),
        (Target::Publisher, &sfu.from_client),
    ] {
        let weak = Rc::downgrade(&sfu);
        let on_candidate = Closure::<dyn FnMut(RtcPeerConnectionIceEvent)>::new(
            move |event: RtcPeerConnectionIceEvent| {
                if let (Some(sfu), Some(candidate)) = (weak.upgrade(), event.candidate()) {
                    sfu.push_candidate(target, &candidate);
                }
            },
        );
        pc.set_onicecandidate(Some(on_candidate.as_ref().unchecked_ref()));
        sfu.handlers.borrow_mut().push(Box::new(on_candidate));
    }
    let weak = Rc::downgrade(&sfu);
    let on_track = Closure::<dyn FnMut(RtcTrackEvent)>::new(move |event: RtcTrackEvent| {
        if let Some(sfu) = weak.upgrade() {
            sfu.received_track_ids.borrow_mut().push(event.track().id());
        }
    });
    sfu.from_client
        .set_ontrack(Some(on_track.as_ref().unchecked_ref()));
    sfu.handlers.borrow_mut().push(Box::new(on_track));
    let dialer = Rc::new(ScriptedDialer {
        sfu: Rc::clone(&sfu),
        requests: RefCell::new(Some(requests_rx)),
        requests_tx,
        events: RefCell::new(Some(events_rx)),
        closed: Rc::new(RefCell::new(false)),
        greeting: RefCell::new(greeting),
        takes_back: RefCell::new(None),
        asked_again: RefCell::default(),
        given_up: Rc::default(),
    });
    (sfu, dialer)
}

fn grant() -> SfuGrant {
    SfuGrant {
        url: "wss://sfu.test.invalid".into(),
        token: "scripted".into(),
    }
}

fn backend(dialer: Rc<ScriptedDialer>, provider: TrackProvider) -> WebCallMedia {
    WebCallMedia::new(provider, E2eeOptions::default())
        .with_dialer(dialer)
        .without_frame_e2ee_for_tests()
}

fn no_tracks() -> TrackProvider {
    Rc::new(|_| None)
}

async fn connect(backend: &WebCallMedia) -> Box<dyn MediaSession> {
    match backend.connect(grant()).await {
        Ok(session) => session,
        Err(e) => panic!("connect failed: {e:?}"),
    }
}

fn bob() -> ParticipantId {
    ParticipantId {
        user_id: "@bob:example.org".into(),
        device_id: "BOBDEVICE".into(),
    }
}

// ---------------------------------------------------------------------------------------
// Connect errors
// ---------------------------------------------------------------------------------------

#[wasm_bindgen_test]
async fn a_socket_that_cannot_open_is_unreachable() {
    // Nothing listens on port 1, and the validate request fails at the network level too.
    let backend = WebCallMedia::new(no_tracks(), E2eeOptions::default());
    let result = backend
        .connect(SfuGrant {
            url: "ws://127.0.0.1:1".into(),
            token: "t".into(),
        })
        .await;
    match result {
        Err(ConnectError::Unreachable { url, .. }) => assert_eq!(url, "ws://127.0.0.1:1"),
        Err(other) => panic!("expected Unreachable, got {other:?}"),
        Ok(_) => panic!("connected to nothing"),
    }
}

#[wasm_bindgen_test]
async fn a_url_that_is_not_an_sfu_url_is_a_signalling_fault() {
    let backend = WebCallMedia::new(no_tracks(), E2eeOptions::default());
    let result = backend
        .connect(SfuGrant {
            url: "ftp://example.org".into(),
            token: "t".into(),
        })
        .await;
    assert!(matches!(result, Err(ConnectError::Signalling { .. })));
}

#[wasm_bindgen_test]
async fn a_socket_that_closes_before_the_join_response_is_a_signalling_fault() {
    let (sfu, dialer) = scripted(None);
    sfu.hang_up();
    let result = backend(dialer, no_tracks()).connect(grant()).await;
    assert!(matches!(result, Err(ConnectError::Signalling { .. })));
}

#[wasm_bindgen_test]
async fn no_join_response_in_time_is_a_timeout() {
    let (_sfu, dialer) = scripted(None);
    let result = backend(dialer, no_tracks())
        .with_connect_timeout_ms(400)
        .connect(grant())
        .await;
    match result {
        Err(ConnectError::TimedOut { url }) => assert_eq!(url, grant().url),
        Err(other) => panic!("expected TimedOut, got {other:?}"),
        Ok(_) => panic!("joined without a join response"),
    }
}

// ---------------------------------------------------------------------------------------
// A joined session
// ---------------------------------------------------------------------------------------

#[wasm_bindgen_test]
async fn subscribe_knows_who_is_in_the_room_and_stats_say_connected() {
    let (_sfu, dialer) = scripted(Some(join(vec![participant(
        "PA_bob",
        "@bob:example.org:BOBDEVICE",
        &[],
    )])));
    let session = connect(&backend(dialer, no_tracks())).await;

    let id = session.subscribe(bob(), TrackKind::Camera).await.unwrap();
    assert_eq!(id.0, "@bob:example.org:BOBDEVICE/video-camera");
    let stranger = ParticipantId {
        user_id: "@eve:example.org".into(),
        device_id: "E".into(),
    };
    assert!(matches!(
        session.subscribe(stranger, TrackKind::Camera).await,
        Err(SessionError::ParticipantNotFound { .. })
    ));
    let stats = session.stats();
    assert_eq!(stats.call.state, CallState::Connected);
    assert_eq!(stats.call.participants, 1);
    assert!(session.frame_slot(&id).is_some());
    assert!(
        session
            .frame_slot(
                &session
                    .subscribe(bob(), TrackKind::Microphone)
                    .await
                    .unwrap()
            )
            .is_none()
    );
}

#[wasm_bindgen_test]
async fn publishing_with_no_local_track_fails_and_tells_the_sfu_nothing() {
    let (sfu, dialer) = scripted(Some(join(vec![])));
    let session = connect(&backend(dialer, no_tracks())).await;
    let result = session.publish(TrackKind::Camera).await;
    assert!(matches!(result, Err(SessionError::Transport { .. })));
    assert!(!sfu.has_seen(|m| matches!(m, lk::signal_request::Message::AddTrack(_))));
}

#[wasm_bindgen_test]
async fn dropping_the_session_tells_the_sfu_to_leave() {
    let (sfu, dialer) = scripted(Some(join(vec![])));
    let session = connect(&backend(dialer, no_tracks())).await;
    drop(session);
    wait_for("the leave request", || {
        sfu.has_seen(|m| matches!(m, lk::signal_request::Message::Leave(_)))
    })
    .await;
}

#[wasm_bindgen_test]
async fn a_remote_video_track_reaches_its_participants_frame_slot() {
    let (sfu, dialer) = scripted(Some(join(vec![participant(
        "PA_bob",
        "@bob:example.org:BOBDEVICE",
        &[("TR_bob_cam", lk::TrackSource::Camera)],
    )])));
    let session = connect(&backend(dialer, no_tracks())).await;
    let track_id = session.subscribe(bob(), TrackKind::Camera).await.unwrap();
    let slot = session.frame_slot(&track_id).unwrap();

    let media = make_media();
    sfu.offer_media(&video_track(&media), "PA_bob|TR_bob_cam", None)
        .await;

    wait_for("the client's answer to the SFU offer", || {
        sfu.has_seen(|m| matches!(m, lk::signal_request::Message::Answer(_)))
    })
    .await;
    let mut frame = None;
    wait_for("a decoded frame in the slot", || {
        frame = frame.take().or_else(|| slot.take_picture());
        frame.is_some()
    })
    .await;
    let frame = frame.unwrap();
    assert!(frame.width() > 0 && frame.height() > 0);
    wait_for("inbound stats for bob", || {
        session
            .stats()
            .inbound
            .iter()
            .any(|t| t.participant == bob() && t.frames_decoded > 0)
    })
    .await;
    assert!(session.take_unsupported_media().is_empty());
    let VideoPicture::Rgba(pixels) = &frame else {
        panic!("the browser hands over pixels, not {frame:?}");
    };
    assert_eq!(
        pixels.data.len(),
        usize::try_from(frame.width() * frame.height() * 4).unwrap()
    );

    // Another participant's slot stayed empty.
    let other = ParticipantId {
        user_id: "@bob:example.org".into(),
        device_id: "OTHER".into(),
    };
    assert!(
        session
            .frame_slot(&photon_browser::call_media::remote_track_id(
                &photon_browser::call_media::identity_of(&other),
                TrackKind::Camera
            ))
            .unwrap()
            .take()
            .is_none()
    );
    drop(session);
    stop_media(&media);
}

#[wasm_bindgen_test]
async fn a_published_camera_reaches_the_sfu_and_unpublish_renegotiates() {
    let (sfu, dialer) = scripted(Some(join(vec![])));
    let media = make_media();
    let camera = video_track(&media);
    // `MediaStreamTrack::clone` is the JS method that makes a new track with a new id;
    // `Clone::clone` is another handle to the same one.
    let provided = Clone::clone(&camera);
    let provider: TrackProvider =
        Rc::new(move |kind| (kind == TrackKind::Camera).then(|| Clone::clone(&provided)));
    let session = connect(&backend(dialer, provider)).await;

    let id = session.publish(TrackKind::Camera).await.unwrap();
    assert_eq!(id.0, "video-camera");
    assert_eq!(
        session.publish(TrackKind::Camera).await.unwrap(),
        id,
        "publishing a published kind again is the same track"
    );

    let add = sfu
        .seen
        .borrow()
        .iter()
        .find_map(|m| match m {
            lk::signal_request::Message::AddTrack(a) => Some(a.clone()),
            _ => None,
        })
        .expect("an AddTrack request");
    assert_eq!(add.cid, camera.id(), "the cid is the MediaStreamTrack id");
    assert_eq!(add.source, i32::from(lk::TrackSource::Camera));
    assert_eq!(add.r#type, i32::from(lk::TrackType::Video));
    assert_eq!(add.encryption, i32::from(lk::encryption::Type::None));
    assert_eq!(
        add.simulcast_codecs.first().map(|c| c.codec.as_str()),
        Some("vp8")
    );

    wait_for("the publisher offer", || sfu.count_offers() >= 1).await;
    wait_for("the SFU to receive the track", || {
        sfu.received_track_ids.borrow().contains(&camera.id())
    })
    .await;
    let offer = sfu
        .seen
        .borrow()
        .iter()
        .find_map(|m| match m {
            lk::signal_request::Message::Offer(o) => Some(o.sdp.clone()),
            _ => None,
        })
        .unwrap();
    assert!(offer.contains("m=video"));
    assert!(offer.to_lowercase().contains("vp8"));

    wait_for("outbound video stats", || {
        !session.stats().outbound_video.is_empty()
    })
    .await;

    session.unpublish(id.clone()).await.unwrap();
    wait_for("the renegotiation offer", || sfu.count_offers() >= 2).await;
    assert!(matches!(
        session.unpublish(id).await,
        Err(SessionError::TrackNotFound { .. })
    ));
    drop(session);
    stop_media(&media);
}

#[wasm_bindgen_test]
async fn an_encrypted_publish_declares_gcm_and_still_negotiates() {
    let (sfu, dialer) = scripted(Some(join(vec![])));
    let media = make_media();
    let camera = video_track(&media);
    let provided = Clone::clone(&camera);
    let provider: TrackProvider =
        Rc::new(move |kind| (kind == TrackKind::Camera).then(|| Clone::clone(&provided)));
    // The default backend: frame E2EE on, so the transform is attached before any frame.
    let backend = WebCallMedia::new(provider, E2eeOptions::default()).with_dialer(dialer);
    let session = connect(&backend).await;

    session.publish(TrackKind::Camera).await.unwrap();

    let declared = sfu
        .seen
        .borrow()
        .iter()
        .find_map(|m| match m {
            lk::signal_request::Message::AddTrack(a) => Some(a.encryption),
            _ => None,
        })
        .unwrap();
    assert_eq!(declared, i32::from(lk::encryption::Type::Gcm));
    wait_for("the SFU to receive the encrypted track", || {
        sfu.received_track_ids.borrow().contains(&camera.id())
    })
    .await;
    drop(session);
    stop_media(&media);
}

#[wasm_bindgen_test]
async fn a_track_in_a_codec_the_client_cannot_decrypt_is_reported_unsupported() {
    let (sfu, dialer) = scripted(Some(join(vec![participant(
        "PA_bob",
        "@bob:example.org:BOBDEVICE",
        &[("TR_bob_cam", lk::TrackSource::Camera)],
    )])));
    let session = connect(&backend(dialer, no_tracks())).await;
    let media = make_media();
    sfu.offer_media(&video_track(&media), "PA_bob|TR_bob_cam", Some("video/VP9"))
        .await;

    let mut reported = Vec::new();
    wait_for("an unsupported-media report", || {
        reported.extend(session.take_unsupported_media());
        !reported.is_empty()
    })
    .await;
    assert_eq!(reported.len(), 1);
    let report = reported.first().unwrap();
    assert_eq!(report.participant, bob());
    assert_eq!(report.track, TrackKind::Camera);
    assert!(matches!(
        &report.reason,
        UnsupportedReason::Codec { codec } if codec.eq_ignore_ascii_case("video/VP9")
    ));
    assert!(
        session.take_unsupported_media().is_empty(),
        "each report is returned once"
    );
    drop(session);
    stop_media(&media);
}

// ---------------------------------------------------------------------------------------
// Taking the session up again
// ---------------------------------------------------------------------------------------

fn taken_back() -> lk::signal_response::Message {
    lk::signal_response::Message::Reconnect(lk::ReconnectResponse::default())
}

fn bobs_camera() -> lk::signal_response::Message {
    join(vec![participant(
        "PA_bob",
        "@bob:example.org:BOBDEVICE",
        &[("TR_bob_cam", lk::TrackSource::Camera)],
    )])
}

#[wasm_bindgen_test]
async fn a_closed_signalling_socket_is_replaced_and_the_media_goes_on() {
    use lk::signal_request::Message;

    let (sfu, dialer) = scripted(Some(bobs_camera()));
    let media = make_media();
    let camera = video_track(&media);
    let provided = Clone::clone(&camera);
    let provider: TrackProvider =
        Rc::new(move |kind| (kind == TrackKind::Camera).then(|| Clone::clone(&provided)));
    let session = connect(&backend(Rc::clone(&dialer), provider)).await;
    session.publish(TrackKind::Camera).await.unwrap();
    sfu.offer_media(&camera, "PA_bob|TR_bob_cam", None).await;
    let track_id = session.subscribe(bob(), TrackKind::Camera).await.unwrap();
    let slot = session.frame_slot(&track_id).unwrap();
    wait_for("a picture", || slot.take_picture().is_some()).await;
    wait_for("the SFU to receive the track", || {
        !sfu.received_track_ids.borrow().is_empty()
    })
    .await;
    assert_eq!(sfu.offered_paths().len(), 1);
    let call = session.stats().call;
    assert_eq!((call.resuming.state, call.resuming.done), (ResumeState::Ready, 0));

    sfu.push(lk::signal_response::Message::RefreshToken("newer".into()));
    sfu.hang_up();
    wait_for("the closed socket to be noticed", || {
        session.stats().call.state == CallState::Reconnecting
    })
    .await;
    wait_for("a picture without a socket", || slot.take_picture().is_some()).await;

    *dialer.takes_back.borrow_mut() = Some(taken_back());
    session.resume();
    assert_eq!(session.stats().call.resuming.state, ResumeState::Running);
    wait_for("the session to be taken back", || {
        session.stats().call.resuming.done == 1
    })
    .await;
    assert_eq!(session.stats().call.state, CallState::Connected);
    assert_eq!(
        *dialer.asked_again.borrow(),
        [("newer".to_owned(), "PA_me".to_owned())]
    );

    wait_for("the offer of a new path", || sfu.offered_paths().len() == 2).await;
    let paths = sfu.offered_paths();
    assert_ne!(paths[0], paths[1], "the offer restarts ICE");
    let synced = sfu.seen.borrow().iter().find_map(|m| match m {
        Message::SyncState(sync) => Some(sync.clone()),
        _ => None,
    });
    let published = synced.unwrap().publish_tracks;
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].cid, camera.id());

    // The SFU looks for a new path for what it sends, and the same slot goes on.
    sfu.offer("PA_bob|TR_bob_cam", true).await;
    wait_for("the answer to it", || {
        let seen = sfu.seen.borrow();
        seen.iter().filter(|m| matches!(m, Message::Answer(_))).count() == 2
    })
    .await;
    let _ = slot.take();
    wait_for("a picture on the new path", || slot.take_picture().is_some()).await;

    // What is negotiated from then on goes over the new socket.
    session.unpublish(photon_browser::call_media::local_track_id(TrackKind::Camera))
        .await
        .unwrap();
    wait_for("the renegotiation offer", || sfu.offered_paths().len() == 3).await;
    drop(session);
    stop_media(&media);
}

#[wasm_bindgen_test]
async fn a_track_published_without_a_socket_goes_out_on_the_next_one() {
    let (sfu, dialer) = scripted(Some(join(vec![])));
    let media = make_media();
    let camera = video_track(&media);
    let provided = Clone::clone(&camera);
    let provider: TrackProvider =
        Rc::new(move |kind| (kind == TrackKind::Camera).then(|| Clone::clone(&provided)));
    let session = connect(&backend(Rc::clone(&dialer), provider)).await;
    sfu.hang_up();
    wait_for("the closed socket to be noticed", || {
        session.stats().call.state == CallState::Reconnecting
    })
    .await;

    *dialer.takes_back.borrow_mut() = Some(taken_back());
    let publish = session.publish(TrackKind::Camera);
    let resume = async {
        JsFuture::from(sleep(POLL_MS)).await.unwrap();
        session.resume();
    };
    let (published, ()) = futures_util::future::join(publish, resume).await;
    published.unwrap();
    wait_for("the SFU to receive the track", || {
        sfu.received_track_ids.borrow().contains(&camera.id())
    })
    .await;
    drop(session);
    stop_media(&media);
}

#[wasm_bindgen_test]
async fn an_sfu_that_does_not_know_the_session_refuses_for_good() {
    let (_sfu, dialer) = scripted(Some(join(vec![])));
    let session = connect(&backend(Rc::clone(&dialer), no_tracks())).await;
    *dialer.takes_back.borrow_mut() = Some(lk::signal_response::Message::Leave(
        lk::LeaveRequest::default(),
    ));
    session.resume();
    wait_for("the refusal", || {
        session.stats().call.resuming.state == ResumeState::Refused
    })
    .await;
}

#[wasm_bindgen_test]
async fn a_try_that_is_not_answered_ends_or_is_started_over() {
    let (_sfu, dialer) = scripted(Some(join(vec![])));
    let session = connect(&backend(Rc::clone(&dialer), no_tracks())).await;
    session.resume();
    wait_for("the first try", || dialer.asked_again.borrow().len() == 1).await;
    session.resume();
    wait_for("the second try", || dialer.asked_again.borrow().len() == 2).await;
    assert_eq!(dialer.given_up.get(), 1, "the first is let go of");
    assert_eq!(session.stats().call.resuming.state, ResumeState::Running);
    wait_for("the second try to end", || {
        session.stats().call.resuming.state == ResumeState::Ready
    })
    .await;
    let call = session.stats().call;
    assert_eq!(call.resuming.done, 0);
    assert_eq!(call.state, CallState::Connected, "the first socket is still open");
}

#[wasm_bindgen_test]
async fn a_dropped_session_stops_asking() {
    let (_sfu, dialer) = scripted(Some(join(vec![])));
    let session = connect(&backend(Rc::clone(&dialer), no_tracks())).await;
    session.resume();
    wait_for("the try", || dialer.asked_again.borrow().len() == 1).await;
    drop(session);
    wait_for("its connection to close", || dialer.given_up.get() == 1).await;
}

#[wasm_bindgen_test]
async fn coming_onto_a_network_has_the_session_taken_up_again() {
    let (_sfu, dialer) = scripted(Some(join(vec![])));
    let session = connect(&backend(Rc::clone(&dialer), no_tracks())).await;
    let window = web_sys::window().unwrap();
    let online = || window.dispatch_event(&web_sys::Event::new("online").unwrap());
    assert_eq!(session.stats().call.state, CallState::Connected);
    online().unwrap();
    assert_eq!(session.stats().call.state, CallState::Reconnecting);

    session.resume();
    wait_for("the try", || dialer.asked_again.borrow().len() == 1).await;
    *dialer.takes_back.borrow_mut() = Some(taken_back());
    // What the running try sent went out on the network from before.
    online().unwrap();
    wait_for("the session to be taken back", || {
        session.stats().call.resuming.done == 1
    })
    .await;
    assert_eq!(dialer.asked_again.borrow().len(), 2);
    assert_eq!(session.stats().call.state, CallState::Connected);
}
