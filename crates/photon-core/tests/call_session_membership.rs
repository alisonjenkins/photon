//! The membership sends of `HttpMembership` (join, renewal, leave, lifetime) over a port the test
//! answers, and the renewal clock `CallSession` keeps for a live membership. No network: every
//! request goes to the scripted port, and the media is the platform fake.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use photon_matrixrtc::http::{HttpError, HttpPort, HttpRequest, HttpResponse, Method};
use photon_matrixrtc::membership_send::SendError;
use photon_matrixrtc::sfu_grant::{
    GrantRequest, Jwt, SfuGrant as GrantReply, SfuGrantError, SfuGrantProvider,
};
use photon_platform::fake::FakeCallMedia;
use photon_core::call::delayed_leave::HeldLeave;
use photon_core::call::session::{
    CallSession, CallSessionConfig, HttpMembership, MembershipPort, SentJoin,
};
use photon_core::call::state::ReconnectPolicy;
use serde_json::{Value, json};

const NOW: Duration = Duration::ZERO;

type Answer = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, HttpError> + Send + Sync>;

/// Answers each request with `answer` and keeps every request it was sent.
struct Port {
    answer: Answer,
    sent: Mutex<Vec<HttpRequest>>,
}

impl Port {
    fn new(answer: Answer) -> Self {
        Self {
            answer,
            sent: Mutex::new(Vec::new()),
        }
    }

    fn sent(&self) -> Vec<HttpRequest> {
        self.sent.lock().unwrap().clone()
    }
}

impl HttpPort for Port {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let answer = (self.answer)(&request);
        self.sent.lock().unwrap().push(request);
        answer
    }
}

fn respond(status: u16, body: &Value) -> HttpResponse {
    HttpResponse {
        status,
        body: serde_json::to_vec(body).expect("a JSON body"),
    }
}

/// A homeserver that takes everything. No membership is left over from an earlier run (the
/// state read is a 404), the join is `$join`, and the join read back was made at 1000 ms.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the port answers with a Result: a transport failure is an Err, and every test answer here is a response"
)]
fn healthy(request: &HttpRequest) -> Result<HttpResponse, HttpError> {
    match request.method {
        Method::Get if request.url.contains("/event/") => {
            Ok(respond(200, &json!({ "origin_server_ts": 1000 })))
        }
        Method::Get => Ok(respond(404, &json!({}))),
        Method::Put | Method::Post => Ok(respond(200, &json!({ "event_id": "$join" }))),
    }
}

/// A homeserver that refuses everything with a server error.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the port answers with a Result: a transport failure is an Err, and every test answer here is a response"
)]
fn refusing(_request: &HttpRequest) -> Result<HttpResponse, HttpError> {
    Ok(respond(500, &json!({})))
}

fn membership(answer: Answer) -> HttpMembership<Port> {
    HttpMembership {
        port: Port::new(answer),
        homeserver: "https://hs.example.org".to_owned(),
        room_id: "!room:example.org".to_owned(),
        user_id: "@alice:example.org".to_owned(),
        device_id: "DEVICE_A".to_owned(),
        livekit_service_url: "https://sfu.example.org".to_owned(),
        livekit_alias: "!room:example.org".to_owned(),
        intent: "video".to_owned(),
        expires_ms: 600_000,
        sent: SentJoin::default(),
        held: HeldLeave::default(),
        voice: std::sync::Arc::default(),
        topic: std::sync::Arc::default(),
    }
}

#[tokio::test]
async fn a_membership_lapses_after_its_expiry() {
    let membership = membership(Box::new(healthy));

    assert_eq!(
        membership.lifetime(),
        Some(Duration::from_mins(10)),
        "the join stays live for the expiry it was sent with"
    );
}

#[tokio::test]
async fn a_join_the_homeserver_refuses_is_an_error() {
    let refused = membership(Box::new(refusing));
    let accepted = membership(Box::new(healthy));

    let refused_result = refused.send_join().await;
    let accepted_result = accepted.send_join().await;

    assert!(
        matches!(refused_result, Err(SendError::Status { status: 500, .. })),
        "a refused join is reported, got {refused_result:?}"
    );
    assert!(accepted_result.is_ok(), "an accepted join is Ok");
}

#[tokio::test]
async fn a_leave_the_homeserver_refuses_is_an_error() {
    let refused = membership(Box::new(refusing));
    let accepted = membership(Box::new(healthy));

    let refused_result = refused.send_leave().await;
    let accepted_result = accepted.send_leave().await;

    assert!(
        matches!(refused_result, Err(SendError::Status { status: 500, .. })),
        "a refused leave is reported, got {refused_result:?}"
    );
    assert!(accepted_result.is_ok(), "an accepted leave is Ok");
}

