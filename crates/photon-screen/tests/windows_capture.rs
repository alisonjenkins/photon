//! Sharing a real screen and a real window on Windows, picked the way the app picks them.
//! Needs a signed-in desktop: `scripts/windows-test.sh` runs it in the Windows test machine.
#![cfg(target_os = "windows")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::panic,
    reason = "tests fail by panicking"
)]

mod desktop;

use std::sync::{Arc, mpsc};
use std::time::Instant;

use desktop::{PATIENCE, Program, is_notepad, pick, runtime};
use photon_platform::{CaptureStartError, ScreenCaptureBackend, ShareSource, SourceChooser};
use photon_screen::windows::WindowsScreenBackend;
use photon_types::VideoPicture;

/// Whether the picture shows something, instead of one flat colour.
fn shows_something(picture: &VideoPicture) -> bool {
    match picture {
        VideoPicture::Rgba(frame) => {
            let mut pixels = frame.data.as_chunks::<4>().0.iter();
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
