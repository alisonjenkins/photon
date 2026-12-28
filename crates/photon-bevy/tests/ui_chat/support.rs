//! Imports and helpers shared by every `ui_chat` module.
#![allow(
    unused_imports,
    reason = "each module takes what it needs from the shared set"
)]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

pub use std::sync::Arc;
pub use std::time::{Duration, Instant};

pub use bevy::input_focus::{FocusCause, InputFocus};
pub use bevy::prelude::*;
pub use bevy::text::EditableText;
pub use photon_client::fake::{FakeClient, Operation};
pub use photon_client::{
    CallMember, Decryption, EventItem, EventRef, ItemBody, ItemContent, Media, Membership,
    Reaction, RoomSummary, SendState, Sender, TimelineItem, UnreadCounts,
};
pub use photon_api::rooms::UnreadBadge;
pub use photon_bevy::client_bridge::{
    ClientHandle, CloseThreadRequested, HistoryState, LoadOlderRequested, OpenRoomRequested,
    OpenThreadRequested, OutgoingState, ReadReceiptState, RoomOpenState, SendFileRequested,
    SendMessageRequested, SessionControl, SessionShown, SignInError, ThreadRef, ThreadState,
    TimelineState, ToggleReactionRequested, TypingState,
};
pub use photon_bevy::client_port::{ClientPortError, FakePort, Password, PasswordSignIn};
pub use photon_bevy::frontend::BevyFrontend;
pub use photon_bevy::runtime::RuntimePlugin;
pub use photon_bevy::ui::ChatLogicPlugin;
pub use photon_bevy::ui::composer::{ComposerInput, compose, composer_notice, placeholder};
pub use photon_bevy::ui::delete::{CancelDelete, Delete, DeleteRequested, PendingDelete};
pub use photon_bevy::ui::edit::{CancelEdit, Edit, EditDraft, EditRequested};
pub use photon_bevy::ui::emoji_picker::{
    EmojiPicker, EmojiSearchField, JumpToSection, OpenEmojiPickerRequested, PickEmoji, Section,
};
pub use photon_bevy::ui::focus::{FocusStop, OpenPanels, UiFocus};
pub use photon_bevy::ui::focus_ring::{FocusRingViewPlugin, ring};
pub use photon_bevy::ui::reply::{CancelReply, Reply, ReplyDraft, ReplyRequested};
pub use photon_bevy::ui::room_list::{RoomNav, RoomSelection, call_names, moved_to, row_label};
pub use photon_bevy::ui::save_diagnostics::SaveDiagnostics;
pub use photon_bevy::ui::sign_in::{
    FormError, SignInField, SignInFormError, SubmitSignIn, SubmitSso,
};
pub use photon_bevy::ui::timeline::{self, TimelineView};

pub const USER: &str = "@tester1:example.org";
pub const PASSWORD: &str = "correct horse battery staple";

pub fn room(id: &str, name: &str, unread: u64) -> RoomSummary {
    RoomSummary {
        powers: photon_client::RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: name.to_owned(),
        encrypted: true,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts {
            messages: 0,
            notifications: unread,
            highlights: 0,
        },
        membership: Membership::Joined,
        kind: photon_client::RoomKind::Room,
    }
}

/// `summary` as the core's room list shows it to the GUI.
pub fn row(summary: &RoomSummary) -> photon_api::rooms::RoomRow {
    photon_core::row_of(summary)
}

pub fn fake() -> FakeClient {
    FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(room("!a:example.org", "General", 0), vec![])
        .with_room(room("!b:example.org", "Releases", 3), vec![])
}

pub fn app_over(client: &FakeClient) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin, ChatLogicPlugin))
        .insert_resource(ClientHandle::new(Arc::new(FakePort::new(client.clone()))));
    app
}

/// Update until `done` holds, at most five seconds, so a broken test fails instead of hanging.
pub fn run_until(app: &mut App, done: impl Fn(&World) -> bool) -> bool {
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

pub fn sign_in_request(user: &str, password: &str) -> PasswordSignIn {
    PasswordSignIn {
        homeserver: "https://example.org".to_owned(),
        username: user.to_owned(),
        password: Password::new(password.to_owned()),
    }
}

pub fn signed_in_app(client: &FakeClient) -> App {
    let mut app = app_over(client);
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(sign_in_request(USER, PASSWORD));
    })
    .expect("the bridge resources");
    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    app
}
