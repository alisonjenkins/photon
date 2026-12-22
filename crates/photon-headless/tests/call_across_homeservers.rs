//! T020 (spec 021): two real Photon clients, each on its own homeserver with its own media
//! server, see and hear each other in one call.
//!
//! Nothing is faked but the camera (a generated picture), the microphone (a tone file) and the
//! speakers (none are opened). It needs the two-homeserver stack of `test-env`, so it is
//! ignored by default: run `just test-call-homeservers`.
#![cfg(target_os = "linux")]
#![allow(clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_photon-headless");
/// The other homeserver's media server, which the test stops for a while.
const FAR_SFU: &str = "photon-test-livekit-far";
/// Signing in, syncing over federation, joining, then the first diagnostics line at 10 s.
const LIMIT: Duration = Duration::from_secs(90);

fn test_env() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-env")
}

/// The room and the two accounts `provision-homeservers.sh` made.
struct Fixture(serde_json::Value);

impl Fixture {
    fn new() -> Self {
        let made = Command::new(test_env().join("provision-homeservers.sh"))
            .stderr(Stdio::inherit())
            .output()
            .expect("run provision-homeservers.sh");
        assert!(made.status.success(), "is the two-homeserver stack up?");
        Self(serde_json::from_slice(&made.stdout).expect("the fixture is JSON"))
    }

    fn text(&self, path: &str) -> &str {
        self.0
            .pointer(path)
            .and_then(serde_json::Value::as_str)
            .expect("the fixture names it")
    }
}

/// One client in the call, with its own data and its output in files.
struct Client {
    name: &'static str,
    child: Child,
    home: tempfile::TempDir,
}

impl Client {
    /// Signs `who` of the fixture in and joins the room's call.
    fn join(name: &'static str, fixture: &Fixture) -> Self {
        let home = tempfile::tempdir().expect("tempdir");
        let at = |file: &str| home.path().join(file);
        let out = |file: &str| std::fs::File::create(at(file)).expect("an output file");
        std::fs::write(
            at("asound.conf"),
            "pcm.!default { type null }\nctl.!default { type null }\n",
        )
        .expect("the silent ALSA config");
        let child = Command::new(BIN)
            .args(["--join", fixture.text("/room_id")])
            .env(
                "PHOTON_TEST_HOMESERVER",
                fixture.text(&format!("/{name}/homeserver")),
            )
            .env("PHOTON_TEST_USER", fixture.text(&format!("/{name}/user")))
            .env(
                "PHOTON_TEST_PASSWORD",
                fixture.text(&format!("/{name}/password")),
            )
            .env("PHOTON_TEST_SECRET_PASSPHRASE", "call-across-homeservers")
            .env("PHOTON_TEST_SYNTHETIC_MEDIA", "1")
            .env("PHOTON_FAKE_MIC", test_env().join("tone-440.wav"))
            .env("ALSA_CONFIG_PATH", at("asound.conf"))
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .env("XDG_DATA_HOME", home.path())
            .env("XDG_STATE_HOME", home.path())
            .env("XDG_RUNTIME_DIR", home.path())
            .env("NO_COLOR", "1")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env_remove("PIPEWIRE_REMOTE")
            .env_remove("PULSE_SERVER")
            .env_remove("RUST_LOG")
            .stdout(out("stdout"))
            .stderr(out("stderr"))
            .spawn()
            .expect("spawn photon-headless");
        Self { name, child, home }
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.home.path().join(file)).expect("its output")
    }

    /// The call as it last said it is: `connected participants=2`.
    fn call(&self) -> String {
        self.read("stdout")
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix("call "))
            .unwrap_or_default()
            .to_owned()
    }

    /// How many tracks of `user` the newest diagnostics line says were decoded, each at least
    /// a second of video or audio.
    fn tracks_decoded_from(&self, user: &str) -> usize {
        let log = self.read("stderr");
        let Some(line) = log
            .lines()
            .rev()
            .find(|line| line.contains("own_key_index="))
        else {
            return 0;
        };
        line.split(" | ")
            .filter(|part| part.contains(&format!("in participant={user}/")))
            .filter_map(|part| part.split("frames_decoded=").nth(1))
            .filter_map(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
            .filter(|frames| *frames >= 25)
            .count()
    }

    /// Waits until the call reads `wanted`.
    fn wait_for_call(&mut self, wanted: &str) {
        self.wait(|client| client.call() == wanted, wanted);
    }

    fn wait(&mut self, mut done: impl FnMut(&Self) -> bool, what: &str) {
        let start = Instant::now();
        while !done(self) {
            let gone = self.child.try_wait().expect("poll the client");
            assert!(
                gone.is_none() && start.elapsed() < LIMIT,
                "{}: never reached {what:?}; the call is {:?}; it logged:\n{}",
                self.name,
                self.call(),
                self.read("stderr")
            );
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // It may have ended already, and either way there is nobody left to tell.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Runs `docker <verb>` on the other homeserver's media server.
fn far_sfu(verb: &str) {
    let done = Command::new("docker")
        .args([verb, FAR_SFU])
        .stdout(Stdio::null())
        .status()
        .expect("run docker");
    assert!(done.success(), "docker {verb} {FAR_SFU}");
}

/// Starts the other homeserver's media server again however the test ends.
struct FarSfuStopped;

impl FarSfuStopped {
    fn new() -> Self {
        far_sfu("stop");
        Self
    }
}

impl Drop for FarSfuStopped {
    fn drop(&mut self) {
        far_sfu("start");
    }
}

#[test]
#[ignore = "needs the two-homeserver stack: run `just test-call-homeservers`"]
fn people_on_two_homeservers_see_and_hear_each_other() {
    let fixture = Fixture::new();
    let mut near = Client::join("near", &fixture);
    let mut far = Client::join("far", &fixture);
    // The count takes in this client itself.
    near.wait_for_call("connected participants=2");
    far.wait_for_call("connected participants=2");
    // Their microphone and their camera.
    near.wait(
        |client| client.tracks_decoded_from("@spanfar:localhost:9448") == 2,
        "sound and picture from the other homeserver",
    );
    far.wait(
        |client| client.tracks_decoded_from("@spannear:localhost") == 2,
        "sound and picture from the other homeserver",
    );

    // Their media server going away takes them, and leaves our call up, which says why.
    let stopped = FarSfuStopped::new();
    near.wait_for_call("connected participants=1 missing=localhost:9448");
    drop(stopped);
    near.wait_for_call("connected participants=2");
}
