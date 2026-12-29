//! A link to a call: opening one leads to the check before joining, and never into the call by
//! itself; the call has a button that copies one.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_client::CallMember;
use photon_client::RoomSummary;
use photon_core::FakeCallCommand;
use photon_core::FakeCore;
use photon_core::FakePort;
use photon_core::device_check::CheckDevices;
use photon_iced::call::COPY_LINK;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::TimelineMsg;
use photon_platform::fake::FakeAudioDevices;
use photon_platform::fake::FakeCallEncoders;
use photon_platform::fake::FakeCamera;
use support::click;
use support::client;
use support::room;
use support::send;
use support::call_offers;
use support::settle_shows;
use support::shell_with_port;
use support::shows;

const CHECK: &str = "Check your camera and microphone";
const LINK: &str = "https://matrix.to/#/!general:example.org?via=example.org\
    &com.alisonjenkins.photon.call=!general:example.org";

/// A signed-in shell with no room open, and Amy in General's call if `goes_on`.
fn signed_in(goes_on: bool) -> (Shell<FakeCore>, FakePort) {
    let amy = CallMember {
        user_id: "@amy:example.org".to_owned(),
        display_name: Some("Amy".to_owned()),
        avatar: None,
    };
    let general = RoomSummary {
        call: goes_on.then_some(amy).into_iter().collect(),
        ..room("!general:example.org", "General")
    };
    let (mut shell, port) = shell_with_port(client().with_room(general, Vec::new()));
    shell.core().device_checks().use_devices(CheckDevices {
        audio: Arc::new(FakeAudioDevices::default()),
        camera: Arc::new(FakeCamera::default()),
        encoders: Arc::new(FakeCallEncoders::new()),
    });
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

fn open_link(shell: &mut Shell<FakeCore>) {
    let link = Message::Timeline(TimelineMsg::OpenLink(LINK.into()));
    send(shell, link);
    send(shell, Message::CoreChanged);
}

fn joined(port: &FakePort) -> bool {
    port.call_commands()
        .iter()
        .any(|command| matches!(command, FakeCallCommand::Join { .. }))
}

#[test]
fn a_link_to_a_running_call_asks_before_joining() {
    let (mut shell, port) = signed_in(true);
    open_link(&mut shell);
    assert!(shows(&shell, CHECK));
    assert!(!joined(&port), "nobody is put in a call by a link");
}

#[test]
fn whoever_skips_the_check_still_presses_join() {
    let (mut shell, port) = signed_in(true);
    photon_api::device_check::DeviceCheckApi::skip_device_check(&**shell.core(), true);
    open_link(&mut shell);
    assert!(!joined(&port), "nobody is put in a call by a link");
    assert!(shows(&shell, "Join call"));
}

#[test]
fn a_link_to_a_call_that_ended_opens_the_room() {
    let (mut shell, port) = signed_in(false);
    open_link(&mut shell);
    assert!(!shows(&shell, CHECK), "it would start a new call");
    assert!(!joined(&port));
    assert!(shows(&shell, "Video call"));
}

#[test]
fn the_link_button_shows_only_in_a_call() {
    let (mut shell, _port) = signed_in(false);
    click(&mut shell, "General");
    assert!(!shows(&shell, "Call options"));
    click(&mut shell, "Video call");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Join now");
    settle_shows(&mut shell, "Call options");
    assert!(call_offers(&mut shell, COPY_LINK));
}
