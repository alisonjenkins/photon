//! The open room's call presence with its Join button, and the control bar of a call that is up.

use iced::Element;
use iced::Widget as _;
use iced::widget::{Column, Row, column, container, popover, row, text, tooltip};
use iced::{Center, Fill};
use photon_api::calls::MicrophoneTrouble;
use photon_api::call_reactions::{CallEmoji, CallReactionsVm};
use photon_api::calls::{CallStatus, CallVm};
use photon_api::camera_effects::{
    BlurStrength, CameraEffect, CameraEffectEdit, CameraEffectVm, CameraFilter,
};
use photon_api::ids::UserId;
use photon_api::keymap::Action;
use photon_api::keymap::KeymapVm;
use photon_api::captions::CaptionsVm;
use photon_api::recording::RecordingVm;
use photon_api::ringing::CallKind;
use photon_api::rooms::RoomRow;
use photon_api::share_clip::ClipVm;
use photon_api::share::ShareFlow;
use photon_api::share::{ObsEndpointVm, ObsKeyState, SharePromptVm, ShareVm, SharedVideo};
use photon_api::sounds::BoardSound;
use photon_api::voice::{InputProfile, NoiseSuppression, VoiceVm};
use photon_text::tr;
use photon_text::trn;

use crate::device_picker::DevicePickerMsg;
use crate::encryption::Words;
use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;
use crate::tile_chrome::fallback_name;

mod phone;

pub use phone::view as on_phone;

/// What the user pressed in the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallBarMsg {
    /// Join the open room's call, as what it is for.
    Join,
    /// Start a call in the open room.
    Start(CallKind),
    Leave,
    ToggleMicrophone,
    /// Send away those who ask this user to mute.
    DismissMuteAsk,
    /// Nobody controls the shared screen any more.
    TakeBackControl,
    ToggleDeafen,
    ToggleCamera,
    /// Start the screen share, or stop the one that is live.
    ToggleShare,
    /// Share the camera at this place in [`CallVm::share_cameras`].
    ShareCamera(usize),
    /// Share the sound at this place in [`CallVm::share_sounds`], with no picture.
    ShareSound(usize),
    /// Send all of the live share again.
    ShareAll,
    /// Mark a part of the live share, or start a share of a part.
    SharePart,
    /// Switch the live share's audio to the next choice.
    NextShareAudio,
    /// Pause the own share, or go on with it.
    TogglePauseShare,
    /// Save the last moments of the live share as a video.
    SaveClip,
    /// Turn "Follow active tab" on or off for the live share.
    ToggleFollowTab,
    /// Share what OBS streams, or stop that share or the wait for it.
    ToggleObsShare,
    /// Pick the microphone's input profile (spec 020 T015).
    Profile(InputProfile),
    /// Turn push to talk on or off.
    PushToTalk(bool),
    /// Pick what goes behind the person on camera (spec 020).
    Background(BackgroundPick),
    /// Raise this user's hand, or lower it.
    RaiseHand(bool),
    /// Show this emoji on this user's tile for everyone.
    React(CallEmoji),
    /// Play this sound into the call.
    PlaySound(BoardSound),
    /// Show captions, or stop.
    Captions(bool),
    /// Start recording the call, or stop.
    Record(bool),
    /// Put away what the last recording came to.
    ForgetRecording,
    /// Open `BarMenu`, or close it when it is the one open.
    Menu(BarMenu),
    /// Close the open menu: a click outside it, or on the ▾ that opened it.
    CloseMenu,
}

/// A menu that opens above the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarMenu {
    /// The camera's backgrounds.
    Background,
    /// The microphone's input profiles.
    Microphone,
    /// The emoji to react with.
    Reactions,
    /// Why this device is silent: it is the user's second one in the call. Opens by itself.
    SecondDevice,
    /// How much of a screen to share, or which sound alone.
    Share,
    /// The sounds to play into the call.
    Soundboard,
    /// What captions need, and the button that fetches it.
    Captions,
    /// What recording the call does, and the button that starts it.
    Recording,
    /// Everything without a control of its own in a phone's bar.
    More,
}

/// The ▾ beside the microphone, which opens its profiles.
pub const MICROPHONE_MENU: &str = "call-bar-microphone-menu";
/// The ▾ beside the camera, which opens its backgrounds.
pub const BACKGROUND_MENU: &str = "call-bar-background-menu";
/// The ▾ beside the share button, which opens how much of a screen to share, and the sounds
/// to share with no picture.
pub const SHARE_MENU: &str = "call-bar-share-menu";

/// What the camera's background menu calls [`BackgroundPick::Brighten`].
pub const BRIGHTEN: &str = "Brighten when dark";

/// What the camera's background menu calls [`BackgroundPick::Soften`].
pub const SOFTEN: &str = "Soft focus";

/// A choice in the camera's background menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundPick {
    Off,
    Blur,
    StrongBlur,
    /// The background picture at this place in [`CameraEffectVm::backgrounds`].
    Picture(usize),
    /// Brighten the picture when the room is dark, or stop; whatever is behind the person stays.
    Brighten(bool),
    /// Soften skin, or stop.
    Soften(bool),
    /// Send the picture in these colours.
    Colours(CameraFilter),
}

