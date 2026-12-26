//! The card that signs another device in with a QR code (parity row A6).
//!
//! The steps are the core's ([`photon_api::link_device::LinkDeviceApi`]). The area keeps that
//! copy, the code as a picture, and the digits being typed.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Space;
use iced::widget::container;
use iced::widget::image;
use iced::widget::image::FilterMethod;
use iced::widget::image::Handle;
use iced::widget::row;
use iced::widget::text;
use photon_api::link_device::LinkDeviceVm;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::handle_of;
use crate::shell::LINK_NOT_OPENED;
use crate::shell::Message;

/// The field for the digits, which takes focus when they are asked for.
pub const DIGITS_FIELD: &str = "link-digits";

const WIDTH: f32 = 440.0;
/// How large the code is drawn: enough for a phone held a little away.
pub(crate) const CODE_SIZE: f32 = 280.0;
const DIGITS_WIDTH: f32 = 120.0;

/// What the card reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkMsg {
    /// Open the card, or show a new code.
    Start,
    /// Something was typed into the field for the digits.
    Digits(String),
    SendDigits,
    /// Open the web page that allows the new device.
    Allow,
    /// The linking ended; the core has published how.
    Ended,
    Close,
}

/// The card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct LinkDeviceArea {
    card: Option<LinkDeviceVm>,
    /// The code on show. Made once: iced uploads each new handle again.
    code: Option<Handle>,
    digits: String,
    /// The digits were just asked for, so their field wants the focus.
    wants_focus: bool,
    /// The web page would not open.
    page_failed: bool,
}

const fn send(message: LinkMsg) -> Message {
    Message::LinkDevice(message)
}

impl LinkDeviceArea {
    /// Take the core's card: `None` while it is closed.
    pub fn show(&mut self, card: Option<&LinkDeviceVm>) {
        let asked = self.card == Some(LinkDeviceVm::Digits);
        self.code = match card {
            Some(LinkDeviceVm::Scan(code)) => Some(handle_of(code)),
            _ => None,
        };
        self.card = card.cloned();
        let asks = self.card == Some(LinkDeviceVm::Digits);
        if !asks {
            self.digits.clear();
        }
        if self.card != Some(LinkDeviceVm::Allowing) {
            self.page_failed = false;
        }
        self.wants_focus = asks && (self.wants_focus || !asked);
    }

