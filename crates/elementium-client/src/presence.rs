//! The signed-in user's own presence (spec 018 US4).
//!
//! Sliding sync carries no presence, so it is set with the presence endpoint, once per change.
//! Do Not Disturb is MSC3026 busy presence, sent only when the homeserver says it has it
//! (`org.matrix.msc3026.busy_presence` in `/versions`); elsewhere it falls back to online.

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

/// Why the presence was not set.
#[derive(Debug, thiserror::Error)]
pub enum PresenceError {
    #[error("the presence could not be set")]
    Set(#[source] matrix_sdk::Error),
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
    fn busy_is_sent_with_the_unstable_name() {
        assert_eq!(OwnPresence::Busy.state().as_str(), BUSY_PRESENCE);
        assert_eq!(OwnPresence::Unavailable.state(), PresenceState::Unavailable);
    }
}