impl BackgroundPick {
    /// The change this pick stands for in `effects`; `None` for a picture no longer offered.
    #[must_use]
    pub fn edit(self, effects: &CameraEffectVm) -> Option<CameraEffectEdit> {
        match self {
            Self::Brighten(on) => Some(CameraEffectEdit::Brighten(on)),
            Self::Soften(on) => Some(CameraEffectEdit::Soften(on)),
            Self::Colours(filter) => Some(CameraEffectEdit::Filter(filter)),
            _ => self.effect(effects).map(CameraEffectEdit::Effect),
        }
    }

    /// The effect this pick stands for in `effects`; `None` for a picture no longer offered,
    /// and for the colours, brightening and softening, which are beside the effect.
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
            Self::Brighten(_) | Self::Soften(_) | Self::Colours(_) => None,
        }
    }
}

/// Whether the call is up, so the control bar applies. While it is joining or leaving
/// nothing in the bar can act.
pub(crate) const fn is_up(status: &CallStatus) -> bool {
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
    Some(tr!("In the call here: {names}", names = names.join(", ")))
}

/// What there is to know of `room`'s call before joining it, a line each: who is in it, and
/// what it is about.
fn before_joining<'a>(call: &CallVm, room: &RoomRow) -> impl Iterator<Item = Element<'a, Message>> {
    [presence_line(room), about_line(call, room)].into_iter().flatten().map(quiet)
}

/// What `room`'s call is about, or `None` when nobody is in it or wrote that.
#[must_use]
pub fn about_line(call: &CallVm, room: &RoomRow) -> Option<String> {
    let topic = call.topic_in(room.id.as_str()).filter(|_| room.in_call())?;
    Some(tr!("The call is about: {topic}", topic = topic))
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
                tr!("OBS, re-encoding")
            } else {
                tr!("Sharing OBS")
            }
        }
        _ if call.share_prompt == Some(SharePromptVm::WaitingForStream) => tr!("Waiting for OBS"),
        _ => tr!("Share OBS"),
    }
}

/// Where to point OBS, as one line. The stream key is never in it, only where to copy it from.
#[must_use]
pub fn obs_line(endpoint: &ObsEndpointVm) -> String {
    match &endpoint.key {
        ObsKeyState::Ready => tr!(
            "OBS: stream to {server}, with the key from Settings › OBS",
            server = endpoint.server
        ),
        ObsKeyState::Making => tr!("OBS: making a stream key…").to_owned(),
        ObsKeyState::Missing { reason } => tr!("OBS has no stream key: {reason}", reason = reason),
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

/// A browser sends the microphone and the camera itself. So a key held to talk and a changed
/// picture would do nothing there, and are not offered.
const IN_A_PAGE: bool = cfg!(target_arch = "wasm32");

/// The microphone menu: the profiles to pick from, the one in use ticked, then push to talk.
/// Stages changed one by one read as Custom, which is not a button.
fn profiles<'a>(voice: &VoiceVm) -> Element<'a, Message> {
    let current = voice.prefs.profile();
    let mut items: Vec<(String, CallBarMsg, bool)> = InputProfile::PICKABLE
        .into_iter()
        .map(|profile| {
            (
                profile_label(profile, current),
                CallBarMsg::Profile(profile),
                profile == current,
            )
        })
        .collect();
    let talk = voice.prefs.push_to_talk.on;
    let tick = if talk { "\u{2713} " } else { "" };
    if !IN_A_PAGE {
        items.push((
            format!("{tick}{}", tr!("Push to talk")),
            CallBarMsg::PushToTalk(!talk),
            talk,
        ));
    }
    let custom = (current == InputProfile::Custom).then(|| profile_label(current, current));
    let menu = menu_card(tr!("Microphone"), std::mem::take(&mut items));
    match custom {
        Some(custom) => column![menu, text(custom).size(look::size::SMALL)].boxed(),
        None => menu,
    }
}

/// A menu above the bar: its title, then one row for each item, the chosen one lit.
fn menu_card<'a>(title: &'a str, items: Vec<(String, CallBarMsg, bool)>) -> Element<'a, Message> {
    let rows = items.into_iter().fold(
        Column::<Element<'a, Message>>::new()
            .spacing(2)
            .push(text(title).size(look::size::CAPTION).style(look::faint_text).boxed()),
        |rows, (label, message, chosen)| {
            rows.push(
                focusable_button(
                    text(label).size(look::size::BODY),
                    Message::CallBar(message),
                )
                .width(Fill)
                .padding([6, 10])
                .style(if chosen {
                    look::selected_row
                } else {
                    look::plain_row
                })
                .boxed(),
            )
        },
    );
    container(rows)
        .width(220)
        .padding(8)
        .style(look::raised)
        .boxed()
}

