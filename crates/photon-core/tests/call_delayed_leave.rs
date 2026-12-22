//! The leave the homeserver holds while this device is in a call (spec 021 T012): scheduled
//! after the join, put off while the call runs, sent as the call is left, and nothing at all on
//! a homeserver without delayed events. Every request goes to a homeserver played here.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "tests over small made-up values that should stop on anything unexpected"
)]

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use photon_core::call::delayed_leave::{HeldLeave, LEAVE_AFTER};
use photon_core::call::session::{HttpMembership, MembershipPort, SentJoin};
use photon_core::runtime::TokioClock;
use photon_matrixrtc::http::{HttpError, HttpPort, HttpRequest, HttpResponse, Method};
use serde_json::{Value, json};
use tokio::time::Instant;

const MANAGE: &str = "/_matrix/client/unstable/org.matrix.msc4140/delayed_events";

/// A homeserver with delayed events, on tokio's paused clock.
#[derive(Clone)]
struct Homeserver(Arc<Mutex<State>>);

#[expect(
    clippy::struct_excessive_bools,
    reason = "each says one independent thing about the homeserver"
)]
struct State {
    supported: bool,
    /// Knows only the older endpoint, with the action in the body.
    old_endpoint: bool,
    offline: bool,
    max_delay_ms: Option<u64>,
    /// The held leave's id, how long it is held for, and when it goes out.
    held: Option<(String, u64, Instant)>,
    scheduled: u32,
    /// Whether the room's state has us in the call.
    in_call: bool,
    /// What an earlier run left scheduled.
    leftovers: Vec<Value>,
    log: Vec<String>,
}

impl Homeserver {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(State {
            supported: true,
            old_endpoint: false,
            offline: false,
            max_delay_ms: None,
            held: None,
            scheduled: 0,
            in_call: false,
            leftovers: Vec::new(),
            log: Vec::new(),
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        let mut state = self.0.lock().unwrap();
        if state.held.as_ref().is_some_and(|(_, _, at)| *at <= Instant::now()) {
            state.held = None;
            state.in_call = false;
        }
        state
    }

    fn in_call(&self) -> bool {
        self.state().in_call
    }

    fn membership(&self) -> HttpMembership<Self> {
        HttpMembership {
            port: self.clone(),
            homeserver: "https://hs.example.org/".to_owned(),
            room_id: "!room:example.org".to_owned(),
            user_id: "@alice:example.org".to_owned(),
            device_id: "DEVICE_A".to_owned(),
            livekit_service_url: "https://sfu.example.org".to_owned(),
            livekit_alias: "!room:example.org".to_owned(),
            intent: "video".to_owned(),
            expires_ms: 14_400_000,
            sent: SentJoin::default(),
            held: HeldLeave::default(),
            voice: Arc::default(),
        }
    }
}

fn answer(status: u16, body: &Value) -> HttpResponse {
    HttpResponse {
        status,
        body: serde_json::to_vec(body).unwrap(),
    }
}

impl State {
    fn put(&mut self, url: &str, body: &Value) -> HttpResponse {
        let Some((_, delay)) = url.split_once("?org.matrix.msc4140.delay=") else {
            self.in_call = body.get("device_id").is_some();
            self.log
                .push(if self.in_call { "join" } else { "leave" }.to_owned());
            return answer(200, &json!({ "event_id": "$event" }));
        };
        assert!(self.supported, "a delay the homeserver would not understand");
        assert_eq!(*body, json!({}), "a leave is empty");
        let delay: u64 = delay.parse().unwrap();
        if let Some(max) = self.max_delay_ms.filter(|max| delay > *max) {
            return answer(
                400,
                &json!({
                    "errcode": "M_UNKNOWN",
                    "org.matrix.msc4140.errcode": "M_MAX_DELAY_EXCEEDED",
                    "org.matrix.msc4140.max_delay": max,
                }),
            );
        }
        self.scheduled += 1;
        let id = format!("delay{}", self.scheduled);
        self.held = Some((
            id.clone(),
            delay,
            Instant::now() + Duration::from_millis(delay),
        ));
        self.log.push(format!("schedule {delay}"));
        answer(200, &json!({ "delay_id": id }))
    }

