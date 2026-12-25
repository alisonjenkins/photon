//! The list of the accounts signed in on this device, and the card that shows it.

use std::sync::Mutex;
use std::sync::PoisonError;

use photon_api::Observable;
use photon_api::accounts::AccountVm;
use photon_api::accounts::AccountsVm;
use photon_api::accounts::SwitchRefused;

use crate::places::SavedAccount;
use crate::request_ui_wake;

/// What the card is built from.
#[derive(Debug, Default)]
struct State {
    saved: Vec<SavedAccount>,
    can_add: bool,
    open: bool,
    refused: Option<SwitchRefused>,
    /// Streamer mode hides who the user is.
    hidden: bool,
}

/// The accounts on this device, as last read.
#[derive(Debug)]
pub struct AccountsShared {
    state: Mutex<State>,
    vm: Observable<AccountsVm>,
}

impl AccountsShared {
    pub fn new() -> Self {
        Self {
            state: Mutex::default(),
            vm: Observable::new(AccountsVm::default(), request_ui_wake),
        }
    }

    pub const fn vm(&self) -> &Observable<AccountsVm> {
        &self.vm
    }

    pub fn show(&self, saved: Vec<SavedAccount>, can_add: bool) {
        self.change(|state| {
            state.saved = saved;
            state.can_add = can_add;
        });
    }

    /// Open or close the card.
    pub fn set_open(&self, open: bool) {
        self.change(|state| {
            state.open = open;
            state.refused = None;
        });
    }

    pub fn refuse(&self, why: SwitchRefused) {
        self.change(|state| state.refused = Some(why));
    }

    pub fn hide(&self, hidden: bool) {
        self.change(|state| state.hidden = hidden);
    }

    // The lock is held while the list is published, so two changes racing cannot leave the
    // older one on screen.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut state);
        let accounts = state.saved.iter().zip(1_u32..);
        let vm = AccountsVm {
            accounts: accounts
                .map(|(saved, number)| AccountVm {
                    id: saved.id,
                    name: if state.hidden {
                        format!("Account {number}")
                    } else {
                        saved.user_id.clone()
                    },
                    in_use: saved.in_use,
                })
                .collect(),
            can_add: state.can_add,
            open: state.open,
            refused: state.refused,
        };
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
        drop(state);
    }
}