/// The background menu's buttons for `effects`, as label and pick, the chosen one ticked; then
/// the colours, where a press goes on to the next, and softening and brightening, each ticked
/// while it is on.
#[must_use]
pub fn background_buttons(effects: &CameraEffectVm) -> Vec<(String, BackgroundPick)> {
    let fixed = [
        (tr!("Off"), BackgroundPick::Off),
        (tr!("Blur"), BackgroundPick::Blur),
        (tr!("Strong blur"), BackgroundPick::StrongBlur),
    ];
    let pictures = effects
        .backgrounds
        .iter()
        .enumerate()
        .map(|(index, choice)| (&*choice.label, BackgroundPick::Picture(index)));
    let (soften, brighten) = (effects.prefs.soften, effects.prefs.brighten);
    let filter = effects.prefs.filter;
    let ticked = |label: &str, on: bool| {
        let tick = if on { "\u{2713} " } else { "" };
        format!("{tick}{label}")
    };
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
        .chain([
            (
                ticked(
                    &tr!("Colours: {name}", name = filter.label()),
                    filter != CameraFilter::None,
                ),
                BackgroundPick::Colours(filter.next()),
            ),
            (ticked(tr(SOFTEN), soften), BackgroundPick::Soften(!soften)),
            (
                ticked(tr(BRIGHTEN), brighten),
                BackgroundPick::Brighten(!brighten),
            ),
        ])
        .collect()
}

/// The camera's background menu.
fn backgrounds<'a>(effects: &CameraEffectVm) -> Element<'a, Message> {
    let items = background_buttons(effects)
        .into_iter()
        .map(|(label, pick)| {
            let chosen = label.starts_with('\u{2713}');
            (label, CallBarMsg::Background(pick), chosen)
        })
        .collect();
    menu_card(tr!("Background"), items)
}

/// Whether a call can be started in `room`: none is going on there, and this user is in none.
#[must_use]
pub fn can_start(call: &CallVm, room: &RoomRow) -> bool {
    can_join(&call.status) && !room.in_call()
}

/// Whether the bar has nothing to show for the `open` room: no call to join or to be in, and
/// no `recording` to tell of.
#[must_use]
pub fn says_nothing(call: &CallVm, open: Option<&RoomRow>, recording: &RecordingVm) -> bool {
    matches!(call.status, CallStatus::Idle)
        && !open.is_some_and(RoomRow::in_call)
        && crate::recording::outcome(recording).is_none()
}

/// The button that puts this user in the call going on in `room`, if there is one.
fn way_in<'a>(room: &RoomRow) -> Option<Element<'a, Message>> {
    let join = || {
        focusable_button(
            text(tr!("Join call")).size(look::size::BODY),
            Message::CallBar(CallBarMsg::Join),
        )
        .padding([8, 16])
        .style(look::primary)
        .boxed()
    };
    room.in_call().then(join)
}

/// The bar for `call`, pinned to the foot of the stage.
///
/// `open` is the room on screen, for its presence line and Join button. The microphone menu
/// comes once the core has shown `voice`, the background menu once it has shown `camera`;
/// `menu` is the one open above the bar, if any. `say` words why a device did not start.
#[must_use]
#[allow(
    clippy::too_many_arguments,
    reason = "each is one thing the bar shows"
)]
pub fn view<'a>(
    call: &CallVm,
    open: Option<&RoomRow>,
    voice: Option<&VoiceVm>,
    camera: Option<&CameraEffectVm>,
    reactions: &CallReactionsVm,
    (recording, captions, clip): (&RecordingVm, &CaptionsVm, &ClipVm),
    menu: Option<BarMenu>,
    keys: &KeymapVm,
    say: Words,
) -> Element<'a, Message> {
    let mut bar = Column::<Element<'a, Message>>::new()
        .spacing(6)
        .extend(crate::recording::outcome(recording));
    if !is_up(&call.status) {
        // Who is in the call stands beside the button that joins it.
        let lines = open.into_iter().flat_map(|room| before_joining(call, room));
        let way = open.filter(|_| can_join(&call.status)).and_then(way_in);
        return bar
            .push(
                Row::with_children(way)
                    .push(Column::with_children(lines).width(Fill).boxed())
                    .spacing(12)
                    .align_y(Center)
                    .boxed(),
            )
            .boxed();
    }
    let camera = camera.filter(|_| !IN_A_PAGE);
    let stream = sharing_stream(call);
    let open_card = |which: BarMenu| open_card(which, menu, voice, camera);
    let mut controls = row![with_menu(
        crate::mute_ask::over(mic(call, voice, keys), &call.mute_asks),
        voice.map(|_| (BarMenu::Microphone, MICROPHONE_MENU, tr!("Microphone options"))),
        open_card(BarMenu::Microphone),
    )]
    .spacing(BETWEEN)
    .align_y(Center);
    controls = controls.push(crate::second_device::over(
        deafen(call, keys),
        menu == Some(BarMenu::SecondDevice),
    ));
    controls = controls.push(with_menu(
        camera_control(call, keys),
        camera.map(|_| (BarMenu::Background, BACKGROUND_MENU, tr!("Camera options"))),
        open_card(BarMenu::Background),
    ));
    // One share at a time: each share button steps aside while the other is in use.
    if offers_share(call) {
        let (icon, words, style) = share_face(call);
        let share = tip(
            bare(icon, words, CallBarMsg::ToggleShare, style),
            keys.with_keys(words, Action::ToggleScreenShare),
        );
        let card = (menu == Some(BarMenu::Share))
            .then(|| share_card(call));
        let caret = has_share_menu(call).then_some((BarMenu::Share, SHARE_MENU, tr!("Share options")));
        let share = crate::screen_control::over(share, &call.control);
        controls = controls.push(with_menu(share, caret, card));
    }
    controls = controls.extend(obs_share(call, stream));
    controls = controls.extend(call.local_share.iter().flat_map(|share| share_controls(share, clip)));
    if call.local_share.is_some() {
        controls = controls.push(watchers(&call.share_watchers));
    }
    controls = controls
        .push(crate::call_reactions::hand(reactions))
        .push(crate::call_reactions::react(menu == Some(BarMenu::Reactions)))
        .extend(crate::soundboard::board(
            menu == Some(BarMenu::Soundboard),
            call.mute.microphone_muted,
            &call.own_sounds,
        ))
        .extend(crate::captions::button(captions, menu == Some(BarMenu::Captions)))
        .extend(crate::recording::record(recording, menu == Some(BarMenu::Recording)))
        .push(tip(
            icon_button(
                Icon::Sliders,
                tr!("Devices"),
                Message::DevicePicker(DevicePickerMsg::Open),
                Style::Quiet,
                CONTROL,
            ),
            keys.with_keys(tr!("Devices"), Action::DevicePicker),
        ))
        .extend(way_back(call, open))
        .push(leave(keys));
    bar = bar
        .extend(reactions.failure.as_ref().map(why_not))
        .extend(device_failures(call, say));
    // The controls float as one card, centred at the foot of the stage. Where the stage is too
    // narrow for them they go on in a second line, so that none, Leave above all, is cut off.
    bar.push(
        container(
            container(controls.wrap().vertical_spacing(BETWEEN))
                .padding(BAR_PADDING)
                .align_y(Center)
                .style(look::raised),
        )
        .center_x(Fill)
        .boxed(),
    )
    .boxed()
}

