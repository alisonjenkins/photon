//! The device picker: a card listing the microphones, cameras and speakers a call can switch to.
//!
//! It opens from the call bar's Devices button or when the core asks for it, and each row
//! marks the device the call uses now. Choosing a row asks the core and leaves the card open,
//! so the mark moves once the core publishes the change.

use iced::Widget as _;
use std::sync::Arc;

use iced::Element;
use iced::Fill;
use iced::widget::{column, scrollable, text};
use photon_api::calls::{CallDevice, CallVm, DeviceKind};
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// What the user did on the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePickerMsg {
    /// Show the card; the core looks the devices up again.
    Open,
    Close,
    /// Switch `kind` to the device with this id, or the system default for `None`.
    Choose(DeviceKind, Option<Arc<str>>),
}

/// Whether the picker card is showing.
#[derive(Debug, Default)]
pub struct DevicePickerArea {
    open: bool,
}

impl DevicePickerArea {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    pub const fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    /// The card for `call`, or nothing while it is closed.
    #[must_use]
    pub fn view<'a>(&self, call: &'a CallVm) -> Option<Element<'a, Message>> {
        if !self.open {
            return None;
        }
        let devices = &call.devices;
        let choose = |kind, id| Message::DevicePicker(DevicePickerMsg::Choose(kind, id));
        let mut listed = column![
            section(
                tr!("Microphone"),
                DeviceKind::Microphone,
                &devices.microphones,
                devices.microphone.as_deref(),
                choose,
            ),
            section(
                tr!("Camera"),
                DeviceKind::Camera,
                &devices.cameras,
                devices.camera.as_deref(),
                choose,
            ),
        ]
        .spacing(12)
        .width(Fill);
        if !devices.speakers.is_empty() {
            listed = listed.push(section(
                tr!("Speaker"),
                DeviceKind::Speaker,
                &devices.speakers,
                devices.speaker.as_deref(),
                choose,
            ));
        }
        let card = column![
            text(tr!("Devices")).size(22),
            // Before the devices: a long list would leave it no room.
            focusable_button(
                text(tr!("Close devices")),
                Message::DevicePicker(DevicePickerMsg::Close),
            ),
            scrollable(listed).height(iced::Shrink).spacing(look::space::BESIDE_BAR),
        ]
        .spacing(12)
        .padding(16)
        .width(360);
        Some(card.boxed())
    }
}

/// One kind's rows: the system default, then each listed device. Pressing one sends `choose`.
pub(crate) fn section<'a>(
    title: &'a str,
    kind: DeviceKind,
    listed: &'a [CallDevice],
    current: Option<&str>,
    choose: impl Fn(DeviceKind, Option<Arc<str>>) -> Message,
) -> Element<'a, Message> {
    let default = row_for(tr!("System default"), choose(kind, None), current.is_none());
    let rows = listed.iter().fold(column![default], |rows, device| {
        let chosen = current == Some(&*device.id);
        rows.push(row_for(
            &device.label,
            choose(kind, Some(Arc::clone(&device.id))),
            chosen,
        ))
    });
    column![text(title).size(14), rows.spacing(4)]
        .spacing(4)
        .boxed()
}

fn row_for<'a>(label: &str, choose: Message, chosen: bool) -> Element<'a, Message> {
    let line = if chosen {
        format!("✓ {label}")
    } else {
        label.to_owned()
    };
    focusable_button(text(line), choose).boxed()
}
