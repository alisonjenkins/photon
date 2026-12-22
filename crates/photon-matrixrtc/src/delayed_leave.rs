//! A leave the homeserver sends for us (MSC4140 delayed events), through [`HttpPort`].
//!
//! While in a call this device keeps a leave scheduled a little ahead and keeps putting it
//! off. If it crashes or loses the network it stops doing that, and the homeserver sends the
//! leave, so the others see it go instead of waiting for `expires`.
//!
//! The shapes are the ones Synapse serves and `ruma-client-api` 0.26 defines: a state `PUT`
//! with `org.matrix.msc4140.delay`, and `/delayed_events` under the unstable prefix. A
//! homeserver that does not know the parameter ignores it and sends the leave at once, so
//! nothing here may be used before [`is_supported`] said yes.

use serde_json::{Value, json};

use crate::http::{HttpPort, HttpRequest, HttpResponse, Method};
use crate::membership_send::{
    SENT_EVENT_TYPE, SendError, encode_segment, host_of, leave_content, state_key, state_request,
};

const FEATURE: &str = "org.matrix.msc4140";
const MANAGE: &str = "/_matrix/client/unstable/org.matrix.msc4140/delayed_events";

/// Whose leave it is, and where.
#[derive(Debug, Clone, Copy)]
pub struct LeaveOf<'a> {
    pub homeserver: &'a str,
    pub room_id: &'a str,
    pub user_id: &'a str,
    pub device_id: &'a str,
}

/// A leave the homeserver holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelayedLeave {
    pub id: String,
    /// How long after the last restart it is sent: what was asked for, or less if the
    /// homeserver allows less.
    pub delay_ms: u64,
}

/// What to do with a held leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    /// Put it off by its whole delay again.
    Restart,
    /// Send it now.
    Send,
    /// Never send it.
    Cancel,
}

impl Update {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Restart => "restart",
            Self::Send => "send",
            Self::Cancel => "cancel",
        }
    }
}

/// Why an [`update`] failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    /// It was sent or cancelled already.
    #[error("the homeserver no longer holds the delayed leave")]
    Gone,
    #[error(transparent)]
    Send(#[from] SendError),
}

fn url(homeserver: &str, path: &str) -> String {
    format!("{}{path}", homeserver.trim_end_matches('/'))
}

const fn ok(response: &HttpResponse) -> bool {
    response.status >= 200 && response.status < 300
}

fn json_of(response: &HttpResponse) -> Value {
    serde_json::from_slice(&response.body).unwrap_or(Value::Null)
}

/// Whether the homeserver takes delayed events from this account.
///
/// # Errors
/// [`SendError`] when it did not say.
pub async fn is_supported<P: HttpPort>(port: &P, homeserver: &str) -> Result<bool, SendError> {
    let request = HttpRequest {
        method: Method::Get,
        url: url(homeserver, "/_matrix/client/versions"),
        authenticated: true,
        body: None,
    };
    let host = host_of(&request.url);
    let response = port.send(request).await?;
    if !ok(&response) {
        return Err(SendError::Status {
            host,
            status: response.status,
        });
    }
    Ok(json_of(&response)
        .get("unstable_features")
        .and_then(|features| features.get(FEATURE))
        .and_then(Value::as_bool)
        .unwrap_or(false))
}

/// Have the homeserver send our leave `delay_ms` from now, or sooner when it does not allow
/// one that long.
///
/// # Errors
/// [`SendError`] when the homeserver did not take it.
pub async fn schedule<P: HttpPort>(
    port: &P,
    of: LeaveOf<'_>,
    delay_ms: u64,
) -> Result<DelayedLeave, SendError> {
    match try_schedule(port, of, delay_ms).await? {
        Scheduled::Held(leave) => Ok(leave),
        Scheduled::TooLong { max_ms } => match try_schedule(port, of, max_ms).await? {
            Scheduled::Held(leave) => Ok(leave),
            Scheduled::TooLong { .. } => Err(SendError::InvalidResponse {
                host: host_of(of.homeserver),
            }),
        },
    }
}

enum Scheduled {
    Held(DelayedLeave),
    /// Refused: the homeserver holds an event for `max_ms` at most.
    TooLong {
        max_ms: u64,
    },
}

