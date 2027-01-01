//! The bar of a call in a window as narrow as a phone: the controls a call needs all the time,
//! in one row, with the rest as named lines in a sheet above it.

use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::{Column, Row, column, container, popover, row, scrollable, text};
use iced::Center;
use iced::widget::popover::Position;
use photon_api::call_reactions::CallReactionsVm;
use photon_api::calls::CallVm;
use photon_api::camera_effects::CameraEffectVm;
use photon_api::captions::CaptionsVm;
use photon_api::keymap::KeymapVm;
use photon_api::recording::RecordingVm;
use photon_api::rooms::RoomRow;
use photon_api::share::SharePromptVm;
use photon_api::share_clip::ClipVm;
use photon_api::voice::VoiceVm;
use photon_text::tr;

use super::{BarMenu, CallBarMsg, ICON_SIZE, IN_A_PAGE, MENU_GAP, MicState, SILENT, Style};
use crate::device_picker::DevicePickerMsg;
use crate::encryption::Words;
use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;

/// The height of a control and of a line: as much as a fingertip needs.
const TOUCH: f32 = 48.0;
/// How wide the row grows before its controls stand too far apart.
const ROW_WIDTH: u32 = 420;
/// How tall a sheet grows before it scrolls, so that some of the call stays in view.
const SHEET_HEIGHT: u32 = 420;

/// The bar for `call`, as [`super::view`] is for a wide window.
#[must_use]
#[allow(clippy::too_many_arguments, reason = "each is one thing the bar shows")]
pub fn view<'a>(
    call: &CallVm,
    open: Option<&RoomRow>,
    voice: Option<&VoiceVm>,
    camera: Option<&CameraEffectVm>,
    reactions: &CallReactionsVm,
    extras: (&RecordingVm, &CaptionsVm, &ClipVm),
    menu: Option<BarMenu>,
    keys: &KeymapVm,
    say: Words,
) -> Element<'a, Message> {
    if !super::is_up(&call.status) {
        return super::view(call, open, voice, camera, reactions, extras, menu, keys, say);
    }
    let (recording, captions, _) = extras;
    let camera = camera.filter(|_| !IN_A_PAGE);
    let sheet = menu.and_then(|menu| match menu {
        BarMenu::More => Some(more(call, open, voice, camera, reactions, extras)),
        BarMenu::Microphone => voice.map(super::profiles).map(scrolled),
        BarMenu::Background => camera.map(super::backgrounds).map(scrolled),
        BarMenu::Reactions => Some(scrolled(crate::call_reactions::emoji())),
        BarMenu::Share => Some(scrolled(super::share_card(call))),
        BarMenu::Soundboard => Some(scrolled(crate::soundboard::card(
            call.mute.microphone_muted,
            &call.own_sounds,
        ))),
        BarMenu::Captions => Some(scrolled(crate::captions::card(captions))),
        BarMenu::Recording => Some(scrolled(crate::recording::card())),
        // It explains the sound control, so it opens over that one.
        BarMenu::SecondDevice => None,
    });

    let (icon, label, style) = MicState::of(call, voice).face();
    let microphone = crate::mute_ask::over(
        key(icon, label, CallBarMsg::ToggleMicrophone, style),
        &call.mute_asks,
    );
    let (icon, label, style) = super::camera_face(call);
    let camera_key = key(icon, label, CallBarMsg::ToggleCamera, style);
    let (icon, label, style) = super::deafen_face(call);
    let sound = crate::second_device::over(
        key(icon, label, CallBarMsg::ToggleDeafen, style),
        menu == Some(BarMenu::SecondDevice),
    );
    let captioned = crate::captions::face(captions).is_some_and(|(_, _, style)| style == Style::On);
    let press = if sheet.is_some() { CallBarMsg::CloseMenu } else { CallBarMsg::Menu(BarMenu::More) };
    let look = if sheet.is_some() || captioned { Style::On } else { Style::Quiet };
    let options = crate::screen_control::over(
        key(Icon::ChevronUp, tr!("More in this call"), press, look),
        &call.control,
    );
    let leave = key(Icon::PhoneOff, tr!("Leave"), CallBarMsg::Leave, Style::End);
    let controls = container(
        row![microphone, camera_key, sound, options, leave]
            .spacing(6)
            .align_y(Center),
    )
    .padding(6)
    .width(Fill.max(ROW_WIDTH))
    .style(look::raised);
    let bar = popover(container(controls).center_x(Fill), sheet)
        .position(Position::Top)
        .gap(MENU_GAP)
        .on_close(Message::CallBar(CallBarMsg::CloseMenu));

    Column::<Element<'a, Message>>::new()
        .spacing(6)
        .extend(crate::recording::outcome(recording))
        .extend(reactions.failure.as_ref().map(super::why_not))
        .extend(super::device_failures(call, say))
        .extend(microphone_trouble(call, voice))
        .extend(under_way(call, reactions, recording))
        .push(bar.boxed())
        .boxed()
}

