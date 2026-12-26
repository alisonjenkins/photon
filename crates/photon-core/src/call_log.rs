//! The calls of the past, served through `CallLogApi` (spec 021 C1).
//!
//! The list is kept on this device and says what this device saw. Of a call that rang while
//! Photon was closed or offline it says only that, since another device may have taken it. It
//! holds which room a call was in, when, and how it ended;
//! names are looked up as it is read, so none is written down.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::call_log::PastCallVm;
use photon_api::ringing::CallKind;
use photon_api::{RoomId, UserId};
use photon_text::tr;
use serde::{Deserialize, Serialize};

use crate::call_story::length;
use crate::local_time::Clock;
use crate::settings::Setting;
use crate::settings::sections::calls::CallsPage;
use crate::settings::sections::time::TimePrefs;

/// How many calls are kept. The oldest go first.
const MOST: usize = 100;
const MINUTE_MS: u64 = 60_000;
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;
/// How long after a call began to ring this device may have listed it: no call rings longer.
const RINGS_MS: u64 = 2 * MINUTE_MS;
/// How far this device's clock may be behind the homeserver's.
const CLOCKS_MS: u64 = MINUTE_MS;

/// How a call ended for this account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallEnd {
    /// It rang here and nobody took it.
    Missed,
    Declined,
    /// It rang while Photon was closed or offline.
    Unheard,
    /// This account took it on another device.
    Elsewhere,
    /// This device was in it.
    Joined {
        /// This account started it.
        mine: bool,
        /// Someone else was in it too.
        taken: bool,
        /// How long this device was in it. `None` until it left, and for a call that Photon
        /// closed in.
        lasted_ms: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KeptPastCall {
    room: String,
    video: bool,
    /// When it ended, or when this device joined it: milliseconds since the Unix epoch.
    at_ms: u64,
    end: CallEnd,
}

/// The calls of `user`, the newest first.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptPastCalls {
    user: String,
    /// When the list was begun or last cleared; what rang before is not listed.
    since_ms: u64,
    calls: Vec<KeptPastCall>,
    /// The lists of the other accounts that are signed in on this device.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    others: Vec<Self>,
}

impl Setting for KeptPastCalls {
    const KEY: &'static str = "past_calls";
}

struct State {
    /// The signed-in account.
    user: String,
    /// This device is in the newest call that it joined.
    in_call: bool,
    now_ms: fn() -> u64,
}

/// Keeps the calls of the past.
pub struct CallLog {
    page: Arc<CallsPage>,
    state: Mutex<State>,
}

impl std::fmt::Debug for CallLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallLog").finish_non_exhaustive()
    }
}

impl CallLog {
    #[must_use]
    pub fn new(page: Arc<CallsPage>, now_ms: fn() -> u64) -> Self {
        Self {
            page,
            state: Mutex::new(State {
                user: String::new(),
                in_call: false,
                now_ms,
            }),
        }
    }

