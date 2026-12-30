//! A background picture of the user's own: asks for a file and reads it.
//!
//! Reading is on a thread of its own, which ends with the answer.

use std::path::{Path, PathBuf};

use photon_core::background::read;
use photon_core::background::{BackgroundError, BackgroundFiles, OnChosen, OnLoaded};
use photon_core::picture::DynamicImage;
#[cfg(target_os = "linux")]
use photon_text::tr;

/// The largest file read, in bytes.
const MAX_FILE: u64 = 64 * 1024 * 1024;

/// Background pictures from files on this computer.
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeBackgroundFiles;

impl BackgroundFiles for NativeBackgroundFiles {
    fn choose(&self, chosen: OnChosen) {
        on_a_thread(move || chosen(ask()));
    }

    fn load(&self, file: PathBuf, loaded: OnLoaded) {
        on_a_thread(move || loaded(load(&file)));
    }
}

fn on_a_thread(work: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("background".to_owned())
        .spawn(work);
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start the background picture thread");
    }
}

#[cfg(target_os = "linux")]
fn ask() -> Result<Option<PathBuf>, BackgroundError> {
    use ashpd::desktop::file_chooser::FileFilter;

    let kinds = FileFilter::new("Pictures")
        .mimetype("image/png")
        .mimetype("image/jpeg")
        .mimetype("image/webp")
        .mimetype("image/gif");
    let file = crate::files::ask_for_file(tr!("Choose a background"), "Choose", Some(kinds));
    futures_lite::future::block_on(file).map_err(|error| {
        tracing::warn!(%error, "could not ask for a background picture");
        BackgroundError::NoChooser
    })
}

/// This target has no file chooser.
#[cfg(not(target_os = "linux"))]
const fn ask() -> Result<Option<PathBuf>, BackgroundError> {
    Err(BackgroundError::NoChooser)
}

fn load(file: &Path) -> Result<DynamicImage, BackgroundError> {
    let unreadable = |error: std::io::Error| {
        tracing::warn!(%error, "could not read a background picture");
        BackgroundError::Unreadable
    };
    let found = std::fs::metadata(file).map_err(unreadable)?;
    // Opening a pipe would wait for its other end.
    if !found.is_file() {
        return Err(BackgroundError::Unreadable);
    }
    if found.len() > MAX_FILE {
        return Err(BackgroundError::NotAPicture);
    }
    read(&std::fs::read(file).map_err(unreadable)?)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn loaded(file: PathBuf) -> Result<(u32, u32), BackgroundError> {
        let (answer, answers) = mpsc::channel();
        let told = move |loaded: Result<DynamicImage, BackgroundError>| {
            let size = loaded.map(|picture| (picture.width(), picture.height()));
            answer.send(size).expect("the test waits");
        };
        NativeBackgroundFiles.load(file, Box::new(told));
        answers.recv().expect("an answer")
    }

    #[test]
    fn a_large_picture_is_made_smaller_and_other_files_say_why_not() {
        let dir = tempfile::tempdir().expect("a directory");
        let picture = dir.path().join("wide.png");
        DynamicImage::new_rgb8(3840, 1080)
            .save(&picture)
            .expect("it is written");
        assert_eq!(loaded(picture), Ok((1920, 540)));

        let words = dir.path().join("words.png");
        std::fs::write(&words, "hello").expect("it is written");
        assert_eq!(loaded(words), Err(BackgroundError::NotAPicture));
        let gone = dir.path().join("gone.png");
        assert_eq!(loaded(gone), Err(BackgroundError::Unreadable));
        assert_eq!(
            loaded(dir.path().to_owned()),
            Err(BackgroundError::Unreadable)
        );
    }
}
