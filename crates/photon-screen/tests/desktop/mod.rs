//! What the tests on a real Windows desktop share.
#![allow(
    dead_code,
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::panic,
    reason = "each test uses some of this, and fails by panicking"
)]

use std::process::{Child, Command};
use std::time::{Duration, Instant};

use photon_platform::{PickRequest, ScreenCaptureBackend, ShareSource, SourceChooser};
use photon_screen::windows::WindowsScreenBackend;

/// A slow machine opens a window and starts a capture well within this.
pub const PATIENCE: Duration = Duration::from_secs(20);

const EVERYTHING: PickRequest = PickRequest {
    monitors: true,
    windows: true,
};

/// Closes the program it started, also when the test fails.
pub struct Program(pub Child);

impl Program {
    pub fn notepad() -> Self {
        Self(Command::new("notepad.exe").spawn().expect("start Notepad"))
    }

    pub fn close(&mut self) {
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

pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

/// Picks the first listed source that `wanted` accepts, asking again until there is one.
pub async fn pick(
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

pub fn is_notepad(source: &ShareSource) -> bool {
    matches!(source, ShareSource::Window { title, .. } if title.contains("Notepad"))
}
