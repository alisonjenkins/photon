//! The browser's passphrase gate in front of restoring the saved session (spec 017, T048;
//! row 8).
//!
//! The core's `VaultVm` says what the prompt asks; the area keeps that copy and the two
//! passphrases being typed, as `Password`s, so they are wiped when sent or dropped. The shell
//! holds the gate's typestate token and the signed-out session it guards: only an open gate
//! reaches the restore. Where there is no gate (native builds), the first probe answers open
//! and the prompt never shows.

use iced::Element;
use iced::widget::{Column, Row, column, text, text_input};
use photon_api::session::Password;
use photon_api::vault::{PromptFields, Stage, VaultSlot, VaultVm};

use crate::focusable_button::focusable_button;
use crate::shell::{Handoff, Message};

/// A text field of the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateField {
    Passphrase,
    Confirm,
}

/// What the passphrase prompt reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateMsg {
    /// Text typed into a field.
    Typed(GateField, String),
    /// Create or unlock with what was typed.
    Submit,
    /// Delete the saved sign-in and choose a new passphrase.
    Forget,
    /// Ask the store again after it could not be reached.
    Retry,
    /// A gate step ended, with the gate's new token.
    Stepped(Handoff<VaultSlot>),
}

/// The passphrase prompt as the iced GUI draws it.
#[derive(Debug)]
pub struct GateArea {
    vm: Option<VaultVm>,
    passphrase: Password,
    confirm: Password,
}

impl Default for GateArea {
    fn default() -> Self {
        Self {
            vm: None,
            passphrase: empty(),
            confirm: empty(),
        }
    }
}

fn empty() -> Password {
    Password::new(String::new())
}

impl GateArea {
    /// Show what the core says about the gate.
    pub fn show_vault(&mut self, vault: &VaultVm) {
        self.vm = Some(vault.clone());
    }

    /// Take what was typed into `field`.
    pub fn edit(&mut self, field: GateField, value: String) {
        match field {
            GateField::Passphrase => self.passphrase = Password::new(value),
            GateField::Confirm => self.confirm = Password::new(value),
        }
    }

    /// The passphrase and its repeat, for one submit. The fields are emptied.
    pub fn take(&mut self) -> (Password, Password) {
        (
            std::mem::replace(&mut self.passphrase, empty()),
            std::mem::replace(&mut self.confirm, empty()),
        )
    }

    /// Whether the prompt has anything to show: a question, a check, or a store that could
    /// not be reached. An open gate shows nothing.
    #[must_use]
    pub fn is_showing(&self) -> bool {
        self.vm
            .as_ref()
            .is_some_and(|vm| vm.stage != Stage::Open && !vm.prompt.title.is_empty())
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        let Some(vm) = &self.vm else {
            return Column::new().into();
        };
        let prompt = &vm.prompt;
        let mut card = column![text(prompt.title).size(20), text(prompt.body)]
            .spacing(8)
            .max_width(420);
        if !prompt.error.is_empty() {
            card = card.push(text(prompt.error.as_str()));
        }
        let submits = prompt.submit.is_some();
        if matches!(
            prompt.fields,
            PromptFields::Passphrase | PromptFields::PassphraseAndConfirm
        ) {
            let mut field = text_input("Passphrase", self.passphrase.expose())
                .secure(true)
                .on_input(|value| gate(GateMsg::Typed(GateField::Passphrase, value)));
            if submits && prompt.fields == PromptFields::Passphrase {
                field = field.on_submit(gate(GateMsg::Submit));
            }
            card = card.push(field);
        }
        if prompt.fields == PromptFields::PassphraseAndConfirm {
            let mut field = text_input("Repeat the passphrase", self.confirm.expose())
                .secure(true)
                .on_input(|value| gate(GateMsg::Typed(GateField::Confirm, value)));
            if submits {
                field = field.on_submit(gate(GateMsg::Submit));
            }
            card = card.push(field);
        }
        let mut buttons = Row::new().spacing(8);
        if let Some(label) = prompt.submit {
            buttons = buttons.push(focusable_button(text(label), gate(GateMsg::Submit)));
        }
        if prompt.offers_retry {
            buttons = buttons.push(focusable_button(text("Try again"), gate(GateMsg::Retry)));
        }
        if prompt.offers_forget {
            buttons = buttons.push(focusable_button(
                text("Forget saved sign-in"),
                gate(GateMsg::Forget),
            ));
        }
        card.push(buttons).into()
    }
}

const fn gate(message: GateMsg) -> Message {
    Message::Gate(message)
}
