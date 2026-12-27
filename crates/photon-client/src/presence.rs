//! The signed-in user's own presence (spec 018 US4).
//!
//! Sliding sync carries no presence, so it is set with the presence endpoint, once per change.
//! Do Not Disturb is MSC3026 busy presence, sent only when the homeserver says it has it
//! (`org.matrix.msc3026.busy_presence` in `/versions`); elsewhere it falls back to online.

use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::api::client::presence::get_presence;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::presence::PresenceState;

use crate::SignedIn;

/// MSC3026's unstable presence state, exactly as the proposal names it.
pub const BUSY_PRESENCE: &str = "org.matrix.msc3026.busy";

/// MSC3026's `/versions` flag.
pub const BUSY_PRESENCE_FEATURE: &str = "org.matrix.msc3026.busy_presence";

/// A presence one can set for oneself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OwnPresence {
    Online,
    /// Away, or idle.
    Unavailable,
    /// Do Not Disturb.
    Busy,
    /// Invisible: others see offline.
    Offline,
}

impl OwnPresence {
    fn state(self) -> PresenceState {
        match self {
            Self::Online => PresenceState::Online,
            Self::Unavailable => PresenceState::Unavailable,
            Self::Busy => PresenceState::from(BUSY_PRESENCE),
            Self::Offline => PresenceState::Offline,
        }
    }
}

/// Someone's presence as their server reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SeenPresence {
    Online,
    /// Away, or idle.
    Unavailable,
    /// Do Not Disturb (MSC3026).
    Busy,
    Offline,
    /// Offline, and never seen active. A server with presence turned off says this of everyone.
    NeverActive,
    /// Their server refuses to say, or has no presence.
    NotTold,
}

impl SeenPresence {
    /// Read a presence state; one this does not know reads as offline.
    #[must_use]
    pub fn of(state: &str) -> Self {
        match state {
            "online" => Self::Online,
            "unavailable" => Self::Unavailable,
            BUSY_PRESENCE => Self::Busy,
            _ => Self::Offline,
        }
    }

    /// Read a whole answer: a presence state, and whether it says when they were last active.
    #[must_use]
    pub fn told(state: &str, says_when: bool) -> Self {
        match Self::of(state) {
            Self::Offline if !says_when => Self::NeverActive,
            seen => seen,
        }
    }
}

/// Why a presence was not set or read.
#[derive(Debug, thiserror::Error)]
pub enum PresenceError {
    #[error("the presence could not be set")]
    Set(#[source] matrix_sdk::Error),
    #[error("{user_id} is not a Matrix user id")]
    InvalidUserId { user_id: String },
    #[error("the presence could not be read")]
    Fetch(#[source] matrix_sdk::Error),
}

/// `user_id`'s presence, asked of the server once (sliding sync carries none).
///
/// # Errors
/// [`PresenceError::InvalidUserId`] for text that is not a user id;
/// [`PresenceError::Fetch`] when the server cannot be asked. One that refuses (presence off, or
/// not shared) is an answer: [`SeenPresence::NotTold`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "presence.fetch", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn fetch_presence(
    signed_in: &SignedIn,
    user_id: &str,
) -> Result<SeenPresence, PresenceError> {
    let user = UserId::parse(user_id).map_err(|_| PresenceError::InvalidUserId {
        user_id: user_id.to_owned(),
    })?;
    let asked = signed_in
        .client
        .send(get_presence::v3::Request::new(user))
        .await;
    match asked {
        Ok(response) => Ok(SeenPresence::told(
            response.presence.as_str(),
            response.last_active_ago.is_some(),
        )),
        Err(error) => match error.client_api_error_kind() {
            Some(ErrorKind::Forbidden | ErrorKind::NotFound | ErrorKind::Unrecognized) => {
                Ok(SeenPresence::NotTold)
            }
            _ => Err(PresenceError::Fetch(error.into())),
        },
    }
}

/// What `wanted` becomes on a server with or without busy presence.
#[must_use]
pub const fn presence_to_send(wanted: OwnPresence, busy_supported: bool) -> OwnPresence {
    match wanted {
        OwnPresence::Busy if !busy_supported => OwnPresence::Online,
        other => other,
    }
}

/// Set the signed-in user's presence to `wanted`, for now and for the syncs to come. Returns
/// what was sent: online in place of busy on a server without MSC3026.
///
/// # Errors
/// [`PresenceError::Set`] when the server refuses or cannot be asked.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "presence.set", skip_all, fields(session_id = %signed_in.session_id, ?wanted))]
pub async fn set_own_presence(
    signed_in: &SignedIn,
    wanted: OwnPresence,
) -> Result<OwnPresence, PresenceError> {
    let client = &signed_in.client;
    let busy_supported = wanted != OwnPresence::Busy
        || client
            .unstable_features()
            .await
            .inspect_err(|error| tracing::debug!(%error, "unstable features not known"))
            .is_ok_and(|features| {
                features
                    .iter()
                    .any(|feature| feature.as_str() == BUSY_PRESENCE_FEATURE)
            });
    let sent = presence_to_send(wanted, busy_supported);
    client
        .set_presence(sent.state(), None, true)
        .await
        .map_err(PresenceError::Set)?;
    tracing::debug!(?sent, "presence set");
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_falls_back_to_online_without_msc3026() {
        assert_eq!(
            presence_to_send(OwnPresence::Busy, false),
            OwnPresence::Online
        );
        assert_eq!(presence_to_send(OwnPresence::Busy, true), OwnPresence::Busy);
        assert_eq!(
            presence_to_send(OwnPresence::Offline, false),
            OwnPresence::Offline
        );
    }

    #[test]
    fn presence_states_read_with_busy_and_unknown_ones_as_offline() {
        assert_eq!(SeenPresence::of("online"), SeenPresence::Online);
        assert_eq!(SeenPresence::of("unavailable"), SeenPresence::Unavailable);
        assert_eq!(SeenPresence::of(BUSY_PRESENCE), SeenPresence::Busy);
        assert_eq!(SeenPresence::of("offline"), SeenPresence::Offline);
        assert_eq!(SeenPresence::of("dancing"), SeenPresence::Offline);
    }

    #[test]
    fn someone_offline_who_was_never_active_is_told_apart() {
        assert_eq!(SeenPresence::told("offline", true), SeenPresence::Offline);
        assert_eq!(
            SeenPresence::told("offline", false),
            SeenPresence::NeverActive
        );
        assert_eq!(SeenPresence::told("online", false), SeenPresence::Online);
    }

    #[test]
    fn busy_is_sent_with_the_unstable_name() {
        assert_eq!(OwnPresence::Busy.state().as_str(), BUSY_PRESENCE);
        assert_eq!(OwnPresence::Unavailable.state(), PresenceState::Unavailable);
    }
}
