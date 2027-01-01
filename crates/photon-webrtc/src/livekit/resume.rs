//! Takes a room's session up again after its network went away or changed.
//!
//! `LiveKit` keeps a participant it does not hear for about 20 s. Within that time a new
//! WebSocket can take the place of the lost one: participant, tracks, subscriptions and frame
//! keys all stay, and both media connections look for a new path. What was sent just before the
//! old WebSocket was lost may not have arrived, so the SFU is told anew how things stand.

use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use livekit_protocol::{MuteTrackRequest, UpdateSubscription};
use livekit_protocol::{signal_request, signal_response};
use photon_platform::call_media::{ResumeState, Resuming};
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;
use tracing::Instrument as _;

use super::pings::Pings;
use super::room::PublishState;
use super::signaling::{ResumeError, SignalClient, SignalReceiver};
use super::trust::SfuTrust;
use super::video_router::RemoteVideoRouter;
use crate::media_socket::{local_ipv6, route_address};
use crate::peer_connection::{PeerConnectionHandle, follow_addresses, get_local_ip, lock_pc};

/// How long one try may take. A network that is back answers within a second or two, and a new
/// try reaches it sooner than one whose packets were lost and wait to be sent again.
const TRY_TIMEOUT: Duration = Duration::from_secs(5);

/// What the room, its signal loop and a running try share.
#[derive(Debug)]
pub(super) struct Standing {
    /// What the SFU lets us in with. It sends a new one from time to time, as they expire.
    token: Mutex<String>,
    progress: Mutex<Progress>,
    /// The address of this machine that the media connections are on.
    address: Mutex<Option<IpAddr>>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Progress {
    resuming: Resuming,
    cut_off: bool,
}

impl Standing {
    pub(super) fn new(token: &str) -> Arc<Self> {
        Arc::new(Self {
            token: Mutex::new(token.to_owned()),
            progress: Mutex::new(Progress {
                resuming: Resuming {
                    state: ResumeState::Ready,
                    done: 0,
                },
                cut_off: false,
            }),
            address: Mutex::new(route_address()),
        })
    }

    pub(super) fn renew_token(&self, token: String) {
        *lock(&self.token) = token;
    }

    /// How taking the session up again goes.
    pub(super) fn resuming(&self) -> Resuming {
        lock(&self.progress).resuming
    }

    /// Whether the WebSocket is closed and none has taken its place yet, or this machine has
    /// moved to another address, to which the SFU does not send.
    pub(super) fn is_cut_off(&self) -> bool {
        lock(&self.progress).cut_off || self.has_moved(route_address())
    }

    /// Whether the session is on another address than `now`. No address is no news: there is
    /// no network then to take the session up on.
    fn has_moved(&self, now: Option<IpAddr>) -> bool {
        now.is_some() && *lock(&self.address) != now
    }

    fn cut_off(&self, cut_off: bool) {
        lock(&self.progress).cut_off = cut_off;
    }

