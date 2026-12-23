//! Which rooms' pictures show without asking (MSC4278, spec 021 S9).
//!
//! The choice is the account data Element keeps it in, so both clients agree.

use matrix_sdk::ruma::events::media_preview_config::MediaPreviews;

use crate::SignedIn;

/// Which pictures show without asking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShowMedia {
    #[default]
    Always,
    /// Only the ones in rooms that not just anyone can join.
    Private,
    Never,
}

/// The choice was not read or changed.
#[derive(Debug, thiserror::Error)]
#[error("the choice of which pictures show is not available")]
pub struct ShowMediaError(#[source] matrix_sdk::Error);

/// Which pictures the account wants shown: what this device last knew, or when `ask` is set, what
/// the homeserver says now. A device that knows nothing asks too: it may only be new.
///
/// # Errors
/// [`ShowMediaError`] when the store cannot be read, or the homeserver is asked and cannot be
/// reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "show_media.read", skip_all, fields(session_id = %signed_in.session_id, ask))]
pub async fn show_media(signed_in: &SignedIn, ask: bool) -> Result<ShowMedia, ShowMediaError> {
    let account = signed_in.client.account();
    let known = if ask {
        None
    } else {
        account
            .get_media_preview_config_event_content()
            .await
            .map_err(ShowMediaError)?
    };
    let config = match known {
        Some(config) => Some(config),
        None => account
            .fetch_media_preview_config_event_content()
            .await
            .map_err(ShowMediaError)?,
    };
    Ok(match config.and_then(|config| config.media_previews) {
        Some(MediaPreviews::Off) => ShowMedia::Never,
        Some(MediaPreviews::Private) => ShowMedia::Private,
        // On, no choice yet, and a value this does not know, which the MSC reads as on.
        _ => ShowMedia::Always,
    })
}

/// Choose which pictures the account wants shown.
///
/// # Errors
/// [`ShowMediaError`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "show_media.set", skip_all, fields(session_id = %signed_in.session_id, ?choice))]
pub async fn set_show_media(
    signed_in: &SignedIn,
    choice: ShowMedia,
) -> Result<(), ShowMediaError> {
    let previews = match choice {
        ShowMedia::Always => MediaPreviews::On,
        ShowMedia::Private => MediaPreviews::Private,
        ShowMedia::Never => MediaPreviews::Off,
    };
    signed_in
        .client
        .account()
        .set_media_previews_display_policy(previews)
        .await
        .map_err(ShowMediaError)?;
    tracing::info!("changed which pictures show");
    Ok(())
}
