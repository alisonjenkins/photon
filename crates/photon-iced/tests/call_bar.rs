//! Joining, leaving and steering a call from the open room, over the fake call task: no
//! network, no sound device.

mod support;

use photon_api::call_reactions::CallReactionsVm;
use photon_api::ringing::CallKind;
use photon_client::CallIntent;
use photon_client::CallMember;
use photon_core::FakeCallCommand;
use photon_iced::call_bar::{BACKGROUND_MENU, MICROPHONE_MENU};
use photon_iced::shell::Message;
use support::{click, client, named_button, room, send, settle_hides, settle_shows, shell_with_port, shows};

const GENERAL: &str = "!general:example.org";

fn busy_room() -> photon_client::RoomSummary {
    photon_client::RoomSummary {
        call: vec![CallMember {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room(GENERAL, "General")
    }
}

#[test]
fn an_open_room_with_a_call_shows_who_is_in_it_and_a_join_button() {
    let (mut shell, _port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "Join call"), "no room is open yet");

    click(&mut shell, "General");
    settle_shows(&mut shell, "In the call here: Bob");
    assert!(shows(&shell, "Join call"));
}

#[test]
fn a_room_with_no_call_still_offers_to_start_one() {
    let (mut shell, _port) =
        shell_with_port(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    settle_shows(&mut shell, "Video call");
    assert!(shows(&shell, "Voice call"));
    assert!(!shows(&shell, "Join call"), "there is none to join");
    assert!(!shows(&shell, "In the call here: Bob"));
}

/// The call the shell started last: what it is for, and whether it began with the camera on.
fn started(shell: &photon_iced::shell::Shell<photon_core::FakeCore>) -> (CallKind, bool) {
    let start = shell.core().calls().call_start();
    (start.kind, start.camera_on)
}

#[test]
fn a_call_is_started_as_the_kind_that_was_pressed() {
    for (label, kind, intent) in [
        ("Voice call", CallKind::Voice, CallIntent::Audio),
        ("Video call", CallKind::Video, CallIntent::Video),
    ] {
        let (mut shell, port) =
            shell_with_port(client().with_room(room(GENERAL, "General"), Vec::new()));
        support::sign_in(&mut shell);
        click(&mut shell, "General");
        click(&mut shell, label);
        settle_shows(&mut shell, "In the call.");
        assert_eq!(started(&shell), (kind, kind == CallKind::Video));
        assert_eq!(port.announced_calls(), [(GENERAL.to_owned(), intent)]);
    }
}

#[test]
fn a_screen_is_not_offered_where_none_can_be_shared() {
    let (mut shell, _port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "Share screen");

    shell.core().calls().show_no_screens();
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "Share screen"));
    assert!(shows(&shell, "Leave"), "the rest of the bar stays");
}

#[test]
fn a_running_call_is_joined_as_what_it_is_for() {
    for (call_intent, kind) in [
        (CallIntent::Audio, CallKind::Voice),
        (CallIntent::Video, CallKind::Video),
        (CallIntent::Unspecified, CallKind::Video),
    ] {
        let busy = photon_client::RoomSummary {
            call_intent,
            ..busy_room()
        };
        let (mut shell, _port) = shell_with_port(client().with_room(busy, Vec::new()));
        support::sign_in(&mut shell);
        click(&mut shell, "General");
        settle_shows(&mut shell, "Join call");
        assert!(!shows(&shell, "Voice call") && !shows(&shell, "Video call"));
        click(&mut shell, "Join call");
        settle_shows(&mut shell, "In the call.");
        assert_eq!(started(&shell), (kind, kind == CallKind::Video));
    }
}

