//! What happens to the camera's picture before it is sent (spec 020): blur, remove or replace
//! the background, and the person's preferences around it.
//!
//! The effect is per person, not per call: it follows them into the next call. Self-view
//! shows it, so what they see is what others see.

use std::fmt;
use std::sync::Arc;

use photon_text::tr;

use crate::Observable;

/// What the core offers for the camera's background.
pub trait CameraEffectsApi: Sized {
    /// The Camera page and the call's camera menu.
    fn camera_effects(&self) -> &Observable<CameraEffectVm>;

    /// Apply one change, keep it, and publish it.
    ///
    /// # Errors
    /// [`CameraEffectsEditError`] when a picked picture cannot be used, or the change could
    /// not be saved (it still applies until the next start).
    fn edit_camera_effect(&self, edit: CameraEffectEdit) -> Result<(), CameraEffectsEditError>;
}

/// How much the background is blurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlurStrength {
    Light,
    Strong,
}

/// An opaque colour, for a removed background.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

/// A picture to put behind the person.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BackgroundId {
    /// One that ships with Photon, by its stable name.
    BuiltIn(Arc<str>),
    /// One the person picked, by the path the core keeps its copy at.
    Picked(Arc<str>),
}

/// What is done to the background.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum CameraEffect {
    /// The camera as it is: the default, and free.
    #[default]
    Off,
    Blur(BlurStrength),
    /// The background becomes one plain colour.
    Remove(Rgb),
    Replace(BackgroundId),
}

/// The colours of the whole picture, whatever is behind the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CameraFilter {
    /// The colours as the camera sees them.
    #[default]
    None,
    Warm,
    Cool,
    Vivid,
    BlackAndWhite,
    Sepia,
}

impl CameraFilter {
    /// Each of them, in the order they are offered.
    pub const ALL: [Self; 6] = [
        Self::None,
        Self::Warm,
        Self::Cool,
        Self::Vivid,
        Self::BlackAndWhite,
        Self::Sepia,
    ];

    /// What it is called.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::None => tr!("None"),
            Self::Warm => tr!("Warm"),
            Self::Cool => tr!("Cool"),
            Self::Vivid => tr!("Vivid"),
            Self::BlackAndWhite => tr!("Black and white"),
            Self::Sepia => tr!("Sepia"),
        }
    }

    /// The one offered after it, and the first after the last.
    #[must_use]
    pub fn next(self) -> Self {
        let mut after = Self::ALL.into_iter().skip_while(|filter| *filter != self);
        after.nth(1).unwrap_or_default()
    }
}

/// Where the effect is computed (spec 020 D2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EffectPath {
    /// The GPU where it can, the CPU where it cannot: the default.
    #[default]
    Automatic,
    /// Always the CPU.
    Cpu,
}

/// Which path is running now, for the page and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunningPath {
    Gpu,
    Cpu,
    /// The GPU was wanted but could not be used; `why` is for the person.
    CpuAfterGpuFailed {
        why: String,
    },
}

/// Everything the person chose about camera effects. Kept by the core across runs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is a switch of its own"
)]
pub struct CameraEffectPrefs {
    pub effect: CameraEffect,
    pub filter: CameraFilter,
    pub path: EffectPath,
    /// Keep everyone the camera sees. Off by default: someone passing behind the person is
    /// covered with the rest of the room.
    pub keep_others: bool,
    /// Brighten the picture when the room is dark. Off by default: it takes some battery.
    pub brighten: bool,
    /// Soften skin, and keep features sharp. Off by default: it takes some battery.
    pub soften: bool,
    /// Leave virtual cameras (OBS, v4l2loopback) alone, since they are usually processed
    /// already (D9). On by default.
    pub skip_virtual_cameras: bool,
    /// Cameras the person chose to apply effects to anyway, by
    /// [`crate::calls::CallDevice::id`].
    pub effects_anyway_on: Vec<Arc<str>>,
}

impl Default for CameraEffectPrefs {
    fn default() -> Self {
        Self {
            effect: CameraEffect::Off,
            filter: CameraFilter::None,
            path: EffectPath::Automatic,
            keep_others: false,
            brighten: false,
            soften: false,
            skip_virtual_cameras: true,
            effects_anyway_on: Vec::new(),
        }
    }
}

impl CameraEffectPrefs {
    /// These preferences with `edit` applied. Every edit is valid; checking a picked picture
    /// is the core's, when it is copied in.
    #[must_use]
    pub fn apply(mut self, edit: CameraEffectEdit) -> Self {
        match edit {
            CameraEffectEdit::Effect(effect) => self.effect = effect,
            CameraEffectEdit::Filter(filter) => self.filter = filter,
            CameraEffectEdit::Path(path) => self.path = path,
            CameraEffectEdit::KeepOthers(on) => self.keep_others = on,
            CameraEffectEdit::Brighten(on) => self.brighten = on,
            CameraEffectEdit::Soften(on) => self.soften = on,
            CameraEffectEdit::SkipVirtualCameras(on) => self.skip_virtual_cameras = on,
            CameraEffectEdit::EffectsAnyway { camera, on } => {
                self.effects_anyway_on.retain(|kept| *kept != camera);
                if on {
                    self.effects_anyway_on.push(camera);
                    self.effects_anyway_on.sort();
                }
            }
        }
        self
    }
}

