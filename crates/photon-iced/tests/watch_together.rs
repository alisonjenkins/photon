//! Watching a video of the chat together with the call (spec 021 B23), through the shell over
//! the fakes.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use photon_client::{ItemBody, ItemContent, Media};
use photon_core::call::watch_together::{Showing, WatchRequest, WatchStatus};
use photon_core::{FakeCallCommand, FakeCore, FakePort};
use photon_iced::shell::{Message, Shell};
use photon_platform::FrameSlot;
use photon_platform::video_player::{VideoClip, VideoPlayer};
use photon_platform::voice_player::{TellVoice, VoiceRun};
use support::{click, client, message_from_bob, room, send, settle_shows, shell_with_port, shows};

const ROOM: &str = "!general:example.org";
const CLIP: &str = "mxc://example.org/clip";
const EVENT: &str = "$v1";
const SHOW: &str = "Watch together";

struct Still;

impl VideoPlayer for Still {
    fn play(&self, _: VideoClip, _: Duration, _: FrameSlot, _: TellVoice) -> VoiceRun {
        VoiceRun::default()
    }
}

/// General, open on a video.
fn opened() -> (Shell<FakeCore>, FakePort) {
    let mut item = message_from_bob("v1", "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::Video {
            name: "clip.mp4".to_owned(),
            caption: None,
            size: Some(9),
            media: Media::plain(CLIP),
            width: Some(64),
            height: Some(48),
            length: Some(Duration::from_secs(1)),
        };
    }
    let client = client().with_room(room(ROOM, "General"), vec![item]);
    let file = include_bytes!("../../photon-core/tests/data/small.mp4");
    client.set_media(CLIP, file.to_vec());
    let (mut shell, port) = shell_with_port(client);
    shell.core().use_video_player(Arc::new(Still));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

fn in_call() -> (Shell<FakeCore>, FakePort) {
    let (mut shell, port) = opened();
    settle_shows(&mut shell, "Voice call");
    click(&mut shell, "Voice call");
    settle_shows(&mut shell, "In the call.");
    (shell, port)
}

fn waiting() -> Showing {
    Showing {
        event_id: EVENT.to_owned(),
        playing: false,
        at: Duration::ZERO,
    }
}

/// The call says that `host` shows the video.
fn shown(shell: &Shell<FakeCore>, host: &str, hosting: bool, joined: bool) {
    let calls = shell.core().calls();
    let mut detail = calls.detail().1;
    detail.together = Some(WatchStatus {
        showing: waiting(),
        turn: 1,
        host: host.to_owned(),
        hosting,
        joined,
    });
    calls.publish_detail(detail);
}

fn asked(shell: &mut Shell<FakeCore>, port: &FakePort, wants: WatchRequest) {
    let wants = FakeCallCommand::WatchTogether(wants);
    support::settle_until(shell, "what was asked of the call", |_| {
        port.call_commands().contains(&wants)
    });
}

#[test]
fn a_video_can_be_shown_from_the_chat_while_a_call_is_up() {
    let (shell, _) = opened();
    assert!(!shows(&shell, SHOW));
    let (mut shell, port) = in_call();
    settle_shows(&mut shell, SHOW);
    click(&mut shell, SHOW);
    asked(&mut shell, &port, WatchRequest::Show(waiting()));
}

#[test]
fn what_somebody_shows_is_offered_and_can_be_left() {
    let (mut shell, port) = in_call();
    shown(&shell, "@amy:example.org", false, false);
    settle_shows(&mut shell, "amy shows clip.mp4");
    click(&mut shell, "Watch");
    asked(&mut shell, &port, WatchRequest::Join);
    shown(&shell, "@amy:example.org", false, true);
    settle_shows(&mut shell, "Stop watching");
    click(&mut shell, "Stop watching");
    asked(&mut shell, &port, WatchRequest::Leave);
}

#[test]
fn who_shows_it_is_told_that_it_stops_for_everyone() {
    let (mut shell, _port) = in_call();
    shown(&shell, "@me:example.org", true, true);
    settle_shows(&mut shell, "You show clip.mp4");
    assert!(shows(&shell, "Stop for everyone"));
}
