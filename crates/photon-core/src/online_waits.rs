//! The people the user asked to be told about when they come online (backlog B107).
//!
//! Each wait is for one time and lasts until they are online, the user calls it off, or the
//! account signs out. Sliding sync carries no presence, so a wait asks their server once a
//! minute, and nothing asks while nobody is waited for.

use std::collections::HashMap;

use photon_api::RoomId;
use photon_api::UserId;

/// A wait that just started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wait {
    /// Which wait this is, so one called off and started again ends the old one.
    pub number: u64,
    /// Who to say came online.
    pub name: String,
    /// The room to open from the notice: a chat with them.
    pub room: RoomId,
}

/// Who is waited for, and the number of the wait for each.
#[derive(Debug, Default)]
pub struct Waits {
    last: u64,
    by_user: HashMap<UserId, u64>,
}

impl Waits {
    /// Wait for `user`; returns the number of the wait, or `None` when one is already on.
    pub fn start(&mut self, user: &UserId) -> Option<u64> {
        if self.is_on(user) {
            return None;
        }
        self.last = self.last.wrapping_add(1);
        self.by_user.insert(user.clone(), self.last);
        Some(self.last)
    }

    /// Whether `user` is waited for.
    #[must_use]
    pub fn is_on(&self, user: &UserId) -> bool {
        self.by_user.contains_key(user)
    }

    /// Whether the wait `number` for `user` is still on.
    #[must_use]
    pub fn holds(&self, user: &UserId, number: u64) -> bool {
        self.by_user.get(user) == Some(&number)
    }

    /// Stop waiting for `user`.
    pub fn stop(&mut self, user: &UserId) {
        self.by_user.remove(user);
    }

    /// Stop waiting for everyone.
    pub fn stop_all(&mut self) {
        self.by_user.clear();
    }
}
