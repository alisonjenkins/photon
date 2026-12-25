//! The voice message or the video in hand: fetched, read, and played by the platform's player.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::time::Duration;

use photon_api::Observable;
use photon_api::media::MediaKey;
use photon_api::voice_messages::VoicePlaying;
use photon_api::voice_messages::VoiceState;
use photon_platform::voice_player::TellVoice;
use photon_platform::voice_player::VoiceProgress;
use photon_platform::voice_player::VoiceRun;

use crate::request_ui_wake;

/// What can be in hand.
pub trait Clip: Clone + Send + 'static {
    type Player: ?Sized + Send + Sync;

    /// What it is called in the log.
    const NAME: &'static str;

    fn lasts(&self) -> Duration;

    fn play(self, player: &Self::Player, from: Duration, tell: TellVoice) -> VoiceRun;
}

struct InHand<C> {
    /// Which asking this is: what an earlier one still says is not heard.
    turn: u64,
    shown: VoicePlaying,
    clip: Option<C>,
    /// The playing, which stops when this goes.
    run: Option<VoiceRun>,
}

impl<C: Clip> InHand<C> {
    fn standing(&self) -> Standing {
        match (self.shown.state, &self.clip) {
            (VoiceState::Loading, _) => Standing::Loading,
            (VoiceState::Failed, _) => Standing::Failed,
            // Paused before it was here.
            (_, None) => Standing::Elsewhere,
            (state, Some(clip)) => Standing::Here {
                playing: state == VoiceState::Playing,
                at: self.shown.at,
                length: clip.lasts(),
            },
        }
    }
}

struct Held<C: Clip> {
    turns: u64,
    in_hand: Option<InHand<C>>,
    player: Option<Arc<C::Player>>,
}

impl<C: Clip> Held<C> {
    fn standing(&self, key: &MediaKey) -> Standing {
        self.in_hand
            .as_ref()
            .filter(|now| now.shown.key == *key)
            .map_or(Standing::Elsewhere, InHand::standing)
    }
}

impl<C: Clip> Default for Held<C> {
    fn default() -> Self {
        Self {
            turns: 0,
            in_hand: None,
            player: None,
        }
    }
}

/// What an asking to play leads to.
pub enum Asked {
    /// It plays already, or cannot.
    Done,
    /// Its file is wanted, for [`ClipInHand::fetched`] with this turn.
    Fetch(u64),
}

/// How one clip stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Another is in hand, or none.
    Elsewhere,
    Loading,
    Failed,
    Here {
        playing: bool,
        at: Duration,
        length: Duration,
    },
}

/// The one voice message or video in hand, and what plays it.
pub struct ClipInHand<C: Clip> {
    held: Mutex<Held<C>>,
    seen: Arc<Observable<Option<VoicePlaying>>>,
    after: OnceLock<After>,
}

/// Told of each one that was played to its end.
pub type After = Box<dyn Fn(&MediaKey) + Send + Sync>;

impl<C: Clip> Default for ClipInHand<C> {
    fn default() -> Self {
        Self {
            held: Mutex::default(),
            seen: Arc::new(Observable::new(None, request_ui_wake)),
            after: OnceLock::new(),
        }
    }
}

impl<C: Clip> ClipInHand<C> {
    fn held(&self) -> MutexGuard<'_, Held<C>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change what is in hand, and show it when it differs.
    fn change<T>(&self, change: impl FnOnce(&mut Held<C>) -> T) -> T {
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

    pub fn use_player(&self, player: Arc<C::Player>) {
        self.held().player = Some(player);
    }

    /// Tell `after` of each one that was played to its end. The first one stays.
    pub fn tell_after(&self, after: impl FnOnce() -> After) {
        self.after.get_or_init(after);
    }

    pub fn player(&self) -> Option<Arc<C::Player>> {
        self.held().player.clone()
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
    pub fn fetched(this: &Arc<Self>, turn: u64, clip: Option<C>) {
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

    /// [`Self::fetched`], and it plays from `at`.
    pub fn fetched_at(this: &Arc<Self>, turn: u64, clip: Option<C>, at: Duration) {
        this.for_turn(turn, |in_hand| in_hand.shown.at = at);
        Self::fetched(this, turn, clip);
    }

    /// [`Self::fetched`], but it waits at `at` until it is played.
    pub fn fetched_paused(&self, turn: u64, clip: Option<C>, at: Duration) {
        self.for_turn(turn, |in_hand| {
            let Some(clip) = clip else {
                in_hand.shown.state = VoiceState::Failed;
                return;
            };
            in_hand.shown.length = Some(clip.lasts());
            in_hand.shown.state = VoiceState::Paused;
            in_hand.shown.at = at;
            in_hand.clip = Some(clip);
        });
    }

    /// How `key` stands.
    pub fn standing(&self, key: &MediaKey) -> Standing {
        self.held().standing(key)
    }

    /// Change what is in hand, if it is still the one asked for in `turn`.
    fn for_turn(&self, turn: u64, change: impl FnOnce(&mut InHand<C>)) {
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
        let run = clip.play(
            &player,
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
            let ended = self.change(|held| held.in_hand.take_if(|now| now.turn == turn));
            if let (Some(ended), Some(after)) = (ended, self.after.get()) {
                after(&ended.shown.key);
            }
            return;
        }
        self.for_turn(turn, |in_hand| match progress {
            VoiceProgress::At(at) => in_hand.shown.at = at,
            VoiceProgress::Failed | VoiceProgress::Ended => {
                tracing::warn!("a {} could not be played", C::NAME);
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

    /// Pause `key`, if it is the one in hand, and move it to `at`.
    pub fn pause_at(&self, key: &MediaKey, at: Duration) {
        if self.standing(key) == Standing::Elsewhere {
            return;
        }
        self.pause();
        self.change(|held| {
            if let Some(in_hand) = held.in_hand.as_mut().filter(|now| now.shown.key == *key) {
                in_hand.shown.at = at;
            }
        });
    }

    /// Begin the one that plays anew from where it is, as how it is played has changed.
    pub fn go_on(this: &Arc<Self>) {
        let plays = |held: &mut Held<C>| {
            let next = held.turns.saturating_add(1);
            let now = held.in_hand.as_mut()?;
            if now.shown.state != VoiceState::Playing {
                return None;
            }
            now.turn = next;
            now.run = None;
            held.turns = next;
            Some(next)
        };
        if let Some(turn) = this.change(plays) {
            Self::start(this, turn);
        }
    }

    /// What is in hand, with its clip once that is here.
    pub fn now(&self) -> Option<(MediaKey, Option<C>)> {
        self.held()
            .in_hand
            .as_ref()
            .map(|in_hand| (in_hand.shown.key.clone(), in_hand.clip.clone()))
    }

    /// Stop `key`, if it is the one in hand, and hold none.
    pub fn stop_only(&self, key: &MediaKey) {
        self.change(|held| held.in_hand.take_if(|now| now.shown.key == *key));
    }

    /// Stop, and hold none.
    pub fn stop(&self) {
        self.change(|held| held.in_hand = None);
    }
}
