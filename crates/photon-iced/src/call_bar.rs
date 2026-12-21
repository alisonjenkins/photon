//! The open room's call presence with its Join button, and the control bar of a call that is up.

use iced::Element;
use iced::Widget as _;
use iced::widget::{Column, container, row, text};
use iced::{Center, Fill};
use photon_api::calls::{CallStatus, CallVm};
use photon_api::camera_effects::{BlurStrength, CameraEffect, CameraEffectVm};
use photon_api::rooms::RoomRow;
use photon_api::share::{ObsEndpointVm, ObsKeyState, SharePromptVm, SharedVideo};
use photon_api::voice::{InputProfile, VoiceVm};

use crate::device_picker::DevicePickerMsg;
use crate::focusable_button::focusable_button;
use crate::look;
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
    /// Share what OBS streams, or stop that share or the wait for it.
    ToggleObsShare,
    /// Pick the microphone's input profile (spec 020 T015).
    Profile(InputProfile),
    /// Pick what goes behind the person on camera (spec 020).
    Background(BackgroundPick),
}

/// A choice in the camera's background menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundPick {
    Off,
    Blur,
    StrongBlur,
    /// The background picture at this place in [`CameraEffectVm::backgrounds`].
    Picture(usize),
}

impl BackgroundPick {
    /// The effect this pick stands for in `effects`; `None` for a picture no longer offered.
    #[must_use]
    pub fn effect(self, effects: &CameraEffectVm) -> Option<CameraEffect> {
        match self {
            Self::Off => Some(CameraEffect::Off),
            Self::Blur => Some(CameraEffect::Blur(BlurStrength::Light)),
            Self::StrongBlur => Some(CameraEffect::Blur(BlurStrength::Strong)),
            Self::Picture(index) => effects
                .backgrounds
                .get(index)
                .map(|choice| CameraEffect::Replace(choice.id.clone())),
        }
    }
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

/// Whether the share going out, or being waited for, is OBS's stream rather than the screen.
#[must_use]
pub fn sharing_stream(call: &CallVm) -> bool {
    call.share_prompt == Some(SharePromptVm::WaitingForStream)
        || call
            .local_share
            .as_ref()
            .is_some_and(|share| matches!(share.video, SharedVideo::Stream { .. }))
}

/// The OBS button's label, from what the call says of the stream share.
fn obs_label(call: &CallVm) -> &'static str {
    match &call.local_share {
        Some(share) if matches!(share.video, SharedVideo::Stream { .. }) => {
            if share.transcoded {
                "OBS, re-encoding"
            } else {
                "Sharing OBS"
            }
        }
        _ if call.share_prompt == Some(SharePromptVm::WaitingForStream) => "Waiting for OBS",
        _ => "Share OBS",
    }
}

/// Where to point OBS, as one line. The stream key is never in it, only where to copy it from.
#[must_use]
pub fn obs_line(endpoint: &ObsEndpointVm) -> String {
    match &endpoint.key {
        ObsKeyState::Ready => format!(
            "OBS: stream to {}, with the key from Settings › OBS",
            endpoint.server
        ),
        ObsKeyState::Making => "OBS: making a stream key…".to_owned(),
        ObsKeyState::Missing { reason } => format!("OBS has no stream key: {reason}"),
    }
}

/// What a profile button in the microphone menu says: the one in use is ticked.
#[must_use]
pub fn profile_label(profile: InputProfile, current: InputProfile) -> String {
    if profile == current {
        format!("\u{2713} {}", profile.label())
    } else {
        profile.label().to_owned()
    }
}

/// The microphone menu: the profiles to pick from, the one in use ticked. Stages changed one
/// by one read as Custom, which is not a button.
fn profiles<'a>(voice: &VoiceVm) -> Element<'a, Message> {
    let current = voice.prefs.profile();
    let mut menu = row![text("Microphone:").size(look::size::SMALL).color(look::TEXT_3)]
        .spacing(8)
        .align_y(iced::Alignment::Center);
    for profile in InputProfile::PICKABLE {
        menu = menu.push(
            focusable_button(
                text(profile_label(profile, current)).size(look::size::SMALL),
                Message::CallBar(CallBarMsg::Profile(profile)),
            )
            .padding([3, 8])
            .style(if profile == current {
                look::primary
            } else {
                look::ghost
            })
            .boxed(),
        );
    }
    if current == InputProfile::Custom {
        menu = menu.push(text(profile_label(current, current)).boxed());
    }
    menu.boxed()
}

/// The background menu's buttons for `effects`, as label and pick, the chosen one ticked.
#[must_use]
pub fn background_buttons(effects: &CameraEffectVm) -> Vec<(String, BackgroundPick)> {
    let fixed = [
        ("Off", BackgroundPick::Off),
        ("Blur", BackgroundPick::Blur),
        ("Strong blur", BackgroundPick::StrongBlur),
    ];
    let pictures = effects
        .backgrounds
        .iter()
        .enumerate()
        .map(|(index, choice)| (&*choice.label, BackgroundPick::Picture(index)));
    fixed
        .into_iter()
        .chain(pictures)
        .map(|(label, pick)| {
            if pick.effect(effects).as_ref() == Some(&effects.prefs.effect) {
                (format!("\u{2713} {label}"), pick)
            } else {
                (label.to_owned(), pick)
            }
        })
        .collect()
}

