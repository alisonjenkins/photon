//! The open room's call presence with its Join button, and the control bar of a call that is up.

use iced::Element;
use iced::Widget as _;
use iced::widget::{Column, row, text};
use photon_api::calls::{CallStatus, CallVm};
use photon_api::rooms::RoomRow;

use crate::device_picker::DevicePickerMsg;
use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// What the user pressed in the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallBarMsg {
    /// Join the open room's call.
    Join,
    Leave,
    ToggleMicrophone,
    ToggleCamera,
    /// Start the screen share, or stop the one that is live.
    ToggleShare,
    /// Switch the live share's audio to the next choice.
    NextShareAudio,
    /// Turn "Follow active tab" on or off for the live share.
    ToggleFollowTab,
}

/// Whether the call is up, so the control bar applies. While it is joining or leaving
/// nothing in the bar can act.
const fn is_up(status: &CallStatus) -> bool {
    matches!(
        status,
        CallStatus::Connected | CallStatus::Reconnecting { .. }
    )
}

/// Whether a join may start: no call is running or coming up.
const fn can_join(status: &CallStatus) -> bool {
    matches!(status, CallStatus::Idle | CallStatus::Failed(_))
}

/// The people in `room`'s call as one line, or `None` when nobody is in it.
#[must_use]
pub fn presence_line(room: &RoomRow) -> Option<String> {
    if !room.in_call() {
        return None;
    }
    let names: Vec<&str> = room.call.iter().map(|person| &*person.name).collect();
    Some(format!("In the call here: {}", names.join(", ")))
}

/// The bar for `call`, with the presence and Join button of `open`, the room on screen.
#[must_use]
pub fn view<'a>(call: &CallVm, open: Option<&RoomRow>) -> Element<'a, Message> {
    let mut bar = Column::<Element<'a, Message>>::new().spacing(4);
    if let Some(line) = open.and_then(presence_line) {
        bar = bar.push(text(line).boxed());
    }
    if open.is_some() && can_join(&call.status) {
        bar = bar.push(button("Join call", CallBarMsg::Join));
    }
    if is_up(&call.status) {
        let mut controls = row![
            button(
                if call.mute.microphone_muted {
                    "Unmute"
                } else {
                    "Mute"
                },
                CallBarMsg::ToggleMicrophone
            ),
            button(
                if call.mute.camera_on {
                    "Camera off"
                } else {
                    "Camera on"
                },
                CallBarMsg::ToggleCamera
            ),
            focusable_button(
                text("Devices"),
                Message::DevicePicker(DevicePickerMsg::Open)
            ),
            button(
                if call.local_share.is_some() {
                    "Stop sharing"
                } else {
                    "Share screen"
                },
                CallBarMsg::ToggleShare
            ),
        ]
        .spacing(8);
        if call
            .local_share
            .as_ref()
            .is_some_and(|share| share.audio_can_change)
        {
            controls = controls.push(button("Share audio", CallBarMsg::NextShareAudio));
        }
        if let Some(share) = &call.local_share {
            controls = controls.push(button(
                if share.follow_active_tab {
                    "Stop following tab"
                } else {
                    "Follow active tab"
                },
                CallBarMsg::ToggleFollowTab,
            ));
        }
        bar = bar.push(controls.push(button("Leave", CallBarMsg::Leave)).boxed());
    }
    bar.boxed()
}

fn button(label: &str, message: CallBarMsg) -> Element<'_, Message> {
    focusable_button(text(label), Message::CallBar(message)).boxed()
}