/// What is wrong with the microphone, in words: its control here has room for its icon only.
fn microphone_trouble<'a>(call: &CallVm, voice: Option<&VoiceVm>) -> Option<Element<'a, Message>> {
    let line = match MicState::of(call, voice) {
        MicState::Silent => text(tr(SILENT)).style(look::alarm_text),
        MicState::Noisy => text(tr!("The others hear steady noise from your microphone."))
            .style(look::quiet_text),
        _ => return None,
    };
    Some(container(line.size(look::size::SMALL)).center_x(Fill).boxed())
}

/// What the user has going, each with the press that ends it. They show with the sheet closed,
/// as nobody should have to look for whether their screen is still shared.
fn under_way<'a>(
    call: &CallVm,
    reactions: &CallReactionsVm,
    recording: &RecordingVm,
) -> Option<Element<'a, Message>> {
    let recorded = crate::recording::face(recording)
        .filter(|(_, press, _)| matches!(press, CallBarMsg::Record(false)))
        .map(|(words, press, style)| super::worded(Icon::Record, words, press, style));
    let shared = call.local_share.as_ref().map(|_| {
        if super::sharing_stream(call) {
            super::worded(Icon::Radio, super::obs_label(call), CallBarMsg::ToggleObsShare, Style::On)
        } else {
            let (icon, words, style) = super::share_face(call);
            super::worded(icon, words, CallBarMsg::ToggleShare, style)
        }
    });
    let raised = reactions.own_hand.then(|| {
        let (words, style) = crate::call_reactions::hand_face(reactions);
        super::worded(Icon::Hand, words, CallBarMsg::RaiseHand(false), style)
    });
    let chips: Vec<_> = recorded.into_iter().chain(shared).chain(raised).collect();
    (!chips.is_empty()).then(|| {
        container(Row::with_children(chips).spacing(6).wrap().vertical_spacing(6))
            .center_x(Fill)
            .boxed()
    })
}

