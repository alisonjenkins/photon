//! Running several calls at once, each in a process and a network of its own.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};

use tracing_subscriber::EnvFilter;

use crate::report::{Outcome, table};
use crate::scenario::{Options, Scenario};

/// The media server's program, when it is not `livekit-server` on the path.
const LIVEKIT_ENV: &str = "LIVEKIT_SERVER";
/// Where each call leaves its logs and its numbers.
const OUT_ENV: &str = "WEAK_NETWORK_OUT";

fn out_dir() -> PathBuf {
    std::env::var_os(OUT_ENV).map_or_else(|| PathBuf::from("target/weak-network"), PathBuf::from)
}

/// Runs the calls and prints what came of them. `false` if targets are checked and one is missed.
pub fn outside(options: &Options) -> io::Result<bool> {
    let out = out_dir();
    std::fs::create_dir_all(&out)?;
    let processors = std::thread::available_parallelism()?.get();
    let jobs = options.jobs.unwrap_or_else(|| (processors / 2).max(1));
    let waiting = Mutex::new(
        options
            .scenarios
            .iter()
            .enumerate()
            .rev()
            .collect::<Vec<_>>(),
    );
    let results = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(options.scenarios.len()) {
            scope.spawn(|| {
                loop {
                    let next = waiting.lock().unwrap_or_else(PoisonError::into_inner).pop();
                    let Some((place, scenario)) = next else {
                        return;
                    };
                    eprintln!("{}: {}", scenario.name, scenario.about);
                    let outcome = in_own_network(scenario, &out.join(&scenario.name));
                    results
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((place, scenario.clone(), outcome));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap_or_else(PoisonError::into_inner);
    results.sort_by_key(|(place, ..)| *place);
    let mut came_of = Vec::new();
    let mut failed = false;
    for (_, scenario, outcome) in results {
        match outcome {
            Ok(outcome) => came_of.push((scenario, outcome)),
            Err(error) => {
                eprintln!("{}: {error}", scenario.name);
                failed = true;
            }
        }
    }
    println!("{}", table(&came_of));
    println!("Logs and numbers: {}", out.display());
    let met = came_of
        .iter()
        .all(|(scenario, outcome)| scenario.targets.iter().all(|target| target.met(outcome)));
    Ok(!failed && (met || !options.check))
}

/// Runs `scenario` in a child process that is root in namespaces of its own and nowhere else.
fn in_own_network(scenario: &Scenario, dir: &Path) -> io::Result<Outcome> {
    std::fs::create_dir_all(dir)?;
    let log = std::fs::File::create(dir.join("photon.log"))?;
    // The scenario is asked for as it was here, so that `custom` is the same one.
    let asked = std::env::args().skip(1).filter(|arg| {
        arg != "--check"
            && !crate::scenario::all()
                .iter()
                .any(|known| known.name == *arg)
            && arg != "custom"
    });
    let done = Command::new("unshare")
        .args([
            "--user",
            "--map-root-user",
            "--net",
            "--pid",
            "--fork",
            "--kill-child",
            "--",
        ])
        .arg(std::env::current_exe()?)
        .arg("--inside")
        .arg(&scenario.name)
        .args(asked)
        .env(OUT_ENV, dir)
        .stdin(Stdio::null())
        .stderr(log)
        .output()
        .map_err(|error| io::Error::other(format!("cannot start `unshare`: {error}")))?;
    if !done.status.success() {
        let log = std::fs::read_to_string(dir.join("photon.log")).unwrap_or_default();
        let last = log.lines().last().unwrap_or("it said nothing");
        return Err(io::Error::other(format!("the run failed: {last}")));
    }
    std::fs::write(dir.join("outcome.json"), &done.stdout)?;
    serde_json::from_slice(&done.stdout).map_err(io::Error::other)
}

/// Runs the one scenario here and prints its numbers.
pub fn inside(options: &Options) -> io::Result<bool> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_ansi(false)
        .with_writer(io::stderr)
        .init();
    let [scenario] = &options.scenarios[..] else {
        return Err(io::Error::other("--inside takes one scenario"));
    };
    let livekit = std::env::var(LIVEKIT_ENV).unwrap_or_else(|_| "livekit-server".to_owned());
    let outcome = crate::run::run(scenario, &livekit, &out_dir())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&outcome).map_err(io::Error::other)?
    );
    Ok(true)
}
