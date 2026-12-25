//! The card that signs this window in with a phone (parity row A6), in place of the sign-in
//! form.
//!
//! The steps are the core's ([`photon_api::phone_sign_in::PhoneSignInApi`]). The area keeps
//! that copy, the code as a picture, and the digits being typed.

use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::container;
use iced::widget::image::Handle;
use iced::widget::text;
use photon_api::phone_sign_in::PhoneSignInVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::link_device::CODE_SIZE;
use crate::link_device::code_picture;
use crate::link_device::digits_line;
use crate::link_device::quiet;
use crate::link_device::say;
use crate::look;
use crate::media::handle_of;
use crate::shell::Message;

/// The field for the digits, which takes focus when they are asked for.
pub const DIGITS_FIELD: &str = "phone-digits";

const WIDTH: f32 = 440.0;

/// What the card reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneSignInMsg {
    /// Show a code for a phone to scan.
    Start,
    /// Something was typed into the field for the digits.
    Digits(String),
    SendDigits,
}

/// The card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct PhoneSignInArea {
    step: Option<PhoneSignInVm>,
    /// The code on show. Made once: iced uploads each new handle again.
    code: Option<Handle>,
    digits: String,
    /// The digits were just asked for, so their field wants the focus.
    wants_focus: bool,
}

const fn send(message: PhoneSignInMsg) -> Message {
    Message::PhoneSignIn(message)
}

impl PhoneSignInArea {
    /// Take where the core's sign-in stands: `None` while there is none.
    pub fn show(&mut self, step: Option<&PhoneSignInVm>) {
        let asked = self.step == Some(PhoneSignInVm::Digits);
        self.code = match step {
            Some(PhoneSignInVm::Scan(code)) => Some(handle_of(code)),
            _ => None,
        };
        self.step = step.cloned();
        let asks = self.step == Some(PhoneSignInVm::Digits);
        if !asks {
            self.digits.clear();
        }
        self.wants_focus = asks && (self.wants_focus || !asked);
    }

    /// Whether the field for the digits wants the focus, once each time they are asked for.
    pub const fn take_focus(&mut self) -> bool {
        std::mem::replace(&mut self.wants_focus, false)
    }

    /// The field for the digits was typed into.
    pub fn set_digits(&mut self, typed: String) {
        self.digits = typed;
    }

    /// The digits as typed.
    #[must_use]
    pub fn digits(&self) -> &str {
        &self.digits
    }

    /// The card, or `None` while no phone signs this window in.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let step = self.step.as_ref()?;
        let card = Column::<Element<'_, Message>>::new()
            .spacing(12)
            .width(Fit.max(WIDTH))
            .push(
                text(tr!("Sign in with your phone"))
                    .size(look::size::TITLE)
                    .style(look::quiet_text)
                    .boxed(),
            );
        let card = match step {
            PhoneSignInVm::Starting => card.push(quiet(tr!("Asking your server for a code…"))),
            PhoneSignInVm::Scan(_) => card
                .push(say(
                    tr!("On a phone where you are signed in, open the app's settings, choose to link a new device, and scan this code."),
                ))
                .extend(self.code.as_ref().map(|code| code_picture(code, CODE_SIZE))),
            PhoneSignInVm::Digits => card
                .push(say(tr!("Type the two digits your phone shows.")))
                .push(digits_line(
                    DIGITS_FIELD,
                    &self.digits,
                    |typed| send(PhoneSignInMsg::Digits(typed)),
                    &send(PhoneSignInMsg::SendDigits),
                ))
                .push(quiet(tr!("No digits there? Cancel: something else scanned the code."))),
            PhoneSignInVm::Checking => card.push(quiet(tr!("Checking the digits…"))),
            PhoneSignInVm::Allow { code } => card
                .push(say(tr!("Now allow this sign-in on your phone.")))
                .push(quiet(tr!("If the page there shows a code, it must be this one:")))
                .push(
                    text(code.to_string())
                        .size(look::size::TITLE)
                        .style(look::main_text)
                        .boxed(),
                ),
            PhoneSignInVm::TakingKeys => {
                card.push(quiet(tr!("Signed in. Your phone is sending your keys…")))
            }
        };
        // Once signed in there is nothing left to stop.
        let cancel = (*step != PhoneSignInVm::TakingKeys).then(|| {
            focusable_button(tr!("Cancel"), Message::CancelSso)
                .style(look::secondary)
                .boxed()
        });
        Some(
            container(
                container(card.extend(cancel))
                    .padding(24)
                    .style(look::raised),
            )
            .center_x(Fill)
            .padding([24, 0])
            .boxed(),
        )
    }
}