    /// Whether the field for the digits wants the focus, once each time they are asked for.
    pub const fn take_focus(&mut self) -> bool {
        std::mem::replace(&mut self.wants_focus, false)
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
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

    /// Whether the web page that allows the new device would not open.
    pub const fn set_page_failed(&mut self, failed: bool) {
        self.page_failed = failed;
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let state = self.card.as_ref()?;
        let close = match state {
            LinkDeviceVm::Done => tr!("Done"),
            LinkDeviceVm::Failed(_) => tr!("Close"),
            _ => tr!("Cancel"),
        };
        let header = row![
            text(tr!("Link another device"))
                .size(look::size::TITLE)
                .style(look::main_text),
            Space::new().width(Fill),
            button(close, LinkMsg::Close),
        ]
        .align_y(Center);
        let card = Column::<Element<'_, Message>>::new()
            .push(header.boxed())
            .spacing(12);
        let card = match state {
            LinkDeviceVm::Starting => card.push(quiet(tr!("Asking your server for a code…"))),
            LinkDeviceVm::Scan(_) => self.code(card),
            LinkDeviceVm::Digits => self.ask_digits(card),
            LinkDeviceVm::Checking => card.push(quiet(tr!("Checking the digits…"))),
            LinkDeviceVm::Allow => card
                .push(say(
                    tr!("The devices are connected. Now allow the new one on your server's page."),
                ))
                .push(main_button(tr!("Open the page"), LinkMsg::Allow)),
            LinkDeviceVm::Allowing => self.allowing(card),
            LinkDeviceVm::SendingKeys => {
                card.push(quiet(tr!("Signed in. Sending your keys to the new device…")))
            }
            LinkDeviceVm::Done => card.push(say(
                tr!("The new device is signed in and verified. It can read your encrypted messages."),
            )),
            LinkDeviceVm::Failed(failure) => {
                let card = card.push(failed(failure.to_string()));
                if failure.can_retry() {
                    card.push(main_button(tr!("Show a new code"), LinkMsg::Start))
                } else {
                    card
                }
            }
        };
        Some(container(card).padding(16).width(Fit.max(WIDTH)).boxed())
    }

    fn code<'a>(&'a self, card: Column<Element<'a, Message>>) -> Column<Element<'a, Message>> {
        card.push(say(
            tr!("On the new device, choose to sign in with a QR code, and scan this one."),
        ))
        .extend(self.code.as_ref().map(|code| code_picture(code, CODE_SIZE)))
        .push(quiet(
            tr!("Scan it only with a device of your own: whoever finishes this can read your messages."),
        ))
    }

    fn ask_digits<'a>(
        &'a self,
        card: Column<Element<'a, Message>>,
    ) -> Column<Element<'a, Message>> {
        card.push(say(tr!("Type the two digits the new device shows.")))
            .push(digits_line(
                DIGITS_FIELD,
                &self.digits,
                |typed| send(LinkMsg::Digits(typed)),
                &send(LinkMsg::SendDigits),
            ))
            .push(quiet(
                tr!("No digits there? Cancel: something else scanned the code."),
            ))
    }

    fn allowing<'a>(&'a self, card: Column<Element<'a, Message>>) -> Column<Element<'a, Message>> {
        let card = if self.page_failed {
            card.push(failed(tr(LINK_NOT_OPENED).to_owned()))
        } else {
            card.push(say(
                tr!("Allow the new device in your browser, if the page and the device show the same code."),
            ))
        };
        card.push(button(tr!("Open the page again"), LinkMsg::Allow))
    }
}

/// The code to scan, drawn so that a phone can read it.
pub(crate) fn code_picture(code: &Handle, size: f32) -> Element<'static, Message> {
    container(
        image(code.clone())
            .width(size)
            .height(size)
            .filter_method(FilterMethod::Nearest),
    )
    .center_x(Fill)
    .boxed()
}

/// The field `id` for the two digits the other device shows, and the button that sends them.
pub(crate) fn digits_line<'a>(
    id: &'static str,
    digits: &'a str,
    typed: impl Fn(String) -> Message + 'a,
    sent: &Message,
) -> Element<'a, Message> {
    row![
        text_input("00", digits)
            .named(tr!("The two digits the other device shows"))
            .id(id)
            .on_input(typed)
            .on_submit(sent.clone())
            .width(DIGITS_WIDTH)
            .style(look::field),
        primary(tr!("Go on"), sent.clone()),
    ]
    .spacing(8)
    .align_y(Center)
    .boxed()
}

fn button(label: &'static str, message: LinkMsg) -> Element<'static, Message> {
    focusable_button(text(label).size(look::size::SMALL), send(message))
        .padding([4, 10])
        .style(look::secondary)
        .boxed()
}

fn main_button(label: &'static str, message: LinkMsg) -> Element<'static, Message> {
    primary(label, send(message))
}

fn primary(label: &'static str, message: Message) -> Element<'static, Message> {
    focusable_button(text(label).size(look::size::BODY), message)
        .padding([6, 14])
        .style(look::primary)
        .boxed()
}

pub(crate) fn say(line: &'static str) -> Element<'static, Message> {
    text(line).size(look::size::BODY).style(look::main_text).boxed()
}

pub(crate) fn quiet(line: &'static str) -> Element<'static, Message> {
    text(line)
        .size(look::size::SMALL)
        .style(look::faint_text)
        .boxed()
}

fn failed(line: String) -> Element<'static, Message> {
    text(line)
        .size(look::size::BODY)
        .style(look::alarm_text)
        .boxed()
}
