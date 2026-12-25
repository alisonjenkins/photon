//! Voice messages in the chat.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use photon_api::media::MediaKey;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
use photon_core::FakeCore;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::voice_messages::FAILED;
use photon_iced::voice_messages::VoiceMessageMsg;
use photon_platform::voice_player::HowToPlay;
use photon_platform::voice_player::TellVoice;
use photon_platform::voice_player::VoiceClip;
use photon_platform::voice_player::VoicePlayer;
use photon_platform::voice_player::VoiceProgress;
use photon_platform::voice_player::VoiceRun;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shows;

const HELLO: &str = "mxc://example.org/hello";
const NAME: &str = "Voice message.ogg";

/// Keeps what tells of the last thing played.
#[derive(Default)]
struct Recorder(Mutex<Option<TellVoice>>);

impl VoicePlayer for Recorder {
    fn play(&self, _: VoiceClip, _: HowToPlay, tell: TellVoice) -> VoiceRun {
        *self.0.lock().expect("not poisoned") = Some(tell);
        VoiceRun::default()
    }
}

/// An Ogg page holding `packet`.
fn page(packet: &[u8]) -> Vec<u8> {
    let mut page = b"OggS\0".to_vec();
    page.extend_from_slice(&[0; 21]);
    page.push(1);
    page.push(u8::try_from(packet.len()).expect("a short packet"));
    page.extend_from_slice(packet);
    page
}

/// Three seconds of 60 ms packets.
fn ogg() -> Vec<u8> {
    let head = page(b"OpusHead\x01\x01\0\0\x80\xbb\0\0\0\0\0");
    let mut file = [head, page(b"OpusTags")].concat();
    for _ in 0..50 {
        file.extend(page(&[3 << 3, 1, 2]));
    }
    file
}

/// General, open on a voice message, with `player` to play it.
fn opened(player: Option<Arc<Recorder>>) -> Shell<FakeCore> {
    let mut item = message_from_bob("v1", "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::Voice {
            name: NAME.to_owned(),
            size: Some(9),
            media: Media::plain(HELLO),
            length: Some(Duration::from_secs(65)),
            loudness: vec![100, 800, 300],
        };
    }
    let client = client().with_room(room("!general:example.org", "General"), vec![item]);
    client.set_media(HELLO, ogg());
    let (mut shell, _port) = support::shell_with_port(client);
    if let Some(player) = player {
        shell.core().use_voice_player(player);
    }
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

fn play(shell: &mut Shell<FakeCore>, from: Option<Duration>) {
    let key = MediaKey::new(HELLO);
    send(
        shell,
        Message::VoiceMessage(VoiceMessageMsg::Play { key, from }),
    );
}

#[test]
fn a_voice_message_shows_its_time_and_how_far_it_is() {
    let player = Arc::new(Recorder::default());
    let mut shell = opened(Some(Arc::clone(&player)));
    assert!(shows(&shell, "1:05"), "as long as the sender said");
    assert!(!shows(&shell, NAME));
    play(&mut shell, None);
    assert!(shows(&shell, "0:00 / 0:03"), "as long as it is");
    let tell = player.0.lock().expect("not poisoned").clone();
    let tell = tell.expect("it was played");
    tell(VoiceProgress::At(Duration::from_secs(2)));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "0:02 / 0:03"));
    send(&mut shell, Message::VoiceMessage(VoiceMessageMsg::Pause));
    assert!(shows(&shell, "0:02 / 0:03"));
    play(&mut shell, Some(Duration::from_secs(1)));
    assert!(shows(&shell, "0:01 / 0:03"));
}

#[test]
fn a_press_changes_the_speed_of_all_voice_messages() {
    let mut shell = opened(Some(Arc::default()));
    click(&mut shell, "1×");
    click(&mut shell, "1.5×");
    assert!(shows(&shell, "2×"));
    click(&mut shell, "2×");
    assert!(shows(&shell, "1×"));
}

#[test]
fn one_that_will_not_play_says_so() {
    let player = Arc::new(Recorder::default());
    let mut shell = opened(Some(Arc::clone(&player)));
    play(&mut shell, None);
    let tell = player.0.lock().expect("not poisoned").clone();
    tell.expect("it was played")(VoiceProgress::Failed);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, FAILED));
}

#[test]
fn it_is_a_file_where_it_cannot_play() {
    let shell = opened(None);
    assert!(shows(&shell, NAME));
    assert!(!shows(&shell, "1:05"));
}
