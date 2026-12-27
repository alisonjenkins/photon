//! Videos in the chat.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::timeline::TimelineApi;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
use photon_client::ShowMedia;
use photon_core::FakeCore;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::video_messages::CLOSE;
use photon_iced::video_messages::FAILED;
use photon_iced::video_messages::LARGER;
use photon_iced::video_messages::VideoMsg;
use photon_platform::FrameSlot;
use photon_platform::video_player::VideoClip;
use photon_platform::video_player::VideoPlayer;
use photon_platform::voice_player::TellVoice;
use photon_platform::voice_player::VoiceProgress;
use photon_platform::voice_player::VoiceRun;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shows;

const CLIP: &str = "mxc://example.org/clip";
/// The still picture its sender sent with it.
const POSTER: &str = "mxc://example.org/poster";
const NAME: &str = "clip.mp4";
const CAPTION: &str = "Look at this";

/// Keeps from where each was played, and what tells of the last.
#[derive(Default)]
struct Recorder {
    starts: Mutex<Vec<Duration>>,
    tell: Mutex<Option<TellVoice>>,
}

impl VideoPlayer for Recorder {
    fn play(&self, _: VideoClip, from: Duration, _: FrameSlot, tell: TellVoice) -> VoiceRun {
        self.starts.lock().expect("not poisoned").push(from);
        *self.tell.lock().expect("not poisoned") = Some(tell);
        VoiceRun::default()
    }
}

impl Recorder {
    fn tell(&self, progress: VoiceProgress) {
        let tell = self.tell.lock().expect("not poisoned").clone();
        tell.expect("it was played")(progress);
    }

    fn starts(&self) -> Vec<Duration> {
        self.starts.lock().expect("not poisoned").clone()
    }
}

/// General, open on a video, with `player` to play it.
fn opened(player: Option<Arc<Recorder>>) -> Shell<FakeCore> {
    opened_showing(player, ShowMedia::Always)
}

/// The same for an account that chose `choice`.
fn opened_showing(player: Option<Arc<Recorder>>, choice: ShowMedia) -> Shell<FakeCore> {
    let video = ItemContent::Video {
        name: NAME.to_owned(),
        caption: Some(CAPTION.to_owned()),
        size: Some(9),
        media: Media::plain_with_thumbnail(CLIP, POSTER),
        width: Some(64),
        height: Some(48),
        length: Some(Duration::from_secs(65)),
    };
    let file = include_bytes!("../../photon-core/tests/data/small.mp4");
    opened_on(video, file, player, choice)
}

/// General, open on a message of `content`, whose file is `file`.
fn opened_on(
    content: ItemContent,
    file: &[u8],
    player: Option<Arc<Recorder>>,
    choice: ShowMedia,
) -> Shell<FakeCore> {
    let mut item = message_from_bob("v1", "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = content;
    }
    let client = client()
        .with_room(room("!general:example.org", "General"), vec![item])
        .with_show_media(choice);
    client.set_media(CLIP, file.to_vec());
    let (mut shell, _port) = support::shell_with_port(client);
    if let Some(player) = player {
        shell.core().use_video_player(player);
    }
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

fn play(shell: &mut Shell<FakeCore>) {
    send(shell, Message::Video(VideoMsg::Play(MediaKey::new(CLIP))));
}

#[test]
fn a_video_shows_its_time_and_how_far_it_is() {
    let player = Arc::new(Recorder::default());
    let mut shell = opened(Some(Arc::clone(&player)));
    assert!(shows(&shell, "1:05"), "as long as the sender said");
    assert!(shows(&shell, "clip.mp4: Look at this"));
    assert!(!shows(&shell, CAPTION), "said once");
    play(&mut shell);
    assert!(shows(&shell, "0:00 / 0:01"), "as long as it is");
    player.tell(VoiceProgress::At(Duration::from_secs(1)));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "0:01 / 0:01"));
    send(&mut shell, Message::Video(VideoMsg::Pause));
    assert!(shows(&shell, "0:01 / 0:01"));
}

