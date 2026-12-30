//! Sharing a real screen and a real window on Windows, picked the way the app picks them.
//! Needs a signed-in desktop: `scripts/windows-test.sh` runs it in the Windows test machine.
#![cfg(target_os = "windows")]
#![allow(clippy::expect_used, clippy::panic, reason = "tests fail by panicking")]

use std::process::{Child, Command};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use photon_platform::{
    CaptureStartError, PickRequest, ScreenCaptureBackend, ShareSource, SourceChooser,
};
use photon_screen::windows::WindowsScreenBackend;
use photon_types::VideoPicture;

/// A slow machine opens a window and starts a capture well within this.
const PATIENCE: Duration = Duration::from_secs(20);

const EVERYTHING: PickRequest = PickRequest {
    monitors: true,
    windows: true,
};

/// Closes the program it started, also when the test fails.
struct Program(Child);

impl Program {
    fn notepad() -> Self {
        Self(Command::new("notepad.exe").spawn().expect("start Notepad"))
    }

    fn close(&mut self) {
        self.0.kill().expect("close Notepad");
        self.0.wait().expect("wait for Notepad");
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

/// Picks the first listed source that `wanted` accepts, asking again until there is one.
async fn pick(
    backend: &WindowsScreenBackend,
    chooser: &SourceChooser,
    wanted: fn(&ShareSource) -> bool,
) -> ShareSource {
    let deadline = Instant::now() + PATIENCE;
    let mut listed = Vec::new();
    while Instant::now() < deadline {
        let answer = async {
            loop {
                if let Some(prompt) = chooser.prompt() {
                    if let Some(source) = prompt.sources.iter().find(|source| wanted(source)) {
                        assert!(chooser.choose(prompt.id, source), "the answer is taken");
                    } else {
                        let _ = chooser.cancel(prompt.id);
                    }
                    return prompt.sources;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let (picked, sources) = tokio::time::timeout(PATIENCE, async {
            tokio::join!(backend.pick(EVERYTHING), answer)
        })
        .await
        .expect("the question is asked and answered");
        if let Ok(source) = picked {
            return source;
        }
        listed = sources;
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("not listed: {listed:?}");
}

/// Whether the picture shows something, instead of one flat colour.
fn shows_something(picture: &VideoPicture) -> bool {
    match picture {
        VideoPicture::Rgba(frame) => {
            let mut pixels = frame.data.chunks_exact(4);
            let first = pixels.next();
            pixels.any(|pixel| Some(pixel) != first)
        }
        VideoPicture::I420(frame) => {
            let mut luma = frame.y().iter();
            let first = luma.next();
            luma.any(|value| Some(value) != first)
        }
        VideoPicture::Mjpeg(_) => false,
    }
}

async fn assert_delivers_a_picture(backend: &WindowsScreenBackend, source: ShareSource) {
    let (sender, frames) = mpsc::channel();
    let sink = Arc::new(move |picture| {
        let _ = sender.send(picture);
    });
    let capture = backend.start(source, sink).await.expect("start");
    let deadline = Instant::now() + PATIENCE;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let picture = frames
            .recv_timeout(left)
            .expect("a picture with something in it");
        assert!(picture.width() > 0 && picture.height() > 0);
        if shows_something(&picture) {
            break;
        }
    }
    capture.stop().expect("stop");
}

const fn is_monitor(source: &ShareSource) -> bool {
    matches!(source, ShareSource::Monitor { .. })
}

fn is_notepad(source: &ShareSource) -> bool {
    matches!(source, ShareSource::Window { title, .. } if title.contains("Notepad"))
}

/// One test, so that two do not start and close Notepad at once.
#[test]
fn a_screen_and_a_window_are_picked_and_captured() {
    let chooser = SourceChooser::default();
    let backend = WindowsScreenBackend::new(chooser.clone());
    runtime().block_on(async {
        let mut notepad = Program::notepad();

        let window = pick(&backend, &chooser, is_notepad).await;
        assert_delivers_a_picture(&backend, window.clone()).await;

        let monitor = pick(&backend, &chooser, is_monitor).await;
        assert_delivers_a_picture(&backend, monitor).await;

        notepad.close();
        let started = backend.start(window, Arc::new(|_| {})).await;
        let Err(error) = started else {
            panic!("a closed window was shared");
        };
        assert!(
            matches!(error, CaptureStartError::SourceGone { .. }),
            "{error:?}"
        );
    });
}
