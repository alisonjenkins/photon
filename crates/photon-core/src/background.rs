//! A picture of the user's own behind the window's panels, in place of the night sky.
//!
//! The core keeps which file was chosen and shows it on the appearance page. Asking for a file
//! and reading it is the platform's, behind [`BackgroundFiles`]; a GUI without one shows no row.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::Observable;
use photon_api::settings::{Background, Edit, Row, SettingsEditError};
use photon_text::tr;
use serde::{Deserialize, Serialize};

use crate::picture::DynamicImage;
use crate::request_ui_wake;
use crate::settings::sections::appearance::PAGE;
use crate::settings::{Setting, SettingsService};
use crate::sounds::own::name_of;

const ROW: &str = "background";
const CHOOSE: &str = "choose-background";
const SKY: &str = "night-sky";

/// The longest side kept, in pixels: sharp enough behind glass, and at most 15 MB.
pub const MAX_SIDE: u32 = 1920;

/// How much of the picture's light is left, in 256ths: text over it stays readable.
const LIGHT: u32 = 90;

/// Why a file can't be used as a background.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BackgroundError {
    /// The file is gone or may not be read.
    #[error("The file could not be read. The background was not changed.")]
    Unreadable,
    /// It is no picture, of a kind Photon does not know, or far too large.
    #[error("Photon can show PNG, JPEG, WebP and GIF pictures. The background was not changed.")]
    NotAPicture,
    /// The desktop could not ask for a file.
    #[error("The file chooser did not open.")]
    NoChooser,
}

/// Told which file the user chose; `None` when they closed the chooser.
pub type OnChosen = Box<dyn FnOnce(Result<Option<PathBuf>, BackgroundError>) + Send>;
/// Told what the file shows, no larger than [`MAX_SIDE`].
pub type OnLoaded = Box<dyn FnOnce(Result<DynamicImage, BackgroundError>) + Send>;

/// Asks for picture files and reads them. Both return at once and answer from any thread.
pub trait BackgroundFiles: Send + Sync {
    /// Ask the user for a picture file.
    fn choose(&self, chosen: OnChosen);
    /// Read `file`.
    fn load(&self, file: PathBuf, loaded: OnLoaded);
}

/// The file chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackgroundFile {
    file: Option<PathBuf>,
}

impl Setting for BackgroundFile {
    const KEY: &'static str = "background";
}

struct State {
    settings: Arc<SettingsService>,
    files: Option<Arc<dyn BackgroundFiles>>,
    /// The file chooser is open.
    choosing: bool,
    /// Counts the pictures asked for: only the newest is shown when it has been read.
    asked: u64,
    /// What went wrong last.
    problem: Option<String>,
}

/// The picture behind the panels, and its row on the appearance page.
pub struct BackgroundShared {
    shown: Observable<Option<Arc<Background>>>,
    state: Mutex<State>,
}

impl std::fmt::Debug for BackgroundShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackgroundShared").finish_non_exhaustive()
    }
}

impl BackgroundShared {
    pub fn new(settings: Arc<SettingsService>) -> Self {
        settings.keep::<BackgroundFile>();
        Self {
            shown: Observable::new(None, request_ui_wake),
            state: Mutex::new(State {
                settings,
                files: None,
                choosing: false,
                asked: 0,
                problem: None,
            }),
        }
    }

    /// The picture to show; `None` for the night sky.
    pub const fn shown(&self) -> &Observable<Option<Arc<Background>>> {
        &self.shown
    }

