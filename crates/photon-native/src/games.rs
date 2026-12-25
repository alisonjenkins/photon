//! The game the person plays, from Steam.
//!
//! Steam starts each game through its `reaper` program, whose command line names the game's
//! number, and keeps the names of the installed games in its folders. Only those are read. A new
//! process is looked at twice, a scan apart, as it can be seen before it became the program it
//! starts; after that only its folder's name in `/proc` is seen, so a scan costs little.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use futures_channel::oneshot;
use photon_platform::BoxFuture;
use photon_platform::games::{Game, GameSink, GameWatch, Watching};

/// The wait between two looks at what runs.
const EVERY: Duration = Duration::from_secs(15);
/// How many looks a process gets before it is taken for what it is.
const LOOKS: u8 = 2;
/// Programs Steam starts as games that are none: `SteamVR`.
const NO_GAMES: [u32; 1] = [250_820];

/// The games Steam runs.
#[derive(Debug)]
pub struct SteamGames {
    proc: PathBuf,
    /// Where Steam may be installed.
    steam: Vec<PathBuf>,
    every: Duration,
}

impl SteamGames {
    /// The user's Steam; `None` without a home folder.
    #[must_use]
    pub fn new() -> Option<Self> {
        let home = dirs::home_dir()?;
        let data = dirs::data_dir().unwrap_or_else(|| home.join(".local/share"));
        Some(Self {
            proc: PathBuf::from("/proc"),
            steam: vec![
                data.join("Steam"),
                home.join(".steam/steam"),
                home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            ],
            every: EVERY,
        })
    }

    fn scan(&self) -> Scan {
        Scan {
            proc: self.proc.clone(),
            steam: self.steam.clone(),
            // Another user's games are not this one's.
            owner: fs::metadata(self.proc.join("self")).ok().map(|me| me.uid()),
            seen: HashMap::new(),
        }
    }
}

/// Ends the thread that watches once dropped.
struct Stop(#[expect(dead_code, reason = "dropping it ends the watch")] Sender<()>);

impl GameWatch for SteamGames {
    fn watch(&self, on_change: GameSink) -> Watching {
        let mut scan = self.scan();
        let every = self.every;
        let (stop, stopped) = channel::<()>();
        let watch = move || {
            let mut told = None;
            loop {
                let game = scan.game().map(|game| game.name);
                if game != told {
                    on_change(game.clone());
                    told = game;
                }
                if stopped.recv_timeout(every) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        };
        if let Err(error) = std::thread::Builder::new()
            .name("photon-games".to_owned())
            .spawn(watch)
        {
            tracing::warn!(%error, "cannot watch for games");
        }
        Box::new(Stop(stop))
    }

    fn now(&self) -> BoxFuture<'static, Option<Game>> {
        let mut scan = self.scan();
        let (tell, told) = oneshot::channel();
        let look = move || {
            let _ = tell.send(scan.game());
        };
        // Dropped with the closure when no thread starts, so the answer is `None` then.
        if let Err(error) = std::thread::Builder::new()
            .name("photon-game-now".to_owned())
            .spawn(look)
        {
            tracing::warn!(%error, "cannot look for a game");
        }
        Box::pin(async move { told.await.ok().flatten() })
    }
}

/// What is known of a process.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    /// No game after so many looks.
    Other(u8),
    /// A game.
    Game(Game),
}

struct Scan {
    proc: PathBuf,
    steam: Vec<PathBuf>,
    owner: Option<u32>,
    seen: HashMap<u32, Seen>,
}

impl Scan {
    /// The game that runs now; of several, the one started last.
    fn game(&mut self) -> Option<Game> {
        let running: Vec<u32> = fs::read_dir(&self.proc)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .collect();
        let before = std::mem::take(&mut self.seen);
        for pid in running {
            let known = before.get(&pid);
            let seen = match known {
                Some(Seen::Game(_) | Seen::Other(LOOKS..)) => known.cloned(),
                Some(Seen::Other(looks)) => Some(self.look(pid, looks.saturating_add(1))),
                None => Some(self.look(pid, 1)),
            };
            if let Some(seen) = seen {
                self.seen.insert(pid, seen);
            }
        }
        self.seen
            .iter()
            .filter_map(|(pid, seen)| match seen {
                Seen::Game(game) => Some((self.started(*pid), game)),
                Seen::Other(_) => None,
            })
            .max_by_key(|(started, _)| *started)
            .map(|(_, game)| game.clone())
    }

