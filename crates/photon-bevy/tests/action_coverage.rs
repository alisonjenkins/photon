//! The action-coverage suite over Bevy, headless (spec 017 FR-005): each `UserAction` is
//! driven through the way in `BevyFrontend::way_in` names, against the core on the fake port,
//! and the port must have logged the matching request. No window, no GPU, no sound.
//!
//! A control is driven by writing the message the control sends (`SubmitSignIn` for the
//! sign-in button), with the form's fields spawned as entities; a shortcut by writing the
//! message it resolves to once confirmed. The widgets themselves are covered by the `ui_*`
//! tests.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::arithmetic_side_effects, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::text::EditableText;
use photon_client::fake::FakeClient;
use photon_client::{Membership, RoomSummary, UnreadCounts};
use photon_api::Frontend;
use photon_api::actions::{UserAction, WayIn};
use photon_api::contract::actions::{Drive, GuiHarness, actions_contract, expected_request};
use photon_bevy::client_bridge::{
    ClientHandle, OpenRoomRequested, RoomOpenState, SessionControl, SignOutRequested,
};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;
use photon_bevy::ui::sign_in::{SignInField, SubmitSignIn, SubmitSso};

const USER: &str = "@alice:example.org";
const PASSWORD: &str = "test password";
const ROOM: &str = "!room:example.org";
const HOMESERVER: &str = "https://example.org";
const DEADLINE: Duration = Duration::from_secs(5);

struct Bevy {
    app: App,
    port: FakePort,
}

impl Bevy {
    fn new() -> Self {
        let client = FakeClient::new().with_account(USER, PASSWORD).with_room(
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
                encrypted: false,
                call_intent: photon_client::CallIntent::Unspecified,
                unread: UnreadCounts::default(),
                membership: Membership::Joined,
                kind: photon_client::RoomKind::Room,
            },
            vec![],
        );
        let port = FakePort::new(client);
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, RuntimePlugin, ChatLogicPlugin))
            .insert_resource(ClientHandle::new(Arc::new(port.clone())))
            .init_resource::<ButtonInput<KeyCode>>();
        Self { app, port }
    }

    /// Update until `done` holds, so a broken harness fails instead of hanging.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) -> Result<(), String> {
        let deadline = Instant::now() + DEADLINE;
        while !done(self) {
            if Instant::now() >= deadline {
                return Err(format!("timed out waiting for {what}"));
            }
            self.app.update();
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    fn field(&mut self, field: SignInField, value: &str) {
        self.app
            .world_mut()
            .spawn((field, EditableText::new(value)));
    }

    fn sign_in(&mut self) -> Result<(), String> {
        SessionControl::apply(self.app.world_mut(), |control| {
            control.sign_in_password(PasswordSignIn {
                homeserver: HOMESERVER.to_owned(),
                username: USER.to_owned(),
                password: Password::new(PASSWORD.to_owned()),
            });
        })
        .map_err(|error| format!("no session control: {error:?}"))?;
        self.until("the room list", |gui| {
            gui.app
                .world()
                .resource::<BevyFrontend>()
                .shown_rooms()
                .state()
                .loaded
        })
    }
}

impl GuiHarness for Bevy {
    fn way_in(action: UserAction) -> WayIn {
        BevyFrontend::way_in(action)
    }

    fn prepare(&mut self, action: UserAction) -> Result<(), String> {
        match action {
            UserAction::OpenRoom | UserAction::SignOut => self.sign_in(),
            _ => Ok(()),
        }
    }

    fn perform(&mut self, action: UserAction, _: WayIn) -> Result<Drive, String> {
        match action {
            UserAction::SignInPassword => {
                self.field(SignInField::Homeserver, HOMESERVER);
                self.field(SignInField::Username, USER);
                self.field(SignInField::Password, PASSWORD);
                self.app.world_mut().write_message(SubmitSignIn);
            }
            UserAction::SignInSso => {
                self.field(SignInField::Homeserver, HOMESERVER);
                self.app.world_mut().write_message(SubmitSso);
            }
            UserAction::OpenRoom => {
                self.app.world_mut().write_message(OpenRoomRequested {
                    room_id: ROOM.to_owned(),
                });
            }
            UserAction::SignOut => {
                self.app.world_mut().write_message(SignOutRequested);
            }
            _ => return Ok(Drive::NotDriven("the Bevy harness does not drive it yet")),
        }
        let expected = expected_request(action).map_err(str::to_owned)?;
        self.until(expected, |gui| gui.port.requests().contains(&expected))?;
        // Let the room finish opening, so nothing is left running when the app drops.
        if action == UserAction::OpenRoom {
            self.until("the room to open", |gui| {
                matches!(
                    gui.app.world().resource::<RoomOpenState>(),
                    RoomOpenState::Open(_)
                )
            })?;
        }
        Ok(Drive::Done)
    }

    fn take_requests(&mut self) -> Vec<&'static str> {
        self.port.take_requests()
    }
}

#[test]
fn bevy_drives_every_action_it_can_and_declines_the_rest_with_a_reason() {
    let coverage = actions_contract(Bevy::new).unwrap_or_else(|failures| panic!("{failures}"));
    let covered: Vec<_> = coverage.covered().map(UserAction::name).collect();
    assert_eq!(
        covered,
        ["SignInPassword", "SignInSso", "SignOut", "OpenRoom"]
    );
    for (action, why) in coverage.declined() {
        assert!(
            !why.is_empty(),
            "{} is declined without a reason",
            action.name()
        );
    }
}
