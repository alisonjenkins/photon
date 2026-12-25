//! The lock on the window (backlog B123): what covers every window while Photon is locked, and
//! the card that sets, replaces or removes the PIN.
//!
//! The lock is the core's ([`photon_api::app_lock::AppLockApi`]). The area keeps that copy and
//! what is being typed, which is wiped when it is handed over or dropped.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Space;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use iced::widget::text_input;
use photon_api::app_lock::AppLockVm;
use photon_api::app_lock::PinChange;
use photon_api::app_lock::PinEntry;
use photon_api::session::Password;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Handoff;
use crate::shell::Message;

pub const TITLE: &str = "Photon is locked";
pub const UNLOCK: &str = "Unlock";
pub const FORGOT: &str = "Forgot your PIN? Sign out…";

const WIDTH: f32 = 380.0;

/// What a PIN is typed into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinField {
    /// On the lock itself.
    Unlock,
    /// The PIN in use, on the card.
    Current,
    New,
    Repeat,
}

impl PinField {
    /// The field's id, to put the focus in it.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Unlock => "lock.pin",
            Self::Current => "pin.current",
            Self::New => "pin.new",
            Self::Repeat => "pin.repeat",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Unlock => "PIN",
            Self::Current => tr!("Current PIN"),
            Self::New => tr!("New PIN"),
            Self::Repeat => tr!("New PIN again"),
        }
    }
}

/// What the lock and its card react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppLockMsg {
    /// Lock now.
    Lock,
    Typed(PinField, Handoff<Password>),
    Unlock,
    /// Open the card.
    Ask(PinChange),
    /// Do what the card says.
    Save,
    Close,
    /// A check or change ended; the core has published how.
    Ended,
    /// Ask to sign out from the locked window.
    Forgot,
}

/// The lock as the iced GUI draws it.
#[derive(Debug)]
pub struct AppLockArea {
    vm: Arc<AppLockVm>,
    /// The locked window's field.
    pin: Password,
    current: Password,
    new: Password,
    repeat: Password,
    wants_focus: Option<PinField>,
}

impl Default for AppLockArea {
    fn default() -> Self {
        Self {
            vm: Arc::default(),
            pin: empty(),
            current: empty(),
            new: empty(),
            repeat: empty(),
            wants_focus: None,
        }
    }
}

fn empty() -> Password {
    Password::new(String::new())
}

const fn send(message: AppLockMsg) -> Message {
    Message::AppLock(message)
}

impl AppLockArea {
    /// Take the core's lock.
    pub fn show(&mut self, vm: Arc<AppLockVm>) {
        let before = std::mem::replace(&mut self.vm, vm);
        if self.vm.locked && (!before.locked || (before.busy && !self.vm.busy)) {
            self.wants_focus = Some(PinField::Unlock);
        }
        if !self.vm.locked {
            self.pin = empty();
        }
        let change = self.vm.card.map(|card| card.change);
        if change != before.card.map(|card| card.change) {
            self.clear_card();
            self.wants_focus = change.map(first_field);
        }
    }

    fn clear_card(&mut self) {
        self.current = empty();
        self.new = empty();
        self.repeat = empty();
    }

    /// The field that wants the focus, once each time one does. The one that unlocks waits until
    /// the lock is `covering` the window: at a start that is only once the account is back.
    pub const fn take_focus(&mut self, covering: bool) -> Option<PinField> {
        if matches!(self.wants_focus, Some(PinField::Unlock)) && !covering {
            return None;
        }
        self.wants_focus.take()
    }

    #[must_use]
    pub fn is_locked(&self) -> bool {
        self.vm.locked
    }

