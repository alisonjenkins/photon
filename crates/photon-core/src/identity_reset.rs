//! The card that resets the account's identity, served through `IdentityResetApi`.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::Observable;
use photon_api::identity_reset::{IdentityResetVm, ResetAsk, ResetNotice};
use photon_client::identity_reset::ResetStep;

use crate::client_port::ClientPortError;
use crate::links::{LinkTarget, classify};
use crate::request_ui_wake;

/// The open card.
#[derive(Debug)]
pub struct IdentityResetShared {
    vm: Observable<Option<IdentityResetVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Bumped by each open and close, so what a closed card asked for is dropped.
    opened: u64,
    card: Option<IdentityResetVm>,
}

/// Which opening of the card a step belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened(u64);

/// What the core does after a step.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// The card says how it stands.
    Shown,
    Approve(Arc<str>),
    /// The identity is new: make a new recovery key.
    RenewRecovery,
}

impl IdentityResetShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<IdentityResetVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, state: MutexGuard<'_, State>) {
        let shown = state.card.clone();
        drop(state);
        self.vm.publish(shown);
    }

    /// Open the card, unless it is open.
    pub fn open(&self) {
        let mut state = self.state();
        if state.card.is_none() {
            state.opened = state.opened.wrapping_add(1);
            state.card = Some(IdentityResetVm::default());
            self.publish(state);
        }
    }

    /// Close the card, whatever it is doing.
    pub fn close(&self) {
        let mut state = self.state();
        if state.card.take().is_some() {
            state.opened = state.opened.wrapping_add(1);
            self.publish(state);
        }
    }

    /// Close the card if the user still can. Says whether a reset may be under way to give up.
    pub fn cancel(&self) -> bool {
        let mut state = self.state();
        let Some(card) = state.card.as_ref().filter(|card| card.can_cancel()) else {
            return false;
        };
        let started = matches!(card.ask, ResetAsk::Password | ResetAsk::Approve);
        state.opened = state.opened.wrapping_add(1);
        state.card = None;
        self.publish(state);
        started
    }

    /// The user said yes: what to. `None` when there is nothing to say yes to.
    pub fn confirm(&self, has_password: bool) -> Option<(Opened, ResetAsk)> {
        let mut state = self.state();
        let opened = Opened(state.opened);
        let card = state.card.as_mut().filter(|card| !card.busy)?;
        let ask = card.ask;
        if ask == ResetAsk::Nothing || (ask == ResetAsk::Password && !has_password) {
            return None;
        }
        card.busy = true;
        card.notice = None;
        let shown = state.card.clone();
        drop(state);
        self.vm.publish(shown);
        Some((opened, ask))
    }

    /// The step the user said yes to ended.
    pub fn stepped(&self, opened: Opened, step: Result<ResetStep, ClientPortError>) -> Next {
        if matches!(step, Ok(ResetStep::Done)) {
            // Even when the card was closed meanwhile: the old recovery key is of no use now.
            return Next::RenewRecovery;
        }
        let mut next = Next::Shown;
        let (ask, notice) = match step {
            Ok(ResetStep::Done | ResetStep::NeedsPassword) => (ResetAsk::Password, None),
            Ok(ResetStep::WrongPassword) => (ResetAsk::Password, Some(ResetNotice::WrongPassword)),
            Ok(ResetStep::OnWebsite(url)) if is_web_page(&url) => {
                next = Next::Approve(Arc::from(url));
                (ResetAsk::Approve, None)
            }
            Ok(ResetStep::OnWebsite(_)) => {
                tracing::warn!("the homeserver's approval page is not a web address");
                (ResetAsk::Sure, Some(ResetNotice::NotOffered))
            }
            Ok(ResetStep::NotApproved) => (ResetAsk::Sure, Some(ResetNotice::NotApproved)),
            Ok(ResetStep::NotOffered) => (ResetAsk::Sure, Some(ResetNotice::NotOffered)),
            Err(error) => {
                tracing::warn!(%error, "identity not reset");
                (ResetAsk::Sure, Some(ResetNotice::Failed))
            }
        };
        let open = self.show(
            opened,
            IdentityResetVm {
                ask,
                busy: false,
                notice,
            },
        );
        if open { next } else { Next::Shown }
    }

    /// The identity is new, but recovery could not be set up again.
    pub fn no_new_key(&self, opened: Opened) {
        self.show(
            opened,
            IdentityResetVm {
                ask: ResetAsk::Nothing,
                busy: false,
                notice: Some(ResetNotice::NoNewKey),
            },
        );
    }

    /// Show `card` if the card is still open; says whether it is.
    fn show(&self, opened: Opened, card: IdentityResetVm) -> bool {
        let mut state = self.state();
        if state.opened != opened.0 || state.card.is_none() {
            return false;
        }
        state.card = Some(card);
        self.publish(state);
        true
    }
}

/// Whether the browser can open `url`. The homeserver chose it, so it is checked here.
fn is_web_page(url: &str) -> bool {
    let web = url.starts_with("https://") || url.starts_with("http://");
    web && matches!(classify(url), Some(LinkTarget::Web(_)))
}