/// Why something the person did in the call came to nothing.
fn why_not<'a>(failure: &impl ToString) -> Element<'a, Message> {
    text(failure.to_string())
        .size(look::size::SMALL)
        .style(look::alarm_text)
        .boxed()
}

/// Why the microphone or the camera did not start, as words on the bar.
fn device_failures<'a>(call: &CallVm, say: Words) -> Vec<Element<'a, Message>> {
    [call.microphone_failure, call.camera_failure]
        .into_iter()
        .flatten()
        .map(|id| why_not(&say(id)))
        .collect()
}

/// The controls the small call window keeps: the microphone, the camera and Leave.
pub(crate) fn small<'a>(
    call: &CallVm,
    voice: Option<&VoiceVm>,
    keys: &KeymapVm,
) -> Element<'a, Message> {
    row![
        mic(call, voice, keys),
        camera_control(call, keys),
        leave(keys),
    ]
    .spacing(BETWEEN)
    .boxed()
}

/// While another room is on screen, the way back to the chat of the room the call is in.
fn way_back<'a>(call: &CallVm, open: Option<&RoomRow>) -> Option<Element<'a, Message>> {
    let room = call
        .room
        .clone()
        .filter(|room| open.is_none_or(|open| open.id != *room))?;
    let button = icon_button(
        Icon::MessageSquare,
        tr!("Call's chat"),
        Message::OpenRoom(room),
        Style::Quiet,
        CONTROL,
    );
    Some(tip(button, tr!("Go to the room this call is in")))
}

/// Whether the share button shows: while a stream is shared it steps aside, and where no screen
/// can be shared there is only a share to stop.
fn offers_share(call: &CallVm) -> bool {
    !sharing_stream(call) && (call.local_share.is_some() || !call.cannot_share_screen)
}

fn share_face(call: &CallVm) -> (Icon, &'static str, Style) {
    if call.local_share.is_some() {
        (Icon::MonitorX, tr!("Stop sharing"), Style::On)
    } else {
        (Icon::MonitorUp, tr!("Share screen"), Style::Quiet)
    }
}

/// What the share button's menu holds.
fn share_card<'a>(call: &CallVm) -> Element<'a, Message> {
    let card = menu_card(tr!("Share"), crate::share_part::menu(call));
    crate::share_sound::menu(call, crate::share_camera::menu(call, card))
}

/// Whether the control that shares from OBS shows. Where no screen can be shared, no OBS runs
/// beside the app either.
fn offers_obs(call: &CallVm) -> bool {
    let may_start = call.local_share.is_none() && !call.cannot_share_screen;
    call.obs_endpoint.is_some() && (sharing_stream(call) || may_start)
}

