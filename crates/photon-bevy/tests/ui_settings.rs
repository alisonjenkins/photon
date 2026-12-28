//! The settings screen, headless, against the client fake: Ctrl+, opens it over the chat and
//! gives it the keyboard, the keys walk its pages and change a setting, the choice is kept in
//! its own file and read back on the next launch, and the account page hands over to the
//! sign-out card.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use photon_client::fake::FakeClient;
use photon_client::{Membership, RoomSummary, UnreadCounts};
use photon_api::emoji::{EmojiApi, EmojiSection};
use photon_api::settings::{Control, SettingsApi};
use photon_bevy::client_bridge::{ClientHandle, OpenRoomRequested, RoomOpenState, SessionControl};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::notifications::NotificationPlugin;
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::settings::sections::calls::{CallLook, SpeakingLook};
use photon_bevy::ui::ChatLogicPlugin;
use photon_bevy::ui::focus::{FocusStop, OpenPanels, UiFocus};
use photon_bevy::ui::settings::{OpenSettingsRequested, SettingsScreen};
use photon_core::settings::{FsStorage, SettingsService};

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";
const ROOM: &str = "!a:example.org";

fn fake() -> FakeClient {
    FakeClient::new().with_account(USER, PASSWORD).with_room(
        RoomSummary {
            powers: photon_client::RoomPowers::default(),
            marks: photon_client::RoomMarks::default(),
            topic: None,
            versions: photon_client::RoomVersions::default(),
            public: false,
            call: Vec::new(),
            avatar: None,
            room_id: ROOM.to_owned(),
            display_name: "General".to_owned(),
            encrypted: true,
            call_intent: photon_client::CallIntent::Unspecified,
            unread: UnreadCounts::default(),
            membership: Membership::Joined,
            kind: photon_client::RoomKind::Room,
        },
        vec![],
    )
}

fn app_over(client: &FakeClient, dir: Option<&Path>) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        RuntimePlugin,
        ChatLogicPlugin,
        NotificationPlugin,
    ))
    .insert_resource(handle_over(client, dir))
    .init_resource::<ButtonInput<KeyCode>>();
    app
}

/// The core over `client`, keeping its settings in `dir` as the app does.
fn handle_over(client: &FakeClient, dir: Option<&Path>) -> ClientHandle {
    let port = Arc::new(FakePort::new(client.clone()));
    ClientHandle::with_settings(
        port,
        SettingsService::new(
            Arc::new(FsStorage),
            dir.map(Path::to_path_buf),
            photon_core::request_ui_wake,
        ),
        dir.map(|dir| dir.join("recent_emoji.json")),
    )
}

/// The recent emoji the picker shows first, in order.
fn recent_emoji(handle: &ClientHandle) -> Vec<&'static str> {
    let vm = handle.core().emoji("");
    vm.runs
        .iter()
        .find(|run| run.section == EmojiSection::Recent)
        .map_or_else(Vec::new, |run| {
            vm.results[run.start..run.start + run.len]
                .iter()
                .map(|cell| cell.glyph)
                .collect()
        })
}

/// Update until `done` holds, at most five seconds, so a broken test fails instead of hanging.
fn run_until(app: &mut App, done: impl Fn(&World) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(app.world()) {
        if Instant::now() >= deadline {
            return false;
        }
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

fn signed_in_app(client: &FakeClient, dir: Option<&Path>) -> App {
    let mut app = app_over(client, dir);
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(PasswordSignIn {
            homeserver: "https://example.org".to_owned(),
            username: USER.to_owned(),
            password: Password::new(PASSWORD.to_owned()),
        });
    })
    .expect("the bridge resources");
    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    app.world_mut().write_message(OpenRoomRequested {
        room_id: ROOM.to_owned(),
    });
    assert!(run_until(&mut app, |w| matches!(
        w.resource::<RoomOpenState>(),
        RoomOpenState::Open(_)
    )));
    app
}

fn tap(app: &mut App, keys: &[KeyCode]) {
    {
        let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        for key in keys {
            input.press(*key);
        }
    }
    app.update();
    let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    for key in keys {
        input.release(*key);
    }
    input.clear();
}

fn open_settings(app: &mut App) {
    tap(app, &[KeyCode::ControlLeft, KeyCode::Comma]);
    app.update();
}

fn settings_open(world: &World) -> bool {
    world.resource::<OpenPanels>().settings
}

fn page_index(app: &App, id: &str) -> usize {
    app.world()
        .resource::<BevyFrontend>()
        .shown_settings()
        .pages()
        .iter()
        .position(|page| page.info.id == id)
        .expect("the page is listed")
}

/// How many buttons of the page `id` come before the row `row`.
fn buttons_before(app: &App, id: &str, row: &str) -> usize {
    app.world()
        .resource::<BevyFrontend>()
        .shown_settings()
        .pages()
        .iter()
        .find(|page| page.info.id == id)
        .expect("the page is listed")
        .rows
        .iter()
        .take_while(|shown| shown.id != row)
        .map(|shown| shown.actions.len())
        .sum()
}

