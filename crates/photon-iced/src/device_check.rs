//! The check of the camera, microphone and speaker before joining a call (spec 021 T014).
//!
//! A card over the window: the camera's picture mirrored as in a call, how loud the
//! microphone is, what is picked, and Join. The core runs the devices while it is open.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Row;
use iced::widget::column;
use iced::widget::container;
use iced::widget::progress_bar;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::shader;
use iced::widget::text;
use photon_api::RoomId;
use photon_api::calls::CallVm;
use photon_api::calls::DeviceKind;
use photon_api::camera_effects::CameraEffectVm;
use photon_api::device_check::CheckedDevice;
use photon_api::device_check::DeviceCheckVm;
use photon_api::device_check::preview;
use photon_api::frontend::DeviceCheckView;
use photon_api::ringing::CallKind;
use photon_text::tr;

use crate::call_bar::CallBarMsg;
use crate::call_bar::background_buttons;
use crate::device_picker::section;
use crate::encryption::Words;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::ring_ask::rings_line;
use crate::shell::Message;
use crate::tile::VideoTile;
use crate::video::VideoFrames;

const CARD_WIDTH: f32 = 420.0;
/// 16 by 9 at the card's width.
const PICTURE_HEIGHT: f32 = 236.0;

/// What the user did on the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceCheckMsg {
    /// Put the check away without joining.
    Cancel,
    /// Use the device with this id, or the system default for `None`.
    Choose(DeviceKind, Option<Arc<str>>),
    /// Join the call of this room with what is picked.
    Join(RoomId, CallKind),
    /// Join it, and the calls after it, without a check.
    JoinAndSkip(RoomId, CallKind),
    /// Turn the microphone or the camera on or off.
    Turn(DeviceKind, bool),
}

/// The check, as the core last showed it.
#[derive(Debug, Default)]
pub struct DeviceCheckArea {
    shown: Option<DeviceCheckVm>,
    /// Who the call rings, as of opening the check.
    rings: Option<Arc<str>>,
}

impl DeviceCheckView for DeviceCheckArea {
    fn show_device_check(&mut self, check: Option<&DeviceCheckVm>) {
        self.shown = check.cloned();
    }
}

const fn send(message: DeviceCheckMsg) -> Message {
    Message::DeviceCheck(message)
}

impl DeviceCheckArea {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    /// Say that the call about to be joined rings this person, or nobody.
    pub fn rings(&mut self, name: Option<Arc<str>>) {
        self.rings = name;
    }

    /// The card, or nothing while there is no check. `call` has the speakers, `frames` the
    /// camera's picture, `effects` what can go behind the person, and `say` the core's text.
    #[must_use]
    pub fn card<'a>(
        &'a self,
        call: &'a CallVm,
        frames: &'a VideoFrames,
        effects: Option<&CameraEffectVm>,
        say: Words,
    ) -> Option<Element<'a, Message>> {
        let check = self.shown.as_ref()?;
        let choose = |kind, id| send(DeviceCheckMsg::Choose(kind, id));
        let mut devices = column![
            section(
                tr!("Microphone"),
                DeviceKind::Microphone,
                &check.microphones,
                check.microphone.as_deref(),
                choose,
            ),
            section(
                tr!("Camera"),
                DeviceKind::Camera,
                &check.cameras,
                check.camera.as_deref(),
                choose,
            ),
        ]
        .spacing(12)
        .width(Fill);
        if !call.devices.speakers.is_empty() {
            devices = devices.push(section(
                tr!("Speaker"),
                DeviceKind::Speaker,
                &call.devices.speakers,
                call.devices.speaker.as_deref(),
                choose,
            ));
        }
        let card = column![
            title(self.rings.as_deref()),
            picture(check, frames, say),
            switches(check, say),
            microphone_line(check, say),
            // Before the devices: a column gives each item what those above it left, and a
            // long list leaves nothing.
            answers(&check.room, check.kind),
        ]
        // A background shows only in a picture.
        .extend(
            effects
                .filter(|_| check.camera_state.wanted())
                .map(backgrounds),
        )
        .push(scrollable(devices).height(iced::Shrink).spacing(look::space::BESIDE_BAR).boxed())
        .spacing(12)
        .width(CARD_WIDTH);
        Some(card.boxed())
    }
}