#[tokio::test]
async fn a_renewal_resends_the_join_made_at_its_time_with_a_later_expiry() {
    let membership = membership(Box::new(healthy));
    membership.send_join().await.unwrap();

    membership.send_renewal().await.unwrap();

    let sent = membership.port.sent();
    assert_eq!(
        sent.len(),
        4,
        "state read, join, read of the join's time, then the renewal: {sent:?}"
    );
    let renewal = &sent[3];
    assert!(
        matches!(renewal.method, Method::Put),
        "the renewal is a state write"
    );
    let content = renewal.body.as_ref().expect("the renewal carries content");
    assert_eq!(
        content.get("created_ts").and_then(Value::as_u64),
        Some(1000),
        "the renewal keeps the time the join was made"
    );
    assert_eq!(
        content.get("expires").and_then(Value::as_u64),
        Some(1_200_000),
        "the renewal lives one more lifetime past the first"
    );
}

/// A membership that does not say how long it lasts, and counts its renewals.
struct Bare {
    renewals: AtomicUsize,
}

impl MembershipPort for Bare {
    async fn send_join(&self) -> Result<(), SendError> {
        Ok(())
    }

    async fn send_leave(&self) -> Result<(), SendError> {
        Ok(())
    }

    async fn send_renewal(&self) -> Result<(), SendError> {
        self.renewals.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// A membership with a lifetime, which refuses its first `refusals` renewals.
struct Lapsing {
    lifetime: Duration,
    refusals: AtomicUsize,
    renewals: AtomicUsize,
}

impl MembershipPort for Lapsing {
    async fn send_join(&self) -> Result<(), SendError> {
        Ok(())
    }

    async fn send_leave(&self) -> Result<(), SendError> {
        Ok(())
    }

    fn lifetime(&self) -> Option<Duration> {
        Some(self.lifetime)
    }

    async fn send_renewal(&self) -> Result<(), SendError> {
        self.renewals.fetch_add(1, Ordering::SeqCst);
        let refuse = self
            .refusals
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok();
        if refuse {
            return Err(SendError::Status {
                host: "hs.example.org".to_owned(),
                status: 500,
            });
        }
        Ok(())
    }
}

struct Grants;

impl SfuGrantProvider for Grants {
    async fn grant(&self, _request: &GrantRequest) -> Result<GrantReply, SfuGrantError> {
        Ok(GrantReply {
            url: "wss://sfu.example.test".to_owned(),
            jwt: Jwt::new("jwt-for-tests".to_owned()),
        })
    }
}

fn session<S: MembershipPort>(membership: S) -> CallSession<FakeCallMedia, Grants, S> {
    CallSession::new(
        FakeCallMedia::default(),
        Grants,
        membership,
        CallSessionConfig {
            grant_request: GrantRequest {
                room_id: "!room:example.org".to_owned(),
                device_id: "DEVICE_A".to_owned(),
            },
            publish: Vec::new(),
            reconnect: ReconnectPolicy::default(),
        },
    )
}

#[tokio::test]
async fn a_membership_with_no_lifetime_is_never_renewed() {
    let membership = Arc::new(Bare {
        renewals: AtomicUsize::new(0),
    });
    let mut session = session(Shared(Arc::clone(&membership)));
    session.join(NOW).await.unwrap();

    session.renew_membership(Duration::from_hours(5)).await;

    assert_eq!(
        membership.renewals.load(Ordering::SeqCst),
        0,
        "a membership that does not lapse is not renewed"
    );
}

/// Lets the test keep a handle on a membership the session owns.
struct Shared<T>(Arc<T>);

impl<T: MembershipPort + Send + Sync> MembershipPort for Shared<T> {
    async fn send_join(&self) -> Result<(), SendError> {
        self.0.send_join().await
    }

    async fn send_leave(&self) -> Result<(), SendError> {
        self.0.send_leave().await
    }

    fn lifetime(&self) -> Option<Duration> {
        self.0.lifetime()
    }

    async fn send_renewal(&self) -> Result<(), SendError> {
        self.0.send_renewal().await
    }

    fn content_changed(&self) -> bool {
        self.0.content_changed()
    }
}

#[tokio::test]
async fn a_live_membership_is_renewed_ten_minutes_before_it_lapses() {
    let membership = Arc::new(Lapsing {
        lifetime: Duration::from_hours(1),
        refusals: AtomicUsize::new(0),
        renewals: AtomicUsize::new(0),
    });
    let mut session = session(Shared(Arc::clone(&membership)));
    session.join(NOW).await.unwrap();

    session.renew_membership(Duration::from_secs(2999)).await;
    assert_eq!(membership.renewals.load(Ordering::SeqCst), 0, "not due yet");

    session.renew_membership(Duration::from_mins(50)).await;
    assert_eq!(
        membership.renewals.load(Ordering::SeqCst),
        1,
        "due exactly ten minutes before the hour lapses"
    );

    session.renew_membership(Duration::from_mins(50)).await;
    assert_eq!(
        membership.renewals.load(Ordering::SeqCst),
        1,
        "the renewal moved the next one an hour on"
    );
}

#[tokio::test]
async fn a_refused_renewal_is_tried_again_thirty_seconds_later() {
    let membership = Arc::new(Lapsing {
        lifetime: Duration::from_hours(1),
        refusals: AtomicUsize::new(1),
        renewals: AtomicUsize::new(0),
    });
    let mut session = session(Shared(Arc::clone(&membership)));
    session.join(NOW).await.unwrap();

    session.renew_membership(Duration::from_mins(50)).await;
    assert_eq!(
        membership.renewals.load(Ordering::SeqCst),
        1,
        "the first try is refused"
    );

    session.renew_membership(Duration::from_secs(3001)).await;
    assert_eq!(
        membership.renewals.load(Ordering::SeqCst),
        1,
        "a second try waits out the retry delay, it is not made at once"
    );

    session.renew_membership(Duration::from_secs(3030)).await;
    assert_eq!(
        membership.renewals.load(Ordering::SeqCst),
        2,
        "the retry is made once the delay is over"
    );
}

/// A membership with a lifetime whose content can change, and counts its renewals.
struct Changing {
    changed: std::sync::atomic::AtomicBool,
    renewals: AtomicUsize,
}

impl MembershipPort for Changing {
    async fn send_join(&self) -> Result<(), SendError> {
        Ok(())
    }

    async fn send_leave(&self) -> Result<(), SendError> {
        Ok(())
    }

    fn lifetime(&self) -> Option<Duration> {
        Some(Duration::from_hours(1))
    }

    async fn send_renewal(&self) -> Result<(), SendError> {
        self.renewals.fetch_add(1, Ordering::SeqCst);
        self.changed.store(false, Ordering::SeqCst);
        Ok(())
    }

    fn content_changed(&self) -> bool {
        self.changed.load(Ordering::SeqCst)
    }
}

#[tokio::test]
async fn a_changed_join_is_sent_again_at_once_rather_than_when_due() {
    let membership = Arc::new(Changing {
        changed: std::sync::atomic::AtomicBool::new(false),
        renewals: AtomicUsize::new(0),
    });
    let mut session = session(Shared(Arc::clone(&membership)));
    session.join(NOW).await.unwrap();

    session.renew_membership(Duration::from_mins(1)).await;
    assert_eq!(
        membership.renewals.load(Ordering::SeqCst),
        0,
        "unchanged and not due"
    );

    membership.changed.store(true, Ordering::SeqCst);
    session.renew_membership(Duration::from_mins(2)).await;
    assert_eq!(
        membership.renewals.load(Ordering::SeqCst),
        1,
        "sent at once"
    );

    session.renew_membership(Duration::from_mins(3)).await;
    assert_eq!(
        membership.renewals.load(Ordering::SeqCst),
        1,
        "once is enough"
    );
}

#[tokio::test]
async fn the_join_says_music_and_a_change_of_music_is_a_changed_join() {
    let mut membership = membership(Box::new(healthy));
    let voice = Arc::new(photon_core::voice::VoiceControl::default());
    membership.voice = Arc::clone(&voice);
    assert!(!membership.content_changed(), "nothing sent yet");
    membership.send_join().await.unwrap();
    assert!(!membership.content_changed());

    let music = photon_core::voice::MicVoice {
        stages: photon_api::voice::VoiceStages::of(
            photon_api::voice::InputProfile::MusicAndTeaching,
        )
        .expect("music has its stages"),
        music_stereo: true,
        talk_release: None,
    };
    voice.set(music);
    assert!(
        membership.content_changed(),
        "music turned on since the join"
    );
    membership.send_renewal().await.unwrap();
    assert!(!membership.content_changed(), "the renewal said so");
    let sent = membership.port.sent();
    let renewal = sent
        .last()
        .and_then(|request| request.body.as_ref())
        .expect("a renewal");
    assert_eq!(
        renewal.get(photon_matrixrtc::namespace::music_field().as_str()),
        Some(&Value::Bool(true))
    );
}

#[tokio::test]
async fn a_topic_is_sent_with_the_membership_and_the_others_read_it() {
    use photon_core::call::participants::participants_from;
    use photon_platform::call_media::ParticipantId;

    let membership = membership(Box::new(healthy));
    membership.send_join().await.unwrap();
    assert!(!membership.content_changed(), "nothing new to say");

    membership.topic.set("Raid night", 5);
    assert!(membership.content_changed(), "the call sends it early");
    membership.send_renewal().await.unwrap();
    assert!(!membership.content_changed());

    let sent = membership.port.sent();
    let content = sent.last().and_then(|request| request.body.clone());
    let event = json!({
        "type": "org.matrix.msc3401.call.member",
        "state_key": "_@alice:example.org_DEVICE_A_m.call",
        "sender": "@alice:example.org",
        "origin_server_ts": 1000,
        "content": content.expect("the renewal carries content"),
    });
    let bob = ParticipantId {
        user_id: "@bob:example.org".to_owned(),
        device_id: "B".to_owned(),
    };
    let read = participants_from(&[event], 2000, &bob);
    let topic = read.joined[0].topic.as_ref().expect("a topic");
    assert_eq!((topic.text(), topic.at_ms()), ("Raid night", 5));
}
