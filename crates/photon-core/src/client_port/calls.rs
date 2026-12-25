//! What a call needs from the account. The call itself runs as the core's call task.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use super::*;
use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use std::collections::BTreeSet;
use photon_api::call_trust::CallTrust;
use photon_client::CallAlert;
use photon_client::CallGroups;
use photon_client::CallIntent;
use photon_client::CallReaction;
use photon_client::CallStage;
use photon_client::RaisedHand;
use photon_platform::BoxFuture;
use std::sync::Arc;

/// Takes the bytes of a file as they come; `false` once no more are wanted.
pub type TakeBytes = Box<dyn FnMut(&[u8]) -> bool + Send>;

/// Fetches the file at an address.
pub type FileFetcher =
    Arc<dyn Fn(String, TakeBytes) -> BoxFuture<'static, Result<(), ClientPortError>> + Send + Sync>;

/// What a call needs from the account.
/// Part of [`ClientPort`].
pub trait CallsPort {
    /// The signed-in account as a call needs it: homeserver, user id, device id and the HTTP
    /// adapter that sends as it.
    ///
    /// # Errors
    /// [`ClientPortError::NotSignedIn`] before sign-in; [`ClientPortError::Unsupported`] from a
    /// port with no homeserver behind it.
    fn call_account(&self) -> Result<CallAccount, ClientPortError> {
        Err(ClientPortError::Unsupported {
            operation: "Calling",
        })
    }

    /// The next thing someone else did to a call in one of this account's rooms: started it, or
    /// declined it. `None` when nothing waits. Never blocks.
    fn poll_call_alert(&self) -> Option<CallAlert> {
        None
    }

    /// Tell `room_id` that this account started the call it is now in: it rings in a chat
    /// between two people and notifies in a larger room. Nothing is sent before it is polled.
    fn announce_call(
        &self,
        _room_id: String,
        _intent: CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Ringing the others",
            })
        })
    }

    /// Tell `room_id` that this account declines the call `notification_id` rang for.
    fn decline_call(
        &self,
        _room_id: String,
        _notification_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Declining a call",
            })
        })
    }

    /// Whether somebody of those who tell this device to leave the call in `room_id` may do so:
    /// true once one does whom the room lets remove this account, false when `told` ends first.
    fn taken_out(
        &self,
        _room_id: String,
        _told: UnboundedReceiver<String>,
    ) -> BoxFuture<'static, bool> {
        Box::pin(async { false })
    }

    /// What reads the files of `room_id` while a call runs there; `None` where none are played.
    fn call_files(&self, _room_id: String) -> Option<std::sync::Arc<dyn CallFiles>> {
        None
    }

    /// The next thing that happened to the hands and emoji in the call of one of this account's
    /// rooms. `None` when nothing waits. Never blocks.
    fn poll_call_reaction(&self) -> Option<CallReaction> {
        None
    }

    /// Tells `tell` who may speak in the call of `room_id`, now and after each change.
    fn follow_call_stage(
        &self,
        _room_id: String,
        _tell: UnboundedSender<CallStage>,
    ) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }

    /// Tells `tell` the breakout rooms of the call of `room_id`, now and after each change.
    fn follow_call_groups(
        &self,
        _room_id: String,
        _tell: UnboundedSender<CallGroups>,
    ) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }

    /// Put the people of the call of `room_id` in these breakout rooms; none brings them back.
    fn set_call_groups(
        &self,
        _room_id: String,
        _groups: CallGroups,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing the breakout rooms",
            })
        })
    }

    /// Give the call of `room_id` a stage on which these people may speak beside its hosts, or
    /// take the stage away.
    fn set_call_stage(
        &self,
        _room_id: String,
        _invited: Option<BTreeSet<String>>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing who may speak",
            })
        })
    }

    /// Whether any device or identity this account knows changed since the last call. Never
    /// blocks.
    fn poll_trust_changed(&self) -> bool {
        false
    }

    /// What this account's keys know about each of `devices`, (user id, device id) pairs.
    fn call_device_trust(
        &self,
        _devices: Vec<(String, String)>,
    ) -> BoxFuture<'static, Result<Vec<(String, CallTrust)>, ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Checking who is in a call",
            })
        })
    }

    /// Tell `room_id`, where this device is in a call, `words` about it, in a message that
    /// every client shows. Resolves once the homeserver took it.
    fn tell_call(
        &self,
        _room_id: String,
        _words: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Telling the call's room",
            })
        })
    }

    /// What fetches a large public file, such as the speech model of the captions.
    ///
    /// # Errors
    /// [`ClientPortError::NotSignedIn`] before sign-in; [`ClientPortError::Unsupported`] where
    /// files are not kept.
    fn file_fetcher(&self) -> Result<FileFetcher, ClientPortError> {
        Err(ClientPortError::Unsupported {
            operation: "Fetching a file",
        })
    }

    /// Ring `user_id`, and nobody else, into the call this device is in in `room_id`.
    fn ring_person(
        &self,
        _room_id: String,
        _user_id: String,
        _intent: CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Ringing someone",
            })
        })
    }

    /// The hands that are up in `room_id`'s call.
    fn raised_hands(
        &self,
        _room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RaisedHand>, ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Looking up raised hands",
            })
        })
    }

    /// Raise this account's hand in `room_id`'s call, which this device is in.
    fn raise_hand(
        &self,
        _room_id: String,
    ) -> BoxFuture<'static, Result<RaisedHand, ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Raising a hand",
            })
        })
    }

    /// Lower the hand that the event `hand` raised in `room_id`.
    fn lower_hand(
        &self,
        _room_id: String,
        _hand: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Lowering a hand",
            })
        })
    }

    /// Send `emoji`, known as `name`, to `room_id`'s call, which this device is in.
    fn send_call_reaction(
        &self,
        _room_id: String,
        _emoji: String,
        _name: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Sending a reaction",
            })
        })
    }
}

