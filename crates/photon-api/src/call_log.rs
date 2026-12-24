//! The calls of the past (spec 021 C1): what came in, what this user started and how each
//! ended, as this device saw them.

use std::sync::Arc;

use crate::RoomId;
use crate::ringing::CallKind;
use crate::session::{Session, SignedIn};

/// One call of the past.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastCallVm {
    /// The room the call was in, where it can be called again.
    pub room: RoomId,
    pub room_name: Arc<str>,
    pub kind: CallKind,
    /// What became of it, such as "Missed voice call" or "Video call, 12 min".
    pub line: Arc<str>,
    /// It rang here and nobody took it.
    pub missed: bool,
    /// When it was, such as "14:32" or "Yesterday, 14:32".
    pub when: Arc<str>,
}

/// What the core offers about past calls.
pub trait CallLogApi: Sized {
    /// The calls of the past, the newest first. Read it when the list is opened.
    fn past_calls(&self, session: &Session<SignedIn>) -> Vec<PastCallVm>;

    /// Forget every call of the past.
    fn clear_past_calls(&self, session: &Session<SignedIn>);
}
