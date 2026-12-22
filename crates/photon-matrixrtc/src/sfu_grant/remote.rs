//! A grant for another homeserver's SFU, to receive what its users publish there.
//!
//! Two ways in, by what the member's membership names. A `livekit_service_url` is asked
//! directly, with an `OpenID` token from our homeserver: the exchange [`LegacyGrant`] does for
//! our own SFU. A `url` is asked for through our homeserver, which passes the request on over
//! federation (MSC4195). With both, the service goes first and the homeserver is the fallback.
//!
//! Such a grant is only good for receiving, unless the other server allows more.

use serde_json::{Value, json};
use tracing::{info, warn};

use photon_platform::call_media::SfuAddress;

use super::legacy::{LegacyGrant, host_of};
use super::{GrantRequest, Jwt, SfuGrant, SfuGrantError, SfuGrantProvider as _};
use crate::http::{HttpPort, HttpRequest, Method};
use crate::sfu_plan::{is_usable_sfu_url, usable_service_url, usable_sfu_url};

const PATH: &str = "remote";
/// MSC4195 as accepted, then as earlier homeservers serve it.
const GET_TOKEN_PATHS: [&str; 2] = [
    "/_matrix/client/v1/rtc/livekit/get_token",
    "/_matrix/client/unstable/io.element.msc4195/rtc/livekit/get_token",
];
/// The MSC4143 slot of a room's one call. Token services read this and `m.call#room` as one.
const SLOT_ID: &str = "m.call#ROOM";
const NOT_FOUND: u16 = 404;

/// Gets grants for the SFUs of other homeservers.
#[derive(Debug, Clone)]
pub struct RemoteGrants<P> {
    port: P,
    homeserver: String,
    user_id: String,
    /// Whether plain `http` and `ws` are allowed, see [`crate::sfu_plan::HomeSfu`].
    plain_text: bool,
}

impl<P: HttpPort + Clone> RemoteGrants<P> {
    #[must_use]
    pub fn new(
        port: P,
        homeserver: impl Into<String>,
        user_id: impl Into<String>,
        plain_text: bool,
    ) -> Self {
        Self {
            port,
            homeserver: homeserver.into().trim_end_matches('/').to_owned(),
            user_id: user_id.into(),
            plain_text,
        }
    }

    /// A grant for `sfu`.
    ///
    /// # Errors
    /// The last way's [`SfuGrantError`]; [`SfuGrantError::NotAdvertised`] when `sfu` names no
    /// address we would use.
    pub async fn grant(
        &self,
        sfu: &SfuAddress,
        request: &GrantRequest,
    ) -> Result<SfuGrant, SfuGrantError> {
        let url = usable_sfu_url(sfu, self.plain_text);
        let Some(service_url) = usable_service_url(sfu, self.plain_text) else {
            return match url {
                Some(url) => self.ask_homeserver(url, &sfu.server_name, request).await,
                None => Err(SfuGrantError::NotAdvertised),
            };
        };
        match (self.ask_service(service_url, request).await, url) {
            (Err(error), Some(url)) => {
                warn!(host = %host_of(service_url), path = PATH, %error, "the token service gave no grant; asking our homeserver");
                self.ask_homeserver(url, &sfu.server_name, request).await
            }
            (result, _) => result,
        }
    }

    async fn ask_service(
        &self,
        service_url: &str,
        request: &GrantRequest,
    ) -> Result<SfuGrant, SfuGrantError> {
        let grant = LegacyGrant::new(
            self.port.clone(),
            self.homeserver.clone(),
            self.user_id.clone(),
            service_url,
        )
        .grant(request)
        .await?;
        if is_usable_sfu_url(&grant.url, self.plain_text) {
            return Ok(grant);
        }
        Err(SfuGrantError::InvalidResponse {
            host: host_of(service_url),
            reason: "the service named an SFU address that is not secure".into(),
        })
    }

    async fn ask_homeserver(
        &self,
        url: &str,
        server_name: &str,
        request: &GrantRequest,
    ) -> Result<SfuGrant, SfuGrantError> {
        let host = host_of(&self.homeserver);
        for path in GET_TOKEN_PATHS {
            let sent = HttpRequest {
                method: Method::Post,
                url: format!("{}{path}", self.homeserver),
                authenticated: true,
                body: Some(json!({
                    "url": url,
                    "server_name": server_name,
                    "room_id": request.room_id,
                    "slot_id": SLOT_ID,
                    "member_id": format!("{}:{}", self.user_id, request.device_id),
                })),
            };
            let response =
                self.port
                    .send(sent)
                    .await
                    .map_err(|error| SfuGrantError::ServiceRequest {
                        host: host.clone(),
                        status: None,
                        reason: error.reason,
                    })?;
            if response.status == NOT_FOUND {
                continue;
            }
            if !(200..300).contains(&response.status) {
                warn!(host = %host, path = PATH, status = response.status, "get_token was refused");
                return Err(SfuGrantError::ServiceRequest {
                    host,
                    status: Some(response.status),
                    reason: format!("get_token answered HTTP {}", response.status),
                });
            }
            let jwt = serde_json::from_slice::<Value>(&response.body)
                .ok()
                .and_then(|body| Some(body.get("jwt")?.as_str()?.to_owned()))
                .filter(|jwt| !jwt.is_empty());
            let Some(jwt) = jwt else {
                return Err(SfuGrantError::InvalidResponse {
                    host,
                    reason: "get_token response needs a non-empty jwt string".into(),
                });
            };
            info!(host = %host, path = PATH, "sfu grant obtained");
            return Ok(SfuGrant {
                url: url.to_owned(),
                jwt: Jwt::new(jwt),
            });
        }
        info!(host = %host, path = PATH, "our homeserver does not implement get_token");
        Err(SfuGrantError::NotAdvertised)
    }
}
