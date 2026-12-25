//! The game being played as the user's status (spec 021, B108), over the fake client.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use photon_api::commands::CommandsApi as _;
use photon_api::profiles::{PresenceChoice, ProfileEdit, ProfilesApi};
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_api::settings::{Control, Edit, SettingsApi};
use photon_client::fake::{FakeClient, Operation};
use photon_core::settings::{MemoryStorage, SettingsService};
use photon_core::{Core, FakeCore, FakePort};
use photon_platform::BoxFuture;
use photon_platform::games::{Game, GameSink, GameWatch, Watching};
use photon_platform::music::{MusicSink, MusicWatch, Track};
use serde_json::{Value, json};
use support::{SECRET, USER, fake_client, signed_in};

const STATUS: &str = "org.matrix.msc4426.status";

#[derive(Default)]
struct Steam {
    sink: Mutex<Option<GameSink>>,
    watches: Arc<AtomicUsize>,
}

struct Watch(Arc<AtomicUsize>);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl GameWatch for Steam {
    fn watch(&self, on_change: GameSink) -> Watching {
        *self.sink.lock().unwrap() = Some(on_change);
        self.watches.fetch_add(1, Ordering::SeqCst);
        Box::new(Watch(Arc::clone(&self.watches)))
    }

    fn now(&self) -> BoxFuture<'static, Option<Game>> {
        let game = Game {
            name: "Celeste".to_owned(),
            app: 504_230,
        };
        Box::pin(std::future::ready(Some(game)))
    }
}

impl Steam {
    fn plays(&self, game: Option<&str>) {
        let sink = self.sink.lock().unwrap().clone().expect("a watch");
        sink(game.map(str::to_owned));
    }

