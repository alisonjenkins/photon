//! How long a room's messages last before the homeserver deletes them (MSC1763).
//!
//! matrix-sdk sends and asks for the room's rule under the proposal's own name, which Synapse
//! does not read. So it is sent and read here under the name homeservers act on, in requests of
//! our own: every one of the SDK's turns the one name into the other.

use std::time::Duration;

use matrix_sdk::Room;
use matrix_sdk::ruma::api::client::retention::RoomIdOrAllRooms;
use matrix_sdk::ruma::api::client::retention::get_retention_configuration::msc1763::LifetimeLimits;
use matrix_sdk::ruma::api::client::retention::get_retention_configuration::msc1763::Response as Limits;
use photon_api::keeping::KeepFor;
use photon_api::keeping::Keeping;
use photon_matrixrtc::http::HttpError;
use photon_matrixrtc::http::HttpPort as _;
use photon_matrixrtc::http::HttpRequest;
use photon_matrixrtc::http::HttpResponse;
use photon_matrixrtc::http::Method;
use serde_json::Value;
use serde_json::json;

use crate::ClientHttp;

/// The name of the room's rule.
const RULE: &str = "m.room.retention";

/// Why the room's rule was not read or changed.
#[derive(Debug, thiserror::Error)]
pub enum RuleError {
    #[error("the homeserver's address takes no path")]
    Address,
    #[error("the homeserver did not answer")]
    Request(#[from] HttpError),
    #[error("the homeserver answered {status}")]
    Refused { status: u16 },
}

/// Ask the homeserver how long messages of `room` last. `None` when it never deletes old ones;
/// what was `known` when it does not answer.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn keeping(room: &Room, known: Option<Keeping>) -> Option<Keeping> {
    let limits = match room.client().retention_configuration().await {
        Ok(limits) => limits?,
        Err(error) => {
            tracing::debug!(%error, "how long messages may last was not read");
            return known;
        }
    };
    match rule(room).await {
        Ok(asked) => Some(Keeping {
            asked,
            real: real(room, asked, &limits),
        }),
        Err(error) => {
            tracing::debug!(%error, "how long the room's messages last was not read");
            known
        }
    }
}

/// Make messages of `room` last for `keep`.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn keep_for(room: &Room, keep: KeepFor) -> Result<(), RuleError> {
    let rule = keep.age().map_or_else(
        || json!({}),
        |age| json!({ "max_lifetime": u64::try_from(age.as_millis()).unwrap_or(u64::MAX) }),
    );
    let answer = ask(room, Method::Put, Some(rule)).await?;
    match answer.status {
        200 => Ok(()),
        status => Err(RuleError::Refused { status }),
    }
}

/// How old messages get as the room says.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn rule(room: &Room) -> Result<Option<Duration>, RuleError> {
    let answer = ask(room, Method::Get, None).await?;
    match answer.status {
        200 => {
            let rule = serde_json::from_slice::<Value>(&answer.body).unwrap_or_default();
            let age = rule.get("max_lifetime").and_then(Value::as_u64);
            Ok(age.map(Duration::from_millis))
        }
        // The room has no such rule.
        404 => Ok(None),
        status => Err(RuleError::Refused { status }),
    }
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn ask(room: &Room, method: Method, body: Option<Value>) -> Result<HttpResponse, RuleError> {
    let client = room.client();
    let mut url = client.homeserver();
    url.path_segments_mut()
        .map_err(|()| RuleError::Address)?
        .pop_if_empty()
        .extend(["_matrix", "client", "v3", "rooms"])
        .extend([room.room_id().as_str(), "state", RULE, ""]);
    let request = HttpRequest {
        method,
        url: url.to_string(),
        authenticated: true,
        body,
    };
    Ok(ClientHttp::new(client).send(request).await?)
}

/// How old messages get as the homeserver does it.
fn real(room: &Room, asked: Option<Duration>, limits: &Limits) -> Option<Duration> {
    let policy = |of: &RoomIdOrAllRooms| limits.policies.get(of);
    if let Some(own) = policy(&RoomIdOrAllRooms::RoomId(room.room_id().to_owned())) {
        return own.max_lifetime();
    }
    let Some(asked) = asked else {
        return policy(&RoomIdOrAllRooms::AllRooms)?.max_lifetime();
    };
    let bounds = limits.limits.max_lifetime.as_ref();
    let least = bounds
        .and_then(LifetimeLimits::min)
        .unwrap_or(Duration::ZERO);
    let most = bounds
        .and_then(LifetimeLimits::max)
        .unwrap_or(Duration::MAX);
    Some(asked.max(least).min(most))
}
