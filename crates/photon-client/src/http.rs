//! The `HttpPort` the call code sends its requests through, over the signed-in client.
//!
//! Decided overnight, review: the adapter lives here, and `photon-client` depends on
//! `photon-matrixrtc` (which depends only on `photon-types`, so there is no cycle). The
//! other direction would make the signalling crate depend on `matrix-sdk`. The port's futures are
//! `Send` natively and not in the browser, where the SDK's are not.

use photon_matrixrtc::http::{HttpError, HttpPort, HttpRequest, HttpResponse, Method};
use matrix_sdk::Client;
use url::Url;

use crate::call_members::CallMemberWatch;
use crate::to_device::{CallKeyFeed, CallKeyInbox, ClientToDevice};

/// Sends [`HttpRequest`]s with the SDK's HTTP client.
///
/// The access token is attached only to an `authenticated` request whose URL has the
/// homeserver's origin (scheme, host and port). An authenticated request to any other origin is
/// refused before anything is sent, so the token cannot reach the `LiveKit` service or any host a
/// well-known file names.
#[derive(Clone)]
pub struct ClientHttp {
    client: Client,
}

impl std::fmt::Debug for ClientHttp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientHttp").finish_non_exhaustive()
    }
}

impl ClientHttp {
    #[must_use]
    pub const fn new(client: Client) -> Self {
        Self { client }
    }
}

/// What a call needs from the signed-in account: who it is, where its homeserver is, and the
/// adapter that sends requests as it.
#[derive(Debug, Clone)]
pub struct CallAccount {
    /// The homeserver base URL, as the SDK holds it.
    pub homeserver: String,
    pub user_id: String,
    pub device_id: String,
    pub http: ClientHttp,
    /// Sends Olm-encrypted to-device messages as this device.
    pub to_device: ClientToDevice,
    keys: CallKeyInbox,
    client: Client,
}

/// Why no [`CallAccount`] could be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CallAccountError {
    #[error("the client is not signed in")]
    NotSignedIn,
}

impl CallAccount {
    /// # Errors
    /// [`CallAccountError::NotSignedIn`] when the client has no user id or device id yet.
    pub fn from_client(client: &Client, keys: CallKeyInbox) -> Result<Self, CallAccountError> {
        let (Some(user_id), Some(device_id)) = (client.user_id(), client.device_id()) else {
            return Err(CallAccountError::NotSignedIn);
        };
        Ok(Self {
            homeserver: client.homeserver().to_string(),
            user_id: user_id.to_string(),
            device_id: device_id.to_string(),
            http: ClientHttp::new(client.clone()),
            to_device: ClientToDevice::new(client.clone()),
            keys,
            client: client.clone(),
        })
    }

    /// A feed of the decrypted call key events this device receives for `room_id`, starting
    /// with those that arrived before the call. Drop it to stop.
    #[must_use]
    pub fn key_feed(&self, room_id: &str) -> CallKeyFeed {
        self.keys.feed(room_id)
    }

    /// The call memberships of `room_id` as sync stores them, with a wake for each change.
    /// Drop it to stop.
    #[must_use]
    pub fn member_watch(&self, room_id: &str) -> CallMemberWatch {
        CallMemberWatch::start(&self.client, room_id)
    }
}

fn error(host: &str, reason: &str) -> HttpError {
    HttpError {
        host: host.to_owned(),
        reason: reason.to_owned(),
    }
}

