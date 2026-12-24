//! People in a room whose identity changed, and accepting the new one.
//!
//! The SDK remembers the first identity it sees for each person. A new one is normal after
//! someone resets their account, and is also what a homeserver reading along would need to show.

use std::collections::BTreeMap;

use futures_util::{FutureExt as _, StreamExt as _};
use matrix_sdk::Room;
use matrix_sdk::encryption::identities::UserIdentity;
use matrix_sdk::ruma::{OwnedUserId, UserId};
use matrix_sdk::send_queue::LocalEchoContent;
use matrix_sdk::{Client, QueueWedgeError};
use matrix_sdk_base::crypto::{IdentityState, IdentityStatusChange};
use tokio::sync::mpsc;

use crate::rooms::{TaskGuard, spawn_guarded};

/// Someone whose identity is not the one this account knew.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedIdentity {
    pub user_id: String,
    /// Their name in the room.
    pub name: String,
    /// This account had verified them. Messages to them wait until they are verified again or
    /// the new identity is accepted.
    pub was_verified: bool,
}

/// Why a changed identity could not be accepted.
#[derive(Debug, thiserror::Error)]
pub enum AcceptIdentityError {
    #[error("{user_id} is not a user id")]
    InvalidUserId { user_id: String },
    #[error("{user_id} has no identity")]
    NoIdentity { user_id: String },
    #[error("the identity could not be read or saved")]
    Store(#[from] matrix_sdk::encryption::CryptoStoreError),
}

/// The people in one encrypted room whose identity changed. Dropping it stops watching.
///
/// Messages the SDK held back because someone verified had a new identity are sent once nobody
/// in the room is in that state any more.
#[derive(Debug)]
pub struct IdentityWatch {
    rx: mpsc::UnboundedReceiver<Vec<ChangedIdentity>>,
    _task: TaskGuard,
}

impl IdentityWatch {
    /// Start watching `room`. The first list always comes, empty when nothing changed.
    #[must_use]
    pub fn watch(room: &Room) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let task = spawn_guarded(forward(room.clone(), tx));
        Self { rx, _task: task }
    }

    /// The newest list since the last call, or `None` when nothing changed. Never blocks, and
    /// wakes the UI for the next one as [`TypingWatch`](crate::TypingWatch) does.
    pub fn try_latest(&mut self) -> Option<Vec<ChangedIdentity>> {
        let mut latest = None;
        while let Some(Some(people)) =
            photon_platform::ui_wake::poll_once(|cx| self.rx.poll_recv(cx))
        {
            latest = Some(people);
        }
        latest
    }
}

/// Who changed, and whether they had been verified.
type Changed = BTreeMap<OwnedUserId, bool>;

fn apply(changed: &mut Changed, updates: Vec<IdentityStatusChange>) {
    for IdentityStatusChange {
        user_id,
        changed_to,
    } in updates
    {
        match changed_to {
            IdentityState::PinViolation => drop(changed.insert(user_id, false)),
            IdentityState::VerificationViolation => drop(changed.insert(user_id, true)),
            IdentityState::Pinned | IdentityState::Verified => drop(changed.remove(&user_id)),
        }
    }
}

async fn forward(room: Room, tx: mpsc::UnboundedSender<Vec<ChangedIdentity>>) {
    let mut changed = Changed::new();
    if !room.encryption_state().is_encrypted() {
        // An empty list: what an earlier room showed is gone.
        let _ = tx.send(Vec::new());
        return;
    }
    let updates = match room.subscribe_to_identity_status_changes().await {
        Ok(updates) => updates,
        Err(error) => {
            tracing::warn!(room_id = %room.room_id(), %error, "identity changes not watched");
            return;
        }
    };
    let mut updates = std::pin::pin!(updates);
    // The state now comes first, and only when someone changed.
    if let Some(now) = updates.next().now_or_never().flatten() {
        apply(&mut changed, now);
    }
    loop {
        if !changed.values().any(|was_verified| *was_verified) {
            send_waiting(&room).await;
        }
        if !changed.is_empty() {
            tracing::info!(room_id = %room.room_id(), people = changed.len(), "identities changed");
        }
        if tx.send(named(&room, &changed).await).is_err() {
            return;
        }
        let Some(update) = updates.next().await else {
            return;
        };
        apply(&mut changed, update);
    }
}

async fn named(room: &Room, changed: &Changed) -> Vec<ChangedIdentity> {
    let mut people = Vec::with_capacity(changed.len());
    for (user_id, was_verified) in changed {
        let member = room.get_member_no_sync(user_id).await.ok().flatten();
        people.push(ChangedIdentity {
            user_id: user_id.to_string(),
            name: member.map_or_else(
                || user_id.localpart().to_owned(),
                |member| member.name().to_owned(),
            ),
            was_verified: *was_verified,
        });
    }
    people
}

/// Send what waited in `room` for someone's new identity to be settled, oldest first.
async fn send_waiting(room: &Room) {
    let waiting = match room.send_queue().subscribe().await {
        Ok((waiting, _)) => waiting,
        Err(error) => {
            tracing::warn!(room_id = %room.room_id(), %error, "unsent messages not read");
            return;
        }
    };
    for echo in waiting {
        let LocalEchoContent::Event {
            send_handle,
            send_error: Some(QueueWedgeError::IdentityViolations { .. }),
            ..
        } = echo.content
        else {
            continue;
        };
        match send_handle.unwedge().await {
            Ok(()) => tracing::info!(room_id = %room.room_id(), "a held message is sent now"),
            Err(error) => {
                tracing::warn!(room_id = %room.room_id(), %error, "a held message stays unsent");
            }
        }
    }
}

/// Take `user_id`'s new identity as theirs without verifying it. If they had been verified,
/// that is withdrawn.
///
/// # Errors
/// [`AcceptIdentityError`] when they have no identity or the change could not be saved.
#[tracing::instrument(name = "identity.accept", skip_all, fields(%user_id))]
pub async fn accept_identity(client: &Client, user_id: &str) -> Result<(), AcceptIdentityError> {
    let user = UserId::parse(user_id).map_err(|_| AcceptIdentityError::InvalidUserId {
        user_id: user_id.to_owned(),
    })?;
    let identity: Option<UserIdentity> = client.encryption().get_user_identity(&user).await?;
    let identity = identity.ok_or_else(|| AcceptIdentityError::NoIdentity {
        user_id: user_id.to_owned(),
    })?;
    if identity.has_verification_violation() {
        identity.withdraw_verification().await?;
        tracing::info!("verification withdrawn");
    } else {
        identity.pin().await?;
        tracing::info!("new identity accepted");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::owned_user_id;

    fn change(changed_to: IdentityState) -> Vec<IdentityStatusChange> {
        vec![IdentityStatusChange {
            user_id: owned_user_id!("@bob:example.org"),
            changed_to,
        }]
    }

    #[test]
    fn a_settled_identity_leaves_the_list() {
        for settled in [IdentityState::Pinned, IdentityState::Verified] {
            let mut changed = Changed::new();
            apply(&mut changed, change(IdentityState::VerificationViolation));
            assert_eq!(changed.values().collect::<Vec<_>>(), [&true]);
            apply(&mut changed, change(settled));
            assert!(changed.is_empty());
        }
    }

    #[test]
    fn a_change_of_someone_never_verified_is_the_lesser_one() {
        let mut changed = Changed::new();
        apply(&mut changed, change(IdentityState::PinViolation));
        assert_eq!(changed.values().collect::<Vec<_>>(), [&false]);
    }
}
