//! The sound of a share on Windows: one program's, or everything except Photon's.
//!
//! Windows calls this process loopback. Its documentation asks for a newer build than Windows
//! 10 22H2, where it also works, so this asks the system instead of reading its version.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use photon_platform::{
    AudioFrameSink, AudioScope, BoxFuture, CaptureHandle, ShareAudioBackend, ShareAudioCaps,
    ShareAudioError, ShareSource,
};
use photon_types::media::AudioFrame;
use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::oneshot;
use wasapi::{
    AudioCaptureClient, AudioClient, Direction, Handle, SampleType, StreamMode, WasapiError,
    WaveFormat,
};

use crate::program_sound::{Processes, WindowProgram, lineage, processes, window_scope};
use crate::xcap_capture::window_with_id;

/// Windows converts to this format, which the call's encoder takes as it is.
const SAMPLE_RATE: u16 = 48_000;
const CHANNELS: u16 = 2;
const BITS_PER_SAMPLE: usize = 32;

/// How long the pump waits for sound before it looks whether the share ended.
const PUMP_LOOK_MS: u32 = 100;

/// How long after a capture failed it is opened again.
const REOPEN_AFTER: Duration = Duration::from_secs(1);

/// Where opening or reading a capture failed.
#[derive(Debug, thiserror::Error)]
enum LoopbackError {
    #[error("could not ask Windows for the sound of a program")]
    Activate(#[source] WasapiError),
    #[error("could not open the capture service")]
    CaptureClient(#[source] WasapiError),
    #[error("could not start COM")]
    Com(#[source] windows_core::Error),
    #[error("Windows refused the sound format")]
    Initialise(#[source] WasapiError),
    #[error("could not list the running programs")]
    Processes(#[source] sysinfo::Error),
    #[error("could not read the captured sound")]
    Read(#[source] WasapiError),
    #[error("could not create the event that announces sound")]
    ReadyEvent(#[source] WasapiError),
    #[error("could not start the capture")]
    Start(#[source] WasapiError),
    #[error("the capture thread ended before it was ready")]
    ThreadGone(#[source] oneshot::error::RecvError),
    #[error("could not start the capture thread")]
    ThreadSpawn(#[source] std::io::Error),
}

impl From<LoopbackError> for ShareAudioError {
    fn from(error: LoopbackError) -> Self {
        Self::Backend {
            source: Box::new(error),
        }
    }
}

/// An open capture. Used on the thread that opened it.
struct Loopback {
    client: AudioClient,
    capture: AudioCaptureClient,
    ready: Handle,
}

impl Loopback {
    fn open(processes: Processes) -> Result<Self, LoopbackError> {
        windows_core::init_mta().map_err(LoopbackError::Com)?;
        let (pid, include) = match processes {
            Processes::AllExcept(pid) => (pid, false),
            Processes::Tree(pid) => (pid, true),
        };
        let mut client = AudioClient::new_application_loopback_client(pid, include)
            .join()
            .map_err(LoopbackError::Activate)?;
        let format = WaveFormat::new(
            BITS_PER_SAMPLE,
            BITS_PER_SAMPLE,
            SampleType::Float,
            usize::from(SAMPLE_RATE),
            usize::from(CHANNELS),
            None,
        );
        let mode = StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: 0,
        };
        client
            .initialize_client(&format, Direction::Capture, mode, None)
            .map_err(LoopbackError::Initialise)?;
        let ready = client
            .set_get_eventhandle()
            .map_err(LoopbackError::ReadyEvent)?;
        let capture = client
            .get_audiocaptureclient()
            .map_err(LoopbackError::CaptureClient)?;
        client.start_stream().map_err(LoopbackError::Start)?;
        Ok(Self {
            client,
            capture,
            ready,
        })
    }

    /// Hands sound to `sink` until `running` is cleared.
    fn pump(&self, running: &AtomicBool, sink: &AudioFrameSink) -> Result<(), LoopbackError> {
        let mut bytes = VecDeque::new();
        while running.load(Ordering::SeqCst) {
            if self.ready.wait_for_event(PUMP_LOOK_MS).is_err() {
                continue;
            }
            while self.packet_waits()? {
                self.capture
                    .read_from_device_to_deque(&mut bytes)
                    .map_err(LoopbackError::Read)?;
                let frame = audio_frame(bytes.make_contiguous());
                bytes.clear();
                if !running.load(Ordering::SeqCst) {
                    return Ok(());
                }
                sink(frame);
            }
        }
        Ok(())
    }

    fn packet_waits(&self) -> Result<bool, LoopbackError> {
        self.capture
            .get_next_packet_size()
            .map(|frames| frames.is_some_and(|frames| frames > 0))
            .map_err(LoopbackError::Read)
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        if let Err(error) = self.client.stop_stream() {
            tracing::debug!(%error, "share audio capture did not stop cleanly");
        }
    }
}

fn audio_frame(bytes: &[u8]) -> AudioFrame {
    let (samples, _) = bytes.as_chunks::<4>();
    AudioFrame {
        sample_rate: u32::from(SAMPLE_RATE),
        channels: CHANNELS,
        data: samples
            .iter()
            .map(|sample| f32::from_le_bytes(*sample))
            .collect(),
        timestamp_us: 0,
    }
}

/// When process `pid` started, `None` when there is no such process.
///
/// Together with the id this tells a process from a later one that was given the same id.
fn started_at(pid: u32) -> Result<Option<u64>, LoopbackError> {
    let pid = Pid::from_u32(pid);
    let system = running_programs(ProcessesToUpdate::Some(&[pid]))?;
    Ok(system.process(pid).map(Process::start_time))
}

fn running_programs(wanted: ProcessesToUpdate<'_>) -> Result<System, LoopbackError> {
    let mut system = System::new().map_err(LoopbackError::Processes)?;
    system.refresh_processes_specifics(wanted, true, ProcessRefreshKind::nothing());
    Ok(system)
}

/// One share's capture, run on its own thread so COM never meets the UI thread's.
struct Pump {
    processes: Processes,
    running: Arc<AtomicBool>,
    sink: AudioFrameSink,
}

impl Pump {
    /// Captures until the share stops, and tells `ready` once whether the capture opened.
    ///
    /// Windows captures a process that does not exist as silence, so a program is looked up
    /// first: `false` says that it is gone.
    fn run(self, ready: oneshot::Sender<Result<bool, LoopbackError>>) {
        let program = match self.processes {
            Processes::AllExcept(_) => None,
            Processes::Tree(pid) => {
                let started = match started_at(pid) {
                    Ok(Some(started)) => started,
                    Ok(None) => {
                        let _ = ready.send(Ok(false));
                        return;
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                Some((pid, started))
            }
        };
        let mut loopback = match Loopback::open(self.processes) {
            Ok(loopback) => loopback,
            Err(error) => {
                let _ = ready.send(Err(error));
                return;
            }
        };
        if ready.send(Ok(true)).is_err() {
            return;
        }
        while let Err(error) = loopback.pump(&self.running, &self.sink) {
            tracing::warn!(error = ?error, "share audio capture failed, opening it again");
            drop(loopback);
            let Some(reopened) = self.reopen(program) else {
                return;
            };
            loopback = reopened;
        }
    }

    /// Opens the capture again, `None` when the share stopped or its program ended.
    fn reopen(&self, program: Option<(u32, u64)>) -> Option<Loopback> {
        while self.wait_to_reopen() {
            if let Some((pid, started)) = program {
                match started_at(pid) {
                    Ok(now) if now == Some(started) => {}
                    Ok(_) => {
                        tracing::info!("the program whose sound was shared has ended");
                        return None;
                    }
                    Err(error) => {
                        tracing::debug!(error = ?error, "cannot tell whether the program still runs");
                        continue;
                    }
                }
            }
            match Loopback::open(self.processes) {
                Ok(loopback) => return Some(loopback),
                Err(error) => tracing::debug!(error = ?error, "share audio is still unavailable"),
            }
        }
        None
    }

    /// Waits [`REOPEN_AFTER`]. `false` when the share stopped meanwhile.
    fn wait_to_reopen(&self) -> bool {
        let began = Instant::now();
        while began.elapsed() < REOPEN_AFTER {
            if !self.running.load(Ordering::SeqCst) {
                return false;
            }
            thread::sleep(Duration::from_millis(u64::from(PUMP_LOOK_MS)));
        }
        self.running.load(Ordering::SeqCst)
    }
}

/// Share audio on Windows.
pub struct WindowsShareAudio {
    own_pid: u32,
    supported: OnceLock<bool>,
}

impl Default for WindowsShareAudio {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsShareAudio {
    /// Share audio that leaves out this process and the ones it started.
    #[must_use]
    pub fn new() -> Self {
        Self::leaving_out(std::process::id())
    }

    /// Share audio that leaves out process `own_pid` and the ones it started.
    #[must_use]
    pub const fn leaving_out(own_pid: u32) -> Self {
        Self {
            own_pid,
            supported: OnceLock::new(),
        }
    }

    /// Whether this Windows can capture sound by process, asked once.
    fn supported(&self) -> bool {
        *self.supported.get_or_init(|| {
            let own_pid = self.own_pid;
            let opened = thread::Builder::new()
                .name("share-audio-check".to_owned())
                .spawn(move || Loopback::open(Processes::AllExcept(own_pid)).map(drop));
            match opened.map(thread::JoinHandle::join) {
                Ok(Ok(Ok(()))) => true,
                Ok(Ok(Err(error))) => {
                    tracing::warn!(error = ?error, "shares send no sound on this Windows");
                    false
                }
                Ok(Err(_)) => {
                    tracing::warn!("the check for share audio crashed, shares send no sound");
                    false
                }
                Err(error) => {
                    tracing::warn!(%error, "could not check for share audio");
                    false
                }
            }
        })
    }

    fn window_scope(&self, id: &str) -> AudioScope {
        let Some(window) = window_with_id(id) else {
            return AudioScope::NoAudio;
        };
        let Ok(pid) = window.pid() else {
            return AudioScope::NoAudio;
        };
        let system = match running_programs(ProcessesToUpdate::All) {
            Ok(system) => system,
            Err(error) => {
                tracing::warn!(error = ?error, "cannot tell which program owns a shared window");
                return AudioScope::NoAudio;
            }
        };
        let process = |pid: u32| system.process(Pid::from_u32(pid));
        let photon = lineage(self.own_pid, |pid| {
            process(pid).and_then(Process::parent).map(Pid::as_u32)
        });
        let executable = process(pid).map(Process::name).and_then(OsStr::to_str);
        let name = window.app_name().unwrap_or_default();
        window_scope(
            &WindowProgram {
                pid,
                name: if name.is_empty() {
                    executable.unwrap_or_default()
                } else {
                    &name
                },
                executable,
            },
            &photon,
        )
    }
}

impl ShareAudioBackend for WindowsShareAudio {
    fn capabilities(&self) -> ShareAudioCaps {
        let supported = self.supported();
        ShareAudioCaps {
            application: supported,
            system_mix: supported,
        }
    }

    fn scope_for(&self, source: &ShareSource) -> AudioScope {
        if !self.supported() {
            return AudioScope::NoAudio;
        }
        match source {
            ShareSource::Monitor { .. } => AudioScope::SystemMix,
            ShareSource::Window { id, .. } => self.window_scope(id),
        }
    }

    fn choices(&self, source: &ShareSource) -> Vec<AudioScope> {
        if !self.supported() {
            return Vec::new();
        }
        let mut choices = vec![self.scope_for(source), AudioScope::SystemMix];
        choices.retain(|scope| *scope != AudioScope::NoAudio);
        choices.dedup();
        choices
    }

    fn start(
        &self,
        scope: AudioScope,
        sink: AudioFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, ShareAudioError>> {
        Box::pin(async move {
            let processes = processes(&scope, self.own_pid)?;
            let running = Arc::new(AtomicBool::new(true));
            let pump = Pump {
                processes,
                running: Arc::clone(&running),
                sink,
            };
            // Made before the wait, so a share that is given up while it starts stops the pump.
            let handle = CaptureHandle::new(move || {
                running.store(false, Ordering::SeqCst);
                Ok(())
            });
            let (ready, opened) = oneshot::channel();
            thread::Builder::new()
                .name("share-audio".to_owned())
                .spawn(move || pump.run(ready))
                .map_err(LoopbackError::ThreadSpawn)?;
            if !opened.await.map_err(LoopbackError::ThreadGone)?? {
                return Err(ShareAudioError::ScopeUnavailable { scope });
            }
            tracing::info!(?processes, "share audio capturing");
            Ok(handle)
        })
    }
}