/// The control that shares from OBS, once that is set up and unless a screen is shared.
fn obs_share<'a>(call: &CallVm, stream: bool) -> Option<Element<'a, Message>> {
    let endpoint = call.obs_endpoint.as_ref().filter(|_| offers_obs(call))?;
    let toggle = CallBarMsg::ToggleObsShare;
    let button = if stream {
        worded(Icon::Radio, obs_label(call), toggle, Style::On)
    } else if call.share_prompt == Some(SharePromptVm::WaitingForStream) {
        worded(Icon::Radio, obs_label(call), toggle, Style::Quiet)
    } else {
        bare(Icon::Radio, obs_label(call), toggle, Style::Quiet)
    };
    // Where to point OBS shows on hover, not as a line of its own over the bar.
    Some(if call.local_share.is_none() {
        tip(button, format!("{}\n{}", obs_label(call), obs_line(endpoint)))
    } else {
        button
    })
}

/// Whether the share button has its menu: a sound shared by itself, or a camera, has nothing to
/// cut, and where nothing can be cut only another camera is left to choose.
fn has_share_menu(call: &CallVm) -> bool {
    let camera = call.local_share.is_none() && !call.share_cameras.is_empty();
    let can_change = crate::share_part::POSSIBLE || camera;
    can_change && !(crate::share_sound::is_live(call) || crate::share_camera::is_live(call))
}

fn pause_face(share: &ShareVm) -> (Icon, &'static str, Style) {
    if share.flow == ShareFlow::Paused {
        (Icon::Play, tr!("Resume share"), Style::On)
    } else {
        (Icon::Pause, tr!("Pause share"), Style::Quiet)
    }
}

/// How the control that follows the tab looks, where the share has a picture of one.
fn follow_face(share: &ShareVm) -> Option<(Icon, &'static str, Style)> {
    let filmed = matches!(share.video, SharedVideo::Camera { .. } | SharedVideo::SoundOnly);
    (!filmed && !IN_A_PAGE).then(|| {
        if share.follow_active_tab {
            (Icon::MonitorUp, tr!("Stop following tab"), Style::On)
        } else {
            (Icon::MonitorUp, tr!("Follow active tab"), Style::Quiet)
        }
    })
}

/// The controls of a live share: pausing it, a clip of its last moments, its audio, when there is a choice, and following
/// the tab where there is a picture of one.
fn share_controls<'a>(share: &ShareVm, clip: &ClipVm) -> Vec<Element<'a, Message>> {
    let audio = share.audio_can_change.then(|| {
        control(
            Icon::Volume,
            tr!("Share audio"),
            CallBarMsg::NextShareAudio,
            Style::Quiet,
        )
    });
    // In words, as it has the icon of the share button.
    let follow = follow_face(share)
        .map(|(icon, words, style)| worded(icon, words, CallBarMsg::ToggleFollowTab, style));
    let (icon, words, style) = pause_face(share);
    let pause = control(icon, words, CallBarMsg::TogglePauseShare, style);
    let clip = crate::share_clip::button(clip);
    std::iter::once(pause).chain(clip).chain(audio).chain(follow).collect()
}

/// How many people watch the own share, and who on hover. It is there from the start of the
/// share, so that no control moves when somebody begins to watch.
fn watchers<'a>(users: &[UserId]) -> Element<'a, Message> {
    let face = row![
        icons::tinted(Icon::Eye, ICON_SIZE, look::quiet),
        text(trn!(users.len(), "One watching", "{n} watching"))
            .size(look::size::SMALL)
            .style(look::quiet_text)
    ]
    .spacing(6)
    .padding([0, 8])
    .align_y(Center);
    tip(face.boxed(), watcher_names(users))
}

/// Who is known to watch. A client that sends no word is not counted, so nobody known is not
/// nobody there.
fn watcher_names(users: &[UserId]) -> String {
    if users.is_empty() {
        return tr!("Nobody is known to be watching. People on other apps are not counted.").to_owned();
    }
    let names: Vec<String> = users.iter().map(fallback_name).collect();
    tr!("Watching: {names}", names = names.join(", "))
}

/// The card of the `which` menu while it is the `open` one.
fn open_card<'a>(
    which: BarMenu,
    open: Option<BarMenu>,
    voice: Option<&VoiceVm>,
    camera: Option<&CameraEffectVm>,
) -> Option<Element<'a, Message>> {
    match (open == Some(which), which) {
        (true, BarMenu::Microphone) => voice.map(profiles),
        (true, BarMenu::Background) => camera.map(backgrounds),
        // Each opens from its own control; see `call_reactions`, `recording`, `second_device`,
        // `share_part` and `soundboard`.
        (_, BarMenu::Captions
            | BarMenu::More | BarMenu::Reactions | BarMenu::Recording | BarMenu::SecondDevice | BarMenu::Share | BarMenu::Soundboard) | (false, _) => None,
    }
}

/// A quiet line of words over the bar.
fn quiet<'a>(line: String) -> Element<'a, Message> {
    text(line)
        .size(look::size::SMALL)
        .style(look::faint_text)
        .boxed()
}

