//! Voice messages as they are in hand: each plays at the speed the user chose.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use photon_api::Observable;
use photon_api::voice_messages::VoiceSpeed;
use photon_platform::voice_player::{HowToPlay, TellVoice, VoiceClip, VoicePlayer, VoiceRun};
use serde::{Deserialize, Serialize};

use crate::clip_in_hand::{Clip, ClipInHand};
use crate::request_ui_wake;
use crate::settings::{Setting, SettingsService};

/// The speed as it is kept: how many hundredths of the spoken one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptSpeed {
    percent: u16,
}

impl Default for KeptSpeed {
    fn default() -> Self {
        Self { percent: 100 }
    }
}

impl Setting for KeptSpeed {
    const KEY: &'static str = "voice-message-speed";
}

impl KeptSpeed {
    const fn of(speed: VoiceSpeed) -> Self {
        let percent = match speed {
            VoiceSpeed::Spoken => 100,
            VoiceSpeed::Faster => 150,
            VoiceSpeed::Double => 200,
        };
        Self { percent }
    }

    fn speed(self) -> VoiceSpeed {
        let known = VoiceSpeed::ALL.into_iter().find(|speed| Self::of(*speed) == self);
        known.unwrap_or_default()
    }
}

/// A voice message, and how fast they play now.
#[derive(Clone)]
pub struct Spoken {
    clip: VoiceClip,
    speed: Arc<Observable<VoiceSpeed>>,
}

impl Clip for Spoken {
    type Player = dyn VoicePlayer;

    const NAME: &'static str = "voice message";

    fn lasts(&self) -> Duration {
        self.clip.lasts()
    }

    fn play(self, player: &Self::Player, from: Duration, tell: TellVoice) -> VoiceRun {
        let speed = self.speed.snapshot().times();
        player.play(self.clip, HowToPlay { from, speed }, tell)
    }
}

/// The voice message in hand, and the speed.
pub struct Voices {
    pub hand: Arc<ClipInHand<Spoken>>,
    speed: Arc<Observable<VoiceSpeed>>,
    settings: OnceLock<Arc<SettingsService>>,
}

impl Default for Voices {
    fn default() -> Self {
        Self {
            hand: Arc::default(),
            speed: Arc::new(Observable::new(VoiceSpeed::default(), request_ui_wake)),
            settings: OnceLock::new(),
        }
    }
}

impl Voices {
    /// Stop the one in hand.
    pub fn stop(&self) {
        self.hand.stop();
    }

    /// `clip`, to be taken in hand.
    pub fn spoken(&self, clip: VoiceClip) -> Spoken {
        Spoken {
            clip,
            speed: Arc::clone(&self.speed),
        }
    }

    pub fn speed(&self) -> &Observable<VoiceSpeed> {
        &self.speed
    }

    /// Play at the speed `settings` keep, and keep it there.
    pub fn keep_speed(&self, settings: Arc<SettingsService>) {
        settings.keep::<KeptSpeed>();
        if let Some(kept) = settings.value::<KeptSpeed>() {
            self.speed.publish(kept.speed());
        }
        let _ = self.settings.set(settings);
    }

    pub fn set_speed(&self, speed: VoiceSpeed) {
        if *self.speed.snapshot() == speed {
            return;
        }
        self.speed.publish(speed);
        if let Some(settings) = self.settings.get()
            && let Err(error) = settings.set(&KeptSpeed::of(speed))
        {
            tracing::warn!(%error, "the speed of voice messages was not kept");
        }
        ClipInHand::go_on(&self.hand);
    }
}
