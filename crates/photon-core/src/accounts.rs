//! The list of the accounts signed in on this device, and the card that shows it.

use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::accounts::AccountId;
use photon_api::accounts::AccountVm;
use photon_api::accounts::AccountsVm;
use photon_api::accounts::SwitchRefused;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::NotificationVm;
use photon_client::NewsKind;
use photon_text::tr;

use crate::notifications::CALLED;
use crate::notifications::INVITED;
use crate::notifications::MENTIONED;
use crate::notifications::ONE_MESSAGE;
use crate::places::OtherNews;
use crate::places::SavedAccount;
use crate::request_ui_wake;

/// A room of an account that is not in use tells of its messages at most this often: nothing
/// here says whether they were read on another device.
const ROOM_QUIET_MS: u64 = 5 * 60 * 1_000;
/// What was sent longer ago than this came in with the first sync, and is not told one by one.
const OLD_MS: u64 = 2 * 60 * 1_000;

/// What the card is built from.
#[derive(Debug, Default)]
struct State {
    saved: Vec<SavedAccount>,
    can_add: bool,
    open: bool,
    refused: Option<SwitchRefused>,
    /// Streamer mode hides who the user is.
    hidden: bool,
    /// The accounts something came in for since they were last in use.
    news: BTreeSet<AccountId>,
    /// When a room of an account last told of a message, in milliseconds since the Unix epoch.
    told: HashMap<(AccountId, String), u64>,
    /// Whether the other accounts were last asked to sync or to stop; `None` when neither since
    /// this one came into use.
    following: Option<bool>,
}

impl State {
    /// What to call `account`, the one numbered `number` from 1.
    fn name(&self, account: &SavedAccount, number: u32) -> String {
        if self.hidden {
            tr!("Account {number}", number = number)
        } else {
            account.user_id.clone()
        }
    }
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
            // One in use is read as it comes; one that signed out has nothing to read.
            let waits = |id| saved.iter().any(|saved| saved.id == id && !saved.in_use);
            state.news.retain(|id| waits(*id));
            state.told.retain(|(id, _), _| waits(*id));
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

    /// Whether the other accounts have to start syncing (`Some(true)`) or stop (`Some(false)`),
    /// when they should as `wanted` says; `None` when they do as they should.
    pub fn follow(&self, wanted: bool) -> Option<bool> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let others = state.saved.iter().any(|saved| !saved.in_use);
        if !others || state.following == Some(wanted) {
            return None;
        }
        state.following = Some(wanted);
        drop(state);
        Some(wanted)
    }

    /// Another account comes into use: the one that was in use joins the others.
    pub fn changed_hands(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.following = None;
    }

    /// Mark that something came in for an account that is not in use, and return the notice
    /// about it; `None` when it is old, or its room told of a message a moment before `now_ms`.
    pub fn heard(&self, heard: OtherNews, now_ms: u64) -> Option<NotificationVm> {
        let OtherNews { account, news } = heard;
        let mut notice = None;
        self.change(|state| {
            let mut accounts = state.saved.iter().zip(1_u32..);
            let Some(name) = accounts
                .find(|(saved, _)| saved.id == account && !saved.in_use)
                .map(|(saved, number)| state.name(saved, number))
            else {
                return;
            };
            state.news.insert(account);
            if news.age_ms.is_some_and(|age| age > OLD_MS) {
                return;
            }
            let (kind, body) = match news.kind {
                NewsKind::Mention => (NotificationKind::Mention, tr(MENTIONED)),
                NewsKind::Invite => (NotificationKind::Invite, tr(INVITED)),
                NewsKind::Message => (NotificationKind::Messages(1), tr(ONE_MESSAGE)),
                NewsKind::Call { .. } => (NotificationKind::Call, tr(CALLED)),
            };
            let room = (account, news.room_id.clone());
            let told = state.told.get(&room).copied();
            if news.kind == NewsKind::Message
                && told.is_some_and(|told| now_ms.saturating_sub(told) < ROOM_QUIET_MS)
            {
                return;
            }
            state.told.insert(room, now_ms);
            notice = Some(NotificationVm {
                room: RoomId::new(news.room_id.as_str()),
                // The names are in the title: some desktops read the body as markup.
                title: format!("{} ({name})", news.room_name),
                body: body.to_owned(),
                kind,
            });
        });
        notice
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
                    name: state.name(saved, number),
                    in_use: saved.in_use,
                    has_news: state.news.contains(&saved.id),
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