    fn watched(&self) -> usize {
        self.watches.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct Player {
    sink: Mutex<Option<MusicSink>>,
    watches: Arc<AtomicUsize>,
}

impl MusicWatch for Player {
    fn watch(&self, on_change: MusicSink) -> Watching {
        *self.sink.lock().unwrap() = Some(on_change);
        self.watches.fetch_add(1, Ordering::SeqCst);
        Box::new(Watch(Arc::clone(&self.watches)))
    }
}

impl Player {
    fn plays(&self, track: Option<(&str, &str)>) {
        let sink = self.sink.lock().unwrap().clone().expect("a watch");
        sink(track.map(|(title, artist)| Track {
            title: title.to_owned(),
            artist: artist.to_owned(),
        }));
    }
}

struct Photon {
    core: FakeCore,
    steam: Arc<Steam>,
    player: Arc<Player>,
    client: FakeClient,
    session: Session<SignedIn>,
}

/// Photon over `client` and the settings files of `disk`.
fn start(client: &FakeClient, disk: &Arc<MemoryStorage>) -> Photon {
    let settings = SettingsService::new(disk.clone(), Some("/settings".into()), || {});
    let (core, entry) = Core::new(FakePort::new(client.clone()));
    let core = core.with_settings(settings);
    let steam = Arc::new(Steam::default());
    let player = Arc::new(Player::default());
    core.use_games(
        steam.clone(),
        Arc::new(|task| {
            tokio::spawn(task);
        }),
    );
    core.use_music(
        player.clone(),
        Arc::new(|task| {
            tokio::spawn(task);
        }),
    );
    let session = signed_in(&core, entry, USER, SECRET);
    Photon {
        core,
        steam,
        player,
        client: client.clone(),
        session,
    }
}

impl Photon {
    /// Photon with the switch on.
    fn showing() -> Self {
        let photon = start(&account(), &Arc::default());
        photon.switch(true);
        photon
    }

    fn show_music(&self, on: bool) {
        self.core
            .edit_setting("activity", "show-music", Edit::Toggle(on))
            .expect("the switch");
    }

    fn switch(&self, on: bool) {
        self.core
            .edit_setting("activity", "show-game", Edit::Toggle(on))
            .expect("the switch");
    }

    async fn status(&self) -> Option<Value> {
        settle().await;
        status(&self.client).await
    }

    async fn write(&self, text: &str) {
        let status = ProfileEdit::Status {
            emoji: None,
            text: Some(text.to_owned()),
        };
        self.core.save_profile(&self.session, status).await.expect("saved");
    }
}

fn account() -> FakeClient {
    let profile = json!({ "displayname": "Me" });
    fake_client().with_profile(USER, profile.as_object().cloned().expect("an object"))
}

async fn status(client: &FakeClient) -> Option<Value> {
    let profile = client.profile(USER).await.expect("a profile");
    profile.get(STATUS).cloned()
}

#[allow(clippy::unnecessary_wraps, reason = "compared with a status there may be none of")]
fn playing(game: &str) -> Option<Value> {
    Some(json!({ "emoji": "🎮", "text": format!("Playing {game}") }))
}

/// Let what was spawned run; the clock is paused, so this takes no time.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

#[tokio::test(start_paused = true)]
async fn nothing_is_watched_or_shown_until_the_switch_is_on() {
    let photon = start(&account(), &Arc::default());
    let vm = photon.core.settings().snapshot();
    let page = vm.pages.iter().find(|page| page.info.id == "activity");
    let row = page.and_then(|page| page.rows.first()).expect("the row");
    assert!(matches!(row.control, Control::Toggle(false)));
    assert_eq!(photon.steam.watched(), 0);

    photon.switch(true);
    photon.switch(true);
    assert_eq!(photon.steam.watched(), 1);
    assert_eq!(photon.status().await, None);
}

#[tokio::test(start_paused = true)]
async fn the_status_follows_the_game_and_goes_with_it() {
    let photon = Photon::showing();
    photon.steam.plays(Some("Celeste"));
    assert_eq!(photon.status().await, playing("Celeste"));
    photon.steam.plays(Some("Half-Life"));
    assert_eq!(photon.status().await, playing("Half-Life"));
    photon.steam.plays(None);
    assert_eq!(photon.status().await, None);
}

#[tokio::test(start_paused = true)]
async fn switching_it_off_takes_the_status_away() {
    let photon = Photon::showing();
    photon.steam.plays(Some("Celeste"));
    assert_eq!(photon.status().await, playing("Celeste"));
    photon.switch(false);
    assert_eq!(photon.steam.watched(), 0);
    assert_eq!(photon.status().await, None);
}

#[tokio::test(start_paused = true)]
async fn a_status_the_user_wrote_stays() {
    let photon = Photon::showing();
    let mine = Some(json!({ "emoji": "", "text": "On holiday" }));
    photon.write("On holiday").await;
    photon.steam.plays(Some("Celeste"));
    assert_eq!(photon.status().await, mine);
    photon.steam.plays(None);
    assert_eq!(photon.status().await, mine);
}

#[tokio::test(start_paused = true)]
async fn a_status_written_during_the_game_outlives_it() {
    let photon = Photon::showing();
    photon.steam.plays(Some("Celeste"));
    assert_eq!(photon.status().await, playing("Celeste"));
    photon.write("Nearly there").await;
    photon.steam.plays(None);
    assert_eq!(
        photon.status().await,
        Some(json!({ "emoji": "", "text": "Nearly there" }))
    );
}

#[tokio::test(start_paused = true)]
async fn nothing_shows_while_invisible() {
    let photon = Photon::showing();
    photon.steam.plays(Some("Celeste"));
    settle().await;
    let choose = |choice| photon.core.set_presence(&photon.session, choice);
    choose(PresenceChoice::Invisible).await;
    assert_eq!(photon.status().await, None);
    choose(PresenceChoice::Online).await;
    assert_eq!(photon.status().await, playing("Celeste"));
}

#[tokio::test(start_paused = true)]
async fn a_status_the_server_refused_is_sent_again() {
    let photon = Photon::showing();
    photon.client.fail_next(Operation::SaveProfile, "busy");
    photon.steam.plays(Some("Celeste"));
    assert_eq!(photon.status().await, None);
    tokio::time::sleep(Duration::from_secs(31)).await;
    assert_eq!(photon.status().await, playing("Celeste"));

    // And one that could not be taken away.
    photon.client.fail_next(Operation::SaveProfile, "busy");
    photon.steam.plays(None);
    assert_eq!(photon.status().await, playing("Celeste"));
    tokio::time::sleep(Duration::from_secs(31)).await;
    assert_eq!(photon.status().await, None);
}

#[tokio::test(start_paused = true)]
async fn quitting_takes_the_status_away() {
    let photon = Photon::showing();
    assert!(photon.core.stop_playing().is_none(), "nothing to do");
    let photon = Photon::showing();
    photon.steam.plays(Some("Celeste"));
    assert_eq!(photon.status().await, playing("Celeste"));
    photon.core.stop_playing().expect("the status to remove").await;
    assert_eq!(photon.status().await, None);
}

#[tokio::test(start_paused = true)]
async fn signing_out_takes_the_status_away_first() {
    let Photon {
        core,
        steam,
        client,
        session,
        ..
    } = Photon::showing();
    steam.plays(Some("Celeste"));
    settle().await;
    let signed_out = core.sign_out(session).await;
    assert!(signed_out.failure.is_none());
    // Only a signed-in client may read a profile.
    let session = signed_in(&core, signed_out.session, USER, SECRET);
    assert_eq!(status(&client).await, None);
    settle().await;
    assert_eq!(status(&client).await, playing("Celeste"), "it still runs");
    drop(session);
}

#[tokio::test(start_paused = true)]
async fn what_a_crash_left_behind_goes_at_the_next_start() {
    let (client, disk) = (account(), Arc::default());
    let photon = start(&client, &disk);
    photon.switch(true);
    photon.steam.plays(Some("Celeste"));
    assert_eq!(photon.status().await, playing("Celeste"));
    let left = client.profile(USER).await.expect("a profile");
    drop(photon);

    let photon = start(&fake_client().with_profile(USER, left), &disk);
    assert_eq!(photon.steam.watched(), 1, "the switch holds");
    assert_eq!(photon.status().await, None);
}

#[tokio::test(start_paused = true)]
async fn a_long_name_is_cut_to_what_a_status_holds() {
    let photon = Photon::showing();
    photon.steam.plays(Some(&"é".repeat(300)));
    let status = photon.status().await.expect("a status");
    let text = status.get("text").and_then(Value::as_str).expect("text");
    assert!(text.starts_with("Playing é") && text.len() > 250 && text.len() <= 256);
}

#[allow(clippy::unnecessary_wraps, reason = "compared with a status there may be none of")]
fn listening(to: &str) -> Option<Value> {
    Some(json!({ "emoji": "🎵", "text": format!("Listening to {to}") }))
}

/// Longer than a track has to play before it is told.
async fn a_while() {
    tokio::time::sleep(Duration::from_secs(11)).await;
}

#[tokio::test(start_paused = true)]
async fn nothing_listens_for_music_until_its_own_switch_is_on() {
    let photon = Photon::showing();
    assert_eq!(photon.player.watches.load(Ordering::SeqCst), 0);
    photon.show_music(true);
    assert_eq!(photon.player.watches.load(Ordering::SeqCst), 1);
    photon.player.plays(Some(("Resurrections", "Lena Raine")));
    a_while().await;
    assert_eq!(photon.status().await, listening("Resurrections by Lena Raine"));
    photon.show_music(false);
    assert_eq!(photon.player.watches.load(Ordering::SeqCst), 0);
    assert_eq!(photon.status().await, None);
    assert_eq!(photon.steam.watched(), 1, "the other switch holds");
}

#[tokio::test(start_paused = true)]
async fn a_track_is_told_once_it_has_played_for_a_while() {
    let photon = Photon::showing();
    photon.show_music(true);
    photon.player.plays(Some(("One", "A")));
    assert_eq!(photon.status().await, None);
    photon.player.plays(Some(("Two", "B")));
    a_while().await;
    assert_eq!(photon.status().await, listening("Two by B"));

    // The gap between two tracks is none.
    photon.player.plays(None);
    assert_eq!(photon.status().await, listening("Two by B"));
    photon.player.plays(Some(("Three", "C")));
    a_while().await;
    assert_eq!(photon.status().await, listening("Three by C"));
    photon.player.plays(None);
    a_while().await;
    assert_eq!(photon.status().await, None);
}

#[tokio::test(start_paused = true)]
async fn music_still_settling_when_switched_off_is_not_told() {
    let photon = Photon::showing();
    photon.show_music(true);
    photon.player.plays(Some(("One", "A")));
    photon.show_music(false);
    a_while().await;
    assert_eq!(photon.status().await, None);
}

#[tokio::test(start_paused = true)]
async fn a_game_goes_before_music_which_comes_back_after_it() {
    let photon = Photon::showing();
    photon.show_music(true);
    photon.player.plays(Some(("One", "A")));
    a_while().await;
    photon.steam.plays(Some("Celeste"));
    assert_eq!(photon.status().await, playing("Celeste"));
    photon.steam.plays(None);
    assert_eq!(photon.status().await, listening("One by A"));
}

#[tokio::test(start_paused = true)]
async fn a_status_the_user_wrote_stays_whatever_plays() {
    let photon = Photon::showing();
    photon.show_music(true);
    photon.write("On holiday").await;
    photon.player.plays(Some(("One", "A")));
    a_while().await;
    let mine = Some(json!({ "emoji": "", "text": "On holiday" }));
    assert_eq!(photon.status().await, mine);
}

#[tokio::test]
async fn people_can_be_asked_to_the_game_also_when_others_do_not_see_it() {
    let photon = start(&account(), &Arc::default());
    assert_eq!(photon.steam.watched(), 0);
    assert_eq!(
        photon.core.play_invite("").await.as_deref(),
        Some("Come and play Celeste with me! https://store.steampowered.com/app/504230")
    );
}
