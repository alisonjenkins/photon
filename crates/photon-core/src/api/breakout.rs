//! [`BreakoutApi`](photon_api) for [`Core`].

use std::sync::Arc;

use futures_channel::mpsc::unbounded;
use futures_util::StreamExt as _;
use futures_util::future::Abortable;
use futures_util::future::Either;
use futures_util::future::join;
use futures_util::future::select;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::calls::Call;
use photon_api::calls::Joined;
use photon_api::events::Event;
use photon_api::breakout::BreakoutApi;
use photon_api::breakout::BreakoutVm;
use photon_api::session::BoxFuture;
use photon_api::strings::MessageId;
use photon_client::CallGroups;
use tracing::Instrument;

use crate::Core;
use crate::calls::CallShared;
use crate::client_port::CallsPort;
use crate::breakout::dealt;
use crate::runtime::sleep;
use crate::runtime::unix_now_ms;

const MINUTE_MS: u64 = 60_000;

impl<P: CallsPort + Clone + Send + 'static> BreakoutApi for Core<P> {
    fn breakout(&self) -> &Observable<BreakoutVm> {
        self.calls.groups().vm()
    }

    fn split_call(
        &self,
        call: &Call<Joined>,
        groups: usize,
        minutes: Option<u64>,
    ) -> BoxFuture<()> {
        let now = unix_now_ms();
        let shown = self.calls.vm().snapshot();
        let mut people: Vec<_> = shown
            .participants
            .iter()
            .filter(|person| !person.me)
            .map(|person| person.user.to_string())
            .collect();
        // Somebody in the call on two devices is one person.
        people.sort();
        people.dedup();
        let draws: Vec<_> = people.iter().map(|_| draw()).collect();
        self.calls.groups().ask(
            CallGroups {
                groups: dealt(people, &draws, groups),
                ends_ms: minutes
                    .map(|minutes| now.saturating_add(minutes.saturating_mul(MINUTE_MS))),
            },
            now,
        );
        self.send_groups(call, tracing::info_span!("call.split", groups, minutes))
    }

    fn move_to_group(
        &self,
        call: &Call<Joined>,
        user: &UserId,
        group: Option<usize>,
    ) -> BoxFuture<()> {
        self.calls.groups().ask_move(user, group, unix_now_ms());
        self.send_groups(call, tracing::info_span!("call.move_to_group", group))
    }

    fn end_groups(&self, call: &Call<Joined>) -> BoxFuture<()> {
        self.calls
            .groups()
            .ask(CallGroups::default(), unix_now_ms());
        self.send_groups(call, tracing::info_span!("call.end_groups"))
    }
}

/// A number nobody can guess; the same for all where the system gives none.
fn draw() -> u64 {
    let mut bytes = [0; 8];
    if let Err(error) = getrandom::fill(&mut bytes) {
        tracing::warn!(%error, "the groups are not drawn at random");
    }
    u64::from_le_bytes(bytes)
}

impl<P: CallsPort> Core<P> {
    /// Follow the groups of the call in `room`, which `me` is in now, until the call is over.
    pub(super) fn follow_groups(&self, room: &RoomId, me: &UserId) -> BoxFuture<()> {
        let (tell, mut told) = unbounded();
        let follows = self.port.follow_call_groups(room.as_str().to_owned(), tell);
        let calls = Arc::downgrade(&self.calls);
        let me = me.clone();
        Box::pin(async move {
            let Some(registration) = calls.upgrade().map(|calls| {
                let registration = calls.groups().begin(me.as_str());
                // The stage may have said who hosts before this began.
                let hosting = calls.stage().vm().snapshot().hosting;
                calls.groups().hosts(hosting, unix_now_ms());
                registration
            }) else {
                return;
            };
            let hears = async {
                loop {
                    let Some(wait) = calls
                        .upgrade()
                        .map(|calls| calls.groups().next_change(unix_now_ms()))
                    else {
                        return;
                    };
                    let turns = async {
                        match wait {
                            Some(wait) => sleep(wait).await,
                            None => std::future::pending().await,
                        }
                    };
                    let heard = match select(told.next(), Box::pin(turns)).await {
                        Either::Left((None, _)) => return,
                        Either::Left((heard, _)) => heard,
                        Either::Right(((), _)) => None,
                    };
                    let Some(calls) = calls.upgrade() else {
                        return;
                    };
                    regroup(&calls, heard);
                }
            };
            // Ended by the end of the call.
            let _ = Abortable::new(join(follows, hears), registration).await;
        })
    }
}

/// Take in what the room says of the groups, or only the time that went by.
fn regroup(calls: &CallShared, heard: Option<CallGroups>) {
    let now = unix_now_ms();
    let before = calls.groups().vm().snapshot().mine;
    match heard {
        Some(groups) => calls.groups().heard(groups, now),
        None => calls.groups().show(now),
    }
    calls.tell_who_is_heard();
    if before != calls.groups().vm().snapshot().mine {
        calls.say(Event::Toast(if before.is_none() {
            MessageId::InAGroupNow
        } else {
            MessageId::GroupChanged
        }));
    }
}

impl<P: CallsPort + Clone + Send + 'static> Core<P> {
    /// Tell the room the groups as they were last asked for, unless the call ends before its
    /// turn comes: what is held then is not about this call.
    fn send_groups(&self, call: &Call<Joined>, span: tracing::Span) -> BoxFuture<()> {
        let room = call.room().to_string();
        let port = self.port.clone();
        let calls = Arc::clone(&self.calls);
        let asked_in = calls.groups().call();
        Box::pin(
            async move {
                let sending = Arc::clone(calls.groups().sending());
                let _turn = sending.lock().await;
                let groups = calls.groups().asked();
                if calls.groups().call() != asked_in {
                    tracing::info!("the call is over, and the groups stay as they were");
                    return;
                }
                if let Err(error) = port.set_call_groups(room, groups).await {
                    tracing::warn!(%error, "the groups were not changed");
                    calls.groups().not_sent(unix_now_ms());
                    calls.say(Event::Toast(MessageId::GroupsNotChanged));
                }
            }
            .instrument(span),
        )
    }
}