/// The sheet of everything that has no control of its own in the row.
fn more<'a>(
    call: &CallVm,
    open: Option<&RoomRow>,
    voice: Option<&VoiceVm>,
    camera: Option<&CameraEffectVm>,
    reactions: &CallReactionsVm,
    (recording, captions, clip): (&RecordingVm, &CaptionsVm, &ClipVm),
) -> Element<'a, Message> {
    let mut lines = Vec::new();
    let mut add = |icon, words: String, press, style| {
        lines.push(line(icon, words, Message::CallBar(press), style == Style::On));
    };
    let quiet = Style::Quiet;
    if let Some(share) = &call.local_share {
        let (icon, words, style) = super::pause_face(share);
        add(icon, words.to_owned(), CallBarMsg::TogglePauseShare, style);
        if let Some((words, style)) = crate::share_clip::face(clip) {
            add(Icon::Scissors, words.to_owned(), CallBarMsg::SaveClip, style);
        }
        if share.audio_can_change {
            add(Icon::Volume, tr!("Share audio").to_owned(), CallBarMsg::NextShareAudio, quiet);
        }
        if let Some((icon, words, style)) = super::follow_face(share) {
            add(icon, words.to_owned(), CallBarMsg::ToggleFollowTab, style);
        }
    } else {
        if super::offers_share(call) {
            let (icon, words, style) = super::share_face(call);
            add(icon, words.to_owned(), CallBarMsg::ToggleShare, style);
        }
        if super::offers_obs(call) {
            let waiting = call.share_prompt == Some(SharePromptVm::WaitingForStream);
            let style = if waiting { Style::On } else { quiet };
            add(Icon::Radio, super::obs_label(call).to_owned(), CallBarMsg::ToggleObsShare, style);
        }
    }
    if super::offers_share(call) && super::has_share_menu(call) {
        add(Icon::MonitorUp, tr!("Share options").to_owned(), CallBarMsg::Menu(BarMenu::Share), quiet);
    }
    if !reactions.own_hand {
        let (words, style) = crate::call_reactions::hand_face(reactions);
        add(Icon::Hand, words.to_owned(), CallBarMsg::RaiseHand(true), style);
    }
    add(Icon::Smile, tr!("React").to_owned(), CallBarMsg::Menu(BarMenu::Reactions), quiet);
    if !IN_A_PAGE {
        add(Icon::Music, tr!("Soundboard").to_owned(), CallBarMsg::Menu(BarMenu::Soundboard), quiet);
    }
    if let Some((words, press, style)) = crate::captions::face(captions) {
        add(Icon::Captions, words, press, style);
    }
    if let Some((words, press, style)) = crate::recording::face(recording)
        .filter(|(_, press, _)| !matches!(press, CallBarMsg::Record(false)))
    {
        add(Icon::Record, words.to_owned(), press, style);
    }
    if voice.is_some() {
        let press = CallBarMsg::Menu(BarMenu::Microphone);
        add(Icon::Mic, tr!("Microphone options").to_owned(), press, quiet);
    }
    if camera.is_some() {
        let press = CallBarMsg::Menu(BarMenu::Background);
        add(Icon::Video, tr!("Camera options").to_owned(), press, quiet);
    }
    lines.push(line(
        Icon::Sliders,
        tr!("Devices").to_owned(),
        Message::DevicePicker(DevicePickerMsg::Open),
        false,
    ));
    let room = call.room.clone();
    lines.extend(room.filter(|room| open.is_none_or(|open| open.id != *room)).map(|room| {
        line(Icon::MessageSquare, tr!("Call's chat").to_owned(), Message::OpenRoom(room), false)
    }));
    let watched = call.local_share.as_ref().map(|_| super::watchers(&call.share_watchers));
    let obs = call
        .obs_endpoint
        .as_ref()
        .filter(|_| super::offers_obs(call) && call.local_share.is_none())
        .map(|endpoint| super::quiet(super::obs_line(endpoint)));
    let card = container(scrolled(
        column(watched.into_iter().chain(lines).chain(obs)).spacing(2).boxed(),
    ))
    .width(Fill.max(ROW_WIDTH))
    .padding(6)
    .style(look::raised);
    container(card).center_x(Fill).padding([0, 8]).boxed()
}

/// `content`, which scrolls once it is taller than a sheet may be.
fn scrolled(content: Element<'_, Message>) -> Element<'_, Message> {
    scrollable(content).height(Fit.max(SHEET_HEIGHT)).boxed()
}

/// One thing to do in the sheet, tinted while it is on.
fn line<'a>(icon: Icon, words: String, press: Message, lit: bool) -> Element<'a, Message> {
    let face = row![
        icons::tinted(icon, ICON_SIZE, look::main),
        text(words).size(look::size::BODY),
    ]
    .spacing(14)
    .height(TOUCH)
    .align_y(Center);
    focusable_button(face, press)
        .width(Fill)
        .padding([0, 12])
        .style(look::row(lit))
        .boxed()
}

/// A control in the row: its icon, with `label` for a screen reader. No tip, as a finger has no
/// hover to show one.
fn key<'a>(icon: Icon, label: &'static str, press: CallBarMsg, style: Style) -> Element<'a, Message> {
    let style = style.of_button();
    let face = container(super::in_its_colour(icon, style))
        .center_x(Fill)
        .center_y(TOUCH);
    focusable_button(face, Message::CallBar(press))
        .named(label)
        .width(Fill)
        .padding(0)
        .style(style)
        .boxed()
}