/// One change on the Camera page or the call's camera menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CameraEffectEdit {
    Effect(CameraEffect),
    Filter(CameraFilter),
    Path(EffectPath),
    /// Keep other people in the picture, or cover them with the background.
    KeepOthers(bool),
    /// Brighten the picture when the room is dark.
    Brighten(bool),
    /// Soften skin, and keep features sharp.
    Soften(bool),
    SkipVirtualCameras(bool),
    /// "Use Photon's anyway" on a camera that would otherwise be skipped, or back.
    EffectsAnyway {
        camera: Arc<str>,
        on: bool,
    },
}

/// Why a camera effect could not be set or kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CameraEffectsEditError {
    /// The picked picture could not be read; `reason` says why.
    PictureUnreadable { path: String, reason: String },
    /// The picked picture is larger than the core accepts.
    PictureTooLarge { path: String, bytes: u64 },
    /// The edit applied but could not be saved.
    Save { reason: String },
}

impl fmt::Display for CameraEffectsEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PictureUnreadable { path, reason } => {
                write!(f, "could not read the picture `{path}`: {reason}")
            }
            Self::PictureTooLarge { path, bytes } => {
                write!(f, "the picture `{path}` is too large ({bytes} bytes)")
            }
            Self::Save { reason } => write!(f, "could not save the camera settings: {reason}"),
        }
    }
}

impl std::error::Error for CameraEffectsEditError {}

/// Something outside Photon that already processes the camera.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UpstreamCamera {
    /// A virtual camera (OBS, v4l2loopback, a camera fan-out); `name` is the device's name.
    Virtual { name: String },
    /// macOS' Portrait or Studio Light, switched on in Control Center.
    OsPortrait,
    /// Windows Studio Effects' background blur.
    OsStudioEffects,
}

/// A background picture a GUI can offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundChoice {
    pub id: BackgroundId,
    pub label: Arc<str>,
}

/// The Camera page and the call's camera menu, as the core publishes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraEffectVm {
    pub prefs: CameraEffectPrefs,
    /// The effect actually applied to the camera in use, after skipping processed cameras.
    pub in_effect: CameraEffect,
    pub upstream: Option<UpstreamCamera>,
    /// `None` while no effect runs.
    pub running: Option<RunningPath>,
    pub backgrounds: Arc<[BackgroundChoice]>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_no_effect_skipping_virtual_cameras_on_any_path() {
        let prefs = CameraEffectPrefs::default();
        assert_eq!(prefs.effect, CameraEffect::Off);
        assert_eq!(prefs.path, EffectPath::Automatic);
        assert!(!prefs.keep_others);
        assert!(!prefs.brighten);
        assert!(!prefs.soften);
        assert!(prefs.skip_virtual_cameras);
        assert!(prefs.effects_anyway_on.is_empty());
    }

    #[test]
    fn stepping_through_the_filters_reaches_each_and_starts_again() {
        let steps = std::iter::successors(Some(CameraFilter::None), |filter| Some(filter.next()));
        let steps: Vec<_> = steps.take(CameraFilter::ALL.len()).collect();
        assert_eq!(steps, CameraFilter::ALL);
        assert_eq!(CameraFilter::Sepia.next(), CameraFilter::None);
    }

    #[test]
    fn an_effect_edit_sets_the_effect_and_nothing_else() {
        let blur = CameraEffect::Blur(BlurStrength::Strong);
        let prefs = CameraEffectPrefs::default().apply(CameraEffectEdit::Effect(blur.clone()));
        assert_eq!(
            prefs,
            CameraEffectPrefs {
                effect: blur,
                ..CameraEffectPrefs::default()
            }
        );
    }

    #[test]
    fn effects_anyway_is_kept_once_per_camera_and_can_be_undone() {
        let cam: Arc<str> = "cam".into();
        let other: Arc<str> = "a-cam".into();
        let anyway = |camera: &Arc<str>, on| CameraEffectEdit::EffectsAnyway {
            camera: Arc::clone(camera),
            on,
        };
        let prefs = CameraEffectPrefs::default()
            .apply(anyway(&cam, true))
            .apply(anyway(&cam, true))
            .apply(anyway(&other, true));
        assert_eq!(
            prefs.effects_anyway_on,
            vec![Arc::clone(&other), Arc::clone(&cam)]
        );
        assert_eq!(
            prefs.apply(anyway(&cam, false)).effects_anyway_on,
            vec![other]
        );
    }

    #[test]
    fn errors_name_the_picture() {
        assert_eq!(
            CameraEffectsEditError::PictureTooLarge {
                path: "/p.png".into(),
                bytes: 9
            }
            .to_string(),
            "the picture `/p.png` is too large (9 bytes)"
        );
    }
}
