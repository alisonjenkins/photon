//! The music that plays, from the players that tell the desktop (MPRIS, over D-Bus).
//!
//! Nothing polls: the thread sleeps until a player comes, goes or changes, and then asks each
//! what it plays. Browsers and video players tell the desktop too, and what is watched is
//! nobody's business, so only a program whose desktop file calls it a music player is asked. A
//! file without a title and an artist is not told of either: its name may be anything.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::Duration;

use futures_channel::oneshot;
use futures_lite::{StreamExt as _, future};
use photon_platform::games::Watching;
use photon_platform::music::{MusicSink, MusicWatch, Track};
use zbus::connection::Builder;
use zbus::proxy::{Builder as ProxyBuilder, CacheProperties, MethodFlags};
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant, block_on};

const BUS: [&str; 3] = [
    "org.freedesktop.DBus",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus",
];
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// Every player's name on the bus begins with this, and it says there what it is.
const PLAYERS: &str = "org.mpris.MediaPlayer2";
const PLAYER_PATH: &str = "/org/mpris/MediaPlayer2";
/// Where a player says what it plays.
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

/// How long a player gets to answer.
const PATIENCE: Duration = Duration::from_secs(2);

/// The music players of the desktop session.
#[derive(Debug)]
pub struct DesktopMusic {
    /// The folders with the desktop files of the installed programs, the user's own first.
    programs: Vec<PathBuf>,
}