    fn ended(&self, tried: &Result<(), ResumeError>) {
        let mut progress = lock(&self.progress);
        progress.resuming.state = match tried {
            Ok(()) => {
                progress.resuming.done = progress.resuming.done.saturating_add(1);
                ResumeState::Ready
            }
            Err(ResumeError::Refused { .. }) => ResumeState::Refused,
            Err(ResumeError::NotReached(_) | ResumeError::NoAnswer | ResumeError::TimedOut) => {
                ResumeState::Ready
            }
        };
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What takes the place of a lost WebSocket.
struct Replacement {
    early: Vec<signal_response::Message>,
    receiver: SignalReceiver,
}

/// The parts of a room a resume works on.
pub(super) struct Parts {
    pub sfu_url: String,
    pub trust: SfuTrust,
    /// Our participant, which the SFU knows the session by.
    pub local_sid: String,
    pub client: Arc<tokio::sync::Mutex<SignalClient>>,
    pub publisher: PeerConnectionHandle,
    pub subscriber: PeerConnectionHandle,
    pub publish_state: Arc<Mutex<PublishState>>,
    pub router: Arc<RemoteVideoRouter>,
}

/// Takes the session of one room up again when asked. Dropped, it stops trying, and a signal
/// loop without a WebSocket ends.
pub(super) struct Resumer {
    parts: Arc<Parts>,
    standing: Arc<Standing>,
    replace: mpsc::Sender<Replacement>,
    /// Has a running try start over.
    again: Arc<Notify>,
    running: Mutex<Option<JoinHandle<()>>>,
    runtime: Handle,
}

impl Resumer {
    /// The resumer of a room, and the messages of its session, which come from `receiver` at
    /// first.
    pub(super) fn new(
        parts: Parts,
        standing: Arc<Standing>,
        receiver: SignalReceiver,
    ) -> (Self, Messages) {
        let (replace, replaced) = mpsc::channel(1);
        let messages = Messages {
            early: VecDeque::new(),
            receiver: Some(receiver),
            replaced,
            standing: Arc::clone(&standing),
            just_resumed: false,
        };
        let resumer = Self {
            parts: Arc::new(parts),
            standing,
            replace,
            again: Arc::default(),
            running: Mutex::default(),
            runtime: Handle::current(),
        };
        (resumer, messages)
    }

    pub(super) fn standing(&self) -> &Standing {
        &self.standing
    }

    /// Start a try, or have the running one start over on the network there is now.
    pub(super) fn start(&self) {
        let mut running = lock(&self.running);
        if running.as_ref().is_some_and(|task| !task.is_finished()) {
            self.again.notify_one();
            return;
        }
        lock(&self.standing.progress).resuming.state = ResumeState::Running;
        let parts = Arc::clone(&self.parts);
        let standing = Arc::clone(&self.standing);
        let replace = self.replace.clone();
        let again = Arc::clone(&self.again);
        let task = async move {
            let tried = resume(&parts, &standing, &replace, &again).await;
            match &tried {
                Ok(()) => tracing::info!("the SFU took the session back"),
                Err(error) => tracing::warn!(
                    error = %error,
                    reason = ?std::error::Error::source(error).map(ToString::to_string),
                    "the session was not taken up again"
                ),
            }
            standing.ended(&tried);
        };
        let span = tracing::info_span!("call.resume");
        *running = Some(self.runtime.spawn(task.instrument(span)));
    }
}

impl Drop for Resumer {
    fn drop(&mut self) {
        let running = lock(&self.running).take();
        if let Some(task) = running {
            task.abort();
        }
    }
}

async fn resume(
    parts: &Parts,
    standing: &Standing,
    replace: &mpsc::Sender<Replacement>,
    again: &Notify,
) -> Result<(), ResumeError> {
    let resumed = loop {
        let token = lock(&standing.token).clone();
        let asking = SignalClient::resume(&parts.sfu_url, &token, &parts.local_sid, &parts.trust);
        tokio::select! {
            asked = tokio::time::timeout(TRY_TIMEOUT, asking) => {
                break asked.map_err(|_| ResumeError::TimedOut)??;
            }
            () = again.notified() => tracing::info!("the network changed; asking the SFU again"),
        }
    };
    let (ipv4, ipv6) = (get_local_ip(), local_ipv6());
    let follows = |connection| follow_addresses(&mut lock_pc(connection), ipv4, ipv6);
    if !follows(&parts.publisher) || !follows(&parts.subscriber) {
        return Err(ResumeError::Refused {
            reason: "the media connection cannot use this network's IP version".to_owned(),
        });
    }
    if let Some(now) = ipv4.or(ipv6) {
        *lock(&standing.address) = Some(now);
    }
    let mut client = parts.client.lock().await;
    let taken_over = client
        .take_over(resumed, |unsent| how_things_stand(parts, unsent))
        .await;
    drop(client);
    let Some((early, receiver)) = taken_over else {
        return Err(ResumeError::Refused {
            reason: "a track was being published when the connection was lost".to_owned(),
        });
    };
    standing.cut_off(false);
    // Nobody takes it once the room is gone.
    let _ = replace.send(Replacement { early, receiver }).await;
    Ok(())
}

/// What the SFU is told first on a new WebSocket, `unsent` being what the lost one did not take.
/// `None` when the session cannot go on.
fn how_things_stand(
    parts: &Parts,
    unsent: Vec<signal_request::Message>,
) -> Option<Vec<signal_request::Message>> {
    use signal_request::Message;

    let mut state = lock(&parts.publish_state);
    if !state.can_resume() {
        return None;
    }
    let told = parts.router.told();
    let mut first = vec![Message::SyncState(livekit_protocol::SyncState {
        subscription: Some(UpdateSubscription {
            track_sids: told.unsubscribed,
            subscribe: false,
            ..UpdateSubscription::default()
        }),
        publish_tracks: state.publications(),
        track_sids_disabled: told
            .cameras
            .iter()
            .filter(|settings| settings.disabled)
            .flat_map(|settings| settings.track_sids.iter().cloned())
            .collect(),
        ..livekit_protocol::SyncState::default()
    })];
    first.extend(unsent.into_iter().filter(still_counts));
    if !told.subscribed.is_empty() {
        first.push(Message::Subscription(UpdateSubscription {
            track_sids: told.subscribed,
            subscribe: true,
            ..UpdateSubscription::default()
        }));
    }
    first.extend(told.cameras.into_iter().map(Message::TrackSetting));
    first.extend(
        state
            .mutes()
            .map(|(sid, muted)| Message::Mute(MuteTrackRequest { sid, muted })),
    );
    first.extend(state.sizes().map(Message::UpdateVideoTrack));
    // The SFU restarts the connection it sends on by itself.
    match state.restart_offer(&parts.publisher) {
        Ok(offer) => first.extend(offer.map(Message::Offer)),
        Err(error) => {
            tracing::error!(%error, "could not offer the publisher connection a new path");
            return None;
        }
    }
    drop(state);
    Some(first)
}

/// Whether a request that did not leave is still to be sent. Negotiation and pings belong to
/// the WebSocket they were meant for, and the rest is told anew as it stands now.
const fn still_counts(request: &signal_request::Message) -> bool {
    use signal_request::Message;

    !matches!(
        request,
        Message::Offer(_)
            | Message::Answer(_)
            | Message::Trickle(_)
            | Message::Ping(_)
            | Message::PingReq(_)
            | Message::SyncState(_)
            | Message::Subscription(_)
            | Message::TrackSetting(_)
            | Message::Mute(_)
            | Message::UpdateVideoTrack(_)
    )
}

/// The messages of a room's session, over however many connections it takes.
pub(super) struct Messages {
    early: VecDeque<signal_response::Message>,
    /// `None` while there is no WebSocket.
    receiver: Option<SignalReceiver>,
    replaced: mpsc::Receiver<Replacement>,
    standing: Arc<Standing>,
    just_resumed: bool,
}

impl Messages {
    /// The next message, `None` once the room is gone. Waits while there is no WebSocket.
    pub(super) async fn next(&mut self, pings: &mut Pings) -> Option<signal_response::Message> {
        loop {
            if let Some(message) = self.early.pop_front() {
                return Some(message);
            }
            let Some(receiver) = &mut self.receiver else {
                let replacement = self.replaced.recv().await?;
                self.take(replacement);
                continue;
            };
            tokio::select! {
                biased;
                replacement = self.replaced.recv() => self.take(replacement?),
                message = pings.next(receiver) => {
                    if message.is_some() {
                        return message;
                    }
                    tracing::warn!("the signalling connection to the SFU is closed");
                    self.receiver = None;
                    self.standing.cut_off(true);
                }
            }
        }
    }

    fn take(&mut self, replacement: Replacement) {
        self.early = replacement.early.into();
        self.receiver = Some(replacement.receiver);
        self.standing.cut_off(false);
        self.just_resumed = true;
    }

    /// Whether the session was taken up again and `update` is the SFU's list of everybody, of
    /// which it sends one then. It names us, as updates about others do not.
    pub(super) fn lists_everybody(
        &mut self,
        update: &livekit_protocol::ParticipantUpdate,
        local_sid: &str,
    ) -> bool {
        let names_us = update.participants.iter().any(|p| p.sid == local_sid);
        names_us && std::mem::take(&mut self.just_resumed)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::significant_drop_tightening)]
mod tests {
    use futures_util::{SinkExt as _, StreamExt as _};
    use livekit_protocol::participant_info::State;
    use livekit_protocol::{
        LeaveRequest, ParticipantInfo, ParticipantUpdate, ReconnectResponse, SessionDescription,
        SignalRequest, SignalResponse, TrackInfo, TrackSource, UpdateParticipantMetadata,
    };
    use photon_types::MediaTrackKey;
    use prost::Message as _;
    use tokio::net::{TcpListener, TcpStream};
    use tokio_tungstenite::WebSocketStream;
    use tokio_tungstenite::tungstenite::Message as WsMessage;
    use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};

    use super::*;
    use crate::peer_connection::create_peer_connection;

    /// The SFU's side of one WebSocket, and the address it was asked for at.
    struct Line {
        socket: WebSocketStream<TcpStream>,
        asked: String,
    }

    impl Line {
        async fn send(&mut self, message: signal_response::Message) {
            let response = SignalResponse {
                message: Some(message),
            };
            let frame = WsMessage::Binary(response.encode_to_vec().into());
            self.socket.send(frame).await.expect("sent");
        }

        async fn hear(&mut self) -> signal_request::Message {
            loop {
                let frame = self.socket.next().await.expect("open").expect("a frame");
                if let WsMessage::Binary(data) = frame {
                    let request = SignalRequest::decode(data.as_ref()).expect("a request");
                    return request.message.expect("a message");
                }
            }
        }
    }

    struct Sfu(TcpListener);

    impl Sfu {
        async fn line(&self) -> Line {
            let (stream, _) = self.0.accept().await.expect("a client");
            let mut asked = String::new();
            #[allow(clippy::result_large_err, reason = "the library's own type")]
            let note = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
                asked = request.uri().to_string();
                Ok(response)
            };
            let socket = tokio_tungstenite::accept_hdr_async(stream, note)
                .await
                .expect("a websocket");
            Line { socket, asked }
        }
    }