    fn look(&self, pid: u32, looks: u8) -> Seen {
        self.runs(pid).map_or(Seen::Other(looks), Seen::Game)
    }

    /// The game that process `pid` runs, if it is one.
    fn runs(&self, pid: u32) -> Option<Game> {
        let folder = self.proc.join(pid.to_string());
        let app = app_of(&fs::read(folder.join("cmdline")).ok()?)?;
        if NO_GAMES.contains(&app) || fs::metadata(&folder).ok().map(|who| who.uid()) != self.owner
        {
            return None;
        }
        let name = name_of(app, &self.steam);
        if name.is_none() {
            // Such as a program the user added to Steam by hand.
            tracing::debug!(app, "Steam runs something it keeps no name of");
        }
        Some(Game { name: name?, app })
    }

    /// When process `pid` started, in the clock ticks of `/proc/<pid>/stat`.
    fn started(&self, pid: u32) -> u64 {
        fs::read_to_string(self.proc.join(pid.to_string()).join("stat"))
            .ok()
            .and_then(|stat| {
                // The program's name, in brackets, can hold spaces: count from its end.
                let (_, rest) = stat.rsplit_once(')')?;
                rest.split_whitespace().nth(19)?.parse().ok()
            })
            .unwrap_or_default()
    }
}

/// The number of the game a command line starts:
/// `…/reaper SteamLaunch AppId=<number> -- <the game>`.
fn app_of(command: &[u8]) -> Option<u32> {
    let mut words = command.split(|byte| *byte == 0);
    let program = words.next()?;
    if program.rsplit(|byte| *byte == b'/').next() != Some(b"reaper".as_slice())
        || words.next() != Some(b"SteamLaunch".as_slice())
    {
        return None;
    }
    std::str::from_utf8(words.next()?.strip_prefix(b"AppId=")?)
        .ok()?
        .parse()
        .ok()
}

/// The name of the installed game `app`, from the Steam folders of `steam`.
fn name_of(app: u32, steam: &[PathBuf]) -> Option<String> {
    let manifest = format!("steamapps/appmanifest_{app}.acf");
    steam
        .iter()
        .flat_map(|steam| {
            let more = libraries(steam);
            std::iter::once(steam.clone()).chain(more)
        })
        .find_map(|library| {
            let text = fs::read_to_string(library.join(&manifest)).ok()?;
            values(&text, "name").next()
        })
        .filter(|name| !name.trim().is_empty())
}

/// The other folders Steam at `steam` keeps games in.
fn libraries(steam: &Path) -> Vec<PathBuf> {
    fs::read_to_string(steam.join("steamapps/libraryfolders.vdf"))
        .map(|text| values(&text, "path").map(PathBuf::from).collect())
        .unwrap_or_default()
}

/// The values of `key` in Valve's text format, which has one `"key" "value"` on a line.
fn values<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = String> + 'a {
    text.lines().filter_map(move |line| {
        let mut rest = line;
        let (found, value) = (quoted(&mut rest)?, quoted(&mut rest)?);
        found.eq_ignore_ascii_case(key).then_some(value)
    })
}

