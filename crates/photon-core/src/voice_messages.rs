//! The voice message in hand: fetched, read, and played by the platform's player.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;

use photon_api::Observable;
use photon_api::media::MediaKey;
use photon_api::voice_messages::VoicePlaying;
use photon_api::voice_messages::VoiceState;
use photon_platform::voice_player::VoiceClip;
use photon_platform::voice_player::VoicePlayer;
use photon_platform::voice_player::VoiceProgress;
use photon_platform::voice_player::VoiceRun;

use crate::request_ui_wake;

struct InHand {
    /// Which asking this is: what an earlier one still says is not heard.
    turn: u64,
    shown: VoicePlaying,
    clip: Option<VoiceClip>,
    /// The sound, which stops when this goes.
    run: Option<VoiceRun>,
}

#[derive(Default)]
struct Held {
    turns: u64,
    in_hand: Option<InHand>,
    player: Option<Arc<dyn VoicePlayer>>,
}

/// What an asking to play leads to.
pub enum Asked {
    /// It plays already, or cannot.
    Done,
    /// Its file is wanted, for [`VoiceMessages::fetched`] with this turn.
    Fetch(u64),
}

/// The one voice message in hand, and what plays it.
pub struct VoiceMessages {
    held: Mutex<Held>,
    seen: Arc<Observable<Option<VoicePlaying>>>,
}

impl Default for VoiceMessages {
    fn default() -> Self {
        Self {
            held: Mutex::default(),
            seen: Arc::new(Observable::new(None, request_ui_wake)),
        }
    }
}

impl VoiceMessages {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change what is in hand, and show it when it differs.
    fn change<T>(&self, change: impl FnOnce(&mut Held) -> T) -> T {
        let mut held = self.held();
        let value = change(&mut held);
        let shown = held.in_hand.as_ref().map(|in_hand| in_hand.shown.clone());
        // Published under the lock, so two changes cannot swap.
        if *self.seen.snapshot() != shown {
            self.seen.publish(shown);
        }
        drop(held);
        value
    }

    pub fn use_player(&self, player: Arc<dyn VoicePlayer>) {
        self.held().player = Some(player);
    }

    pub fn can_play(&self) -> bool {
        self.held().player.is_some()
    }

    pub fn seen(&self) -> Arc<Observable<Option<VoicePlaying>>> {
        Arc::clone(&self.seen)
    }

    /// Take `key` in hand, in place of any other, to play from `from` or where it was paused.
    pub fn ask(this: &Arc<Self>, key: &MediaKey, from: Option<Duration>) -> Asked {
        let (turn, here) = this.change(|held| {
            held.turns = held.turns.saturating_add(1);
            let before = held
                .in_hand
                .take()
                .filter(|before| before.shown.key == *key);
            let (clip, at, length) = before.map_or((None, Duration::ZERO, None), |before| {
                (before.clip, before.shown.at, before.shown.length)
            });
            let here = clip.is_some();
            held.in_hand = Some(InHand {
                turn: held.turns,
                shown: VoicePlaying {
                    key: key.clone(),
                    state: VoiceState::Loading,
                    at: from.unwrap_or(at),
                    length,
                },
                clip,
                run: None,
            });
            (held.turns, here)
        });
        if here {
            Self::start(this, turn);
            return Asked::Done;
        }
        Asked::Fetch(turn)
    }

    /// The file asked for in `turn` is here and read, or is not to be had.
    pub fn fetched(this: &Arc<Self>, turn: u64, clip: Option<VoiceClip>) {
        this.for_turn(turn, |in_hand| {
            if let Some(clip) = clip {
                in_hand.shown.length = Some(clip.lasts());
                in_hand.clip = Some(clip);
            } else {
                in_hand.shown.state = VoiceState::Failed;
            }
        });
        Self::start(this, turn);
    }

    /// Change what is in hand, if it is still the one asked for in `turn`.
    fn for_turn(&self, turn: u64, change: impl FnOnce(&mut InHand)) {
        self.change(|held| {
            if let Some(in_hand) = held.in_hand.as_mut().filter(|now| now.turn == turn) {
                change(in_hand);
            }
        });
    }

    /// Play what is in hand, if it is still the one asked for in `turn` and is here.
    fn start(this: &Arc<Self>, turn: u64) {
        let ready = this.change(|held| {
            let player = held.player.clone()?;
            let in_hand = held.in_hand.as_mut().filter(|now| now.turn == turn)?;
            let clip = in_hand.clip.clone()?;
            in_hand.shown.state = VoiceState::Playing;
            Some((player, clip, in_hand.shown.at))
        });
        let Some((player, clip, from)) = ready else {
            return;
        };
        let weak = Arc::downgrade(this);
        // Not under the lock: a player may tell of its progress before it returns.
        let run = player.play(
            clip,
            from,
            Arc::new(move |progress| {
                if let Some(this) = weak.upgrade() {
                    this.told(turn, progress);
                }
            }),
        );
        // A run that is no longer wanted is dropped here, which stops it.
        this.for_turn(turn, |in_hand| {
            if in_hand.shown.state == VoiceState::Playing {
                in_hand.run = Some(run);
            }
        });
    }

    fn told(&self, turn: u64, progress: VoiceProgress) {
        if progress == VoiceProgress::Ended {
            self.change(|held| {
                held.in_hand.take_if(|now| now.turn == turn);
            });
            return;
        }
        self.for_turn(turn, |in_hand| match progress {
            VoiceProgress::At(at) => in_hand.shown.at = at,
            VoiceProgress::Failed | VoiceProgress::Ended => {
                tracing::warn!("a voice message could not be played");
                in_hand.shown.state = VoiceState::Failed;
                in_hand.run = None;
            }
        });
    }

    /// Pause the one that plays, or give up fetching it.
    pub fn pause(&self) {
        self.change(|held| {
            // What the run or the fetch under way still says is not heard.
            held.turns = held.turns.saturating_add(1);
            let turn = held.turns;
            if let Some(in_hand) = &mut held.in_hand {
                in_hand.turn = turn;
                in_hand.run = None;
                if in_hand.shown.state != VoiceState::Failed {
                    in_hand.shown.state = VoiceState::Paused;
                }
            }
        });
    }

    /// Stop, and hold none.
    pub fn stop(&self) {
        self.change(|held| held.in_hand = None);
    }
}