    struct Session {
        sfu: Sfu,
        line: Line,
        resumer: Resumer,
        messages: Messages,
        pings: Pings,
        publish_state: Arc<Mutex<PublishState>>,
    }

    async fn session() -> Session {
        let sfu = Sfu(TcpListener::bind("127.0.0.1:0").await.expect("bound"));
        let url = format!("ws://{}", sfu.0.local_addr().expect("an address"));
        let trust = SfuTrust::default();
        let (connected, line) =
            tokio::join!(SignalClient::connect(&url, "first", &trust), sfu.line());
        let (client, receiver) = connected.expect("connected");
        let pings = Pings::new(client.sender(), 60, client.silence());
        let publish_state = Arc::<Mutex<PublishState>>::default();
        let peer = |id: &str| Arc::new(Mutex::new(create_peer_connection(id.to_owned())));
        let parts = Parts {
            sfu_url: url,
            trust,
            local_sid: "PA_me".to_owned(),
            client: Arc::new(tokio::sync::Mutex::new(client)),
            publisher: peer("pub"),
            subscriber: peer("sub"),
            publish_state: Arc::clone(&publish_state),
            router: Arc::default(),
        };
        let (resumer, messages) = Resumer::new(parts, Standing::new("first"), receiver);
        Session {
            sfu,
            line,
            resumer,
            messages,
            pings,
            publish_state,
        }
    }