/// The camera's background menu.
fn backgrounds<'a>(effects: &CameraEffectVm) -> Element<'a, Message> {
    let mut menu = row![text("Background:")]
        .spacing(8)
        .align_y(iced::Alignment::Center);
    for (label, pick) in background_buttons(effects) {
        menu = menu.push(
            focusable_button(text(label), Message::CallBar(CallBarMsg::Background(pick))).boxed(),
        );
    }
    menu.boxed()
}

/// The bar for `call`, with the presence and Join button of `open`, the room on screen, the
/// microphone menu once the core has shown `voice`, and the background menu once it has
/// shown `camera`.
#[must_use]
pub fn view<'a>(
    call: &CallVm,
    open: Option<&RoomRow>,
    voice: Option<&VoiceVm>,
    camera: Option<&CameraEffectVm>,
) -> Element<'a, Message> {
    let mut bar = Column::<Element<'a, Message>>::new().spacing(4);
    if let Some(line) = open.and_then(presence_line) {
        bar = bar.push(
            text(line)
                .size(look::size::SMALL)
                .color(look::TEXT_3)
                .boxed(),
        );
    }
    if open.is_some() && can_join(&call.status) {
        bar = bar.push(styled("Join call", CallBarMsg::Join, Style::Primary));
    }
    if is_up(&call.status) {
        let mut controls = mute_controls(call);
        let stream = sharing_stream(call);
        // One share at a time: each share button steps aside while the other is in use.
        if !stream {
            controls = controls.push(button(
                if call.local_share.is_some() {
                    "Stop sharing"
                } else {
                    "Share screen"
                },
                CallBarMsg::ToggleShare,
            ));
        }
        if let Some(endpoint) = &call.obs_endpoint
            && (stream || call.local_share.is_none())
        {
            controls = controls.push(button(obs_label(call), CallBarMsg::ToggleObsShare));
            if call.local_share.is_none() {
                bar = bar.push(
                    text(obs_line(endpoint))
                        .size(look::size::SMALL)
                        .color(look::TEXT_3)
                        .boxed(),
                );
            }
        }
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
        let controls = controls.push(styled("Leave", CallBarMsg::Leave, Style::End));
        // The controls float as one pill, centred under the stage.
        bar = bar.push(
            container(
                container(controls)
                    .padding([6, 10])
                    .style(pill),
            )
            .center_x(Fill)
            .boxed(),
        );
        if let Some(voice) = voice {
            bar = bar.push(container(profiles(voice)).center_x(Fill).boxed());
        }
        if let Some(camera) = camera {
            bar = bar.push(backgrounds(camera));
        }
    }
    bar.boxed()
}

/// The microphone, camera and device controls: each turned-off one tinted, so it shows.
fn mute_controls<'a>(call: &CallVm) -> iced::widget::Row<Element<'a, Message>> {
    row![
        styled(
            if call.mute.microphone_muted {
                "Unmute"
            } else {
                "Mute"
            },
            CallBarMsg::ToggleMicrophone,
            if call.mute.microphone_muted {
                Style::Off
            } else {
                Style::Quiet
            },
        ),
        styled(
            if call.mute.camera_on {
                "Camera off"
            } else {
                "Camera on"
            },
            CallBarMsg::ToggleCamera,
            if call.mute.camera_on {
                Style::Quiet
            } else {
                Style::Off
            },
        ),
        focusable_button(
            text("Devices").size(look::size::BODY),
            Message::DevicePicker(DevicePickerMsg::Open)
        )
        .padding(CONTROL_PADDING)
        .style(look::secondary),
    ]
    .spacing(8)
    .align_y(Center)
}

/// Room round a control's words.
const CONTROL_PADDING: [u16; 2] = [8, 14];

/// How a control in the bar is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    /// On, and nothing to warn of: a faint frost.
    Quiet,
    /// Something the user turned off, such as a muted microphone: tinted, so it shows.
    Off,
    /// Ends the call.
    End,
    /// The one thing to press: joining.
    Primary,
}

fn button(label: &str, message: CallBarMsg) -> Element<'_, Message> {
    styled(label, message, Style::Quiet)
}

fn styled(label: &str, message: CallBarMsg, style: Style) -> Element<'_, Message> {
    let press = focusable_button(text(label).size(look::size::BODY), Message::CallBar(message))
        .padding(CONTROL_PADDING);
    match style {
        Style::Quiet => press.style(look::secondary),
        Style::Off => press.style(off),
        Style::End => press.style(look::danger),
        Style::Primary => press.style(look::primary),
    }
    .boxed()
}

