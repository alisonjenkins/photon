//! A profile card's picture and banner, headless, against the client fake: opening the card
//! fetches both, a card without them asks for nothing, and closing the card lets them go.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used
)]

use std::io::Cursor;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use photon_client::fake::FakeClient;
use photon_client::{Membership, RoomMember, RoomSummary, UnreadCounts};
use photon_api::timeline::TimelineApi;
use photon_bevy::client_bridge::{
    ClientHandle, CloseProfileRequested, OpenRoomRequested, RoomOpenState, SessionControl,
};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;
use photon_bevy::ui::media::MediaState;
use photon_bevy::ui::profile::{CardAvatar, CardBanner, CardPictures, ProfileClicked};
use serde_json::json;

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";
const BOB: &str = "@bob:example.org";
const CAT: &str = "@cat:example.org";
const ROOM: &str = "!a:example.org";
const FACE: &str = "mxc://example.org/face";
const BANNER: &str = "mxc://example.org/banner";

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(width, height, image::Rgba([200, 80, 40, 255]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode test png");
    bytes
}

fn member(user_id: &str) -> RoomMember {
    RoomMember {
        power_level: 0,
        user_id: user_id.to_owned(),
        display_name: None,
        avatar: None,
    }
}

fn fake() -> FakeClient {
    let serde_json::Value::Object(bob) = json!({
        "displayname": "Bob",
        "avatar_url": FACE,
        "com.alisonjenkins.photon.banner": BANNER,
    }) else {
        panic!("an object");
    };
    let serde_json::Value::Object(cat) = json!({ "displayname": "Cat" }) else {
        panic!("an object");
    };
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(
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
        )
        .with_members(ROOM, vec![member(USER), member(BOB), member(CAT)])
        .with_profile(BOB, bob)
        .with_profile(CAT, cat);
    client.set_media(FACE, png(400, 400));
    client.set_media(BANNER, png(1200, 400));
    client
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

fn signed_in_app(client: &FakeClient) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        RuntimePlugin,
        ChatLogicPlugin,
    ))
    .init_asset::<Image>()
    .insert_resource(ClientHandle::new(Arc::new(FakePort::new(client.clone()))))
    .init_resource::<ButtonInput<KeyCode>>();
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

fn open_card(app: &mut App, user: &str) {
    let user_id = app
        .world()
        .resource::<ClientHandle>()
        .core()
        .parse_user_id(user)
        .expect("a user id");
    app.world_mut().write_message(ProfileClicked { user_id });
    assert!(
        run_until(app, |w| w
            .resource::<BevyFrontend>()
            .shown_profile()
            .is_some_and(|card| !card.loading)),
        "the card never finished loading"
    );
}

fn ready(state: Option<&MediaState>) -> Option<Handle<Image>> {
    match state {
        Some(MediaState::Ready(handle)) => Some(handle.clone()),
        _ => None,
    }
}

fn size(app: &App, handle: &Handle<Image>) -> UVec2 {
    app.world()
        .resource::<Assets<Image>>()
        .get(handle)
        .expect("stored")
        .size()
}

#[test]
fn a_card_shows_their_picture_as_a_small_square_and_their_banner_wide() {
    let client = fake();
    let mut app = signed_in_app(&client);
    open_card(&mut app, BOB);

    assert!(
        run_until(&mut app, |w| {
            let pictures = w.resource::<CardPictures>();
            ready(pictures.avatar()).is_some() && ready(pictures.banner()).is_some()
        }),
        "the card's pictures never arrived"
    );
    let pictures = app.world().resource::<CardPictures>();
    let avatar = ready(pictures.avatar()).expect("a picture");
    let banner = ready(pictures.banner()).expect("a banner");
    let side = photon_core::media::AVATAR_SIDE;
    let face = size(&app, &avatar);
    assert!(face.x <= side && face.y <= side, "picture is {face}");
    let wide = size(&app, &banner);
    assert!(wide.x > wide.y, "the banner lost its shape: {wide}");
}

#[test]
fn the_card_nodes_show_the_pictures_and_hide_without_them() {
    let client = fake();
    let mut app = signed_in_app(&client);
    let avatar_node = app.world_mut().spawn((Node::default(), CardAvatar)).id();
    let banner_node = app.world_mut().spawn((Node::default(), CardBanner)).id();
    let shown = |w: &World, node: Entity| {
        w.get::<Node>(node).expect("a node").display == Display::Flex
            && w.get::<ImageNode>(node).is_some()
    };

    open_card(&mut app, BOB);
    assert!(
        run_until(&mut app, |w| shown(w, avatar_node) && shown(w, banner_node)),
        "the card never drew its pictures"
    );

    open_card(&mut app, CAT);
    assert!(
        run_until(&mut app, |w| !shown(w, avatar_node)
            && !shown(w, banner_node)),
        "a card without pictures still shows the last ones"
    );
    let pictures = app.world().resource::<CardPictures>();
    assert!(pictures.avatar().is_none() && pictures.banner().is_none());
}

#[test]
fn closing_the_card_lets_its_pictures_go() {
    let client = fake();
    let mut app = signed_in_app(&client);
    open_card(&mut app, BOB);
    assert!(run_until(&mut app, |w| ready(
        w.resource::<CardPictures>().avatar()
    )
    .is_some()));

    app.world_mut().write_message(CloseProfileRequested);
    assert!(
        run_until(&mut app, |w| {
            let pictures = w.resource::<CardPictures>();
            pictures.avatar().is_none() && pictures.banner().is_none()
        }),
        "the closed card kept its pictures"
    );
}