    impl Session {
        /// The next message, which must come soon.
        async fn next(&mut self) -> Option<signal_response::Message> {
            tokio::time::timeout(
                Duration::from_secs(10),
                self.messages.next(&mut self.pings),
            )
            .await
            .expect("in time")
        }

        /// Waits until no try is running.
        async fn tried(&self) -> Resuming {
            tokio::time::timeout(Duration::from_secs(10), async {
                while self.resumer.standing().resuming().state == ResumeState::Running {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("in time");
            self.resumer.standing().resuming()
        }
    }

    const fn taken_back() -> signal_response::Message {
        signal_response::Message::Reconnect(ReconnectResponse {
            ice_servers: Vec::new(),
            client_configuration: None,
            server_info: None,
            last_message_seq: 0,
        })
    }

    #[tokio::test]
    async fn a_closed_signalling_connection_is_replaced_and_the_session_goes_on() {
        let mut session = session().await;
        session.line.socket.close(None).await.expect("closed");
        let waiting = session.messages.next(&mut session.pings);
        tokio::time::timeout(Duration::from_millis(300), waiting)
            .await
            .expect_err("there is nothing to say while there is no connection");
        assert!(session.resumer.standing().is_cut_off());

        session.resumer.standing().renew_token("second".to_owned());
        session.resumer.start();
        let mut line = session.sfu.line().await;
        assert!(line.asked.contains("access_token=second"), "{}", line.asked);
        assert!(line.asked.contains("reconnect=1&sid=PA_me"), "{}", line.asked);
        line.send(taken_back()).await;
        line.send(signal_response::Message::Pong(7)).await;

        assert_eq!(session.next().await, Some(signal_response::Message::Pong(7)));
        let first = line.hear().await;
        assert!(matches!(first, signal_request::Message::SyncState(_)), "{first:?}");
        let resuming = Resuming {
            state: ResumeState::Ready,
            done: 1,
        };
        assert_eq!(session.tried().await, resuming);
        assert!(!session.resumer.standing().is_cut_off());
    }

    #[tokio::test]
    async fn the_connection_in_use_stays_so_until_the_sfu_takes_the_session_back() {
        let mut session = session().await;
        session.resumer.start();
        let mut line = session.sfu.line().await;

        session.line.send(signal_response::Message::Pong(1)).await;
        assert_eq!(session.next().await, Some(signal_response::Message::Pong(1)));

        line.send(taken_back()).await;
        line.send(signal_response::Message::Pong(2)).await;
        assert_eq!(session.next().await, Some(signal_response::Message::Pong(2)));
    }

    #[tokio::test]
    async fn an_sfu_that_does_not_know_the_session_refuses_for_good() {
        let session = session().await;
        session.resumer.start();
        let mut line = session.sfu.line().await;
        line.send(signal_response::Message::Leave(LeaveRequest::default()))
            .await;
        assert_eq!(session.tried().await.state, ResumeState::Refused);
    }

    #[tokio::test]
    async fn an_sfu_that_is_not_reached_can_be_asked_again() {
        let mut session = session().await;
        let gone = TcpListener::bind("127.0.0.1:0").await.expect("bound");
        drop(std::mem::replace(&mut session.sfu, Sfu(gone)));
        session.resumer.start();
        let resuming = Resuming {
            state: ResumeState::Ready,
            done: 0,
        };
        assert_eq!(session.tried().await, resuming);
    }

    #[tokio::test]
    async fn a_running_try_starts_over_when_asked_again() {
        let session = session().await;
        session.resumer.start();
        let _unanswered = session.sfu.line().await;
        session.resumer.start();
        let mut line = session.sfu.line().await;
        line.send(taken_back()).await;
        assert_eq!(session.tried().await.done, 1);
    }

    #[tokio::test]
    async fn the_messages_end_with_the_room() {
        let mut session = session().await;
        session.line.socket.close(None).await.expect("closed");
        let Session {
            resumer,
            mut messages,
            mut pings,
            ..
        } = session;
        drop(resumer);
        let end = messages.next(&mut pings);
        let end = tokio::time::timeout(Duration::from_secs(10), end).await;
        assert_eq!(end.expect("in time"), None);
    }

    #[tokio::test]
    async fn a_track_the_sfu_has_not_confirmed_needs_a_new_session() {
        let session = session().await;
        let microphone = MediaTrackKey::microphone();
        lock(&session.publish_state).announce(microphone, "cid".to_owned());
        assert_eq!(how_things_stand(&session.resumer.parts, Vec::new()), None);

        lock(&session.publish_state).confirm_for_test(microphone, "TR_mic");
        assert!(how_things_stand(&session.resumer.parts, Vec::new()).is_some());
    }

    #[tokio::test]
    async fn the_sfu_is_told_anew_how_things_stand() {
        use signal_request::Message;

        let session = session().await;
        let parts = &session.resumer.parts;
        let microphone = MediaTrackKey::microphone();
        {
            let mut state = lock(&session.publish_state);
            state.announce(microphone, "cid".to_owned());
            state.confirm_for_test(microphone, "TR_mic");
            state.note_muted(microphone, true);
        }
        parts.router.note_participant(&ParticipantInfo {
            sid: "PA_bob".to_owned(),
            identity: "@bob:x:DEV".to_owned(),
            state: State::Active.into(),
            tracks: vec![TrackInfo {
                sid: "TR_share".to_owned(),
                source: TrackSource::ScreenShare.into(),
                ..TrackInfo::default()
            }],
            ..ParticipantInfo::default()
        });
        // Nobody watches the share, so the SFU was told not to send it.
        let _ = parts.router.subscription_changes();
        let metadata = Message::UpdateMetadata(UpdateParticipantMetadata::default());
        let unsent = vec![
            Message::Offer(SessionDescription::default()),
            metadata.clone(),
            Message::Mute(MuteTrackRequest {
                sid: "TR_mic".to_owned(),
                muted: false,
            }),
        ];

        let told = how_things_stand(parts, unsent).expect("it can go on");

        let [Message::SyncState(sync), kept, Message::Mute(mute), Message::Offer(offer)] =
            told.as_slice()
        else {
            panic!("told {told:?}");
        };
        assert_eq!(*kept, metadata);
        assert_eq!((mute.sid.as_str(), mute.muted), ("TR_mic", true));
        assert!(offer.sdp.contains("m=audio"), "{}", offer.sdp);
        let subscription = sync.subscription.as_ref().expect("the subscriptions");
        assert_eq!(subscription.track_sids, ["TR_share"]);
        assert!(!subscription.subscribe);
        let [published] = sync.publish_tracks.as_slice() else {
            panic!("published {:?}", sync.publish_tracks);
        };
        assert_eq!(published.cid, "cid");
        // The offer's answer may be lost in its turn; the next resume offers again.
        assert!(how_things_stand(parts, Vec::new()).is_some());
    }

    #[tokio::test]
    async fn the_sfu_lists_everybody_once_after_a_resume() {
        let mut session = session().await;
        let of = |sid: &str| ParticipantUpdate {
            participants: vec![ParticipantInfo {
                sid: sid.to_owned(),
                ..ParticipantInfo::default()
            }],
        };
        assert!(!session.messages.lists_everybody(&of("PA_me"), "PA_me"));
        session.messages.just_resumed = true;
        assert!(!session.messages.lists_everybody(&of("PA_bob"), "PA_me"));
        assert!(session.messages.lists_everybody(&of("PA_me"), "PA_me"));
        assert!(!session.messages.lists_everybody(&of("PA_me"), "PA_me"));
    }

    #[test]
    fn another_address_cuts_the_session_off() {
        let standing = Standing::new("token");
        let (home, away): (IpAddr, IpAddr) = ([10, 0, 0, 1].into(), [10, 9, 0, 1].into());
        *lock(&standing.address) = Some(home);
        assert!(!standing.has_moved(Some(home)));
        assert!(standing.has_moved(Some(away)));
        assert!(!standing.has_moved(None), "without a network there is nowhere to go");
    }
}
