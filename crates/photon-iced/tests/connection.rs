//! Opening a person's card asks the core how they reach this device, and closing it stops.

mod support;

use photon_api::connection::ConnectionVm;
use photon_api::connection::MEASURING;
use photon_api::connection::NOTHING;
use photon_api::ids::UserId;
use photon_iced::shell::Message;
use photon_iced::stage::StageMsg;
use photon_platform::call_media::ParticipantId;
use support::click;
use support::client;
use support::room;
use support::send;
use support::settle_shows;
use support::shell_core_port;
use support::shows;

const GENERAL: &str = "!general:example.org";
const BOB: &str = "@bob:example.org";

#[test]
fn an_open_card_is_measured_until_it_closes() {
    let busy = photon_client::RoomSummary {
        call: vec![photon_client::CallMember {
            user_id: BOB.to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room(GENERAL, "General")
    };
    let (mut shell, core, _port) = shell_core_port(client().with_room(busy, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    let mut detail = core.calls().detail().1;
    detail.members.others.push(ParticipantId {
        user_id: BOB.to_owned(),
        device_id: "BOBDEVICE".to_owned(),
    });
    core.calls().publish_detail(detail);
    settle_shows(&mut shell, "bob");
    let connection = core.calls().connection();
    assert_eq!(connection.watched(), None);

    let bob = UserId::new(BOB);
    let card = || Message::Stage(StageMsg::ToggleMenu(bob.clone()));
    send(&mut shell, card());
    assert_eq!(connection.watched().as_ref(), Some(&bob));
    assert!(shows(&shell, MEASURING));

    connection.answer(ConnectionVm {
        user: bob.clone(),
        own: false,
        unmeasured: false,
        tracks: Vec::new(),
        round_trip_ms: None,
    });
    settle_shows(&mut shell, NOTHING);

    send(&mut shell, card());
    assert_eq!(connection.watched(), None);
}
