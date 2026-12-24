//! Getting back into the call Photon closed in (backlog B33).
//!
//! The call this account is in is kept on disk until the user leaves it. When Photon starts
//! again and a call is still kept, it closed with that call running: a restart, a crash or a
//! power cut. The user is offered the call again for as long as someone else is in it. Nothing
//! joins by itself, because that would open the microphone unasked.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::ringing::{CallKind, CutOffCallVm};
use photon_api::{RoomId, UserId};
use serde::{Deserialize, Serialize};

use crate::settings::Setting;
use crate::settings::sections::calls::CallsPage;

/// How long after the start the call's room has to turn up with someone in its call. The room
/// list fills as sync runs, so an empty call at first says nothing.
const WAIT_MS: u64 = 120_000;

/// The call this account was last in and has not left; no room when there is none.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct KeptCall {
    user: String,
    room: String,
    video: bool,
}

impl Setting for KeptCall {
    const KEY: &'static str = "call_in_progress";
}

#[derive(Debug, Default)]
enum Phase {
    /// Nobody has signed in since the start.
    #[default]
    Starting,
    /// A call was cut off, and nobody else was seen in it yet. It is given up at `until_ms`.
    Waiting { call: KeptCall, until_ms: u64 },
    /// The call is offered.
    Offered { call: KeptCall },
    /// Nothing to offer until the next start.
    Over,
}

/// Keeps which call is running, and offers the one the last run was cut off from.
#[derive(Debug)]
pub struct CutOffCall {
    page: Arc<CallsPage>,
    phase: Mutex<Phase>,
}

impl CutOffCall {
    #[must_use]
    pub fn new(page: Arc<CallsPage>) -> Self {
        Self {
            page,
            phase: Mutex::default(),
        }
    }

    fn phase(&self) -> MutexGuard<'_, Phase> {
        self.phase.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, call: &KeptCall) {
        if let Err(error) = self.page.kept_in().set(call) {
            tracing::warn!(%error, "a restart may offer the wrong call, or none");
        }
    }

    /// `me` starts to join a call here, so no other is offered.
    pub fn joining(&self) {
        *self.phase() = Phase::Over;
    }

    /// `me` is in `room`'s call.
    pub fn joined(&self, me: &UserId, room: &RoomId, kind: CallKind) {
        self.keep(&KeptCall {
            user: me.to_string(),
            room: room.to_string(),
            video: matches!(kind, CallKind::Video),
        });
    }

    /// The user left their call, turned the offer down or signed out.
    pub fn forget(&self) {
        *self.phase() = Phase::Over;
        self.keep(&KeptCall::default());
    }

    /// The call to offer `me` at `now_ms`, if any. `people` gives the user ids in a room's
    /// call, and `name` a room's name.
    pub fn poll(
        &self,
        me: &UserId,
        now_ms: u64,
        people: impl Fn(&str) -> Vec<String>,
        name: impl Fn(&str) -> Option<Arc<str>>,
    ) -> Option<CutOffCallVm> {
        let mut phase = self.phase();
        if matches!(*phase, Phase::Starting) {
            let call = self.page.kept_in().value::<KeptCall>().unwrap_or_default();
            *phase = if call.room.is_empty() || call.user != me.as_str() {
                Phase::Over
            } else {
                Phase::Waiting {
                    call,
                    until_ms: now_ms.saturating_add(WAIT_MS),
                }
            };
        }
        let (call, until_ms) = match &*phase {
            Phase::Starting | Phase::Over => return None,
            Phase::Waiting { call, until_ms } => (call.clone(), Some(*until_ms)),
            Phase::Offered { call } => (call.clone(), None),
        };
        let others = people(&call.room)
            .iter()
            .filter(|user| *user != me.as_str())
            .count();
        if others == 0 {
            if until_ms.is_none_or(|until| now_ms >= until) {
                tracing::info!(room = %call.room, "nobody is left in the call this was cut off from");
                *phase = Phase::Over;
                drop(phase);
                self.keep(&KeptCall::default());
            }
            return None;
        }
        if until_ms.is_some() {
            tracing::info!(room = %call.room, others, "offering the call this was cut off from");
            *phase = Phase::Offered { call: call.clone() };
        }
        drop(phase);
        Some(CutOffCallVm {
            room_name: name(&call.room).unwrap_or_default(),
            room: RoomId::new(call.room.as_str()),
            others,
            kind: if call.video {
                CallKind::Video
            } else {
                CallKind::Voice
            },
        })
    }
}
