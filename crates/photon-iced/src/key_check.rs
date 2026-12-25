//! Checking that the user still has their recovery key (parity row A3): a small form on the
//! encryption panel, and the line at the top of the window that asks for it now and then.
//!
//! What is typed is a `RecoveryKey`, so it is wiped when dropped.

use iced::Alignment;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Space;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use iced::widget::text_input;
use photon_api::encryption::RecoveryKey;
use photon_api::key_check::KeyCheckVm;
use photon_api::key_check::PutOff;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Handoff;
use crate::shell::Message;

pub const ASK: &str = "Check recovery key…";
pub const CHECK: &str = "Check it";
pub const NOT_NOW: &str = "Not now";
/// On the line at the top of the window.
pub const FIND: &str = "Check my key";
pub const LATER: &str = "Later";
pub const NEVER: &str = "Don't ask again";
pub const QUESTION: &str = "Do you still have your recovery key? Without it, losing your devices means losing your encrypted messages.";

const CHECK_LINE: &str = "Enter your recovery key or passphrase from where you keep it, to be sure it is the right one. Nothing changes.";

/// The field for the key, which is focused when the form opens.
pub const KEY_FIELD: &str = "key_check.key";

/// What the form and the line react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyCheckMsg {
    /// Open the form, and the panel it is on.
    Ask,
    Typed(Handoff<RecoveryKey>),
    Check,
    Ended,
    /// Close the form.
    Cancel,
    PutOff(PutOff),
}

/// The form and the line as the iced GUI draws them.
#[derive(Debug)]
pub struct KeyCheckArea {
    vm: KeyCheckVm,
    open: bool,
    typed: RecoveryKey,
}

impl Default for KeyCheckArea {
    fn default() -> Self {
        Self {
            vm: KeyCheckVm::default(),
            open: false,
            typed: empty(),
        }
    }
}

fn empty() -> RecoveryKey {
    RecoveryKey::new(String::new())
}

impl KeyCheckArea {
    pub const fn show(&mut self, vm: KeyCheckVm) {
        self.vm = vm;
    }

    #[must_use]
    pub const fn asks(&self) -> bool {
        self.open
    }

    pub fn ask(&mut self) {
        self.open = true;
        self.typed = empty();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.typed = empty();
    }

    pub fn set_typed(&mut self, typed: RecoveryKey) {
        self.typed = typed;
    }

    /// What was typed. It stays in the field, so a slip can be corrected.
    #[must_use]
    pub fn typed(&self) -> RecoveryKey {
        RecoveryKey::new(self.typed.expose().to_owned())
    }

    /// The button that opens the form, or the open form.
    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        let mut part = Column::new().spacing(6);
        if self.open {
            part = part.push(text(tr(CHECK_LINE)).boxed()).push(
                text_input(tr!("Recovery key or passphrase"), self.typed.expose())
                    .id(KEY_FIELD)
                    .secure(true)
                    .on_input(|typed| {
                        let typed = Handoff::new(RecoveryKey::new(typed));
                        Message::KeyCheck(KeyCheckMsg::Typed(typed))
                    })
                    .on_submit(Message::KeyCheck(KeyCheckMsg::Check))
                    .boxed(),
            );
        }
        if self.vm.busy {
            return part.push(text(tr!("Checking the key…")).boxed()).boxed();
        }
        if let Some(result) = self.vm.result {
            part = part.push(text(result.to_string()).boxed());
        }
        let button =
            |label, message| focusable_button(text(label), Message::KeyCheck(message)).boxed();
        part.push(if self.open {
            row![
                button(tr(NOT_NOW), KeyCheckMsg::Cancel),
                button(tr(CHECK), KeyCheckMsg::Check),
            ]
            .spacing(8)
            .boxed()
        } else {
            button(tr(ASK), KeyCheckMsg::Ask)
        })
        .boxed()
    }

    /// The line at the top of the window, or nothing when it is not time to ask.
    #[must_use]
    pub fn line(&self) -> Element<'_, Message> {
        if !self.vm.due || self.open {
            // Holds the line's place, so what is under it keeps its focus when one comes.
            return Space::new().boxed();
        }
        let button = |label, message| {
            focusable_button(
                text(label).size(look::size::SMALL),
                Message::KeyCheck(message),
            )
            .padding([4, 10])
            .style(look::secondary)
        };
        container(
            row![
                text(tr(QUESTION))
                    .size(look::size::SMALL)
                    .style(look::main_text)
                    .width(Fill),
                button(tr(FIND), KeyCheckMsg::Ask),
                button(tr(LATER), KeyCheckMsg::PutOff(PutOff::Later)),
                button(tr(NEVER), KeyCheckMsg::PutOff(PutOff::Forever)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(|theme| container::Style {
            background: Some(iced::Background::Color(iced::Color {
                a: 0.22,
                ..look::accent(theme)
            })),
            border: iced::Border::default().rounded(look::radius::CONTROL),
            ..container::Style::default()
        })
        .boxed()
    }
}
