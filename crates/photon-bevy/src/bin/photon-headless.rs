//! `photon-headless`: the client with no window and no renderer (spec 016, US1).
//!
//! It restores the saved session, syncs, optionally joins a room's call with `--join`, then
//! idles. It exists so the RAM and CPU of the client's logic can be measured apart from the
//! Bevy renderer. It runs `MinimalPlugins` plus the logic half of the app ([`assembly::build_logic`]),
//! the call owner and the network watcher; it leaves out the views, the scene, the call tiles
//! and stage (which need the asset and render plugins) and screen sharing.

// Bevy systems take their parameters by value.
#![allow(clippy::needless_pass_by_value)]

use std::process::ExitCode;
use std::time::Duration;

use bevy::app::ScheduleRunnerPlugin;
use bevy::prelude::*;
use photon_bevy::assembly;
use photon_bevy::call::CallJoinRequested;
use photon_bevy::call::owner::CallOwner;
use photon_bevy::call::state::CallState;
use photon_bevy::client_bridge::{AuthState, ClientHandle};
use photon_bevy::platform;

/// How long the loop sleeps between frames. Nothing here draws, so 20 Hz is plenty for the
/// bridge to hand results over, and a busy loop would burn a core for nothing.
const FRAME_WAIT: Duration = Duration::from_millis(50);

const USAGE: &str = "usage: photon-headless [--fake] [--join <room-id>] [--exit-after <duration>]\n\
  --fake                 run over the in-memory client (needs a build with the `fake` feature)\n\
  --join <room-id>       join that room's call once signed in\n\
  --exit-after <dur>     exit 0 after this long, e.g. 2s, 500ms, 10m (default: run until killed)";

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    fake: bool,
    join: Option<String>,
    exit_after: Option<Duration>,
}