/// The next quoted text of `rest`, which is left at what follows it.
fn quoted(rest: &mut &str) -> Option<String> {
    let mut letters = rest.trim_start().strip_prefix('"')?.chars();
    let mut text = String::new();
    loop {
        match letters.next()? {
            '"' => break,
            '\\' => text.push(match letters.next()? {
                'n' | 't' => ' ',
                other => other,
            }),
            other => text.push(other),
        }
    }
    *rest = letters.as_str();
    Some(text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc;

    use super::*;

    struct Computer(tempfile::TempDir);

    impl Computer {
        /// Steam with Celeste on the main disk and Half-Life on another.
        fn new() -> Self {
            let computer = Self(tempfile::tempdir().unwrap());
            let other = computer.path("games \"2\"");
            let steam = computer.path("steam/steamapps");
            fs::create_dir_all(&steam).unwrap();
            fs::create_dir_all(other.join("steamapps")).unwrap();
            let listed = other.to_str().unwrap().replace('"', "\\\"");
            fs::write(
                steam.join("libraryfolders.vdf"),
                format!("\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{listed}\"\n\t}}\n}}\n"),
            )
            .unwrap();
            fs::write(steam.join("appmanifest_504230.acf"), manifest("Celeste")).unwrap();
            fs::write(steam.join("appmanifest_250820.acf"), manifest("SteamVR")).unwrap();
            fs::write(
                other.join("steamapps/appmanifest_70.acf"),
                manifest("Half-Life: \\\"Uplink\\\""),
            )
            .unwrap();
            fs::create_dir_all(computer.path("proc/self")).unwrap();
            computer
        }

        fn path(&self, path: &str) -> PathBuf {
            self.0.path().join(path)
        }

        fn run(&self, pid: u32, command: &str, started: u64) {
            let folder = self.path(&format!("proc/{pid}"));
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("cmdline"), command.replace(' ', "\0")).unwrap();
            fs::write(
                folder.join("stat"),
                format!("{pid} (a (b) c) S {}{started} 0", "1 ".repeat(18)),
            )
            .unwrap();
        }

        fn end(&self, pid: u32) {
            fs::remove_dir_all(self.path(&format!("proc/{pid}"))).unwrap();
        }

        fn games(&self) -> SteamGames {
            SteamGames {
                proc: self.path("proc"),
                steam: vec![self.path("nowhere"), self.path("steam")],
                every: Duration::from_millis(5),
            }
        }
    }

    fn manifest(name: &str) -> String {
        format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"1\"\n\t\"name\"\t\t\"{name}\"\n}}\n")
    }

    fn launch(app: u32) -> String {
        format!("/s/ubuntu12_32/reaper SteamLaunch AppId={app} -- /s/wrapper -- game")
    }

    #[test]
    fn the_game_started_last_is_named_until_it_ends() {
        let computer = Computer::new();
        let mut scan = computer.games().scan();
        computer.run(9, "/usr/bin/firefox SteamLaunch AppId=504230", 1);
        assert_eq!(scan.game(), None);
        computer.run(20, &launch(504_230), 50);
        assert_eq!(scan.game().map(|game| game.name).as_deref(), Some("Celeste"));
        computer.run(10, &launch(70), 60);
        assert_eq!(scan.game().map(|game| game.name).as_deref(), Some("Half-Life: \"Uplink\""));
        computer.end(10);
        assert_eq!(scan.game().map(|game| game.name).as_deref(), Some("Celeste"));
        computer.end(20);
        assert_eq!(scan.game(), None);
    }

    #[test]
    fn what_is_no_game_has_no_name() {
        let computer = Computer::new();
        let mut scan = computer.games().scan();
        computer.run(20, &launch(250_820), 1);
        computer.run(21, &launch(3_000_000_000), 1);
        computer.run(22, "/s/reaper SteamLaunch AppId=x --", 1);
        assert_eq!(scan.game(), None);
    }

    #[test]
    fn a_process_seen_before_its_program_started_gets_another_look() {
        let computer = Computer::new();
        let mut scan = computer.games().scan();
        computer.run(20, "/s/steam", 1);
        assert_eq!(scan.game(), None);
        computer.run(20, &launch(504_230), 1);
        assert_eq!(scan.game().map(|game| game.name).as_deref(), Some("Celeste"));
    }

    #[test]
    fn a_change_is_told_once_and_nothing_after_the_watch_ends() {
        let computer = Computer::new();
        let (tell, told) = mpsc::channel();
        let watch = computer.games().watch(Arc::new(move |game| {
            let _ = tell.send(game);
        }));
        computer.run(20, &launch(504_230), 1);
        assert_eq!(told.recv().unwrap().as_deref(), Some("Celeste"));
        computer.end(20);
        assert_eq!(told.recv().unwrap(), None);
        drop(watch);
        // The thread lets go of the sink as it ends.
        assert_eq!(told.recv(), Err(mpsc::RecvError));
    }

    #[tokio::test]
    async fn the_game_that_runs_now_comes_with_its_number() {
        let computer = Computer::new();
        assert_eq!(computer.games().now().await, None);
        computer.run(20, &launch(504_230), 1);
        let celeste = Game {
            name: "Celeste".to_owned(),
            app: 504_230,
        };
        assert_eq!(computer.games().now().await, Some(celeste));
    }
}