#[test]
fn joining_shows_the_control_bar_and_leaving_takes_it_away() {
    let (mut shell, port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    for control in ["Mic", "Camera off", "Share screen", "Leave"] {
        assert!(shows(&shell, control), "no {control:?} control");
    }
    assert!(!shows(&shell, "Join call"), "joined, so Join goes");
    assert_eq!(
        port.call_commands(),
        [FakeCallCommand::Join {
            room_id: GENERAL.to_owned()
        }]
    );

    click(&mut shell, "Leave");
    settle_hides(&mut shell, "Leave");
    assert!(shows(&shell, "Join call"));
    assert!(!shows(&shell, "Leave"));
    assert_eq!(port.call_commands().last(), Some(&FakeCallCommand::Leave));
}

#[test]
fn talking_while_muted_turns_the_microphone_control_into_a_warning_that_unmutes() {
    let (mut shell, port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    let calls = shell.core().calls();
    let (_, mut detail) = calls.detail();
    detail.controls.microphone_live = false;
    detail.controls.talking_muted = true;
    calls.publish_detail(detail);
    settle_shows(&mut shell, "Muted!");

    click(&mut shell, "Muted!");
    assert_eq!(
        port.call_commands().last(),
        Some(&FakeCallCommand::Microphone { muted: false })
    );
}

#[test]
fn a_microphone_that_gives_only_silence_is_told_on_its_control() {
    let (mut shell, _) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    assert!(!shows(&shell, "No sound"));
    let calls = shell.core().calls();
    let (_, mut detail) = calls.detail();
    detail.controls.microphone_silent = true;
    calls.publish_detail(detail);
    settle_shows(&mut shell, "No sound");
}

#[test]
fn a_noisy_microphone_is_said_on_its_control() {
    let (mut shell, _) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    assert!(!shows(&shell, "Noisy"));
    let calls = shell.core().calls();
    let (_, mut detail) = calls.detail();
    detail.controls.microphone_noisy = true;
    calls.publish_detail(detail);
    settle_shows(&mut shell, "Noisy");
}

#[test]
fn each_control_asks_the_core_and_its_state_follows_the_answer() {
    let (mut shell, port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");

    // Each control is named for its device and says its state; a press flips the state.
    click(&mut shell, "Mic");
    settle_shows(&mut shell, "Muted");
    click(&mut shell, "Muted");
    settle_shows(&mut shell, "Mic");

    click(&mut shell, "Sound");
    settle_shows(&mut shell, "Deafened");
    assert!(shows(&shell, "Muted"), "the microphone goes with it");
    click(&mut shell, "Deafened");
    settle_shows(&mut shell, "Sound");
    assert!(shows(&shell, "Mic"), "and comes back with it");

    click(&mut shell, "Camera off");
    settle_shows(&mut shell, "Camera");
    assert!(!shows(&shell, "Camera off"));

    assert!(!shows(&shell, "Share audio"), "nothing is shared yet");
    click(&mut shell, "Share screen");
    settle_shows(&mut shell, "Stop sharing");
    assert!(shows(&shell, "Share audio"));

    click(&mut shell, "Share audio");
    click(&mut shell, "Stop sharing");
    settle_shows(&mut shell, "Share screen");

    let commands = port.call_commands();
    for wanted in [
        FakeCallCommand::Microphone { muted: true },
        FakeCallCommand::Microphone { muted: false },
        FakeCallCommand::Deafen { on: true },
        FakeCallCommand::Deafen { on: false },
        FakeCallCommand::Camera { on: true },
        FakeCallCommand::ShareScreen,
        FakeCallCommand::StopShare,
    ] {
        assert!(
            commands.contains(&wanted),
            "{wanted:?} not asked: {commands:?}"
        );
    }
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, FakeCallCommand::ShareAudio(_))),
        "share audio not asked: {commands:?}"
    );
}