impl<T: CallsPort + ?Sized> CallsPort for std::sync::Arc<T> {
    fn poll_call_reaction(&self) -> Option<CallReaction> {
        (**self).poll_call_reaction()
    }

    fn poll_trust_changed(&self) -> bool {
        (**self).poll_trust_changed()
    }

    fn call_device_trust(
        &self,
        devices: Vec<(String, String)>,
    ) -> BoxFuture<'static, Result<Vec<(String, CallTrust)>, ClientPortError>> {
        (**self).call_device_trust(devices)
    }

    fn tell_call(
        &self,
        room_id: String,
        words: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).tell_call(room_id, words)
    }

    fn file_fetcher(&self) -> Result<FileFetcher, ClientPortError> {
        (**self).file_fetcher()
    }

    fn ring_person(
        &self,
        room_id: String,
        user_id: String,
        intent: CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).ring_person(room_id, user_id, intent)
    }

    fn raised_hands(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RaisedHand>, ClientPortError>> {
        (**self).raised_hands(room_id)
    }

    fn raise_hand(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RaisedHand, ClientPortError>> {
        (**self).raise_hand(room_id)
    }

    fn lower_hand(
        &self,
        room_id: String,
        hand: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).lower_hand(room_id, hand)
    }

    fn send_call_reaction(
        &self,
        room_id: String,
        emoji: String,
        name: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).send_call_reaction(room_id, emoji, name)
    }

    fn call_account(&self) -> Result<CallAccount, ClientPortError> {
        (**self).call_account()
    }

    fn poll_call_alert(&self) -> Option<CallAlert> {
        (**self).poll_call_alert()
    }

    fn announce_call(
        &self,
        room_id: String,
        intent: CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).announce_call(room_id, intent)
    }

    fn call_files(&self, room_id: String) -> Option<std::sync::Arc<dyn CallFiles>> {
        (**self).call_files(room_id)
    }

    fn taken_out(
        &self,
        room_id: String,
        told: UnboundedReceiver<String>,
    ) -> BoxFuture<'static, bool> {
        (**self).taken_out(room_id, told)
    }

    fn follow_call_stage(
        &self,
        room_id: String,
        tell: UnboundedSender<CallStage>,
    ) -> BoxFuture<'static, ()> {
        (**self).follow_call_stage(room_id, tell)
    }

    fn follow_call_groups(
        &self,
        room_id: String,
        tell: UnboundedSender<CallGroups>,
    ) -> BoxFuture<'static, ()> {
        (**self).follow_call_groups(room_id, tell)
    }

    fn set_call_groups(
        &self,
        room_id: String,
        groups: CallGroups,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_call_groups(room_id, groups)
    }

    fn set_call_stage(
        &self,
        room_id: String,
        invited: Option<BTreeSet<String>>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_call_stage(room_id, invited)
    }

    fn decline_call(
        &self,
        room_id: String,
        notification_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).decline_call(room_id, notification_id)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// A port that is not signed in, unlike the trait's default "unsupported".
    struct NotSignedIn;

    impl CallsPort for NotSignedIn {
        fn call_account(&self) -> Result<CallAccount, ClientPortError> {
            Err(ClientPortError::NotSignedIn)
        }
    }

    #[test]
    fn a_shared_port_answers_as_the_port_it_shares() {
        let shared = Arc::new(NotSignedIn);
        assert!(matches!(
            CallsPort::call_account(&shared),
            Err(ClientPortError::NotSignedIn)
        ));
    }
}
