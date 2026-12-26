//! What a call needs from the account. The call itself runs on the client's own job.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use photon_api::call_trust::CallTrust;
use photon_client::CallAccount;
use photon_client::CallAlert;
use photon_client::CallGroups;
use photon_client::CallIntent;
use photon_client::CallReaction;
use photon_client::CallStage;
use photon_client::RaisedHand;
use photon_core::client_port::CallsPort;
use std::collections::BTreeSet;

impl CallsPort for WebClientPort {
    fn call_account(&self) -> Result<CallAccount, ClientPortError> {
        self.here()
            .ok_or(ClientPortError::NotSignedIn)?
            .call_account()
    }

    fn poll_call_alert(&self) -> Option<CallAlert> {
        self.here()?.poll_call_alert()
    }

    fn announce_call(
        &self,
        room_id: String,
        intent: CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Ringing the others", |port| {
            port.announce_call(room_id, intent)
        })
    }

    fn decline_call(
        &self,
        room_id: String,
        notification_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Declining a call", |port| {
            port.decline_call(room_id, notification_id)
        })
    }

    fn taken_out(
        &self,
        room_id: String,
        told: UnboundedReceiver<String>,
    ) -> BoxFuture<'static, bool> {
        match self.here() {
            Some(port) => port.taken_out(room_id, told),
            None => Box::pin(async { false }),
        }
    }

    fn poll_call_reaction(&self) -> Option<CallReaction> {
        self.here()?.poll_call_reaction()
    }

    fn follow_call_stage(
        &self,
        room_id: String,
        tell: UnboundedSender<CallStage>,
    ) -> BoxFuture<'static, ()> {
        match self.here() {
            Some(port) => port.follow_call_stage(room_id, tell),
            None => Box::pin(async {}),
        }
    }

    fn follow_call_groups(
        &self,
        room_id: String,
        tell: UnboundedSender<CallGroups>,
    ) -> BoxFuture<'static, ()> {
        match self.here() {
            Some(port) => port.follow_call_groups(room_id, tell),
            None => Box::pin(async {}),
        }
    }

    fn set_call_groups(
        &self,
        room_id: String,
        groups: CallGroups,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Changing the breakout rooms", |port| {
            port.set_call_groups(room_id, groups)
        })
    }

    fn set_call_stage(
        &self,
        room_id: String,
        invited: Option<BTreeSet<String>>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Changing who may speak", |port| {
            port.set_call_stage(room_id, invited)
        })
    }

    fn poll_trust_changed(&self) -> bool {
        self.here().is_some_and(|port| port.poll_trust_changed())
    }

    fn call_device_trust(
        &self,
        devices: Vec<(String, String)>,
    ) -> BoxFuture<'static, Result<Vec<(String, CallTrust)>, ClientPortError>> {
        self.on_page("Checking who is in a call", |port| {
            port.call_device_trust(devices)
        })
    }

    fn tell_call(
        &self,
        room_id: String,
        words: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Telling the call's room", |port| {
            port.tell_call(room_id, words)
        })
    }

    fn ring_person(
        &self,
        room_id: String,
        user_id: String,
        intent: CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Ringing someone", |port| {
            port.ring_person(room_id, user_id, intent)
        })
    }

    fn raised_hands(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RaisedHand>, ClientPortError>> {
        self.on_page("Looking up raised hands", |port| port.raised_hands(room_id))
    }

    fn raise_hand(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RaisedHand, ClientPortError>> {
        self.on_page("Raising a hand", |port| port.raise_hand(room_id))
    }

    fn lower_hand(
        &self,
        room_id: String,
        hand: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Lowering a hand", |port| port.lower_hand(room_id, hand))
    }

    fn send_call_reaction(
        &self,
        room_id: String,
        emoji: String,
        name: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Sending a reaction", |port| {
            port.send_call_reaction(room_id, emoji, name)
        })
    }
}

impl photon_core::client_port::DirectFilesPort for WebClientPort {}
