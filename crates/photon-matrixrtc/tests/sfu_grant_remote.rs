//! T022 (spec 021): a grant for another homeserver's SFU, by each of the two ways.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::indexing_slicing)]

mod common;

use std::sync::Arc;

use common::FakePort;
use photon_matrixrtc::http::{HttpError, HttpPort, HttpRequest, HttpResponse};
use photon_matrixrtc::sfu_grant::remote::RemoteGrants;
use photon_matrixrtc::sfu_grant::{GrantRequest, SfuGrant, SfuGrantError};
use photon_platform::call_media::SfuAddress;
use serde_json::{Value, json};

type Scripted = Result<HttpResponse, HttpError>;

const CS_STABLE: &str = "https://hs.home.test/_matrix/client/v1/rtc/livekit/get_token";
const CS_UNSTABLE: &str =
    "https://hs.home.test/_matrix/client/unstable/io.element.msc4195/rtc/livekit/get_token";
const SFU: &str = "wss://sfu.away.test";

#[derive(Clone)]
struct Port(Arc<FakePort>);

impl HttpPort for Port {
    async fn send(&self, request: HttpRequest) -> Scripted {
        self.0.send(request).await
    }
}

#[allow(clippy::unnecessary_wraps)]
fn reply(status: u16, body: &Value) -> Scripted {
    Ok(HttpResponse {
        status,
        body: body.to_string().into_bytes(),
    })
}

fn openid() -> Scripted {
    reply(
        200,
        &json!({"access_token": "t", "token_type": "Bearer",
                "matrix_server_name": "home.test", "expires_in": 3600}),
    )
}

async fn ask(
    script: Vec<Scripted>,
    service_url: Option<&str>,
    url: Option<&str>,
) -> (Result<SfuGrant, SfuGrantError>, Vec<HttpRequest>) {
    let port = Port(Arc::new(FakePort::new(script)));
    let grants = RemoteGrants::new(
        port.clone(),
        "https://hs.home.test/",
        "@me:home.test",
        false,
    );
    let sfu = SfuAddress {
        service_url: service_url.map(str::to_owned),
        url: url.map(str::to_owned),
        server_name: "away.test".to_owned(),
    };
    let request = GrantRequest {
        room_id: "!r:home.test".to_owned(),
        device_id: "DEV".to_owned(),
    };
    let result = grants.grant(&sfu, &request).await;
    let sent = port.0.requests.lock().unwrap().clone();
    (result, sent)
}

#[tokio::test]
async fn a_token_service_is_asked_directly_with_an_openid_token() {
    let script = vec![openid(), reply(200, &json!({"url": SFU, "jwt": "J"}))];
    let (grant, sent) = ask(script, Some("https://jwt.away.test"), None).await;
    let grant = grant.expect("a grant");
    assert_eq!((grant.url.as_str(), grant.jwt.expose()), (SFU, "J"));
    assert_eq!(sent[1].url, "https://jwt.away.test/sfu/get");
    assert!(!sent[1].authenticated, "our access token stays home");
}

#[tokio::test]
async fn an_sfu_url_is_asked_for_through_our_homeserver() {
    let (grant, sent) = ask(vec![reply(200, &json!({"jwt": "J"}))], None, Some(SFU)).await;
    assert_eq!(grant.expect("a grant").url, SFU);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url, CS_STABLE);
    assert!(sent[0].authenticated);
    assert_eq!(
        sent[0].body,
        Some(json!({
            "url": SFU, "server_name": "away.test", "room_id": "!r:home.test",
            "slot_id": "m.call#ROOM", "member_id": "@me:home.test:DEV",
        }))
    );
}

#[tokio::test]
async fn an_older_homeserver_is_asked_at_the_unstable_path() {
    let script = vec![reply(404, &json!({})), reply(200, &json!({"jwt": "J"}))];
    let (grant, sent) = ask(script, None, Some(SFU)).await;
    assert!(grant.is_ok());
    assert_eq!(sent[1].url, CS_UNSTABLE);
}

#[tokio::test]
async fn a_homeserver_without_the_endpoint_is_not_advertised() {
    let script = vec![reply(404, &json!({})), reply(404, &json!({}))];
    let (grant, _) = ask(script, None, Some(SFU)).await;
    assert_eq!(grant, Err(SfuGrantError::NotAdvertised));
}

#[tokio::test]
async fn a_failing_service_falls_back_to_our_homeserver() {
    let script = vec![
        openid(),
        reply(500, &json!({})),
        reply(200, &json!({"jwt": "J"})),
    ];
    let (grant, sent) = ask(script, Some("https://jwt.away.test"), Some(SFU)).await;
    assert!(grant.is_ok());
    assert_eq!(sent[2].url, CS_STABLE);
}

#[tokio::test]
async fn a_refusal_and_an_empty_token_are_errors() {
    let (refused, _) = ask(vec![reply(403, &json!({}))], None, Some(SFU)).await;
    assert!(matches!(
        refused,
        Err(SfuGrantError::ServiceRequest {
            status: Some(403),
            ..
        })
    ));
    let (empty, _) = ask(vec![reply(200, &json!({"jwt": ""}))], None, Some(SFU)).await;
    assert!(matches!(empty, Err(SfuGrantError::InvalidResponse { .. })));
}

#[tokio::test]
async fn an_insecure_address_is_never_contacted() {
    let (grant, sent) = ask(vec![], Some("http://jwt.away.test"), Some("ws://sfu")).await;
    assert_eq!(grant, Err(SfuGrantError::NotAdvertised));
    assert!(sent.is_empty());

    let script = vec![
        openid(),
        reply(200, &json!({"url": "ws://sfu", "jwt": "J"})),
    ];
    let (grant, _) = ask(script, Some("https://jwt.away.test"), None).await;
    assert!(
        matches!(grant, Err(SfuGrantError::InvalidResponse { .. })),
        "a secure service may not send us to an insecure SFU"
    );
}