    fn post(&mut self, path: &str, body: &Value) -> HttpResponse {
        let (id, action) = match path.split_once('/') {
            Some(_) if self.old_endpoint => {
                return answer(404, &json!({ "errcode": "M_UNRECOGNIZED" }));
            }
            Some((id, action)) => (id, action.to_owned()),
            None => (path, body["action"].as_str().unwrap().to_owned()),
        };
        self.log.push(format!("{action} {id}"));
        let left_over = self.leftovers.iter().position(|event| event["delay_id"] == id);
        if let Some(index) = left_over {
            self.leftovers.remove(index);
            return answer(200, &json!({}));
        }
        let Some((held, delay, _)) = self.held.clone().filter(|(held, ..)| held == id) else {
            return answer(404, &json!({ "errcode": "M_NOT_FOUND" }));
        };
        match action.as_str() {
            "restart" => {
                let at = Instant::now() + Duration::from_millis(delay);
                self.held = Some((held, delay, at));
            }
            "send" => {
                self.held = None;
                self.in_call = false;
            }
            "cancel" => self.held = None,
            other => panic!("unknown action {other}"),
        }
        answer(200, &json!({}))
    }
}

impl HttpPort for Homeserver {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        assert!(request.authenticated, "{}", request.url);
        // One request at a time, start to end.
        #[expect(clippy::significant_drop_tightening, reason = "held for the whole request")]
        let mut state = self.state();
        if state.offline {
            return Err(HttpError {
                host: "hs.example.org".to_owned(),
                reason: "could not connect".to_owned(),
            });
        }
        let path = request
            .url
            .strip_prefix("https://hs.example.org")
            .expect("our homeserver");
        let body = request.body.unwrap_or(Value::Null);
        Ok(match request.method {
            Method::Put => state.put(path, &body),
            Method::Post => {
                let path = path.strip_prefix(MANAGE).unwrap().trim_start_matches('/');
                state.post(path, &body)
            }
            Method::Get if path == "/_matrix/client/versions" => answer(
                200,
                &json!({ "unstable_features": { "org.matrix.msc4140": state.supported } }),
            ),
            Method::Get if path == MANAGE => {
                answer(200, &json!({ "delayed_events": state.leftovers }))
            }
            Method::Get if path.contains("/event/") => {
                answer(200, &json!({ "origin_server_ts": 1000 }))
            }
            Method::Get => answer(404, &json!({ "errcode": "M_NOT_FOUND" })),
        })
    }
}

