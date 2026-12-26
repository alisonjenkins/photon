//! The browser's passphrase gate in front of restoring the saved session (spec 017, T048;
//! row 8).
//!
//! The core's `VaultVm` says what the prompt asks; the area keeps that copy and the two
//! passphrases being typed, as `Password`s, so they are wiped when sent or dropped. The shell
//! holds the gate's typestate token and the signed-out session it guards: only an open gate
//! reaches the restore. Where there is no gate (native builds), the first probe answers open
//! and the prompt never shows.

use iced::Element;
use iced::Widget as _;
use iced::widget::{Column, text};
use photon_api::session::Password;
use photon_api::vault::{PromptFields, VaultSlot, VaultVm};
use photon_text::tr;

use crate::entry_card::card;
use crate::entry_card::label;
use crate::entry_card::problem;
use crate::entry_card::title;
use crate::entry_card::wide;
use crate::field::Field;
use crate::field::text_input;
use crate::look;
use crate::shell::{Handoff, Message};

/// The passphrase's field, to type into as the prompt opens.
pub const PASSPHRASE_FIELD: &str = "vault-passphrase";

/// The field for the same passphrase again.
pub const REPEAT_FIELD: &str = "vault-passphrase-again";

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
    /// Go on to the field for the same passphrase again.
    Repeat,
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

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        let Some(vm) = &self.vm else {
            return Column::<Element<'_, Message>>::new().boxed();
        };
        let prompt = &vm.prompt;
        let mut lines = vec![title(prompt.title), text(prompt.body).boxed()];
        if !prompt.error.is_empty() {
            lines.push(problem(prompt.error.as_str()));
        }
        let twice = prompt.fields == PromptFields::PassphraseAndConfirm;
        if twice || prompt.fields == PromptFields::Passphrase {
            let submit = prompt.submit.map(|_| gate(GateMsg::Submit));
            // A password field in iced goes wrong on an Enter that does nothing.
            let first = if twice {
                Some(gate(GateMsg::Repeat))
            } else {
                submit.clone()
            };
            lines.push(label(tr!("Passphrase")));
            lines.push(
                typed(tr!("Passphrase"), &self.passphrase, GateField::Passphrase)
                    .id(PASSPHRASE_FIELD)
                    .on_submit_maybe(first)
                    .boxed(),
            );
            if twice {
                lines.push(label(tr!("Repeat the passphrase")));
                lines.push(
                    typed(
                        tr!("Repeat the passphrase"),
                        &self.confirm,
                        GateField::Confirm,
                    )
                    .id(REPEAT_FIELD)
                    .on_submit_maybe(submit)
                    .boxed(),
                );
            }
        }
        if let Some(words) = prompt.submit {
            lines.push(
                wide(words, gate(GateMsg::Submit))
                    .style(look::primary)
                    .boxed(),
            );
        }
        if prompt.offers_retry {
            lines.push(
                wide(tr!("Try again"), gate(GateMsg::Retry))
                    .style(look::secondary)
                    .boxed(),
            );
        }
        if prompt.offers_forget {
            lines.push(
                wide(tr!("Forget saved sign-in"), gate(GateMsg::Forget))
                    .style(look::ghost)
                    .boxed(),
            );
        }
        card(lines)
    }
}

/// A field for a passphrase, `name`d for a screen reader, holding what was `typed` so far.
fn typed<'a>(name: &'static str, typed: &'a Password, field: GateField) -> Field<'a, Message> {
    text_input("", typed.expose())
        .named(name)
        .secure(true)
        .on_input(move |value| gate(GateMsg::Typed(field, value)))
        .padding(8)
        .style(look::field)
}

const fn gate(message: GateMsg) -> Message {
    Message::Gate(message)
}