/// What the card is for, and that the call rings `name`.
fn title<'a>(rings: Option<&str>) -> Element<'a, Message> {
    let title = text(tr!("Check your camera and microphone"))
        .size(look::size::TITLE)
        .style(look::main_text);
    let rings = rings.map(|name| {
        text(rings_line(name))
            .size(look::size::BODY)
            .style(look::quiet_text)
            .boxed()
    });
    column![title].extend(rings).spacing(4).boxed()
}

/// What to put behind the person. The picture above shows it as the call would, so it can be
/// looked at before anyone else sees it.
fn backgrounds<'a>(effects: &CameraEffectVm) -> Element<'a, Message> {
    let picks = background_buttons(effects).into_iter().map(|(label, pick)| {
        focusable_button(
            text(label),
            Message::CallBar(CallBarMsg::Background(pick)),
        )
        .boxed()
    });
    column![
        text(tr!("Background")).size(look::size::BODY),
        Row::with_children(picks).spacing(4).wrap().vertical_spacing(4),
    ]
    .spacing(4)
    .boxed()
}

/// The camera's picture, or why there is none.
fn picture<'a>(
    check: &DeviceCheckVm,
    frames: &'a VideoFrames,
    say: Words,
) -> Element<'a, Message> {
    let target = preview();
    let shown = frames
        .picture(&target)
        .filter(|_| check.camera_state == CheckedDevice::On);
    let why_none = || {
        let line = match check.camera_state {
            CheckedDevice::Off => tr!("Your camera is off"),
            CheckedDevice::Starting | CheckedDevice::On => tr!("Starting your camera…"),
            CheckedDevice::Failed(why) => say(why),
        };
        text(line)
            .size(look::size::BODY)
            .style(look::quiet_text)
            .align_x(Center)
            .boxed()
    };
    let inside: Element<'a, Message> = shown.map_or_else(why_none, |picture| {
        let video = VideoTile::new(target, Arc::clone(picture), frames.gpu().clone());
        shader(video.mirrored(true)).width(Fill).height(Fill).boxed()
    });
    container(inside)
        .center_x(Fill)
        .center_y(PICTURE_HEIGHT)
        .style(look::island)
        .boxed()
}

/// Turning the microphone and the camera on and off.
fn switches<'a>(check: &DeviceCheckVm, say: Words) -> Element<'a, Message> {
    use photon_api::strings::MessageId::{CameraOff, CameraOn, MicOff, MicOn};
    let switch = |kind, state: CheckedDevice, (on, off)| {
        let label = say(if state.wanted() { on } else { off });
        focusable_button(
            text(label).width(Fill).align_x(Center),
            send(DeviceCheckMsg::Turn(kind, !state.wanted())),
        )
        .width(Fill)
    };
    row![
        switch(
            DeviceKind::Microphone,
            check.microphone_state,
            (MicOn, MicOff)
        ),
        switch(DeviceKind::Camera, check.camera_state, (CameraOn, CameraOff)),
    ]
    .spacing(8)
    .boxed()
}

/// How loud the microphone is, or why it is silent.
fn microphone_line<'a>(check: &DeviceCheckVm, say: Words) -> Element<'a, Message> {
    let note = |line: &'static str| {
        text(line)
            .size(look::size::SMALL)
            .style(look::quiet_text)
            .boxed()
    };
    match check.microphone_state {
        CheckedDevice::Off => note(tr!("Your microphone is off")),
        CheckedDevice::Failed(why) => note(say(why)),
        CheckedDevice::Starting | CheckedDevice::On => column![
            note(tr!("Say something: the bar moves when your microphone hears you.")),
            progress_bar(0.0..=100.0, f32::from(check.level)).girth(8),
        ]
        .spacing(4)
        .boxed(),
    }
}

fn answers<'a>(room: &RoomId, kind: CallKind) -> Element<'a, Message> {
    let wide = |label, message| {
        focusable_button(text(label).width(Fill).align_x(Center), send(message)).width(Fill)
    };
    column![
        row![
            wide(tr!("Join now"), DeviceCheckMsg::Join(room.clone(), kind)).style(look::primary),
            wide(tr!("Cancel"), DeviceCheckMsg::Cancel),
        ]
        .spacing(8),
        wide(
            tr!("Join, and skip this check from now on"),
            DeviceCheckMsg::JoinAndSkip(room.clone(), kind)
        )
        .style(look::ghost),
    ]
    .spacing(8)
    .boxed()
}