/// Why a send failed, in words that carry no URL (the SDK's error text includes it).
pub fn reason(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "timed out"
    } else if could_not_connect(error) {
        "could not connect"
    } else if error.is_body() || error.is_decode() {
        "the response body could not be read"
    } else if error.is_builder() {
        "the request could not be built"
    } else {
        "the request failed"
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn could_not_connect(error: &reqwest::Error) -> bool {
    error.is_connect()
}

/// The browser's fetch does not say why a request failed, so a refused connection is not told
/// apart from any other failure.
#[cfg(target_arch = "wasm32")]
const fn could_not_connect(_error: &reqwest::Error) -> bool {
    false
}

/// Most bytes of an answer that are read. The servers asked are not only our own: another
/// member's names the token service of their server. The answers are small JSON documents.
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// Said instead of the body when there is more of it than [`MAX_RESPONSE_BYTES`].
const TOO_LARGE: &str = "the response is too large";

/// The body of `response`, given up as soon as it is longer than [`MAX_RESPONSE_BYTES`].
#[cfg(not(target_arch = "wasm32"))]
async fn read_body(mut response: reqwest::Response, host: &str) -> Result<Vec<u8>, HttpError> {
    refuse_if_announced_too_large(&response, host)?;
    let mut body = Vec::new();
    while let Some(part) = response
        .chunk()
        .await
        .map_err(|source| error(host, reason(&source)))?
    {
        if body.len().saturating_add(part.len()) > MAX_RESPONSE_BYTES {
            return Err(error(host, TOO_LARGE));
        }
        body.extend_from_slice(&part);
    }
    Ok(body)
}

/// The body of `response`, unless it is longer than [`MAX_RESPONSE_BYTES`]. The browser hands
/// over whole bodies only, so one whose length was not announced is measured once it is here.
#[cfg(target_arch = "wasm32")]
async fn read_body(response: reqwest::Response, host: &str) -> Result<Vec<u8>, HttpError> {
    refuse_if_announced_too_large(&response, host)?;
    let body = response
        .bytes()
        .await
        .map_err(|source| error(host, reason(&source)))?;
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(error(host, TOO_LARGE));
    }
    Ok(body.to_vec())
}

fn refuse_if_announced_too_large(
    response: &reqwest::Response,
    host: &str,
) -> Result<(), HttpError> {
    let fits = response.content_length().is_none_or(|announced| {
        usize::try_from(announced).is_ok_and(|length| length <= MAX_RESPONSE_BYTES)
    });
    if fits {
        Ok(())
    } else {
        Err(error(host, TOO_LARGE))
    }
}

/// The status a homeserver answers with when the access token has lapsed.
const UNAUTHORIZED: u16 = 401;

impl ClientHttp {
    /// Sends `request` once, with the token the client holds now when it is authenticated.
    async fn send_once(&self, request: &HttpRequest, url: Url) -> Result<HttpResponse, HttpError> {
        let host = url.host_str().unwrap_or("none").to_owned();
        let token = if request.authenticated {
            if url.origin() != self.client.homeserver().origin() {
                tracing::warn!(%host, "refusing to send the access token to a foreign origin");
                return Err(error(
                    &host,
                    "refusing to send the access token off-homeserver",
                ));
            }
            let Some(token) = self.client.access_token() else {
                return Err(error(&host, "the client has no access token"));
            };
            Some(token)
        } else {
            None
        };

        let http = self.client.http_client().raw();
        let builder = match request.method {
            Method::Get => http.get(url),
            Method::Post => http.post(url),
            Method::Put => http.put(url),
        };
        let builder = match &request.body {
            Some(body) => {
                let bytes = serde_json::to_vec(body)
                    .map_err(|_| error(&host, "the request body is not valid JSON"))?;
                builder
                    .header("content-type", "application/json")
                    .body(bytes)
            }
            None => builder,
        };
        let builder = match token {
            Some(token) => builder.bearer_auth(token),
            None => builder,
        };

        let response = builder
            .send()
            .await
            .map_err(|source| error(&host, reason(&source)))?;
        let status = response.status().as_u16();
        let body = read_body(response, &host).await?;
        Ok(HttpResponse { status, body })
    }
}

impl HttpPort for ClientHttp {
    /// An authenticated request the homeserver rejects with 401 is retried once after the SDK
    /// refreshes the access token: these requests bypass the SDK, which only refreshes for its
    /// own, and short-lived tokens lapse between a call's leave and rejoin.
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let url = Url::parse(&request.url).map_err(|_| error("invalid", "the URL is not valid"))?;
        let response = self.send_once(&request, url.clone()).await?;
        if !request.authenticated || response.status != UNAUTHORIZED {
            return Ok(response);
        }
        let host = url.host_str().unwrap_or("none").to_owned();
        if let Err(refresh) = self.client.refresh_access_token().await {
            tracing::warn!(%host, error = %refresh, "the access token was rejected and could not be refreshed");
            return Ok(response);
        }
        tracing::info!(%host, "refreshed the rejected access token, retrying once");
        self.send_once(&request, url).await
    }
}
