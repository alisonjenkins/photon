//! The user's own sounds on the soundboard (spec 021 B3), read and ready to go out.

use std::path::Path;
use std::sync::Arc;

use photon_api::sounds::{BoardSound, OwnSlot, OwnSoundVm};
use photon_platform::sound::SoundClip;

use super::own::shortened;

/// One of the user's sounds.
#[derive(Debug, Clone)]
pub struct OwnSound {
    name: Arc<str>,
    clip: SoundClip,
}

impl OwnSound {
    /// `clip`, named after the `file` it was read from.
    pub(crate) fn new(file: &Path, clip: SoundClip) -> Self {
        let name = file.file_stem().unwrap_or(file.as_os_str());
        let name = shortened(&name.to_string_lossy(), 12, 4);
        Self {
            name: name.into(),
            clip,
        }
    }
}

/// The user's sounds, in the order of their places.
#[derive(Debug, Default)]
pub struct OwnBoard(Vec<(OwnSlot, OwnSound)>);

impl OwnBoard {
    /// Put `own` in `slot` in place of what was there, or clear the place.
    pub(crate) fn put(&mut self, slot: OwnSlot, own: Option<OwnSound>) {
        self.0.retain(|(taken, _)| *taken != slot);
        self.0.extend(own.map(|own| (slot, own)));
        self.0
            .sort_by_key(|(slot, _)| OwnSlot::ALL.iter().position(|other| other == slot));
    }

    /// The sound in `slot`.
    pub(crate) fn clip(&self, slot: OwnSlot) -> Option<SoundClip> {
        let (_, own) = self.0.iter().find(|(taken, _)| *taken == slot)?;
        Some(own.clip.clone())
    }

    /// The sounds, as a GUI lists them.
    pub(crate) fn vm(&self) -> Arc<[OwnSoundVm]> {
        self.0
            .iter()
            .map(|(slot, own)| OwnSoundVm {
                sound: BoardSound::Own(*slot),
                name: Arc::clone(&own.name),
            })
            .collect()
    }
}