#[test]
fn ctrl_comma_opens_the_screen_with_the_keyboard_and_escape_closes_it() {
    let client = fake();
    let mut app = signed_in_app(&client, None);

    open_settings(&mut app);

    assert!(settings_open(app.world()));
    assert_eq!(app.world().resource::<UiFocus>().stop, FocusStop::Settings);
    let ids: Vec<_> = app
        .world()
        .resource::<BevyFrontend>()
        .shown_settings()
        .pages()
        .iter()
        .map(|page| page.info.id)
        .collect();
    // The OBS page is Linux-only: only there can the app listen for OBS.
    let expected: &[&str] = if cfg!(target_os = "linux") {
        &[
            "account",
            "privacy",
            "appearance",
            "calls",
            "voice",
            "camera",
            "notifications",
            "streamer",
            "sounds",
            "time",
            "obs",
            "telemetry",
            "shortcuts",
        ]
    } else {
        &[
            "account",
            "privacy",
            "appearance",
            "calls",
            "voice",
            "camera",
            "notifications",
            "streamer",
            "sounds",
            "time",
            "telemetry",
            "shortcuts",
        ]
    };
    assert_eq!(ids, expected);
    let account = app
        .world()
        .resource::<BevyFrontend>()
        .shown_settings()
        .page("account")
        .cloned();
    assert!(
        account.is_some_and(|page| page
            .rows
            .iter()
            .any(|row| row.control == photon_bevy::settings::Control::Value(USER.to_owned()))),
        "the account page names who is signed in"
    );

    tap(&mut app, &[KeyCode::Escape]);
    app.update();

    assert!(!settings_open(app.world()));
    assert_eq!(app.world().resource::<UiFocus>().stop, FocusStop::RoomList);
}

#[test]
fn the_keys_change_a_setting_and_it_is_kept_for_the_next_launch() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let client = fake();
    let mut app = signed_in_app(&client, Some(dir.path()));
    open_settings(&mut app);

    // Down to the calls page, into it, and one step right on the speaking indicator.
    let calls = page_index(&app, "calls");
    for _ in 0..calls {
        tap(&mut app, &[KeyCode::ArrowDown]);
    }
    tap(&mut app, &[KeyCode::Enter]);
    tap(&mut app, &[KeyCode::ArrowRight]);
    app.update();

    assert_eq!(
        app.world().resource::<SettingsScreen>().page,
        calls,
        "the calls page is shown"
    );
    assert_eq!(
        app.world().resource::<CallLook>().speaking,
        SpeakingLook::Edge
    );
    assert!(dir.path().join("settings-call_look.json").exists());

    // The next launch reads it back before anything is drawn.
    let mut next = app_over(&client, Some(dir.path()));
    next.update();
    assert_eq!(
        next.world().resource::<CallLook>().speaking,
        SpeakingLook::Edge
    );
}

#[test]
fn turning_notifications_off_from_the_screen_takes_effect_at_once() {
    let client = fake();
    let mut app = signed_in_app(&client, None);
    open_settings(&mut app);
    let notifications = page_index(&app, "notifications");
    for _ in 0..notifications {
        tap(&mut app, &[KeyCode::ArrowDown]);
    }
    // Past the three buttons that snooze, to the switch below them.
    for _ in 0..4 {
        tap(&mut app, &[KeyCode::Tab]);
    }
    tap(&mut app, &[KeyCode::Space]);
    app.update();
    let pages = app
        .world()
        .resource::<ClientHandle>()
        .core()
        .settings()
        .snapshot();
    let desktop = pages
        .pages
        .iter()
        .find(|page| page.info.id == "notifications")
        .and_then(|page| page.rows.iter().find(|row| row.id == "desktop"))
        .map(|row| row.control.clone());
    assert_eq!(desktop, Some(Control::Toggle(false)));
}

#[test]
fn signing_out_from_the_account_page_hands_over_to_the_sign_out_card() {
    let client = fake();
    let mut app = signed_in_app(&client, None);
    open_settings(&mut app);

    // The account page is first: Tab to its buttons, as far as "Sign out…".
    for _ in 0..=buttons_before(&app, "account", "sign-out") {
        tap(&mut app, &[KeyCode::Tab]);
    }
    tap(&mut app, &[KeyCode::Enter]);

    assert!(run_until(&mut app, |w| {
        let panels = w.resource::<OpenPanels>();
        panels.sign_out && !panels.settings
    }));
    assert_eq!(app.world().resource::<UiFocus>().stop, FocusStop::SignOut);
}

#[test]
fn the_screen_does_not_open_over_another_dialog() {
    let client = fake();
    let mut app = signed_in_app(&client, None);
    app.world_mut().resource_mut::<OpenPanels>().room_switcher = true;
    app.world_mut().write_message(OpenSettingsRequested);
    app.update();
    assert!(!settings_open(app.world()));
}

#[test]
fn the_recent_emoji_are_kept_in_the_given_folder_and_read_back_on_the_next_launch() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let client = fake();
    let handle = handle_over(&client, Some(dir.path()));

    handle.core().emoji_used("🎉");
    drop(handle);

    assert_eq!(
        recent_emoji(&handle_over(&client, Some(dir.path()))),
        vec!["🎉"]
    );
    assert!(dir.path().join("recent_emoji.json").exists());
}

#[test]
fn with_no_folder_the_recent_emoji_live_only_in_memory() {
    let client = fake();
    let handle = handle_over(&client, None);

    handle.core().emoji_used("🎉");
    assert_eq!(recent_emoji(&handle), vec!["🎉"]);
    drop(handle);

    assert_eq!(
        recent_emoji(&handle_over(&client, None)),
        Vec::<&str>::new(),
        "a handle given no file read the recent emoji from somewhere else"
    );
}