    /// Tell the time by `now_ms`, in milliseconds since the Unix epoch, from now on.
    pub fn use_wall_clock(&self, now_ms: fn() -> u64) {
        self.state().now_ms = now_ms;
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The list of the account that `state` is for.
    fn kept(&self, state: &State) -> KeptPastCalls {
        let mut kept = self.page.kept_in().value::<KeptPastCalls>().unwrap_or_default();
        if kept.user == state.user {
            return kept;
        }
        let mut others = std::mem::take(&mut kept.others);
        if !kept.user.is_empty() {
            others.push(kept);
        }
        let own = others.iter().position(|kept| kept.user == state.user);
        let own = own.map(|at| others.swap_remove(at));
        KeptPastCalls {
            others,
            ..own.unwrap_or_else(|| KeptPastCalls {
                user: state.user.clone(),
                since_ms: (state.now_ms)(),
                ..KeptPastCalls::default()
            })
        }
    }

    fn calls(&self, state: &State) -> Vec<KeptPastCall> {
        self.kept(state).calls
    }

    fn keep(&self, state: &State, calls: Vec<KeptPastCall>) {
        self.save(&KeptPastCalls {
            calls,
            ..self.kept(state)
        });
    }

    fn save(&self, kept: &KeptPastCalls) {
        if let Err(error) = self.page.kept_in().set(kept) {
            tracing::warn!(%error, "the list of past calls is not kept for the next start");
        }
    }

    fn add(&self, state: &State, room: &RoomId, kind: CallKind, end: CallEnd) {
        let mut calls = self.calls(state);
        calls.insert(
            0,
            KeptPastCall {
                room: room.to_string(),
                video: matches!(kind, CallKind::Video),
                at_ms: (state.now_ms)(),
                end,
            },
        );
        calls.truncate(MOST);
        self.keep(state, calls);
    }

    /// `me` is signed in: the calls from here on are theirs.
    pub fn of(&self, me: &UserId) {
        let mut state = self.state();
        if state.user != me.as_str() {
            state.user = me.to_string();
            state.in_call = false;
            // What rang before this account signed in here is not this device's to tell.
            self.save(&self.kept(&state));
        }
        drop(state);
    }

    /// A call that rang in `room` stopped, and this device was not in it.
    pub fn rang(&self, room: &RoomId, kind: CallKind, end: CallEnd) {
        self.add(&self.state(), room, kind, end);
    }

    /// A call rang in `room` at `sent_ms` and this device did not hear it.
    ///
    /// After a restart the homeserver can tell of a call again, so one that is listed from
    /// when it rang is left as it is.
    pub fn rang_unheard(&self, room: &RoomId, kind: CallKind, sent_ms: u64) {
        let state = self.state();
        let mut kept = self.kept(&state);
        let listed = |call: &KeptPastCall| {
            call.room == room.as_str()
                && call.at_ms >= sent_ms.saturating_sub(CLOCKS_MS)
                && call.at_ms <= sent_ms.saturating_add(RINGS_MS).saturating_add(CLOCKS_MS)
        };
        if sent_ms < kept.since_ms || kept.calls.iter().any(listed) {
            return;
        }
        let at = kept.calls.partition_point(|call| call.at_ms > sent_ms);
        kept.calls.insert(
            at,
            KeptPastCall {
                room: room.to_string(),
                video: matches!(kind, CallKind::Video),
                at_ms: sent_ms,
                end: CallEnd::Unheard,
            },
        );
        kept.calls.truncate(MOST);
        self.save(&kept);
        drop(state);
    }

    /// This account declined the last call in `room` on another device.
    pub fn declined_elsewhere(&self, room: &str) {
        let state = self.state();
        let mut kept = self.kept(&state);
        if let Some(call) = kept.calls.iter_mut().find(|call| call.room == room)
            && call.end == CallEnd::Unheard
        {
            call.end = CallEnd::Declined;
            self.save(&kept);
        }
        drop(state);
    }

    /// This device joined `room`'s call, which `mine` says this account started.
    pub fn joined(&self, room: &RoomId, kind: CallKind, mine: bool) {
        let mut state = self.state();
        let end = CallEnd::Joined {
            mine,
            taken: false,
            lasted_ms: None,
        };
        self.add(&state, room, kind, end);
        state.in_call = true;
        drop(state);
    }

    /// Change the call this device is in, while it is in one.
    fn change(&self, state: &State, change: impl FnOnce(&mut KeptPastCall)) {
        if !state.in_call {
            return;
        }
        let mut calls = self.calls(state);
        let joined = |call: &&mut KeptPastCall| matches!(call.end, CallEnd::Joined { .. });
        if let Some(call) = calls.iter_mut().find(joined) {
            let before = call.clone();
            change(call);
            if *call != before {
                self.keep(state, calls);
            }
        }
    }

    /// This device is still in its call: `people` gives the user ids in a room's call.
    pub fn follow(&self, people: impl Fn(&str) -> Vec<String>) {
        let state = self.state();
        self.change(&state, |call| {
            if let CallEnd::Joined { taken, .. } = &mut call.end
                && !*taken
            {
                *taken = people(&call.room).iter().any(|user| *user != state.user);
            }
        });
    }

    /// This device is in no call any more.
    pub fn left(&self) {
        let mut state = self.state();
        let now = (state.now_ms)();
        self.change(&state, |call| {
            if let CallEnd::Joined { lasted_ms, .. } = &mut call.end {
                *lasted_ms = Some(now.saturating_sub(call.at_ms));
            }
        });
        state.in_call = false;
        drop(state);
    }

    /// Forget every call, except the one this device is in.
    pub fn clear(&self) {
        let state = self.state();
        let mut kept = self.kept(&state);
        let going_on = kept
            .calls
            .iter()
            .position(|call| state.in_call && matches!(call.end, CallEnd::Joined { .. }));
        kept.calls = going_on
            .map(|at| kept.calls.swap_remove(at))
            .into_iter()
            .collect();
        kept.since_ms = (state.now_ms)();
        self.save(&kept);
        drop(state);
    }

    /// Forget the account's calls and whose they were: it signed out.
    pub fn forget(&self) {
        let mut state = self.state();
        let kept = if state.user.is_empty() {
            // It signed out before its calls were asked for.
            self.page.kept_in().value::<KeptPastCalls>().unwrap_or_default()
        } else {
            self.kept(&state)
        };
        state.in_call = false;
        state.user.clear();
        self.save(&KeptPastCalls {
            others: kept.others,
            ..KeptPastCalls::default()
        });
        drop(state);
    }

    /// Another account is used now; this one's calls are kept for when it is used again.
    pub fn set_aside(&self) {
        let mut state = self.state();
        state.in_call = false;
        state.user.clear();
        drop(state);
    }

    /// The calls to show, the newest first. `name` gives the name of a room this account is
    /// in; the calls of other rooms cannot be called again and are left out.
    pub fn shown(&self, name: impl Fn(&str) -> Option<Arc<str>>) -> Vec<PastCallVm> {
        let state = self.state();
        let calls = self.calls(&state);
        let clock = self
            .page
            .kept_in()
            .value::<TimePrefs>()
            .unwrap_or_default()
            .clock();
        let now = (state.now_ms)();
        let mut going_on = state.in_call;
        drop(state);
        let mut shown = Vec::new();
        for call in calls {
            let joined = matches!(call.end, CallEnd::Joined { .. });
            let line = words(call.video, call.end, joined && going_on);
            going_on &= !joined;
            let Some(room_name) = name(&call.room) else {
                continue;
            };
            shown.push(PastCallVm {
                room: RoomId::new(call.room.as_str()),
                room_name,
                kind: if call.video {
                    CallKind::Video
                } else {
                    CallKind::Voice
                },
                line: line.into(),
                missed: call.end == CallEnd::Missed,
                when: when(&clock, call.at_ms, now).into(),
            });
        }
        shown
    }
}

/// What became of a call.
fn words(video: bool, end: CallEnd, going_on: bool) -> String {
    let (call, start) = if video {
        (tr!("video call"), tr!("Video call"))
    } else {
        (tr!("voice call"), tr!("Voice call"))
    };
    match end {
        _ if going_on => tr!("{start}, going on now", start = start),
        CallEnd::Missed => tr!("Missed {call}", call = call),
        CallEnd::Declined => tr!("Declined {call}", call = call),
        CallEnd::Unheard => tr!("{start} while Photon was closed or offline", start = start),
        CallEnd::Elsewhere => tr!("{start}, taken on another device", start = start),
        CallEnd::Joined {
            lasted_ms: None, ..
        } => start.to_owned(),
        CallEnd::Joined {
            mine: true,
            taken: false,
            ..
        } => tr!("Your {call} was not answered", call = call),
        CallEnd::Joined {
            lasted_ms: Some(lasted),
            ..
        } => format!("{start}, {}", length(lasted / MINUTE_MS)),
    }
}

/// When a call was, as seen at `now`.
fn when(clock: &Clock, at: u64, now: u64) -> String {
    let (day, time) = (clock.day(at), clock.time(at));
    if day == clock.day(now) {
        time
    } else if day == clock.day(now.saturating_sub(DAY_MS)) {
        tr!("Yesterday, {time}", time = time)
    } else {
        tr!("{day}, {time}", day = day, time = time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_named_once_it_is_not_today() {
        let clock = Clock::default();
        let now = 1_700_000_000_000;
        assert_eq!(when(&clock, now, now), "22:13");
        assert_eq!(when(&clock, now - DAY_MS, now), "Yesterday, 22:13");
        assert_eq!(
            when(&clock, now - 2 * DAY_MS, now),
            "Sunday 12 November 2023, 22:13"
        );
    }

    #[test]
    fn a_call_photon_closed_in_does_not_claim_a_length() {
        let cut_off = CallEnd::Joined {
            mine: true,
            taken: false,
            lasted_ms: None,
        };
        assert_eq!(words(false, cut_off, false), "Voice call");
        assert_eq!(words(false, cut_off, true), "Voice call, going on now");
    }
}