    /// Whether the card that changes the PIN is open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.vm.card.is_some()
    }

    pub fn set(&mut self, field: PinField, typed: Password) {
        *match field {
            PinField::Unlock => &mut self.pin,
            PinField::Current => &mut self.current,
            PinField::New => &mut self.new,
            PinField::Repeat => &mut self.repeat,
        } = typed;
    }

    /// The PIN typed on the locked window, which is empty from then on.
    pub fn take_pin(&mut self) -> Password {
        std::mem::replace(&mut self.pin, empty())
    }

    /// What the card holds. The fields keep it, so that a slip can be corrected.
    #[must_use]
    pub fn entry(&self) -> PinEntry {
        let copy = |typed: &Password| Password::new(typed.expose().to_owned());
        PinEntry {
            current: copy(&self.current),
            new: copy(&self.new),
            repeat: copy(&self.repeat),
        }
    }

    /// What covers a window while Photon is locked: the sign-out card, if it is open, or the
    /// field for the PIN. `called` when a call rings.
    #[must_use]
    pub fn cover<'a>(
        &'a self,
        sign_out: Option<Element<'a, Message>>,
        called: bool,
    ) -> Element<'a, Message> {
        let inside = sign_out.unwrap_or_else(|| self.ask(called));
        container(inside).center(Fill).boxed()
    }

    fn ask(&self, called: bool) -> Element<'_, Message> {
        let problem = self.vm.problem.map(|problem| warning(problem.to_string()));
        let answer: Element<'_, Message> = if self.vm.busy {
            quiet(tr!("Checking…"))
        } else {
            row![
                self.field(PinField::Unlock, AppLockMsg::Unlock),
                main_button(tr(UNLOCK), AppLockMsg::Unlock),
            ]
            .spacing(8)
            .align_y(Center)
            .boxed()
        };
        let mut lines = Column::<Element<'_, Message>>::new()
            .spacing(12)
            .push(title(tr(TITLE)));
        if called {
            lines = lines.push(say(tr!("Someone is calling. Unlock Photon to answer.")));
        }
        lines = lines.push(answer).extend(problem);
        container(lines.push(button(tr(FORGOT), AppLockMsg::Forgot)))
            .padding(16)
            .width(Fit.max(WIDTH))
            .boxed()
    }

    /// The card that changes the PIN, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let card = self.vm.card?;
        let (heading, about, action) = match card.change {
            PinChange::Set => (
                tr!("Set a PIN"),
                tr!("Photon asks for it when it starts and after it locks. If you forget it, you can \
                 only sign out and sign in again."),
                tr!("Set PIN"),
            ),
            PinChange::Replace => (
                tr!("Change your PIN"),
                tr!("The old one stops working."),
                tr!("Change PIN"),
            ),
            PinChange::TurnOff => (
                tr!("Turn the PIN off"),
                tr!("Anyone at this computer can then open Photon."),
                tr!("Turn off"),
            ),
        };
        let mut lines = Column::<Element<'_, Message>>::new()
            .spacing(12)
            .push(title(heading))
            .push(quiet(about));
        let fields = card
            .change
            .needs_current()
            .then_some(PinField::Current)
            .into_iter()
            .chain(
                card.change
                    .needs_new()
                    .then_some([PinField::New, PinField::Repeat])
                    .into_iter()
                    .flatten(),
            );
        for field in fields {
            lines = lines.push(self.field(field, AppLockMsg::Save));
        }
        lines = lines.extend(card.problem.map(|problem| warning(problem.to_string())));
        let end = if self.vm.busy {
            quiet(tr!("One moment…"))
        } else {
            row![
                Space::new().width(Fill),
                button(tr!("Cancel"), AppLockMsg::Close),
                main_button(action, AppLockMsg::Save),
            ]
            .spacing(8)
            .align_y(Center)
            .boxed()
        };
        Some(
            container(lines.push(end))
                .padding(16)
                .width(Fit.max(WIDTH))
                .boxed(),
        )
    }

    fn field(&self, field: PinField, submit: AppLockMsg) -> Element<'_, Message> {
        let typed = match field {
            PinField::Unlock => &self.pin,
            PinField::Current => &self.current,
            PinField::New => &self.new,
            PinField::Repeat => &self.repeat,
        };
        text_input(field.label(), typed.expose())
            .id(field.id())
            .secure(true)
            .on_input(move |typed| {
                send(AppLockMsg::Typed(field, Handoff::new(Password::new(typed))))
            })
            .on_submit(send(submit))
            .style(look::field)
            .boxed()
    }
}

const fn first_field(change: PinChange) -> PinField {
    if change.needs_current() {
        PinField::Current
    } else {
        PinField::New
    }
}

fn title(line: &'static str) -> Element<'static, Message> {
    text(line).size(look::size::TITLE).style(look::main_text).boxed()
}

fn say(line: &'static str) -> Element<'static, Message> {
    text(line).size(look::size::BODY).style(look::main_text).boxed()
}

fn quiet(line: &'static str) -> Element<'static, Message> {
    text(line)
        .size(look::size::SMALL)
        .style(look::faint_text)
        .boxed()
}

fn warning(line: String) -> Element<'static, Message> {
    text(line)
        .size(look::size::BODY)
        .style(look::alarm_text)
        .boxed()
}

fn button(label: &'static str, message: AppLockMsg) -> Element<'static, Message> {
    focusable_button(text(label).size(look::size::SMALL), send(message))
        .padding([6, 10])
        .style(look::secondary)
        .boxed()
}

fn main_button(label: &'static str, message: AppLockMsg) -> Element<'static, Message> {
    focusable_button(text(label).size(look::size::BODY), send(message))
        .padding([6, 14])
        .style(look::primary)
        .boxed()
}