#[test]
fn the_microphone_menu_picks_a_profile_and_ticks_the_one_in_use() {
    let (mut shell, _port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    assert!(!shows(&shell, "Music and teaching"), "the menu starts closed");
    open_menu(&mut shell, MICROPHONE_MENU);
    settle_shows(&mut shell, "\u{2713} Voice");
    assert!(shows(&shell, "Music and teaching"));

    click(&mut shell, "Music and teaching");
    assert!(!shows(&shell, "Voice"), "a pick closes the menu");
    open_menu(&mut shell, MICROPHONE_MENU);
    settle_shows(&mut shell, "\u{2713} Music and teaching");
    assert!(shows(&shell, "Voice"), "Voice is no longer ticked");
    assert!(!shows(&shell, "\u{2713} Voice"));
    open_menu(&mut shell, MICROPHONE_MENU);
    assert!(!shows(&shell, "Voice"), "the caret closes its menu again");
}

#[test]
fn the_background_menu_opens_from_the_camera_caret_and_one_menu_shows_at_a_time() {
    let (mut shell, _port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    open_menu(&mut shell, MICROPHONE_MENU);
    settle_shows(&mut shell, "\u{2713} Voice");
    open_menu(&mut shell, BACKGROUND_MENU);
    settle_shows(&mut shell, "Strong blur");
    assert!(!shows(&shell, "\u{2713} Voice"), "the microphone menu gave way");
    click(&mut shell, "Colours: None");
    settle_shows(&mut shell, "\u{2713} Colours: Warm");
    click(&mut shell, "\u{2713} Colours: Warm");
    settle_shows(&mut shell, "\u{2713} Colours: Cool");
    click(&mut shell, "Blur");
    assert!(!shows(&shell, "Strong blur"), "a pick closes the menu");
}

/// Press the caret beside a control, found by its id, as a person's click would.
fn open_menu(shell: &mut photon_iced::shell::Shell<photon_core::FakeCore>, id: &'static str) {
    let messages: Vec<Message> = {
        let mut ui = iced_test::simulator(shell.view());
        assert!(
            ui.click(iced_test::selector::id(id)).is_ok(),
            "no caret with the id {id:?}"
        );
        ui.into_messages().collect()
    };
    for message in messages {
        send(shell, message);
    }
}

#[test]
fn a_live_share_can_be_paused_and_resumed() {
    let (mut shell, port) = joined_shell();
    assert!(!shows(&shell, "Pause share"), "nothing is shared yet");
    click(&mut shell, "Share screen");
    settle_shows(&mut shell, "Pause share");

    click(&mut shell, "Pause share");
    settle_shows(&mut shell, "Your share is paused. The others keep its last picture.");
    assert_eq!(
        port.call_commands().last(),
        Some(&FakeCallCommand::SharePaused(true))
    );
    assert!(shows(&shell, "Stop sharing"), "it can end while paused");

    click(&mut shell, "Resume share");
    settle_shows(&mut shell, "Pause share");
    assert!(shows(
        &shell,
        "You are sharing monitor Fake monitor, with no audio"
    ));
}

#[test]
fn a_failed_join_says_why_and_offers_join_again() {
    let (mut shell, port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    port.fail_next_call_join(photon_core::call::state::CallError::SfuUnreachable {
        reason: "down".to_owned(),
    });
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    send(&mut shell, Message::CoreChanged);

    assert!(!shows(&shell, "In the call."));
    assert!(shows(&shell, "Join call"), "the user can try again");
    assert!(!shows(&shell, "Leave"));
}

fn joined_shell() -> (
    photon_iced::shell::Shell<photon_core::FakeCore>,
    photon_core::FakePort,
) {
    let (mut shell, port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    (shell, port)
}

#[test]
fn a_share_is_previewed_on_its_card_until_watched() {
    let (mut shell, port) = joined_shell();
    port.set_call_sharers(&["@bob:example.org"]);
    settle_shows(&mut shell, "Preview");
    let preview = |on| FakeCallCommand::PreviewShare {
        user_id: "@bob:example.org".to_owned(),
        on,
    };

    click(&mut shell, "Preview");
    settle_shows(&mut shell, "Waiting for the picture…");
    assert_eq!(port.call_commands().last(), Some(&preview(true)));

    click(&mut shell, "Stop preview");
    settle_shows(&mut shell, "Preview");
    assert_eq!(port.call_commands().last(), Some(&preview(false)));

    click(&mut shell, "Preview");
    settle_shows(&mut shell, "Stop preview");
    click(&mut shell, "Watch");
    settle_shows(&mut shell, "Stop watching");
    assert!(!shows(&shell, "Stop preview"), "watching ends the preview");
    assert!(!shows(&shell, "Preview"), "a watched share needs none");
}

#[test]
fn a_new_share_is_offered_by_name_and_watched_only_when_chosen() {
    let (mut shell, port) = joined_shell();
    assert!(!shows(&shell, "Watch"));

    port.set_call_sharers(&["@bob:example.org"]);
    settle_shows(&mut shell, "@bob:example.org is sharing their screen");
    assert!(shows(&shell, "Watch"));
    assert!(
        !port
            .call_commands()
            .iter()
            .any(|command| matches!(command, FakeCallCommand::WatchShare { .. })),
        "a share is not watched until chosen"
    );

    click(&mut shell, "Watch");
    settle_shows(&mut shell, "Stop watching");
    assert_eq!(
        port.call_commands().last(),
        Some(&FakeCallCommand::WatchShare {
            user_id: "@bob:example.org".to_owned(),
            watched: true
        })
    );

    click(&mut shell, "Stop watching");
    settle_shows(&mut shell, "Watch");

    port.set_call_sharers(&[]);
    settle_hides(&mut shell, "Watch");
    assert!(
        !shows(&shell, "@bob:example.org is sharing their screen"),
        "the share ended"
    );
}

#[test]
fn the_live_share_says_what_it_sends_and_follow_tab_shows_only_then() {
    let (mut shell, port) = joined_shell();
    assert!(!shows(&shell, "Follow active tab"), "nothing is shared yet");
    assert!(!shows(&shell, "0 watching"), "nothing is shared yet");

    click(&mut shell, "Share screen");
    settle_shows(
        &mut shell,
        "You are sharing monitor Fake monitor, with no audio",
    );
    assert!(shows(&shell, "0 watching"));
    click(&mut shell, "Follow active tab");
    settle_shows(&mut shell, "Stop following tab");
    assert_eq!(
        port.call_commands().last(),
        Some(&FakeCallCommand::FollowActiveTab { on: true })
    );
    assert!(shows(
        &shell,
        "You are sharing monitor Fake monitor, with no audio, following the active tab"
    ));

    click(&mut shell, "Stop following tab");
    settle_shows(&mut shell, "Follow active tab");
    assert_eq!(
        port.call_commands().last(),
        Some(&FakeCallCommand::FollowActiveTab { on: false })
    );

    click(&mut shell, "Stop sharing");
    settle_hides(&mut shell, "Follow active tab");
    assert!(!shows(&shell, "You are sharing"));
}

/// Join the call in General, with OBS left as the settings start it: on, at the default port.
fn joined_with_obs() -> (
    photon_iced::shell::Shell<photon_core::FakeCore>,
    std::sync::Arc<photon_core::FakeCore>,
    photon_core::FakePort,
) {
    let (mut shell, core, port) =
        support::shell_core_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    send(&mut shell, Message::CoreChanged);
    (shell, core, port)
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn share_obs_waits_for_the_stream_and_stops_on_a_second_press() {
    let (mut shell, _core, port) = joined_with_obs();
    assert!(shows(&shell, "Share OBS"));
    assert!(shows(&shell, "Share screen"));

    click(&mut shell, "Share OBS");
    settle_shows(&mut shell, "Waiting for OBS");
    assert!(
        !shows(&shell, "Share screen"),
        "one share at a time: the screen share steps aside"
    );
    assert_eq!(
        port.call_commands().last(),
        Some(&FakeCallCommand::ShareStream)
    );

    click(&mut shell, "Waiting for OBS");
    settle_shows(&mut shell, "Share OBS");
    assert_eq!(
        port.call_commands().last(),
        Some(&FakeCallCommand::StopShare)
    );
    assert!(shows(&shell, "Share screen"));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_screen_share_puts_the_obs_button_aside() {
    let (mut shell, _core, _port) = joined_with_obs();
    click(&mut shell, "Share screen");
    settle_shows(&mut shell, "Stop sharing");
    assert!(!shows(&shell, "Share OBS"));
}

/// Whether resting the pointer on the button labelled `label` shows `tip`.
fn hover_shows(shell: &photon_iced::shell::Shell<photon_core::FakeCore>, label: &str, tip: &str) -> bool {
    use iced::{Event, mouse};
    let mut ui = iced_test::simulator(shell.view());
    let Some(over) = named_button(shell.view(), label) else {
        return false;
    };
    ui.point_at(over);
    let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: over })]);
    ui.find(tip).is_ok()
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_obs_button_says_where_obs_streams_on_hover_without_a_line_of_its_own() {
    let (mut shell, core, _port) = joined_with_obs();
    assert!(
        !shows(&shell, "OBS: making a stream key…"),
        "the OBS line takes a row over the bar"
    );
    assert!(hover_shows(&shell, "Share OBS", "Share OBS\nOBS: making a stream key…"));

    // With no secret store the page has nowhere to keep a key, and the tip says so.
    core.obs().start(None);
    send(&mut shell, Message::CoreChanged);
    assert!(hover_shows(
        &shell,
        "Share OBS",
        "Share OBS\nOBS has no stream key: this system has no secret store to keep it in"
    ));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn turning_obs_off_in_settings_takes_the_button_away() {
    let (mut shell, core, _port) = joined_with_obs();
    assert!(shows(&shell, "Share OBS"));

    let edited = core
        .obs()
        .edit("enabled", &photon_api::settings::Edit::Toggle(false));
    assert!(edited.is_ok(), "{edited:?}");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "Share OBS"));
    assert!(shows(&shell, "Share screen"));
}

#[test]
fn an_open_menu_floats_above_its_caret_and_moves_nothing_under_it() {
    use iced::widget::{column, container, text};
    use iced::{Fill, Size, Widget as _};
    use iced_test::simulator::Simulator;
    use photon_api::calls::{CallStatus, CallVm};
    use photon_api::camera_effects::{CameraEffect, CameraEffectPrefs, CameraEffectVm};
    use photon_api::keymap::KeymapVm;
    use photon_iced::call_bar::{self, BarMenu};

    let call = CallVm {
        status: CallStatus::Connected,
        ..CallVm::default()
    };
    let camera = CameraEffectVm {
        prefs: CameraEffectPrefs::default(),
        in_effect: CameraEffect::Off,
        upstream: None,
        running: None,
        backgrounds: std::sync::Arc::from([]),
    };
    let place = |menu: Option<BarMenu>| {
        let stage = || column![
            container(text("a tile")).center(Fill),
            call_bar::view(
                &call,
                None,
                None,
                Some(&camera),
                &CallReactionsVm::default(),
                (
                    &photon_api::recording::RecordingVm::default(),
                    &photon_api::captions::CaptionsVm::default(),
                    &photon_api::share_clip::ClipVm::default(),
                ),
                menu,
                &KeymapVm::default(),
                |_| "",
            ),
        ]
        .boxed();
        let mut ui =
            Simulator::with_size(iced::Settings::default(), Size::new(1000.0, 700.0), stage());
        let tile = ui.find("a tile").map(|found| found.bounds()).ok();
        let microphone = named_button(stage(), "Mic");
        let caret = ui
            .find(iced_test::selector::id(BACKGROUND_MENU))
            .map(|found| found.bounds())
            .ok();
        let blur = ui.find("Strong blur").map(|found| found.bounds()).ok();
        (tile, microphone, caret, blur)
    };
    let (tile, microphone, _, shut) = place(None);
    assert!(tile.is_some() && microphone.is_some() && shut.is_none());
    let (open_tile, open_microphone, caret, blur) = place(Some(BarMenu::Background));
    assert_eq!(open_tile, tile, "the menu moved the tile");
    assert_eq!(open_microphone, microphone, "the menu moved the bar");
    // The menu opens right above the ▾ that opened it, not somewhere else on the stage.
    assert!(
        caret.zip(blur).is_some_and(|(caret, blur)| blur.y < caret.y
            && (caret.x - blur.x).abs() < 260.0),
        "the menu is not right above its caret: {blur:?} vs {caret:?}"
    );
}

#[test]
fn the_bar_says_why_the_microphone_and_the_camera_did_not_start() {
    use photon_api::calls::{CallStatus, CallVm};
    use photon_api::keymap::KeymapVm;
    use photon_api::strings::MessageId;
    use photon_iced::call_bar;

    let shown = |microphone_failure, camera_failure| {
        let call = CallVm {
            status: CallStatus::Connected,
            microphone_failure,
            camera_failure,
            ..CallVm::default()
        };
        let bar = call_bar::view(
            &call,
            None,
            None,
            None,
            &CallReactionsVm::default(),
            (
                &photon_api::recording::RecordingVm::default(),
                &photon_api::captions::CaptionsVm::default(),
                &photon_api::share_clip::ClipVm::default(),
            ),
            None,
            &KeymapVm::default(),
            |id| match id {
                MessageId::MicrophoneNotAllowed => "no microphone",
                MessageId::CameraNotFound => "no camera",
                _ => "something else",
            },
        );
        let mut ui = iced_test::simulator(bar);
        (ui.find("no microphone").is_ok(), ui.find("no camera").is_ok())
    };
    assert_eq!(shown(None, None), (false, false));
    assert_eq!(shown(Some(MessageId::MicrophoneNotAllowed), None), (true, false));
    assert_eq!(
        shown(Some(MessageId::MicrophoneNotAllowed), Some(MessageId::CameraNotFound)),
        (true, true)
    );
}

#[test]
fn a_call_that_ended_by_itself_leaves_the_way_free_for_the_next() {
    let (mut shell, port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");

    port.end_call();
    settle_hides(&mut shell, "Leave");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
}

#[test]
fn from_another_room_the_bar_leads_back_to_the_calls_own_chat() {
    const TEAM: &str = "!team:example.org";
    let (mut shell, _port) = shell_with_port(
        client()
            .with_room(busy_room(), Vec::new())
            .with_room(room(TEAM, "Team"), Vec::new()),
    );
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    assert!(!shows(&shell, "Call's chat"), "it is the one on screen");

    send(&mut shell, Message::OpenRoom(photon_api::RoomId::new(TEAM)));
    settle_shows(&mut shell, "Call's chat");
    click(&mut shell, "Call's chat");
    assert_eq!(
        shell.gui().open_room_id(),
        Some(&photon_api::RoomId::new(GENERAL))
    );
    assert!(!shows(&shell, "Call's chat"));
}

#[test]
fn the_bar_is_one_low_line_of_icons_with_their_words_in_a_tip() {
    let (mut shell, _port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "Leave");

    let mut ui = iced_test::simulator(shell.view());
    assert!(ui.find("Raise hand").is_err(), "its words take room in the bar");
    drop(ui);
    assert!(hover_shows(&shell, "Raise hand", "Raise hand"));
    let middle = |name| named_button(shell.view(), name).map(|middle| middle.y);
    assert_eq!(middle("Mic"), middle("Leave"), "the bar has a second line");
}