/// What the microphone control tells: the first of these that holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MicState {
    /// Muted, while the user talks.
    TalkingMuted,
    Muted,
    /// On, but it gives only silence.
    Silent,
    /// Push to talk is on, with its key held.
    Talking,
    /// Push to talk is on, with its key up.
    PushToTalk,
    /// On, with steady noise.
    Noisy,
    On,
}

impl MicState {
    fn of(call: &CallVm, voice: Option<&VoiceVm>) -> Self {
        let talk = voice.filter(|voice| voice.prefs.push_to_talk.on);
        if call.mute.talking_muted {
            Self::TalkingMuted
        } else if call.mute.microphone_muted {
            Self::Muted
        } else if call.microphone_trouble == Some(MicrophoneTrouble::Silent) {
            Self::Silent
        } else if let Some(voice) = talk {
            if voice.talking { Self::Talking } else { Self::PushToTalk }
        } else if call.microphone_trouble == Some(MicrophoneTrouble::Noisy) {
            Self::Noisy
        } else {
            Self::On
        }
    }

    fn face(self) -> (Icon, &'static str, Style) {
        match self {
            Self::TalkingMuted => (Icon::MicOff, tr!("Muted!"), Style::End),
            Self::Muted => (Icon::MicOff, tr!("Muted"), Style::Off),
            Self::Silent => (Icon::Mic, tr!("No sound"), Style::End),
            Self::Talking => (Icon::Mic, tr!("Talking"), Style::On),
            Self::PushToTalk => (Icon::MicOff, tr!("Push to talk"), Style::Quiet),
            Self::Noisy => (Icon::Mic, tr!("Noisy"), Style::Quiet),
            Self::On => (Icon::Mic, tr!("Mic"), Style::Quiet),
        }
    }
}

/// What to do about a microphone that gives only silence.
const SILENT: &str = "Your microphone gives only silence. It may be switched off, or the wrong one: \
     pick another under Devices.";

/// The microphone control, named for the device and its state, so the ▾ beside it reads as
/// the microphone's settings: struck through and tinted while muted. What a press does is
/// its tooltip. With push to talk on it says whether the key is held, and names the key.
fn mic<'a>(call: &CallVm, voice: Option<&VoiceVm>, keys: &KeymapVm) -> Element<'a, Message> {
    let state = MicState::of(call, voice);
    let (icon, label, style) = state.face();
    let toggle = CallBarMsg::ToggleMicrophone;
    let says = |words| keys.with_keys(words, Action::ToggleMicrophone);
    let words = match state {
        MicState::TalkingMuted => says(tr!("You are talking, but nobody hears you. Unmute")),
        MicState::Muted => says("Unmute"),
        MicState::Silent => tr(SILENT).to_owned(),
        MicState::Talking | MicState::PushToTalk => voice.map_or_else(String::new, |voice| {
            tr!(
                "Hold {key} to talk. Press to mute.",
                key = voice.prefs.push_to_talk.key.label()
            )
        }),
        MicState::Noisy => noisy(voice).to_owned(),
        MicState::On => says(tr!("Mute")),
    };
    let button = if matches!(state, MicState::Silent | MicState::Noisy) {
        worded(icon, label, toggle, style)
    } else {
        bare(icon, label, toggle, style)
    };
    tip(button, words)
}

/// What to do about steady noise from the microphone, given how much of it is removed now.
fn noisy(voice: Option<&VoiceVm>) -> &'static str {
    match voice.map(|voice| (&voice.upstream, voice.in_effect.noise)) {
        Some((None, NoiseSuppression::Off)) => {
            tr!("The others hear steady noise from your microphone. Pick Voice in the menu beside \
             this button to take it out. Press to mute.")
        }
        Some((None, NoiseSuppression::Standard)) => {
            tr!("The others hear steady noise from your microphone. Pick Voice isolation in the menu \
             beside this button. Press to mute.")
        }
        // As much as can be done is done, or another app does it.
        Some(_) | None => {
            tr!("The others hear steady noise from your microphone. Move it closer to you, or away \
             from what makes the noise. Press to mute.")
        }
    }
}

/// How the control that silences everybody looks, named for its state like [`mic`]: struck
/// through and tinted while nobody is heard.
fn deafen_face(call: &CallVm) -> (Icon, &'static str, Style) {
    if call.mute.deafened {
        (Icon::HeadphonesOff, tr!("Deafened"), Style::Off)
    } else {
        (Icon::Headphones, tr!("Sound"), Style::Quiet)
    }
}

/// The control that silences everybody and the microphone at once.
fn deafen<'a>(call: &CallVm, keys: &KeymapVm) -> Element<'a, Message> {
    let (icon, label, style) = deafen_face(call);
    let words = if call.mute.deafened {
        tr!("Hear everyone again")
    } else {
        tr!("Deafen: mute everyone and your microphone")
    };
    tip(
        bare(icon, label, CallBarMsg::ToggleDeafen, style),
        keys.with_keys(words, Action::ToggleDeafen),
    )
}

/// How the camera control looks, named for the device and its state like [`mic`]: struck
/// through while off.
fn camera_face(call: &CallVm) -> (Icon, &'static str, Style) {
    if call.mute.camera_on {
        (Icon::Video, tr!("Camera"), Style::Quiet)
    } else {
        (Icon::VideoOff, tr!("Camera off"), Style::Quiet)
    }
}