/// Runs the keep-alive beside the test, as the call does; dropping it is a crash.
struct Running(tokio::task::JoinHandle<()>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn keep_alive(membership: &HttpMembership<Homeserver>) -> Running {
    Running(tokio::spawn(
        membership.keep_alive(Arc::new(TokioClock::new())),
    ))
}

async fn pass(seconds: u64) {
    tokio::time::sleep(Duration::from_secs(seconds)).await;
}

#[tokio::test(start_paused = true)]
async fn the_others_see_a_crashed_device_leave_within_a_minute() {
    let homeserver = Homeserver::new();
    let membership = homeserver.membership();
    let running = keep_alive(&membership);
    membership.send_join().await.unwrap();
    pass(300).await;
    assert!(homeserver.in_call(), "a running call must stay in the call");

    drop(running);
    tokio::time::sleep(LEAVE_AFTER).await;
    assert!(!homeserver.in_call(), "the crashed device is still shown");
    assert!(LEAVE_AFTER < Duration::from_mins(1));
}

#[tokio::test(start_paused = true)]
async fn nothing_is_asked_before_the_join() {
    let homeserver = Homeserver::new();
    let membership = homeserver.membership();
    let _running = keep_alive(&membership);
    pass(60).await;
    assert!(homeserver.state().log.is_empty());
}

#[tokio::test(start_paused = true)]
async fn leaving_sends_the_held_leave_once() {
    let homeserver = Homeserver::new();
    let membership = homeserver.membership();
    let _running = keep_alive(&membership);
    membership.send_join().await.unwrap();
    pass(5).await;
    membership.send_leave().await.unwrap();
    assert!(!homeserver.in_call());
    pass(60).await;
    assert_eq!(
        homeserver.state().log,
        ["join", "schedule 30000", "send delay1"],
        "one leave, and nothing after it"
    );
}

#[tokio::test(start_paused = true)]
async fn a_homeserver_without_delayed_events_is_left_directly() {
    let homeserver = Homeserver::new();
    homeserver.state().supported = false;
    let membership = homeserver.membership();
    let _running = keep_alive(&membership);
    membership.send_join().await.unwrap();
    pass(120).await;
    membership.send_leave().await.unwrap();
    assert_eq!(homeserver.state().log, ["join", "leave"]);
}

#[tokio::test(start_paused = true)]
async fn the_older_endpoint_works_too() {
    let homeserver = Homeserver::new();
    homeserver.state().old_endpoint = true;
    let membership = homeserver.membership();
    let _running = keep_alive(&membership);
    membership.send_join().await.unwrap();
    pass(120).await;
    assert!(homeserver.in_call());
    membership.send_leave().await.unwrap();
    assert_eq!(
        homeserver.state().log.last().map(String::as_str),
        Some("send delay1")
    );
}

#[tokio::test(start_paused = true)]
async fn a_homeserver_that_allows_less_is_given_less_and_asked_more_often() {
    let homeserver = Homeserver::new();
    homeserver.state().max_delay_ms = Some(6_000);
    let membership = homeserver.membership();
    let _running = keep_alive(&membership);
    membership.send_join().await.unwrap();
    pass(120).await;
    assert!(homeserver.in_call());
    assert_eq!(homeserver.state().scheduled, 1);
}

#[tokio::test(start_paused = true)]
async fn a_short_outage_keeps_us_in_the_call() {
    let homeserver = Homeserver::new();
    let membership = homeserver.membership();
    let _running = keep_alive(&membership);
    membership.send_join().await.unwrap();
    pass(15).await;
    homeserver.state().offline = true;
    pass(15).await;
    homeserver.state().offline = false;
    pass(60).await;
    assert!(homeserver.in_call());
    assert_eq!(homeserver.state().scheduled, 1, "the same leave is held");
}

#[tokio::test(start_paused = true)]
async fn a_long_outage_takes_us_out_and_back_in_once_it_ends() {
    let homeserver = Homeserver::new();
    let membership = homeserver.membership();
    let _running = keep_alive(&membership);
    membership.send_join().await.unwrap();
    pass(15).await;
    homeserver.state().offline = true;
    pass(60).await;
    assert!(!homeserver.in_call(), "the others still see us");
    homeserver.state().offline = false;
    pass(5).await;
    assert!(homeserver.in_call(), "the others were not told we are back");
    pass(120).await;
    assert!(homeserver.in_call(), "the new leave is not put off");
    assert_eq!(homeserver.state().scheduled, 2);
}

#[tokio::test(start_paused = true)]
async fn an_earlier_runs_leave_does_not_end_this_call() {
    let ours = |id: &str| {
        json!({
            "delay_id": id,
            "room_id": "!room:example.org",
            "type": "org.matrix.msc3401.call.member",
            "state_key": "_@alice:example.org_DEVICE_A_m.call",
        })
    };
    let mut other_room = ours("elsewhere");
    other_room["room_id"] = json!("!other:example.org");
    let mut other_device = ours("phone");
    other_device["state_key"] = json!("_@alice:example.org_PHONE_m.call");
    let mut sent = ours("sent");
    sent["finalised_ts"] = json!(5);
    let homeserver = Homeserver::new();
    homeserver.state().leftovers = vec![ours("old"), other_room, other_device, sent];
    let membership = homeserver.membership();
    let _running = keep_alive(&membership);
    membership.send_join().await.unwrap();
    pass(1).await;
    assert_eq!(
        homeserver.state().log,
        ["join", "cancel old", "schedule 30000"]
    );
}
