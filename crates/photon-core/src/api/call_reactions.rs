//! [`CallReactionsApi`](photon_api) for [`Core`].

use crate::Core;
use crate::call_reactions::HandMove;
use crate::client_port::CallsPort;
use crate::settings::sections::hidden_reactions::HiddenReactions;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::call_reactions::CallEmoji;
use photon_api::call_reactions::CallReactionsApi;
use photon_api::call_reactions::CallReactionsVm;
use photon_api::calls::Call;
use photon_api::calls::CallStatus;
use photon_api::calls::CallVm;
use photon_api::calls::Joined;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

/// The room of the call this device is in, as `call` stands.
const fn joined_room(call: &CallVm) -> Option<&RoomId> {
    if matches!(
        call.status,
        CallStatus::Connected | CallStatus::Reconnecting { .. }
    ) {
        call.room.as_ref()
    } else {
        None
    }
}

impl<P: CallsPort> CallReactionsApi for Core<P> {
    fn call_reactions(&self) -> &Observable<CallReactionsVm> {
        self.call_reactions.vm()
    }

    fn poll_call_reactions(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let call = self.calls.vm().snapshot();
        self.call_reactions
            .follow(joined_room(&call), &session.user().user_id, || {
                let kept = self.settings.value::<HiddenReactions>();
                kept.unwrap_or_default().people
            });
        while let Some(reaction) = self.port.poll_call_reaction() {
            self.call_reactions.heard(reaction);
        }
        let up_before = self
            .call_reactions
            .hands_to_look_up()
            .map(|room| (self.port.raised_hands(room.to_string()), room));
        let clearing = self.call_reactions.start();
        if up_before.is_none() && clearing.is_none() {
            return None;
        }
        let shared = Arc::clone(&self.call_reactions);
        let look_up = async move {
            let Some((asked, room)) = up_before else {
                return;
            };
            match asked.await {
                Ok(hands) => shared.found(&room, hands),
                // Hands raised from now on still show.
                Err(error) => tracing::warn!(%error, "the raised hands were not looked up"),
            }
        };
        let clear = async move {
            if let Some(clearing) = clearing {
                clearing.await;
            }
        };
        Some(Box::pin(
            async move {
                futures_util::future::join(look_up, clear).await;
            }
            .instrument(tracing::info_span!("call.reactions")),
        ))
    }

    fn hide_call_reactions(&self, user: &UserId, hidden: bool) {
        let mut kept = self.settings.value::<HiddenReactions>().unwrap_or_default();
        if hidden {
            kept.people.insert(user.to_string());
        } else {
            kept.people.remove(user.as_str());
        }
        tracing::info!(hidden, "a person's emoji in calls were hidden or shown again");
        if let Err(error) = self.settings.set(&kept) {
            tracing::warn!(%error, "whose emoji are hidden was not kept; it holds until the next start");
        }
        self.call_reactions.hide(kept.people);
    }

    fn raise_hand(
        &self,
        _: &Session<SignedIn>,
        call: &Call<Joined>,
        raised: bool,
    ) -> BoxFuture<()> {
        let room = call.room().clone();
        let Some(asked) = self.call_reactions.move_hand(&room, raised) else {
            tracing::debug!(raised, "the hand is already so, or on its way");
            return Box::pin(std::future::ready(()));
        };
        let span = tracing::info_span!("call.raise_hand", %room, raised);
        let shared = Arc::clone(&self.call_reactions);
        match asked {
            HandMove::Raise => {
                let sent = self.port.raise_hand(room.to_string());
                Box::pin(
                    async move {
                        let hand = sent.await.inspect_err(|error| {
                            tracing::warn!(%error, "the hand was not raised");
                        });
                        shared.raised(&room, hand.ok());
                    }
                    .instrument(span),
                )
            }
            HandMove::Lower(hands) => {
                let sent: Vec<_> = hands
                    .into_iter()
                    .map(|hand| (self.port.lower_hand(room.to_string(), hand.clone()), hand))
                    .collect();
                Box::pin(
                    async move {
                        let asked = sent.len();
                        let mut lowered = Vec::new();
                        for (sent, hand) in sent {
                            match sent.await {
                                Ok(()) => lowered.push(hand),
                                Err(error) => {
                                    tracing::warn!(%error, "the hand was not lowered");
                                }
                            }
                        }
                        shared.lowered(&room, &lowered, lowered.len() == asked);
                    }
                    .instrument(span),
                )
            }
        }
    }

    fn react_in_call(
        &self,
        _: &Session<SignedIn>,
        call: &Call<Joined>,
        emoji: CallEmoji,
    ) -> BoxFuture<()> {
        let room = call.room().clone();
        if !self.call_reactions.react(&room, emoji.emoji) {
            tracing::debug!("the last reaction still shows; this one is not sent");
            return Box::pin(std::future::ready(()));
        }
        let span = tracing::info_span!("call.react", %room, name = emoji.name);
        let sent = self.port.send_call_reaction(
            room.to_string(),
            emoji.emoji.to_owned(),
            emoji.name.to_owned(),
        );
        let shared = Arc::clone(&self.call_reactions);
        Box::pin(
            async move {
                if let Err(error) = sent.await {
                    tracing::warn!(%error, "the reaction was not sent");
                    shared.not_sent(&room);
                }
            }
            .instrument(span),
        )
    }
}
