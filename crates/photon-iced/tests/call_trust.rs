//! Who in the call is verified (spec 021 B18): the badge on a tile, and the card of a person.

mod support;

use photon_api::UserId;
use photon_api::call_trust::CallTrust;
use photon_core::FakeCore;
use photon_core::FakePort;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::stage::StageMsg;
use photon_iced::stage::VERIFY;
use support::click;
use support::client;
use support::room;
use support::send;
use support::settle_shows;
use support::shell_with_port;
use support::shows;

const BOB: &str = "@bob:example.org";
const PHONE: &str = "PHONE";

/// In a call with Bob, who is on a device with `trust`.
fn in_a_call(trust: CallTrust) -> (Shell<FakeCore>, FakePort) {
    let busy = photon_client::RoomSummary {
        call: vec![photon_client::CallMember {
            user_id: BOB.to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room("!general:example.org", "General")
    };
    let (mut shell, port) = shell_with_port(client().with_room(busy, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    port.set_call_trust(BOB, PHONE, trust);
    port.set_call_devices(&[(BOB, PHONE)]);
    settle_shows(&mut shell, "bob");
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

fn open_card(shell: &mut Shell<FakeCore>) {
    let card = StageMsg::ToggleMenu(UserId::new(BOB));
    send(shell, Message::Stage(card));
}

#[test]
fn someone_never_verified_has_no_badge_and_can_be_verified_from_their_card() {
    let (mut shell, _) = in_a_call(CallTrust::Unverified);
    assert!(!shows(&shell, "Unverified device") && !shows(&shell, "Identity changed"));
    open_card(&mut shell);
    assert!(shows(&shell, CallTrust::Unverified.label()));
    click(&mut shell, VERIFY);
    assert!(!shows(&shell, VERIFY), "the card stayed open");
    send(&mut shell, Message::CoreChanged);
    let vm = photon_api::encryption::EncryptionApi::encryption(shell.core().as_ref()).snapshot();
    let session = vm.verification.session.as_ref();
    assert_eq!(session.map(|session| session.other_user_id.as_str()), Some(BOB));
}

#[test]
fn a_verified_person_says_so_and_offers_nothing() {
    let (mut shell, _) = in_a_call(CallTrust::Verified);
    open_card(&mut shell);
    assert!(shows(&shell, CallTrust::Verified.label()));
    assert!(!shows(&shell, VERIFY));
}

#[test]
fn an_unverified_device_is_told_on_the_tile_and_is_not_the_users_to_verify() {
    let (mut shell, _) = in_a_call(CallTrust::UnsignedDevice);
    assert!(shows(&shell, "Unverified device"));
    open_card(&mut shell);
    assert!(shows(&shell, CallTrust::UnsignedDevice.label()));
    assert!(!shows(&shell, VERIFY));
}

#[test]
fn an_identity_that_changes_during_the_call_is_told_at_once() {
    let (mut shell, port) = in_a_call(CallTrust::Verified);
    assert!(!shows(&shell, "Identity changed"));
    port.set_call_trust(BOB, PHONE, CallTrust::IdentityChanged);
    send(&mut shell, Message::CoreChanged);
    settle_shows(&mut shell, "Identity changed");
}
