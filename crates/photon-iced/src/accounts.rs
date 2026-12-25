//! The accounts signed in on this device: the card that lists them, opened from Settings ›
//! Account, and the way back to one of them below the sign-in form (backlog row B125).
//!
//! Which there are is the core's ([`photon_api::accounts::AccountsApi`]); this area mirrors it.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::RoomId;
use photon_api::accounts::AccountChoice;
use photon_api::accounts::AccountId;
use photon_api::accounts::AccountsVm;
use photon_api::session::Session;
use photon_api::session::SignedOut;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Handoff;
use crate::shell::Message;

/// What the accounts react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountsMsg {
    /// Open the card.
    Open,
    Close,
    /// Use an account that is signed in on this device.
    Use(AccountId),
    /// Sign in to one more.
    Add,
    /// The drafts are kept: leave the account in use for this one.
    Leave(AccountChoice),
    /// The account that was in use is set aside.
    Left(Handoff<Session<SignedOut>>),
}

/// The button that signs in to one more account.
pub const ADD: &str = "Add an account";
const TITLE: &str = "Your accounts";
/// What the card says of an account that something came in for.
pub const HAS_NEWS: &str = "New messages";
const QUIET: &str = "The others tell you about new messages and calls, unless you turn that \
                     off in Settings › Notifications. Only the account in use keeps ringing, \
                     and only its messages to send later are sent.";

/// The accounts as the core last published them.
#[derive(Debug, Default)]
pub struct AccountsArea {
    vm: AccountsVm,
    /// The room of a clicked notice, to open once its account is in use.
    going_to: Option<RoomId>,
}

impl AccountsArea {
    pub fn show(&mut self, vm: &AccountsVm) {
        self.vm.clone_from(vm);
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.vm.open
    }

    /// Whether `account` is the one in use.
    #[must_use]
    pub fn uses(&self, account: AccountId) -> bool {
        let mut accounts = self.vm.accounts.iter();
        accounts.any(|shown| shown.id == account && shown.in_use)
    }

    /// Open `room` once the next account is in use, or none.
    pub fn go_to(&mut self, room: Option<RoomId>) {
        self.going_to = room;
    }

    /// The room to open now that another account is in use.
    pub const fn take_room(&mut self) -> Option<RoomId> {
        self.going_to.take()
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        if !self.vm.open {
            return None;
        }
        let accounts = self.vm.accounts.iter().map(|account| {
            let end = if account.in_use {
                text(tr!("In use")).size(12).style(look::quiet_text).boxed()
            } else {
                let use_it = Message::Accounts(AccountsMsg::Use(account.id));
                focusable_button(text(tr!("Use {name}", name = account.name)).size(12), use_it).boxed()
            };
            let mut line = row![text(&account.name).width(Fill)];
            if account.has_news {
                line = line.push(text(tr(HAS_NEWS)).size(12).boxed());
            }
            line.push(end)
                .spacing(8)
                .align_y(Center)
                .boxed()
        });
        let mut lines = column![
            text(tr(TITLE)).size(18),
            scrollable(column(accounts).spacing(6)),
            text(tr(QUIET)).size(12).style(look::quiet_text),
        ]
        .spacing(12)
        .width(460);
        if let Some(why) = self.vm.refused {
            lines = lines.push(text(why.to_string()).style(look::alarm_text).boxed());
        }
        let close = focusable_button(tr!("Close"), Message::Accounts(AccountsMsg::Close));
        let mut buttons = row![close.style(look::secondary)].spacing(8);
        if self.vm.can_add {
            let add = focusable_button(tr(ADD), Message::Accounts(AccountsMsg::Add));
            buttons = buttons.push(add.style(look::secondary).boxed());
        }
        Some(lines.push(buttons.boxed()).boxed())
    }

    /// Below the sign-in form: the accounts one can go on with instead of signing in.
    #[must_use]
    pub fn instead(&self) -> Option<Element<'_, Message>> {
        let mut others = self.vm.others().peekable();
        others.peek()?;
        let buttons = others.map(|account| {
            let use_it = Message::Accounts(AccountsMsg::Use(account.id));
            focusable_button(text(tr!("Use {name}", name = account.name)), use_it)
                .style(look::secondary)
                .boxed()
        });
        let title = text(tr!("Or go on with an account you are signed in to"));
        Some(
            column![
                title.size(12).style(look::quiet_text),
                column(buttons).spacing(6)
            ]
            .spacing(6)
            .boxed(),
        )
    }
}
