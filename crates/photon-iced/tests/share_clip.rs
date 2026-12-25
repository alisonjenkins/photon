//! Saving the last moments of the own share from the call bar (spec 021 B83).
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::time::Duration;
use std::time::Instant;

use photon_core::FakeCore;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_platform::call_media::TrackKind;
use photon_platform::codec::VideoCodec;
use support::click;
use support::client;
use support::room;
use support::send;
use support::shows;

/// Wait for what a task of its own brings on screen.
fn wait_for(shell: &mut Shell<FakeCore>, words: &str) {
    let from = Instant::now();
    while !shows(shell, words) {
        assert!(from.elapsed() < Duration::from_secs(5), "{words} never showed");
        std::thread::sleep(Duration::from_millis(10));
        send(shell, Message::CoreChanged);
    }
}

#[test]
fn a_live_share_can_be_saved_as_a_clip() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut shell, core, _) = support::shell_core_port(client().with_room(room("!general:example.org", "General"), Vec::new()));
    core.offer_clips(folder.path().to_owned());
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Voice call");
    wait_for(&mut shell, "In the call.");
    assert!(!shows(&shell, "Save clip"), "nothing is shared yet");
    click(&mut shell, "Share screen");
    wait_for(&mut shell, "Save clip");

    let clips = core.calls().clips();
    clips.size(640, 360);
    clips.sent(TrackKind::Screen, VideoCodec::Vp8, &[0, 1, 2]);
    click(&mut shell, "Save clip");
    wait_for(&mut shell, "Clip saved");
    let saved = std::fs::read_dir(folder.path()).expect("the folder").count();
    assert_eq!(saved, 1);

    click(&mut shell, "Stop sharing");
    wait_for(&mut shell, "Share screen");
    assert!(!shows(&shell, "Clip saved"));
}