impl DesktopMusic {
    #[must_use]
    pub fn new() -> Self {
        let shared = std::env::var_os("XDG_DATA_DIRS")
            .filter(|dirs| !dirs.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let programs = dirs::data_dir()
            .into_iter()
            .chain(std::env::split_paths(&shared))
            .map(|data| data.join("applications"))
            .collect();
        Self { programs }
    }
}

impl Default for DesktopMusic {
    fn default() -> Self {
        Self::new()
    }
}

/// Ends the thread that listens once dropped.
struct Stop(#[expect(dead_code, reason = "dropping it ends the watch")] oneshot::Sender<()>);

impl MusicWatch for DesktopMusic {
    fn watch(&self, on_change: MusicSink) -> Watching {
        let programs = self.programs.clone();
        let (stop, stopped) = oneshot::channel();
        let watch = move || {
            block_on(future::or(
                async {
                    let _ = stopped.await;
                },
                async {
                    let desktop = Builder::session().method_timeout(PATIENCE).build().await;
                    let followed = match desktop {
                        Ok(desktop) => follow(&desktop, &programs, &on_change).await,
                        Err(error) => Err(error),
                    };
                    match followed {
                        Ok(()) => tracing::info!("the desktop no longer tells which music plays"),
                        Err(error) => {
                            tracing::info!(%error, "the desktop does not tell which music plays");
                        }
                    }
                    // Whatever played last can no longer be known to.
                    on_change(None);
                },
            ));
        };
        if let Err(error) = std::thread::Builder::new()
            .name("photon-music".to_owned())
            .spawn(watch)
        {
            tracing::warn!(%error, "cannot listen for music");
        }
        Box::new(Stop(stop))
    }
}

/// Tells `on_change` of each change of the music until `desktop` goes away.
async fn follow(
    desktop: &Connection,
    programs: &[PathBuf],
    on_change: &MusicSink,
) -> zbus::Result<()> {
    let come_and_go = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(BUS[2])
        .member("NameOwnerChanged")
        .arg0ns(PLAYERS)
        .build()?;
    let change = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(PROPERTIES)
        .member("PropertiesChanged")
        .path(PLAYER_PATH)
        .arg(0, PLAYER)
        .build()?;
    let come_and_go = MessageStream::for_match_rule(come_and_go, desktop, None).await?;
    let changes = MessageStream::for_match_rule(change, desktop, None).await?;
    let mut news = pin!(come_and_go.or(changes));

    let mut told = None;
    loop {
        let playing = playing(desktop, programs).await?;
        if playing != told {
            on_change(playing.clone());
            told = playing;
        }
        if news.next().await.is_none() {
            return Ok(());
        }
        // A player tells of one new track in several signals: one look answers all that are in.
        while future::poll_once(news.next()).await.flatten().is_some() {}
    }
}

/// What the music players play now; of several, the first by name.
async fn playing(desktop: &Connection, programs: &[PathBuf]) -> zbus::Result<Option<Track>> {
    let mut players: Vec<String> = ask(desktop, BUS, "ListNames", &()).await?;
    players.retain(|name| {
        name.strip_prefix(PLAYERS)
            .is_some_and(|rest| rest.starts_with('.'))
    });
    players.sort_unstable();
    for player in players {
        let at = [player.as_str(), PLAYER_PATH, PROPERTIES];
        // One that has just gone, or does not answer, plays nothing.
        let entry: zbus::Result<OwnedVariant> =
            ask(desktop, at, "Get", &(PLAYERS, "DesktopEntry")).await;
        let Some(entry) = entry.ok().and_then(|entry| String::try_from(entry).ok()) else {
            continue;
        };
        if !plays_music(programs, &entry) {
            continue;
        }
        let says: zbus::Result<HashMap<String, OwnedVariant>> =
            ask(desktop, at, "GetAll", &(PLAYER,)).await;
        if let Some(track) = says.ok().and_then(track) {
            return Ok(Some(track));
        }
    }
    Ok(None)
}

/// The answer of the service, path and interface in `at` to `question`; asking starts nothing.
async fn ask<T>(
    desktop: &Connection,
    [service, path, interface]: [&str; 3],
    question: &str,
    about: &(impl zbus::export::serde::Serialize + zbus::zvariant::DynamicType + Sync),
) -> zbus::Result<T>
where
    T: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    let proxy = ProxyBuilder::<zbus::Proxy<'_>>::new(desktop)
        .destination(service)
        .path(path)
        .interface(interface)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    proxy
        .call_with_flags(question, MethodFlags::NO_AUTO_START, about)
        .await?
        .ok_or(zbus::Error::InvalidReply)
}

/// The track a player that `says` this plays, if it plays one with a title and an artist.
fn track(mut says: HashMap<String, OwnedVariant>) -> Option<Track> {
    let status = String::try_from(says.remove("PlaybackStatus")?).ok()?;
    if status != "Playing" {
        return None;
    }
    let mut about = HashMap::<String, OwnedVariant>::try_from(says.remove("Metadata")?).ok()?;
    let title = String::try_from(about.remove("xesam:title")?).ok()?;
    let artists = Vec::<String>::try_from(about.remove("xesam:artist")?).ok()?;
    let artist = artists.join(", ");
    (!title.trim().is_empty() && !artist.trim().is_empty()).then_some(Track { title, artist })
}

/// Whether the program with the desktop file `entry` in one of `programs` is a music player, and
/// neither a browser nor one for films.
fn plays_music(programs: &[PathBuf], entry: &str) -> bool {
    let name = entry.strip_suffix(".desktop").unwrap_or(entry);
    if name.is_empty() || name.contains('/') {
        return false;
    }
    // Some give their name in another case than their file has.
    [
        format!("{name}.desktop"),
        format!("{}.desktop", name.to_lowercase()),
    ]
    .iter()
    .find_map(|file| categories(programs, file))
    .is_some_and(|categories| {
        let has = |wanted: &str| categories.split(';').any(|one| one.trim() == wanted);
        (has("Music") || has("Audio")) && !["Video", "TV", "WebBrowser"].into_iter().any(has)
    })
}

/// The categories in the first of `programs` that holds `file`.
fn categories(programs: &[PathBuf], file: &str) -> Option<String> {
    let text = programs
        .iter()
        .find_map(|folder| std::fs::read_to_string(Path::new(folder).join(file)).ok())?;
    text.lines()
        .find_map(|line| {
            line.strip_prefix("Categories")?
                .trim_start()
                .strip_prefix('=')
        })
        .map(str::to_owned)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc::{Receiver, channel};
    use std::sync::{Arc, Mutex, PoisonError};

    use zbus::Variant;

    use super::*;

    const WAIT: Duration = Duration::from_secs(10);

    /// What the one player on the test's bus says.
    #[derive(Clone)]
    struct Says {
        entry: &'static str,
        status: &'static str,
        title: &'static str,
        artists: Vec<&'static str>,
    }

    impl Says {
        fn plays(title: &'static str) -> Self {
            Self {
                entry: "tunes",
                status: "Playing",
                title,
                artists: vec!["Lena Raine"],
            }
        }
    }

    type Shared = Arc<Mutex<Says>>;

    fn of(says: &Shared) -> Says {
        says.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The names on the bus.
    struct Bus(Vec<&'static str>);

    #[zbus::interface(name = "org.freedesktop.DBus")]
    impl Bus {
        fn list_names(&self) -> Vec<&str> {
            self.0.clone()
        }
    }

    struct Program(Shared);

    #[zbus::interface(name = "org.mpris.MediaPlayer2")]
    impl Program {
        #[zbus(property)]
        fn desktop_entry(&self) -> String {
            of(&self.0).entry.to_owned()
        }
    }

    struct Player(Shared);

    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Player {
        #[zbus(property)]
        fn playback_status(&self) -> String {
            of(&self.0).status.to_owned()
        }

        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, Variant<'static>> {
            let says = of(&self.0);
            HashMap::from([
                ("xesam:title".to_owned(), Variant::from(says.title)),
                ("xesam:artist".to_owned(), Variant::from(says.artists)),
            ])
        }
    }

    /// A folder with the desktop files of a music player, a film player and a browser.
    fn programs() -> tempfile::TempDir {
        let programs = tempfile::tempdir().expect("a folder");
        for (file, kinds) in [
            ("tunes", "GTK;AudioVideo;Audio;Player;"),
            ("films", "AudioVideo;Audio;Video;Player;"),
            ("browser", "Network;WebBrowser;Audio;"),
        ] {
            let text = format!("[Desktop Entry]\nName=A\nCategories={kinds}\n");
            std::fs::write(programs.path().join(format!("{file}.desktop")), text)
                .expect("a desktop file");
        }
        programs
    }

    /// Photon following a desktop with one player.
    struct Desktop {
        theirs: Connection,
        says: Shared,
        heard: Receiver<Option<Track>>,
        _programs: tempfile::TempDir,
    }

    impl Desktop {
        fn with(says: Says) -> Self {
            let programs = programs();
            let says = Arc::new(Mutex::new(says));
            let (ours, theirs) = UnixStream::pair().expect("a socket pair");
            let desktop = {
                let says = Arc::clone(&says);
                std::thread::spawn(move || {
                    let names = vec![BUS[0], "org.mpris.MediaPlayer2.tunes"];
                    block_on(async {
                        Builder::unix_stream(theirs)
                            .server(zbus::Guid::generate())
                            .p2p()
                            .serve_at(BUS[1], Bus(names))
                            .serve_at(PLAYER_PATH, Program(Arc::clone(&says)))
                            .serve_at(PLAYER_PATH, Player(says))
                            .build()
                            .await
                    })
                    .expect("the desktop's end")
                })
            };
            let photon = block_on(Builder::unix_stream(ours).p2p().build()).expect("Photon's end");
            let (tell, heard) = channel();
            let folders = vec![programs.path().to_owned()];
            std::thread::spawn(move || {
                let sink: MusicSink = Arc::new(move |track| {
                    let _ = tell.send(track);
                });
                let _ = block_on(follow(&photon, &folders, &sink));
            });
            Self {
                theirs: desktop.join().expect("the desktop runs"),
                says,
                heard,
                _programs: programs,
            }
        }

        fn now(&self, says: Says) {
            *self.says.lock().unwrap_or_else(PoisonError::into_inner) = says;
            let news = (
                PLAYER,
                HashMap::<&str, Variant<'_>>::new(),
                ["Metadata"].as_slice(),
            );
            block_on(self.theirs.emit_signal(
                None::<&str>,
                PLAYER_PATH,
                PROPERTIES,
                "PropertiesChanged",
                &news,
            ))
            .expect("the signal");
        }

        fn hears(&self) -> Option<Track> {
            self.heard.recv_timeout(WAIT).expect("news")
        }
    }

    fn by_lena(title: &str) -> Track {
        Track {
            title: title.to_owned(),
            artist: "Lena Raine".to_owned(),
        }
    }

    #[test]
    fn the_music_is_told_and_each_change_of_it() {
        let desktop = Desktop::with(Says::plays("Resurrections"));
        assert_eq!(desktop.hears(), Some(by_lena("Resurrections")));
        desktop.now(Says::plays("Reach for the Summit"));
        assert_eq!(desktop.hears(), Some(by_lena("Reach for the Summit")));
        desktop.now(Says {
            status: "Paused",
            ..Says::plays("Reach for the Summit")
        });
        assert_eq!(desktop.hears(), None);
    }

    #[test]
    fn what_a_browser_plays_is_not_told() {
        let desktop = Desktop::with(Says {
            entry: "browser",
            ..Says::plays("A page")
        });
        desktop.now(Says::plays("Resurrections"));
        // The first word is about the music, so the browser gave none.
        assert_eq!(desktop.hears(), Some(by_lena("Resurrections")));
    }

    #[test]
    fn a_file_without_a_title_or_an_artist_is_not_told() {
        let says = |title: &'static str, artists: Vec<&'static str>| {
            let about = HashMap::from([
                ("xesam:title", Variant::from(title)),
                ("xesam:artist", Variant::from(artists)),
            ]);
            [
                ("PlaybackStatus", Variant::from("Playing")),
                ("Metadata", Variant::from(about)),
            ]
            .into_iter()
            .map(|(name, value)| {
                let value = OwnedVariant::try_from(value).expect("a value");
                (name.to_owned(), value)
            })
            .collect::<HashMap<_, _>>()
        };
        assert_eq!(
            track(says("Song", vec!["Lena Raine"])),
            Some(by_lena("Song"))
        );
        assert_eq!(track(says("private.mp3", Vec::new())), None);
        assert_eq!(track(says("private.mp3", vec![""])), None);
        assert_eq!(track(says(" ", vec!["Lena Raine"])), None);
        assert_eq!(track(HashMap::new()), None);
    }

    #[test]
    fn only_a_music_player_is_asked() {
        let programs = programs();
        let folders = [programs.path().to_owned()];
        assert!(plays_music(&folders, "tunes"));
        for entry in ["films", "browser", "gone", "../tunes", "/tunes", ""] {
            assert!(!plays_music(&folders, entry), "{entry}");
        }
    }

    #[test]
    fn several_artists_are_all_named() {
        let desktop = Desktop::with(Says {
            artists: vec!["One", "Two"],
            ..Says::plays("Song")
        });
        assert_eq!(
            desktop.hears().map(|track| track.artist).as_deref(),
            Some("One, Two")
        );
    }

    #[test]
    fn a_name_in_another_case_finds_its_file() {
        let folder = tempfile::tempdir().expect("a folder");
        std::fs::write(
            folder.path().join("spotify.desktop"),
            "[Desktop Entry]\nCategories=Audio;Music;Player;AudioVideo;\n",
        )
        .expect("a desktop file");
        let programs = [folder.path().to_owned()];
        assert!(plays_music(&programs, "Spotify"));
        assert!(plays_music(&programs, "spotify.desktop"));
    }
}
