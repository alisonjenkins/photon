//! The card that resets the account's identity (parity row A3): what is lost, then the
//! homeserver's password question or its web page.
//!
//! The card is the core's ([`photon_api::identity_reset::IdentityResetApi`]); this area mirrors
//! and draws it. The new recovery key shows on the encryption panel, as one from a set-up does.

use iced::Element;
use iced::Fit;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use iced::widget::text_input;
use photon_api::identity_reset::IdentityResetVm;
use photon_api::identity_reset::ResetAnswer;
use photon_api::identity_reset::ResetAsk;
use photon_api::session::Password;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::shell::Handoff;
use crate::shell::Message;

/// The button on the encryption panel that opens the card.
pub const OPEN: &str = "Lost your recovery key?";
/// [`OPEN`] for an account that has none.
pub const START_OVER: &str = "No other session? Start over…";
pub const RESET: &str = "Reset my identity";
pub const CONTINUE: &str = "Continue";
pub const CANCEL: &str = "Cancel";
pub const CLOSE: &str = "Close";

const ONLY_IF: &str =
    "Do this only if you have no recovery key and no other session to verify this one with.";
const LOSSES: [&str; 3] = [
    tr!("Older messages that this session cannot read now stay unreadable for good."),
    tr!("Everyone who verified you has to verify you again."),
    tr!("Your other sessions have to be verified again."),
];
const PASSWORD: &str = "Your server wants your password to allow this.";
const APPROVE: &str =
    "Approve the reset on your server's page in your browser. Photon goes on by itself.";
const PAGE_FAILED: &str = "Your browser did not open. The log has details.";
const WORKING: &str = "Resetting your identity…";

/// The password field, focused when the homeserver asks for it.
pub const PASSWORD_FIELD: &str = "identity_reset.password";

/// What resetting the identity reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityResetMsg {
    /// Open the card.
    Ask,
    /// Typed into the password field.
    Password(Handoff<Password>),
    /// The user said yes to what the card asks.
    Confirm,
    /// A step ended.
    Answered(Handoff<ResetAnswer>),
    /// Close the card, and give up if something waits.
    Cancel,
    /// What waited was given up.
    Cancelled,
}

/// The core's card as it was last published, and the password typed into it.
#[derive(Debug, Default)]
pub struct IdentityResetArea {
    card: Option<IdentityResetVm>,
    password: Option<Password>,
    page_failed: bool,
}

impl IdentityResetArea {
    /// Take the core's card: `None` while it is closed.
    pub fn show(&mut self, card: Option<&IdentityResetVm>) {
        self.card = card.cloned();
        if self.card.is_none() {
            self.password = None;
            self.page_failed = false;
        }
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// Whether the card asks for the password.
    #[must_use]
    pub fn asks_password(&self) -> bool {
        self.card
            .as_ref()
            .is_some_and(|card| card.ask == ResetAsk::Password)
    }

    pub fn set_password(&mut self, typed: Password) {
        self.password = Some(typed);
    }

    pub const fn take_password(&mut self) -> Option<Password> {
        self.password.take()
    }

    /// Whether the homeserver's page could not be opened.
    pub const fn set_page_failed(&mut self, failed: bool) {
        self.page_failed = failed;
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        let mut lines = column![text(tr!("Reset your identity?")).size(18)].spacing(12);
        match card.ask {
            ResetAsk::Sure => {
                lines = lines.push(text(tr(ONLY_IF)).boxed());
                for loss in LOSSES {
                    lines = lines.push(text(format!("• {loss}")).boxed());
                }
            }
            ResetAsk::Password => {
                let typed = self.password.as_ref().map_or("", Password::expose);
                let field = text_input(tr!("Password"), typed)
                    .id(PASSWORD_FIELD)
                    .secure(true)
                    .on_input(|typed| {
                        reset(IdentityResetMsg::Password(Handoff::new(Password::new(
                            typed,
                        ))))
                    })
                    .on_submit(reset(IdentityResetMsg::Confirm));
                lines = lines.push(text(tr(PASSWORD)).boxed()).push(field.boxed());
            }
            ResetAsk::Approve => {
                let words = if self.page_failed {
                    tr(PAGE_FAILED)
                } else {
                    tr(APPROVE)
                };
                lines = lines.push(text(words).boxed());
            }
            ResetAsk::Nothing => {}
        }
        if let Some(notice) = card.notice {
            lines = lines.push(text(notice.to_string()).boxed());
        }
        if card.busy && card.ask != ResetAsk::Approve {
            lines = lines.push(text(tr(WORKING)).boxed());
        }
        let mut buttons = row![].spacing(8);
        if card.can_cancel() {
            let label = if card.ask == ResetAsk::Nothing {
                tr(CLOSE)
            } else {
                tr(CANCEL)
            };
            buttons = buttons
                .push(focusable_button(text(label), reset(IdentityResetMsg::Cancel)).boxed());
        }
        let yes = match card.ask {
            ResetAsk::Sure => Some(tr(RESET)),
            ResetAsk::Password => Some(tr(CONTINUE)),
            ResetAsk::Approve | ResetAsk::Nothing => None,
        };
        if let Some(yes) = yes.filter(|_| !card.busy) {
            buttons =
                buttons.push(focusable_button(text(yes), reset(IdentityResetMsg::Confirm)).boxed());
        }
        lines = lines.push(buttons.boxed());
        Some(container(lines).padding(16).width(Fit.max(460)).boxed())
    }
}

/// The button that opens the card, which says `label`.
#[must_use]
pub fn opener(label: &'static str) -> Element<'static, Message> {
    focusable_button(text(label), reset(IdentityResetMsg::Ask)).boxed()
}

const fn reset(message: IdentityResetMsg) -> Message {
    Message::IdentityReset(message)
}
