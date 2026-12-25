//! Several accounts in the fake: each keeps what it saved while another is in use.

use std::collections::BTreeMap;

use super::{FakeClient, FakeError, FakeSession, Operation, State};
use crate::{AuthKind, CorrelationId};

/// What an account keeps on the device.
#[derive(Debug, Default)]
struct Kept {
    session: Option<FakeSession>,
    drafts: Option<String>,
    scheduled: Option<String>,
}

/// The accounts that are not in use, by number.
#[derive(Debug)]
pub struct Accounts {
    current: u32,
    others: BTreeMap<u32, Kept>,
}

impl Default for Accounts {
    fn default() -> Self {
        Self {
            current: 1,
            others: BTreeMap::new(),
        }
    }
}

impl State {
    /// Put away what the account in use saved, and take out what `next` saved.
    fn use_account(&mut self, next: u32) {
        let kept = Kept {
            session: self.saved.take(),
            drafts: self.kept_drafts.take(),
            scheduled: self.kept_scheduled.take(),
        };
        self.accounts.others.insert(self.accounts.current, kept);
        let taken = self.accounts.others.remove(&next).unwrap_or_default();
        self.saved = taken.session;
        self.kept_drafts = taken.drafts;
        self.kept_scheduled = taken.scheduled;
        self.accounts.current = next;
    }
}

impl FakeClient {
    /// `user_id` is signed in on the device too, and not in use.
    #[must_use]
    pub fn with_other_account(self, user_id: &str) -> Self {
        let mut state = self.state();
        let last = state.accounts.others.keys().next_back();
        let next = last.map_or(state.accounts.current, |last| {
            state.accounts.current.max(*last)
        });
        let session = FakeSession {
            user_id: user_id.to_owned(),
            auth_kind: AuthKind::Password,
            session_id: CorrelationId::new(),
        };
        let kept = Kept {
            session: Some(session),
            ..Kept::default()
        };
        state.accounts.others.insert(next.saturating_add(1), kept);
        drop(state);
        self
    }

    /// The accounts signed in on the device: number, address, and whether it is in use.
    #[must_use]
    pub fn saved_accounts(&self) -> Vec<(u32, String, bool)> {
        let state = self.state();
        let others = state.accounts.others.iter();
        let mut saved: Vec<_> = others
            .filter_map(|(id, kept)| Some((*id, kept.session.as_ref()?.user_id.clone(), false)))
            .collect();
        if let Some(session) = &state.saved {
            saved.push((state.accounts.current, session.user_id.clone(), true));
        }
        drop(state);
        saved.sort_unstable();
        saved
    }

    /// Use the account `next`, or a new one for `None`. `false` when somebody is signed in or
    /// there is no such account.
    #[must_use]
    pub fn choose_account(&self, next: Option<u32>) -> bool {
        let saved = self.saved_accounts();
        let mut state = self.state();
        if state.session.is_some() {
            return false;
        }
        let there = |id: u32| saved.iter().any(|(saved, _, _)| *saved == id);
        let next = match next {
            Some(id) if there(id) => id,
            Some(_) => return false,
            None => (1..=u32::MAX)
                .find(|id| !there(*id) && *id != state.accounts.current)
                .unwrap_or(state.accounts.current),
        };
        if next != state.accounts.current {
            state.use_account(next);
        }
        drop(state);
        true
    }

    /// Stop using the signed-in account, which stays signed in on the device.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    pub fn set_account_aside(&self) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::signed_in(&state, Operation::SignOut)?;
        state.session = None;
        drop(state);
        Ok(())
    }
}