async fn try_schedule<P: HttpPort>(
    port: &P,
    of: LeaveOf<'_>,
    delay_ms: u64,
) -> Result<Scheduled, SendError> {
    let mut request = state_request(
        of.homeserver,
        of.room_id,
        SENT_EVENT_TYPE,
        &state_key(of.user_id, of.device_id),
        leave_content(),
    );
    request.url = format!("{}?{FEATURE}.delay={delay_ms}", request.url);
    let host = host_of(&request.url);
    let response = port.send(request).await?;
    let body = json_of(&response);
    if !ok(&response) {
        let max_ms = body
            .get("org.matrix.msc4140.max_delay")
            .and_then(Value::as_u64)
            .filter(|max_ms| (1..delay_ms).contains(max_ms));
        return max_ms.map_or(
            Err(SendError::Status {
                host,
                status: response.status,
            }),
            |max_ms| Ok(Scheduled::TooLong { max_ms }),
        );
    }
    body.get("delay_id").and_then(Value::as_str).map_or(
        Err(SendError::InvalidResponse { host }),
        |id| {
            Ok(Scheduled::Held(DelayedLeave {
                id: id.to_owned(),
                delay_ms,
            }))
        },
    )
}

/// Restart, send or cancel the held leave `id`.
///
/// # Errors
/// [`UpdateError::Gone`] when the homeserver no longer holds it.
pub async fn update<P: HttpPort>(
    port: &P,
    homeserver: &str,
    id: &str,
    update: Update,
) -> Result<(), UpdateError> {
    let id = encode_segment(id);
    let action = update.as_str();
    let mut request = HttpRequest {
        method: Method::Post,
        url: url(homeserver, &format!("{MANAGE}/{id}/{action}")),
        authenticated: true,
        body: Some(json!({})),
    };
    let host = host_of(&request.url);
    let mut response = port.send(request.clone()).await.map_err(SendError::from)?;
    if is_unknown_endpoint(&response) {
        // Homeservers from before the action moved into the path take it in the body.
        request.url = url(homeserver, &format!("{MANAGE}/{id}"));
        request.body = Some(json!({ "action": action }));
        response = port.send(request).await.map_err(SendError::from)?;
    }
    if ok(&response) {
        return Ok(());
    }
    if response.status == 404 && !is_unknown_endpoint(&response) {
        return Err(UpdateError::Gone);
    }
    Err(UpdateError::Send(SendError::Status {
        host,
        status: response.status,
    }))
}

fn is_unknown_endpoint(response: &HttpResponse) -> bool {
    matches!(response.status, 404 | 405)
        && json_of(response).get("errcode").and_then(Value::as_str) != Some("M_NOT_FOUND")
}

/// Cancel the leaves an earlier run left with the homeserver for this device and room, which
/// would end the call this run is in.
///
/// # Errors
/// [`SendError`] when they could not be listed. One that could not be cancelled is logged.
pub async fn cancel_leftovers<P: HttpPort>(port: &P, of: LeaveOf<'_>) -> Result<(), SendError> {
    let request = HttpRequest {
        method: Method::Get,
        url: url(of.homeserver, MANAGE),
        authenticated: true,
        body: None,
    };
    let host = host_of(&request.url);
    let response = port.send(request).await?;
    if !ok(&response) {
        return Err(SendError::Status {
            host,
            status: response.status,
        });
    }
    for id in ours(&json_of(&response), of) {
        match update(port, of.homeserver, &id, Update::Cancel).await {
            Ok(()) => tracing::info!("cancelled a delayed leave an earlier run left"),
            Err(UpdateError::Gone) => {}
            Err(UpdateError::Send(error)) => {
                tracing::warn!(%error, "could not cancel a delayed leave an earlier run left");
            }
        }
    }
    Ok(())
}

/// The ids in `listed` that are this device's leave from the room and still to be sent.
fn ours(listed: &Value, of: LeaveOf<'_>) -> Vec<String> {
    let key = state_key(of.user_id, of.device_id);
    let is = |event: &Value, field: &str, value: &str| {
        event.get(field).and_then(Value::as_str) == Some(value)
    };
    listed
        .get("delayed_events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|event| {
            is(event, "room_id", of.room_id)
                && is(event, "type", SENT_EVENT_TYPE)
                && is(event, "state_key", &key)
                && event.get("finalised_ts").is_none_or(Value::is_null)
        })
        .filter_map(|event| Some(event.get("delay_id")?.as_str()?.to_owned()))
        .collect()
}