#[test]
fn it_plays_from_where_the_bar_is_let_go() {
    let player = Arc::new(Recorder::default());
    let mut shell = opened(Some(Arc::clone(&player)));
    for ms in [100, 300, 200] {
        let to = Duration::from_millis(ms);
        let key = MediaKey::new(CLIP);
        send(&mut shell, Message::Video(VideoMsg::Move { key, to }));
    }
    assert!(player.starts().is_empty(), "the bar is still held");
    send(&mut shell, Message::Video(VideoMsg::Moved));
    send(&mut shell, Message::Video(VideoMsg::Moved));
    assert_eq!(player.starts(), [Duration::from_millis(200)]);
}

#[test]
fn one_that_will_not_play_says_so() {
    let player = Arc::new(Recorder::default());
    let mut shell = opened(Some(Arc::clone(&player)));
    play(&mut shell);
    player.tell(VoiceProgress::Failed);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, FAILED));
}

#[test]
fn a_song_has_its_own_play_button_and_time() {
    let player = Arc::new(Recorder::default());
    let song = ItemContent::Audio {
        name: "song.mp3".to_owned(),
        caption: None,
        size: Some(9),
        media: Media::plain(CLIP),
        length: Some(Duration::from_secs(65)),
    };
    let file = include_bytes!("../../photon-core/tests/data/song.mp3");
    let mut shell = opened_on(song, file, Some(Arc::clone(&player)), ShowMedia::Always);
    assert!(shows(&shell, "Audio: song.mp3") && shows(&shell, "1:05"));
    play(&mut shell);
    assert!(shows(&shell, "0:00 / 0:01"));
    assert_eq!(player.starts(), [Duration::ZERO]);
}

#[test]
fn it_is_a_file_where_it_cannot_play() {
    let shell = opened(None);
    assert!(shows(&shell, NAME) && shows(&shell, CAPTION));
    assert!(!shows(&shell, "1:05"));
}

#[test]
fn a_video_shown_larger_plays_and_goes_on_in_the_chat() {
    let player = Arc::new(Recorder::default());
    let mut shell = opened(Some(Arc::clone(&player)));
    click(&mut shell, LARGER);
    assert!(shows(&shell, CLOSE));
    assert_eq!(player.starts(), [Duration::ZERO], "it plays at once");

    let key = |shell: &mut Shell<FakeCore>, press| send(shell, Message::Video(press));
    key(&mut shell, VideoMsg::Toggle);
    key(&mut shell, VideoMsg::Toggle);
    assert_eq!(player.starts().len(), 2, "paused, then played again");
    key(&mut shell, VideoMsg::Skip { back: false });
    let end = player.starts().last().map(Duration::as_secs);
    assert_eq!(end, Some(1), "no further than its end");
    key(&mut shell, VideoMsg::Skip { back: true });
    assert_eq!(player.starts().last(), Some(&Duration::ZERO));

    let before = player.starts().len();
    click(&mut shell, CLOSE);
    assert!(!shows(&shell, CLOSE) && shows(&shell, LARGER));
    assert_eq!(player.starts().len(), before);
    key(&mut shell, VideoMsg::Toggle);
    assert_eq!(player.starts().len(), before, "the keys are the card's alone");
}

#[test]
fn the_larger_video_goes_with_its_message() {
    let mut shell = opened(Some(Arc::new(Recorder::default())));
    click(&mut shell, LARGER);
    shell.core().show_room(None);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, CLOSE));
}

#[test]
fn the_still_picture_of_a_covered_video_is_not_fetched() {
    for choice in [ShowMedia::Always, ShowMedia::Never] {
        let mut shell = opened_showing(Some(Arc::new(Recorder::default())), choice);
        assert!(shows(&shell, "1:05"), "{choice:?}: it can be played");
        support::draw(&mut shell);
        let held = shell.gui().pictures().get(&MediaKey::new(CLIP), PictureSize::Thumbnail);
        assert_eq!(held.is_some(), choice == ShowMedia::Always, "{choice:?}");
    }
}