/// The camera control.
fn camera_control<'a>(call: &CallVm, keys: &KeymapVm) -> Element<'a, Message> {
    let (icon, label, style) = camera_face(call);
    let words = if call.mute.camera_on {
        "Turn camera off"
    } else {
        tr!("Turn camera on")
    };
    tip(
        bare(icon, label, CallBarMsg::ToggleCamera, style),
        keys.with_keys(words, Action::ToggleCamera),
    )
}

/// The control that leaves the call: red, and the widest.
fn leave<'a>(keys: &KeymapVm) -> Element<'a, Message> {
    let message = Message::CallBar(CallBarMsg::Leave);
    let words = tr!("Leave");
    tip(
        icon_button(Icon::PhoneOff, words, message, Style::End, LEAVE_WIDTH),
        keys.with_keys(words, Action::JoinOrLeaveCall),
    )
}

/// `control` with `words` in a tip over it while the pointer rests on it.
pub(crate) fn tip<'a>(control: Element<'a, Message>, words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    tooltip(
        control,
        container(text(words).size(look::size::SMALL))
            .padding([4, 8])
            .style(look::raised),
    )
    .position(tooltip::Position::Top)
    .gap(6)
    .boxed()
}

/// `control` with the ▾ that opens its menu beside it, when it has one: the menu, the id of
/// its ▾, and what a screen reader calls that. `card` is that
/// menu while it is open, floating right above the ▾ so the pointer barely moves. A click
/// outside it, or on the ▾ again, closes it.
fn with_menu<'a>(
    control: Element<'a, Message>,
    menu: Option<(BarMenu, &'static str, &'static str)>,
    card: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let Some((menu, id, name)) = menu else {
        return control;
    };
    let open = card.is_some();
    let caret = focusable_button(
        icons::tinted(Icon::ChevronUp, 14.0, look::quiet),
        // The click that lands on the ▾ of an open menu also counts as outside it, so both
        // close: a toggle here would open it again.
        Message::CallBar(if open {
            CallBarMsg::CloseMenu
        } else {
            CallBarMsg::Menu(menu)
        }),
    )
    .named(name)
    .padding([13, 2])
    .style(if open { look::selected_row } else { look::ghost });
    // The id lets a test find the ▾, which has no words.
    let caret = popover(container(caret).id(id), card)
        .position(iced::widget::popover::Position::Top)
        .gap(MENU_GAP)
        .on_close(Message::CallBar(CallBarMsg::CloseMenu));
    row![control, caret]
        .spacing(1)
        .align_y(Center)
        .boxed()
}

/// The side of a control that shows only its icon.
const CONTROL: f32 = 40.0;
/// How wide Leave is: wider than the others, as the one to find in a hurry.
const LEAVE_WIDTH: f32 = 52.0;
/// The bar's card around its controls.
const BAR_PADDING: [f32; 2] = [6.0, 6.0];
/// The room between two controls.
const BETWEEN: f32 = 4.0;
/// The room between an open menu and its ▾.
pub(crate) const MENU_GAP: f32 = 6.0;
/// An icon's size in the bar.
const ICON_SIZE: f32 = 20.0;

/// How a control in the bar is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    /// On, and nothing to warn of: a faint frost.
    Quiet,
    /// Something going out, such as a live share: the accent, faint.
    On,
    /// Something the user turned off, such as a muted microphone: tinted, so it shows.
    Off,
    /// Ends the call, or needs seeing to at once: red.
    End,
}

impl Style {
    const fn of_button(
        self,
    ) -> fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style {
        match self {
            Self::Quiet => look::secondary,
            Self::On => look::selected_row,
            Self::Off => off,
            Self::End => look::danger,
        }
    }
}

/// A control: its icon, with `label` in a tip over it and for a screen reader. The label is
/// also what it does.
pub(crate) fn control<'a>(
    icon: Icon,
    label: impl Into<String>,
    message: CallBarMsg,
    style: Style,
) -> Element<'a, Message> {
    let label = label.into();
    tip(bare(icon, label.clone(), message, style), label)
}

/// A [`control`] with no tip: for one whose caller says more in a tip of its own, or whose menu
/// is open where the tip would be.
pub(crate) fn bare<'a>(
    icon: Icon,
    label: impl Into<String>,
    message: CallBarMsg,
    style: Style,
) -> Element<'a, Message> {
    icon_button(icon, label, Message::CallBar(message), style, CONTROL)
}

/// The control that opens a menu right above itself: a [`control`], without its tip while the
/// menu is `open`, as both want the same place.
pub(crate) fn opener<'a>(
    icon: Icon,
    label: &'static str,
    message: CallBarMsg,
    open: bool,
) -> Element<'a, Message> {
    let control = if open { bare } else { control };
    control(icon, label, message, Style::Quiet)
}