/// Parse `2s`, `500ms`, `10m` or a bare number of seconds.
fn parse_duration(text: &str) -> Result<Duration, String> {
    const UNITS: [(&str, u64); 3] = [("ms", 1), ("s", 1_000), ("m", 60_000)];
    let (digits, unit_ms) = UNITS
        .iter()
        .find_map(|(suffix, ms)| text.strip_suffix(suffix).map(|n| (n, *ms)))
        .unwrap_or((text, 1_000));
    let amount: u64 = digits
        .parse()
        .map_err(|error| format!("bad duration {text:?}: {error}"))?;
    amount
        .checked_mul(unit_ms)
        .map(Duration::from_millis)
        .ok_or_else(|| format!("duration {text:?} is too long"))
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fake" => options.fake = true,
            "--join" => {
                options.join = Some(args.next().ok_or("--join needs a room id")?);
            }
            "--exit-after" => {
                let value = args.next().ok_or("--exit-after needs a duration")?;
                options.exit_after = Some(parse_duration(&value)?);
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(options)
}

/// Quit after this long.
#[derive(Resource)]
struct ExitAfter(Timer);

fn exit_when_due(time: Res<Time>, mut timer: ResMut<ExitAfter>, mut exit: MessageWriter<AppExit>) {
    if timer.0.tick(time.delta()).just_finished() {
        tracing::info!("exit-after reached; quitting");
        exit.write(AppExit::Success);
    }
}

/// The room to join once the session is restored.
#[derive(Resource)]
struct JoinRoom(String);

fn join_once_signed_in(
    room: Res<JoinRoom>,
    auth: Res<AuthState>,
    mut requests: MessageWriter<CallJoinRequested>,
    mut asked: Local<bool>,
) {
    if !*asked && matches!(*auth, AuthState::SignedIn(_)) {
        *asked = true;
        tracing::info!("signed in; joining the call");
        requests.write(CallJoinRequested {
            room_id: room.0.clone(),
        });
    }
}

/// Say on stdout when the call's state or its remote participant count changes, so a measuring
/// script can wait for either.
#[allow(clippy::needless_pass_by_value)]
fn report_call(owner: Option<Res<CallOwner>>, mut last: Local<Option<(CallState, usize)>>) {
    let status = owner.map(|owner| owner.call()).unwrap_or_default();
    let now = (status.state, status.participants);
    if last.as_ref() != Some(&now) {
        let state = format!("{:?}", now.0).to_lowercase();
        println!("call {state} participants={}", now.1);
        *last = Some(now);
    }
}

#[cfg(feature = "fake")]
fn fake_handle() -> Result<ClientHandle, String> {
    use std::sync::Arc;

    use photon_bevy::client_port::FakePort;
    use elementium_client::fake::FakeClient;

    const USER: &str = "@headless:example.org";
    const PASSWORD: &str = "fake-password";
    let client = FakeClient::new().with_account(USER, PASSWORD);
    bevy::tasks::block_on(client.sign_in_with_password(USER, PASSWORD))
        .map_err(|error| format!("cannot sign in to the fake client: {error}"))?;
    Ok(ClientHandle::new(Arc::new(FakePort::new(client))))
}

#[cfg(not(feature = "fake"))]
fn fake_handle() -> Result<ClientHandle, String> {
    Err("--fake needs a build with the `fake` feature".to_owned())
}

/// The real client over the platform's secret store, and the call owner that joins over it.
#[cfg(target_os = "linux")]
fn real_app(app: &mut App) -> Result<ClientHandle, String> {
    let builder = platform::PlatformBackends::builder();
    // A test build can open the encrypted-file secret store without a prompt, like the app does.
    #[cfg(feature = "test-control")]
    let builder = match photon_bevy::test_control::secret_passphrase_from_env() {
        Some(passphrase) => builder.secret_passphrase(passphrase),
        None => builder,
    };
    let backends = builder.build();
    if backends.vault.is_some() {
        return Err(
            "the secret store needs a passphrase, and headless has no prompt to ask for it"
                .to_owned(),
        );
    }
    let client = platform::real_client(backends.secrets).map_err(|error| error.to_string())?;
    let handle = client.handle;
    #[cfg(not(feature = "fake"))]
    {
        app.add_plugins(photon_bevy::call::owner::CallOwnerPlugin::new(
            photon_bevy::call::real::RealCallBuilder::new(handle.port()),
        ));
        app.add_plugins(
            photon_bevy::call::presence_feed::CallPresencePlugin::new(
                photon_bevy::call::presence_feed::ClientPresence::new(handle.port()),
            ),
        );
    }
    #[cfg(feature = "fake")]
    app.add_plugins(photon_bevy::call::owner::CallOwnerPlugin::new(
        photon_bevy::call::owner::fake::FakeCallBuilder,
    ));
    Ok(handle)
}

#[cfg(not(target_os = "linux"))]
fn real_app(_app: &mut App) -> Result<ClientHandle, String> {
    Err("photon-headless runs the real client on Linux only; use --fake".to_owned())
}

fn run(options: Options) -> Result<AppExit, String> {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(FRAME_WAIT)));
    let handle = if options.fake {
        #[cfg(feature = "fake")]
        app.add_plugins(photon_bevy::call::owner::CallOwnerPlugin::new(
            photon_bevy::call::owner::fake::FakeCallBuilder,
        ));
        fake_handle()?
    } else {
        real_app(&mut app)?
    };
    photon_bevy::network::NetworkPlugin::install(&mut app, platform::network_watch());
    assembly::build_logic(&mut app, handle);
    if let Some(room) = options.join {
        app.insert_resource(JoinRoom(room))
            .add_systems(Update, join_once_signed_in);
    }
    if let Some(after) = options.exit_after {
        app.insert_resource(ExitAfter(Timer::new(after, TimerMode::Once)))
            .add_systems(Update, exit_when_due);
    }
    app.add_systems(Update, report_call);
    tracing::info!(fake = options.fake, "photon-headless running");
    Ok(app.run())
}

fn main() -> ExitCode {
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("photon-headless: {message}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let logging = platform::init_logging();
    let result = run(options);
    drop(logging);
    match result {
        Ok(AppExit::Success) => ExitCode::SUCCESS,
        Ok(AppExit::Error(code)) => ExitCode::from(code.get()),
        Err(message) => {
            eprintln!("photon-headless: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn durations_take_units() {
        assert_eq!(parse_duration("2s"), Ok(Duration::from_secs(2)));
        assert_eq!(parse_duration("500ms"), Ok(Duration::from_millis(500)));
        assert_eq!(parse_duration("10m"), Ok(Duration::from_mins(10)));
        assert_eq!(parse_duration("3"), Ok(Duration::from_secs(3)));
        assert!(parse_duration("soon").is_err());
    }

    #[test]
    fn flags_parse_and_unknown_ones_are_named() {
        let parsed = parse_args(args(&["--fake", "--join", "!r:x", "--exit-after", "1s"]));
        assert_eq!(
            parsed,
            Ok(Options {
                fake: true,
                join: Some("!r:x".to_owned()),
                exit_after: Some(Duration::from_secs(1)),
            })
        );
        assert!(parse_args(args(&["--bogus"])).is_err_and(|e| e.contains("--bogus")));
        assert!(parse_args(args(&["--join"])).is_err());
    }
}
