//! Which sound belongs to a shared screen or window, on a system that captures sound by program.

use photon_platform::{AudioScope, ShareAudioError};

/// Programs that own windows but whose sound is not the window's.
///
/// Explorer starts most programs, so its sound is nearly everyone's. The frame host draws the
/// window around a store app, which plays its sound from another program.
const NOT_THE_WINDOWS_SOUND: [&str; 2] = ["explorer.exe", "ApplicationFrameHost.exe"];

/// The program that owns a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowProgram<'a> {
    /// Its process id.
    pub pid: u32,
    /// The name the user knows it by.
    pub name: &'a str,
    /// The file name of its executable, `None` when the system would not say.
    pub executable: Option<&'a str>,
}

/// The process ids from `pid` up to the oldest process that `parent_of` still knows.
///
/// A system may give a dead parent's id to a new process, so the ids can loop. Each one is
/// listed once.
#[must_use]
pub fn lineage(pid: u32, parent_of: impl Fn(u32) -> Option<u32>) -> Vec<u32> {
    let mut lineage = vec![pid];
    let mut current = pid;
    while let Some(parent) = parent_of(current) {
        if lineage.contains(&parent) {
            break;
        }
        lineage.push(parent);
        current = parent;
    }
    lineage
}

/// The sound to send with a window of `program`.
///
/// Capturing a program also captures the programs it started. `photon` is Photon's
/// [`lineage`], and none of those can be captured without sending the call back to itself.
#[must_use]
pub fn window_scope(program: &WindowProgram<'_>, photon: &[u32]) -> AudioScope {
    let Some(executable) = program.executable else {
        return AudioScope::NoAudio;
    };
    let shared_host = NOT_THE_WINDOWS_SOUND
        .iter()
        .any(|host| host.eq_ignore_ascii_case(executable));
    if shared_host || photon.contains(&program.pid) {
        return AudioScope::NoAudio;
    }
    AudioScope::Application {
        name: program.name.to_owned(),
        stream: Some(program.pid.to_string()),
    }
}

/// The processes to capture for a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Processes {
    /// Every process except this one and the ones it started.
    AllExcept(u32),
    /// This process and the ones it started.
    Tree(u32),
}

/// What to capture for `scope`, leaving out Photon, which is process `own_pid`.
///
/// # Errors
///
/// [`ShareAudioError::ScopeUnavailable`] for a scope that [`window_scope`] did not make.
pub fn processes(scope: &AudioScope, own_pid: u32) -> Result<Processes, ShareAudioError> {
    let program = match scope {
        AudioScope::SystemMix => return Ok(Processes::AllExcept(own_pid)),
        AudioScope::Application { stream, .. } => stream.as_deref(),
        AudioScope::NoAudio => None,
    };
    program
        .and_then(|pid| pid.parse().ok())
        .map(Processes::Tree)
        .ok_or_else(|| ShareAudioError::ScopeUnavailable {
            scope: scope.clone(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHOTON: [u32; 3] = [50, 40, 30];

    fn program(pid: u32, executable: Option<&str>) -> WindowProgram<'_> {
        WindowProgram {
            pid,
            name: "A game",
            executable,
        }
    }

    fn game(pid: &str) -> AudioScope {
        AudioScope::Application {
            name: "A game".to_owned(),
            stream: Some(pid.to_owned()),
        }
    }

    #[test]
    fn a_window_sends_its_own_programs_sound() {
        assert_eq!(
            window_scope(&program(7, Some("game.exe")), &PHOTON),
            game("7")
        );
    }

    #[test]
    fn photon_and_the_programs_that_started_it_send_no_sound() {
        for pid in PHOTON {
            assert_eq!(
                window_scope(&program(pid, Some("launcher.exe")), &PHOTON),
                AudioScope::NoAudio,
                "process {pid}"
            );
        }
    }

    #[test]
    fn a_host_of_other_programs_sends_no_sound() {
        for host in ["explorer.exe", "Explorer.EXE", "ApplicationFrameHost.exe"] {
            assert_eq!(
                window_scope(&program(7, Some(host)), &PHOTON),
                AudioScope::NoAudio,
                "{host}"
            );
        }
    }

    #[test]
    fn a_program_the_system_will_not_name_sends_no_sound() {
        assert_eq!(
            window_scope(&program(7, None), &PHOTON),
            AudioScope::NoAudio
        );
    }

    #[test]
    fn a_lineage_runs_from_the_process_to_its_oldest_known_parent() {
        let parent_of = |pid| match pid {
            50 => Some(40),
            40 => Some(30),
            _ => None,
        };
        assert_eq!(lineage(50, parent_of), PHOTON);
    }

    #[test]
    fn a_reused_parent_id_does_not_loop() {
        let parent_of = |pid| match pid {
            50 => Some(40),
            40 => Some(50),
            _ => None,
        };
        assert_eq!(lineage(50, parent_of), [50, 40]);
        assert_eq!(lineage(0, Some), [0]);
    }

    #[test]
    fn a_scope_names_the_processes_to_capture() {
        assert_eq!(processes(&game("7"), 50).ok(), Some(Processes::Tree(7)));
        assert_eq!(
            processes(&AudioScope::SystemMix, 50).ok(),
            Some(Processes::AllExcept(50))
        );
    }

    #[test]
    fn a_scope_without_a_process_is_unavailable() {
        let unnamed = AudioScope::Application {
            name: "A game".to_owned(),
            stream: None,
        };
        for scope in [AudioScope::NoAudio, unnamed, game("game")] {
            let error = processes(&scope, 50);
            assert!(
                matches!(&error, Err(ShareAudioError::ScopeUnavailable { scope: named }) if *named == scope),
                "{scope:?} gave {error:?}"
            );
        }
    }
}