    /// Keep the choice in `settings` from now on.
    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        settings.keep::<BackgroundFile>();
        self.state().settings = settings;
    }

    /// Ask for and read files through `files`, starting with the one chosen before.
    pub fn use_files(self: &Arc<Self>, files: &Arc<dyn BackgroundFiles>) {
        self.state().files = Some(Arc::clone(files));
        self.show_row();
        let Some(file) = self.kept() else {
            return;
        };
        let name = name_of(&file);
        let asked = self.ask();
        let shared = Arc::clone(self);
        let loaded = move |loaded: Result<DynamicImage, BackgroundError>| match loaded {
            Ok(picture) => shared.show(asked, &picture),
            Err(error) => {
                tracing::warn!(%error, "background picture not loaded");
                shared.fail(tr!("{name} could not be read, so the night sky shows.", name = name));
            }
        };
        files.load(file, Box::new(loaded));
    }

    /// Whether `row` of the appearance page is this one.
    #[must_use]
    pub fn has(row: &str) -> bool {
        row == ROW
    }

    /// Apply `edit` to the row.
    ///
    /// # Errors
    /// [`SettingsEditError::UnknownRow`] while the row is not shown, and for an edit it does
    /// not take.
    pub fn edit(self: &Arc<Self>, edit: &Edit) -> Result<(), SettingsEditError> {
        let unknown = || SettingsEditError::UnknownRow {
            page: PAGE.id.to_owned(),
            row: ROW.to_owned(),
        };
        let files = self.state().files.clone().ok_or_else(unknown)?;
        match edit {
            Edit::Action(CHOOSE) => self.choose(&files),
            Edit::Action(SKY) => {
                self.ask();
                self.keep(None);
                self.shown.publish(None);
            }
            _ => return Err(unknown()),
        }
        Ok(())
    }

    fn choose(self: &Arc<Self>, files: &Arc<dyn BackgroundFiles>) {
        if std::mem::replace(&mut self.state().choosing, true) {
            tracing::debug!("the file chooser is already open");
            return;
        }
        let shared = Arc::clone(self);
        let reader = Arc::clone(files);
        files.choose(Box::new(move |chosen| {
            shared.state().choosing = false;
            match chosen {
                Ok(Some(file)) => shared.try_out(&reader, file),
                Ok(None) => shared.settle(),
                Err(error) => shared.fail(error.to_string()),
            }
        }));
    }

    /// Use `file` if it is a picture.
    fn try_out(self: &Arc<Self>, files: &Arc<dyn BackgroundFiles>, file: PathBuf) {
        let asked = self.ask();
        let shared = Arc::clone(self);
        let chosen = file.clone();
        let loaded = move |loaded: Result<DynamicImage, BackgroundError>| match loaded {
            Ok(picture) if shared.is_newest(asked) => {
                shared.keep(Some(chosen));
                shared.show(asked, &picture);
            }
            Ok(_) => tracing::debug!("another background was chosen meanwhile"),
            Err(error) => {
                tracing::info!(?error, "chosen file can't be a background");
                shared.fail(error.to_string());
            }
        };
        files.load(file, Box::new(loaded));
    }

    /// A new picture, or none, is wanted: one still being read no longer is.
    fn ask(&self) -> u64 {
        let mut state = self.state();
        state.asked = state.asked.wrapping_add(1);
        state.asked
    }

    fn is_newest(&self, asked: u64) -> bool {
        self.state().asked == asked
    }

    fn show(&self, asked: u64, picture: &DynamicImage) {
        let dimmed = Arc::new(dimmed(picture));
        // Held while it is published, so that going back to the sky meanwhile stays.
        let state = self.state();
        if state.asked == asked {
            tracing::info!(
                width = dimmed.width,
                height = dimmed.height,
                "background shown"
            );
            self.shown.publish(Some(dimmed));
        }
        drop(state);
    }

    fn keep(&self, file: Option<PathBuf>) {
        let mut state = self.state();
        // It shows either way; only the next start would forget it.
        state.problem = state
            .settings
            .set(&BackgroundFile { file })
            .err()
            .map(|_| "The choice could not be saved.".to_owned());
        drop(state);
        self.show_row();
    }

    fn fail(&self, why: String) {
        self.state().problem = Some(why);
        self.show_row();
    }

    /// Nothing changed; an earlier reason has been read.
    fn settle(&self) {
        self.state().problem = None;
        self.show_row();
    }

    fn show_row(&self) {
        let file = self.kept();
        let state = self.state();
        let hint = match (&state.problem, &file) {
            (Some(why), _) => why.clone(),
            (None, Some(file)) => {
                let name = name_of(file);
                tr!("Shows {name}, darkened so text stays readable.", name = name)
            }
            (None, None) => "The night sky. A picture of yours can show instead.".to_owned(),
        };
        let row = Row::note(ROW, "Background")
            .hint(hint)
            .action(CHOOSE, "Choose picture");
        let row = if file.is_some() {
            row.action(SKY, "Use night sky")
        } else {
            row
        };
        state.settings.show_more(PAGE.id, "background", vec![row]);
        drop(state);
    }

    fn kept(&self) -> Option<PathBuf> {
        let kept: BackgroundFile = self.state().settings.value().unwrap_or_default();
        kept.file
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `picture`, dark enough to read text on. Done once here, so that drawing it costs no more
/// than drawing any picture.
fn dimmed(picture: &DynamicImage) -> Background {
    // See-through parts show black.
    let light = |channel: u8, alpha: u8| {
        let lit = u32::from(channel)
            .saturating_mul(alpha.into())
            .saturating_mul(LIGHT)
            / (255 * 256);
        u8::try_from(lit).unwrap_or(u8::MAX)
    };
    let pixels = picture.to_rgba8();
    let (width, height) = pixels.dimensions();
    let rgba: Vec<u8> = pixels
        .pixels()
        .flat_map(|pixel| {
            let [red, green, blue, alpha] = pixel.0;
            [
                light(red, alpha),
                light(green, alpha),
                light(blue, alpha),
                u8::MAX,
            ]
        })
        .collect();
    Background {
        width,
        height,
        rgba: rgba.into(),
    }
}

/// Read the picture in `bytes`, no larger than [`MAX_SIDE`].
///
/// # Errors
/// [`BackgroundError::NotAPicture`] when it is none, or takes too much memory to read.
pub fn read(bytes: &[u8]) -> Result<DynamicImage, BackgroundError> {
    /// The user's own file may be larger than what strangers send: a photo of 60 megapixels.
    const MAX_BYTES: u64 = 256 * 1024 * 1024;
    crate::picture::decode_bounded(bytes, MAX_SIDE, MAX_BYTES).map_err(|error| {
        tracing::info!(%error, "not a picture Photon can show");
        BackgroundError::NotAPicture
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_darkened_and_has_no_holes() {
        let white = image::RgbaImage::from_fn(2, 1, |x, _| {
            image::Rgba([255, 255, 255, if x == 0 { 255 } else { 0 }])
        });
        let shown = dimmed(&DynamicImage::ImageRgba8(white));
        assert_eq!((shown.width, shown.height), (2, 1));
        assert_eq!(&shown.rgba[..], [89, 89, 89, 255, 0, 0, 0, 255]);
    }

    #[test]
    fn what_is_no_picture_says_so() {
        assert!(matches!(read(b"hello"), Err(BackgroundError::NotAPicture)));
    }
}