/// A control the user turned off: the danger colour, faint, so a muted microphone shows.
fn off(theme: &iced::Theme, status: iced::widget::button::Status) -> iced::widget::button::Style {
    let quiet = look::secondary(theme, status);
    iced::widget::button::Style {
        background: Some(iced::Background::Color(iced::Color {
            a: 0.22,
            ..look::DANGER
        })),
        text_color: look::TEXT,
        border: iced::Border {
            color: iced::Color {
                a: 0.5,
                ..look::DANGER
            },
            ..quiet.border
        },
        ..quiet
    }
}

/// The bar's floating card, with fully rounded ends.
fn pill(theme: &iced::Theme) -> container::Style {
    let raised = look::raised(theme);
    container::Style {
        border: raised.border.rounded(999.0),
        ..raised
    }
}
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photon_api::share::{ShareVm, SharedAudio};

    use super::*;

    fn endpoint(key: ObsKeyState) -> ObsEndpointVm {
        ObsEndpointVm {
            server: "http://127.0.0.1:8189/whip".to_owned(),
            key,
        }
    }

    fn stream_share(transcoded: bool) -> ShareVm {
        ShareVm {
            video: SharedVideo::Stream {
                name: Arc::from("OBS"),
            },
            audio: SharedAudio::Stream {
                name: Arc::from("OBS"),
            },
            follow_active_tab: false,
            transcoded,
            audio_can_change: false,
        }
    }

    #[test]
    fn only_the_profile_in_use_is_ticked() {
        assert_eq!(
            profile_label(InputProfile::Voice, InputProfile::Voice),
            "\u{2713} Voice"
        );
        assert_eq!(
            profile_label(InputProfile::MusicAndTeaching, InputProfile::Voice),
            "Music and teaching"
        );
    }

    fn camera_vm(effect: CameraEffect) -> CameraEffectVm {
        use photon_api::camera_effects::{BackgroundChoice, BackgroundId, CameraEffectPrefs};
        CameraEffectVm {
            prefs: CameraEffectPrefs {
                effect: effect.clone(),
                ..CameraEffectPrefs::default()
            },
            in_effect: effect,
            upstream: None,
            running: None,
            backgrounds: ["Dusk", "Ocean"]
                .map(|label| BackgroundChoice {
                    id: BackgroundId::BuiltIn(label.to_lowercase().into()),
                    label: label.into(),
                })
                .into(),
        }
    }

    #[test]
    fn the_background_menu_lists_blurs_and_pictures_and_ticks_the_chosen_one() {
        use photon_api::camera_effects::BackgroundId;
        let vm = camera_vm(CameraEffect::Replace(BackgroundId::BuiltIn("ocean".into())));
        let labels: Vec<String> = background_buttons(&vm)
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        assert_eq!(
            labels,
            ["Off", "Blur", "Strong blur", "Dusk", "\u{2713} Ocean"]
        );
        let off = camera_vm(CameraEffect::Off);
        assert_eq!(
            background_buttons(&off)
                .first()
                .map(|(label, _)| label.as_str()),
            Some("\u{2713} Off")
        );
    }

    #[test]
    fn a_pick_names_its_effect_and_a_picture_gone_names_none() {
        use photon_api::camera_effects::BackgroundId;
        let vm = camera_vm(CameraEffect::Off);
        assert_eq!(
            BackgroundPick::StrongBlur.effect(&vm),
            Some(CameraEffect::Blur(BlurStrength::Strong))
        );
        assert_eq!(
            BackgroundPick::Picture(0).effect(&vm),
            Some(CameraEffect::Replace(BackgroundId::BuiltIn("dusk".into())))
        );
        assert_eq!(BackgroundPick::Picture(2).effect(&vm), None);
    }

    #[test]
    fn a_ready_key_points_at_the_server_and_where_to_copy_the_key() {
        assert_eq!(
            obs_line(&endpoint(ObsKeyState::Ready)),
            "OBS: stream to http://127.0.0.1:8189/whip, with the key from Settings › OBS"
        );
    }

    #[test]
    fn the_obs_label_follows_the_stream_share() {
        let mut call = CallVm::default();
        assert_eq!(obs_label(&call), "Share OBS");
        assert!(!sharing_stream(&call));

        call.share_prompt = Some(SharePromptVm::WaitingForStream);
        assert_eq!(obs_label(&call), "Waiting for OBS");
        assert!(sharing_stream(&call));

        call.share_prompt = None;
        call.local_share = Some(stream_share(false));
        assert_eq!(obs_label(&call), "Sharing OBS");
        assert!(sharing_stream(&call));

        call.local_share = Some(stream_share(true));
        assert_eq!(obs_label(&call), "OBS, re-encoding");
    }

    #[test]
    fn a_screen_share_is_not_a_stream_share() {
        let call = CallVm {
            local_share: Some(ShareVm {
                video: SharedVideo::Monitor {
                    name: Arc::from("DP-1"),
                },
                ..stream_share(false)
            }),
            share_prompt: Some(SharePromptVm::StartFailed),
            ..CallVm::default()
        };
        assert!(!sharing_stream(&call));
        assert_eq!(obs_label(&call), "Share OBS");
    }
}
