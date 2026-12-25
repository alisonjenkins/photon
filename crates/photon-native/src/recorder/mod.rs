//! Writes a call's sound to an Ogg Opus file in the user's downloads folder, which only the
//! user may read.
//!
//! One thread takes the sound as time passes, encodes it and writes a page a second. Out of a
//! recording there is no thread.

mod ogg;

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use photon_codec::opus_codec::{OpusEncoder, OpusEncoderConfig};
use photon_core::saved_file::create_private;
use photon_platform::recording::{CallRecorder, RECORDING_RATE, RecordingEnded, RecordingSource};
use photon_types::AudioFrame;

use ogg::OggOpus;

/// 20 ms, a channel.
const FRAME: u32 = 960;
const FRAME_SAMPLES: usize = 960 * 2;
const FRAMES_A_SECOND: u128 = 50;
/// How often the thread wakes.
const TICK: Duration = Duration::from_millis(100);

/// Records to files in one folder.
#[derive(Debug)]
pub struct FileRecorder {
    dir: Option<PathBuf>,
    running: Mutex<Option<Running>>,
}

#[derive(Debug)]
struct Running {
    /// Dropped to end the recording.
    going: Sender<()>,
    /// What the file came to, once it is whole or could not be written.
    outcome: Receiver<Result<String, String>>,
}

impl FileRecorder {
    /// Files go to `dir`; `None` where there is no such folder, and nothing can be recorded.
    #[must_use]
    pub const fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            running: Mutex::new(None),
        }
    }
}

impl CallRecorder for FileRecorder {
    fn start(
        &self,
        name: &str,
        source: Arc<dyn RecordingSource>,
        ended: RecordingEnded,
    ) -> Result<(), String> {
        let dir = self
            .dir
            .as_deref()
            .ok_or("this computer has no downloads folder")?;
        let (file, path) = create_private(dir, name).map_err(|error| error.to_string())?;
        let config = OpusEncoderConfig {
            // The file loses no packets, so none of its room goes to repairing them.
            inband_fec: false,
            expected_packet_loss_perc: 0,
            ..OpusEncoderConfig::music(2)
        };
        let encoder = OpusEncoder::with_config(RECORDING_RATE, 2, config)
            .map_err(|error| error.to_string())?;
        let (going, stop) = channel();
        let (tell, outcome) = channel();
        std::thread::Builder::new()
            .name("record-call".to_owned())
            .spawn(move || {
                let written = record(file, encoder, &*source, &stop);
                let failed = written.as_ref().err().cloned();
                // Told first: whoever hears that it ended may be waiting for this.
                let _ = tell.send(written.map(|()| called(&path)));
                if let Some(reason) = failed {
                    ended(reason);
                }
            })
            .map_err(|error| error.to_string())?;
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Running { going, outcome });
        Ok(())
    }

    fn stop(&self) -> Result<String, String> {
        let running = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(Running { going, outcome }) = running else {
            return Err("nothing was being recorded".to_owned());
        };
        drop(going);
        outcome
            .recv()
            .unwrap_or_else(|_| Err("the recorder stopped by itself".to_owned()))
    }
}

fn called(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Write `source` to `file` until the other end of `stop` is dropped.
fn record(
    file: File,
    mut encoder: OpusEncoder,
    source: &dyn RecordingSource,
    stop: &Receiver<()>,
) -> Result<(), String> {
    let mut file = OggOpus::start(file, std::process::id()).map_err(|error| error.to_string())?;
    let started = Instant::now();
    let mut written: u128 = 0;
    let mut frame = AudioFrame {
        sample_rate: RECORDING_RATE,
        channels: 2,
        data: vec![0.0; FRAME_SAMPLES],
        timestamp_us: 0,
    };
    loop {
        let going = matches!(stop.recv_timeout(TICK), Err(RecvTimeoutError::Timeout));
        let due = started
            .elapsed()
            .as_millis()
            .saturating_mul(FRAMES_A_SECOND)
            .div_euclid(1_000);
        while written < due {
            source.next(&mut frame.data);
            let packet = encoder.encode(&frame).map_err(|error| error.to_string())?;
            file.packet(packet.as_bytes(), FRAME)
                .map_err(|error| error.to_string())?;
            written = written.saturating_add(1);
        }
        if !going {
            let file = file.finish().map_err(|error| error.to_string())?;
            return file.sync_all().map_err(|error| error.to_string());
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use super::*;

    /// A steady tone's worth of samples: never silent.
    struct Loud;

    impl RecordingSource for Loud {
        fn next(&self, stereo: &mut [f32]) {
            stereo.fill(0.25);
        }
    }

    fn unexpected() -> RecordingEnded {
        Box::new(|reason| panic!("it ended by itself: {reason}"))
    }

    #[test]
    fn a_recording_is_a_whole_file_under_a_free_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Call.ogg"), b"mine").unwrap();
        let recorder = FileRecorder::new(Some(dir.path().to_owned()));
        recorder
            .start("Call.ogg", Arc::new(Loud), unexpected())
            .unwrap();
        std::thread::sleep(Duration::from_millis(250));
        let name = recorder.stop().unwrap();
        assert_ne!(name, "Call.ogg");
        assert_eq!(std::fs::read(dir.path().join("Call.ogg")).unwrap(), b"mine");
        let path = dir.path().join(name);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "someone else can listen to it");
        }
        let bytes = std::fs::read(path).unwrap();
        assert!(bytes.starts_with(b"OggS"));
        assert!(bytes.windows(8).any(|part| part == b"OpusHead"));
        assert!(recorder.stop().is_err(), "it is over");
    }

    #[test]
    fn without_a_folder_nothing_is_recorded() {
        let recorder = FileRecorder::new(None);
        let refused = recorder.start("Call.ogg", Arc::new(Loud), unexpected());
        assert!(refused.is_err());
    }

    #[test]
    fn a_disk_that_fills_up_is_told_of() {
        let full = File::options().write(true).open("/dev/full").unwrap();
        let encoder = OpusEncoder::new(RECORDING_RATE, 2).unwrap();
        let (_going, stop) = channel();
        assert!(record(full, encoder, &Loud, &stop).is_err());
    }
}