/// A control with its words beside the icon: for a state that the icon alone does not tell,
/// such as a microphone that gives no sound.
pub(crate) fn worded<'a>(
    icon: Icon,
    label: impl text::IntoFragment<'a>,
    message: CallBarMsg,
    style: Style,
) -> Element<'a, Message> {
    let style = style.of_button();
    let face = row![
        in_its_colour(icon, style),
        text(label).size(look::size::SMALL)
    ]
    .spacing(6)
    .height(CONTROL)
    .align_y(Center);
    focusable_button(face, Message::CallBar(message))
        .padding([0, 10])
        .style(style)
        .boxed()
}

fn icon_button<'a>(
    icon: Icon,
    label: impl Into<String>,
    message: Message,
    style: Style,
    width: f32,
) -> Element<'a, Message> {
    let style = style.of_button();
    let face = container(in_its_colour(icon, style))
        .center_x(Fill)
        .center_y(CONTROL);
    focusable_button(face, message)
        .named(label)
        .width(width)
        .padding(0)
        .style(style)
        .boxed()
}

/// `icon` in the colour of the words on a button drawn with `style`, which differs by look.
fn in_its_colour<'a>(
    icon: Icon,
    style: fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style,
) -> Element<'a, Message> {
    icons::tinted(icon, ICON_SIZE, move |theme| {
        style(theme, iced::widget::button::Status::Active).text_color
    })
    .boxed()
}

/// A control the user turned off: the danger colour, faint, so a muted microphone shows.
fn off(theme: &iced::Theme, status: iced::widget::button::Status) -> iced::widget::button::Style {
    let quiet = look::secondary(theme, status);
    iced::widget::button::Style {
        background: Some(iced::Background::Color(iced::Color {
            a: 0.22,
            ..look::alarm(theme)
        })),
        text_color: look::main(theme),
        border: iced::Border {
            color: iced::Color {
                a: 0.5,
                ..look::alarm(theme)
            },
            ..quiet.border
        },
        ..quiet
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photon_api::share::SharedAudio;
    use photon_api::share_cut::ShareCut;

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
            cut: ShareCut::default(),
            flow: ShareFlow::Running,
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
            [
                "Off",
                "Blur",
                "Strong blur",
                "Dusk",
                "\u{2713} Ocean",
                "Colours: None",
                SOFTEN,
                BRIGHTEN
            ]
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
    fn the_watchers_are_named_and_nobody_known_says_why() {
        assert!(watcher_names(&[]).contains("other apps"));
        let users = [UserId::new("@amy:example.org"), UserId::new("@bob:example.org")];
        assert_eq!(watcher_names(&users), "Watching: amy, bob");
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
        assert_eq!(BackgroundPick::Picture(2).edit(&vm), None);
    }

    #[test]
    fn the_background_menu_turns_brightening_on_and_off_beside_the_background() {
        let mut vm = camera_vm(CameraEffect::Blur(BlurStrength::Light));
        for (on, label) in [(false, BRIGHTEN), (true, "\u{2713} Brighten when dark")] {
            vm.prefs.brighten = on;
            let last = background_buttons(&vm).pop();
            assert_eq!(last, Some((label.to_owned(), BackgroundPick::Brighten(!on))));
            assert_eq!(
                BackgroundPick::Brighten(!on).edit(&vm),
                Some(CameraEffectEdit::Brighten(!on))
            );
        }
    }

    #[test]
    fn the_background_menu_turns_soft_focus_on_and_off() {
        let mut vm = camera_vm(CameraEffect::Off);
        for (on, label) in [(false, SOFTEN), (true, "\u{2713} Soft focus")] {
            vm.prefs.soften = on;
            let button = (label.to_owned(), BackgroundPick::Soften(!on));
            assert!(background_buttons(&vm).contains(&button));
            assert_eq!(
                BackgroundPick::Soften(!on).edit(&vm),
                Some(CameraEffectEdit::Soften(!on))
            );
        }
    }

    #[test]
    fn a_press_on_the_colours_goes_on_to_the_next() {
        let mut vm = camera_vm(CameraEffect::Off);
        let shown = |vm: &CameraEffectVm| {
            let mut buttons = background_buttons(vm).into_iter();
            buttons.find(|(label, _)| label.contains("Colours"))
        };
        let warm = BackgroundPick::Colours(CameraFilter::Warm);
        assert_eq!(shown(&vm), Some(("Colours: None".to_owned(), warm)));
        assert_eq!(
            warm.edit(&vm),
            Some(CameraEffectEdit::Filter(CameraFilter::Warm))
        );
        vm.prefs.filter = CameraFilter::Warm;
        let cool = BackgroundPick::Colours(CameraFilter::Cool);
        assert_eq!(
            shown(&vm),
            Some(("\u{2713} Colours: Warm".to_owned(), cool))
        );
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
    fn obs_is_not_offered_where_no_screen_can_be_shared() {
        let call = |cannot_share_screen| CallVm {
            obs_endpoint: Some(endpoint(ObsKeyState::Ready)),
            cannot_share_screen,
            ..CallVm::default()
        };
        assert!(offers_obs(&call(false)));
        assert!(!offers_obs(&call(true)));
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
