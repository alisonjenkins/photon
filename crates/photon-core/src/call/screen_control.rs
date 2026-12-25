//! Letting somebody in the call use the mouse and keyboard of the screen this device shares,
//! and using somebody else's (spec 021 B41).
//!
//! Who watches a share asks, and its user lets one person at a time. What that person does
//! comes as Olm-encrypted messages straight from their device
//! ([`photon_matrixrtc::screen_control`]), and is done here only while all of this holds:
//!
//! - it comes from the one device that was let, and names that permission;
//! - a whole monitor is shared, in full and not paused, and the call is connected, so that
//!   they see all they do;
//! - Photon is not locked, as its user could not take it back then;
//! - it is in order and not late: what was meant for a screen of some seconds ago is dropped.
//!
//! Keys and buttons they hold are let go of whenever anything ends or goes missing, so that
//! none stays down.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures_util::StreamExt as _;
use photon_api::UserId;
use photon_api::frames::{FrameTarget, VideoTrack};
use photon_api::screen_control::{self, ScreenControlVm};
use photon_matrixrtc::screen_control::{Acts, ControlWord, MOST_ACTS};
use photon_matrixrtc::to_device::{ReceivedToDevice, ToDeviceMessage, ToDevicePort};
use photon_platform::call_media::ParticipantId;
use photon_platform::{HeldInput, ScreenInput};
use photon_types::screen_act::{PointerButton, ScreenAct};

use super::frames::target;
use super::keys::{KeyClock, Timed};
use super::status::CallDetail;

/// How long an ask waits for its answer, on both sides.
pub const ASK_FOR: Duration = Duration::from_mins(1);
/// How long somebody who was told no is told so again without asking the user.
pub const QUIET_FOR: Duration = Duration::from_mins(1);
/// How long the one who asked is shown the no.
pub const SHOW_NO_FOR: Duration = Duration::from_secs(6);
/// Acts that come this much later than the quickest did are dropped.
const LATE: Duration = Duration::from_secs(3);
/// Held keys are let go of once nothing came for this long. Who holds one says so each second.
const SILENT: Duration = Duration::from_secs(5);
/// The most people whose asks are kept.
const MOST_ASKS: usize = 16;
/// The shortest time between two messages of acts, in milliseconds. Decided: pointer moves in
/// between are only the last one, and a homeserver is not made to carry each.
const APART_MS: u64 = 33;

/// The keys and buttons that are down.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Down {
    keys: BTreeSet<u16>,
    buttons: BTreeSet<PointerButton>,
}

impl Down {
    /// Takes in `act`; `false` when it changes nothing and need not be done.
    fn follow(&mut self, act: ScreenAct) -> bool {
        match act {
            ScreenAct::Key { code, down: true } => self.keys.insert(code),
            ScreenAct::Key { code, down: false } => self.keys.remove(&code),
            ScreenAct::Button { button, down: true } => self.buttons.insert(button),
            ScreenAct::Button {
                button,
                down: false,
            } => self.buttons.remove(&button),
            ScreenAct::Move(..) | ScreenAct::Scroll(..) => true,
        }
    }

    fn any(&self) -> bool {
        !self.keys.is_empty() || !self.buttons.is_empty()
    }

    /// What lets go of everything.
    fn let_go(&mut self) -> Vec<ScreenAct> {
        let Self { keys, buttons } = std::mem::take(self);
        let buttons = buttons.into_iter().map(|button| ScreenAct::Button {
            button,
            down: false,
        });
        let keys = keys
            .into_iter()
            .map(|code| ScreenAct::Key { code, down: false });
        buttons.chain(keys).collect()
    }
}

/// The one who uses this device's mouse and keyboard.
struct Hands {
    who: ParticipantId,
    grant: u64,
    /// The number of the next message.
    next: u64,
    /// The least time a message took, by two clocks that never agree: only differences count.
    quickest: Option<Duration>,
    heard: Duration,
    down: Down,
    input: Box<dyn HeldInput>,
}

impl Hands {
    fn let_go(&mut self) {
        let acts = self.down.let_go();
        if !acts.is_empty() {
            self.input.act(&acts);
        }
    }

    fn act(&mut self, done: &Acts, now: Duration) {
        let number = done.number;
        if done.grant != self.grant || number < self.next {
            tracing::debug!("dropped acts of an earlier permission, or that came twice");
            return;
        }
        let missing = number != self.next;
        self.next = number.saturating_add(1);
        self.heard = now;
        // Shifted, so that a sender whose clock runs ahead is no negative time.
        let took = now
            .saturating_add(Duration::from_hours(24))
            .saturating_sub(Duration::from_millis(done.at));
        let quickest = self.quickest.map_or(took, |before| before.min(took));
        self.quickest = Some(quickest);
        let late = took.saturating_sub(quickest) > LATE;
        if missing || late {
            tracing::info!(missing, late, "let go of the shared screen's keys");
            self.let_go();
        }
        if late {
            return;
        }
        let acts: Vec<ScreenAct> = done
            .acts
            .iter()
            .copied()
            .filter(|act| self.down.follow(*act))
            .collect();
        if !acts.is_empty() {
            self.input.act(&acts);
        }
    }
}

impl Drop for Hands {
    fn drop(&mut self) {
        self.let_go();
    }
}

/// A word and the device it is for.
type Word = (ParticipantId, ControlWord);

/// The side that shares its screen.
#[derive(Default)]
struct Host {
    asks: Vec<(ParticipantId, Duration)>,
    /// Who was told no, until when that holds.
    quiet: BTreeMap<String, Duration>,
    hands: Option<Hands>,
}

impl Host {
    fn heard(
        &mut self,
        from: &ParticipantId,
        word: &ControlWord,
        can: bool,
        now: Duration,
    ) -> Option<Word> {
        self.quiet.retain(|_, until| *until > now);
        match word {
            ControlWord::Ask => {
                // One who asks again has forgotten what they were let.
                self.forget(from);
                let full = self.asks.len() >= MOST_ASKS;
                if !can || full || self.quiet.contains_key(&from.user_id) {
                    return Some((from.clone(), ControlWord::Refuse));
                }
                self.asks.push((from.clone(), now));
            }
            ControlWord::End => self.forget(from),
            ControlWord::Acts(acts) => match &mut self.hands {
                // It is over with the next tick.
                Some(_) if !can => tracing::debug!("dropped acts on a screen that is not shown"),
                Some(hands) if hands.who == *from => hands.act(acts, now),
                _ => tracing::warn!("dropped acts of somebody who may not control the screen"),
            },
            ControlWord::Allow(_) | ControlWord::Refuse => {}
        }
        None
    }

    fn forget(&mut self, who: &ParticipantId) {
        self.asks.retain(|(asking, _)| asking != who);
        if self.hands.as_ref().is_some_and(|hands| hands.who == *who) {
            self.hands = None;
        }
    }

    /// The user lets `user_id`, of those who ask, instead of anybody they let before.
    fn allow(
        &mut self,
        user_id: &str,
        input: &dyn ScreenInput,
        grant: u64,
        now: Duration,
    ) -> Vec<Word> {
        let asking = |(who, _): &(ParticipantId, Duration)| who.user_id == user_id;
        let Some(at) = self.asks.iter().position(asking) else {
            return Vec::new();
        };
        let (who, _) = self.asks.remove(at);
        let mut words = self.take_back();
        self.hands = Some(Hands {
            who: who.clone(),
            grant,
            next: 0,
            quickest: None,
            heard: now,
            down: Down::default(),
            input: input.take(),
        });
        words.push((who, ControlWord::Allow(grant)));
        words
    }

    fn refuse(&mut self, user_id: &str, now: Duration) -> Vec<Word> {
        self.quiet
            .insert(user_id.to_owned(), now.saturating_add(QUIET_FOR));
        let mut words = Vec::new();
        self.asks.retain(|(who, _)| {
            let refused = who.user_id == user_id;
            if refused {
                words.push((who.clone(), ControlWord::Refuse));
            }
            !refused
        });
        words
    }

    fn take_back(&mut self) -> Vec<Word> {
        let hands = self.hands.take();
        hands
            .map(|hands| (hands.who.clone(), ControlWord::End))
            .into_iter()
            .collect()
    }

    /// Ends what no longer holds; whether that changed anything, and whom to tell.
    fn tick(&mut self, can: bool, in_call: &[ParticipantId], now: Duration) -> (bool, Vec<Word>) {
        let before = self.asks.len();
        let mut words = Vec::new();
        self.asks.retain(|(who, since)| {
            if !can && in_call.contains(who) {
                words.push((who.clone(), ControlWord::Refuse));
            }
            can && in_call.contains(who) && now.saturating_sub(*since) < ASK_FOR
        });
        let mut changed = self.asks.len() != before;
        if let Some(hands) = &mut self.hands {
            if now.saturating_sub(hands.heard) > SILENT {
                hands.let_go();
            }
            let here = in_call.contains(&hands.who);
            let usable = hands.input.works();
            if !can || !here || !usable {
                tracing::info!(
                    shared = can,
                    here,
                    usable,
                    "nobody controls the screen any more"
                );
                words.append(&mut self.take_back());
                changed = true;
            }
        }
        (changed, words)
    }
}

/// How far this device is with somebody else's shared screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ControlOf {
    #[default]
    Nobody,
    /// They were asked and have not answered.
    Asked(ParticipantId),
    /// They said no a moment ago.
    Refused(ParticipantId),
    /// This device's mouse and keyboard may act on theirs.
    Theirs(ParticipantId),
}

impl ControlOf {
    const fn whose(&self) -> Option<&ParticipantId> {
        match self {
            Self::Nobody => None,
            Self::Asked(who) | Self::Refused(who) | Self::Theirs(who) => Some(who),
        }
    }
}

/// The side that acts on somebody else's screen.
#[derive(Debug, Default)]
struct Guest {
    of: ControlOf,
    /// When [`Self::of`] became what it is.
    since: Duration,
    grant: u64,
    down: Down,
}

impl Guest {
    fn become_(&mut self, of: ControlOf, now: Duration) {
        self.of = of;
        self.since = now;
        self.down = Down::default();
    }

    /// `true` when the word changed what this device may do.
    fn heard(&mut self, from: &ParticipantId, word: &ControlWord, now: Duration) -> bool {
        if self.of.whose() != Some(from) {
            return false;
        }
        let of = match (word, &self.of) {
            (ControlWord::Allow(grant), ControlOf::Asked(_)) => {
                self.grant = *grant;
                ControlOf::Theirs(from.clone())
            }
            (ControlWord::Refuse, ControlOf::Asked(_)) => ControlOf::Refused(from.clone()),
            (ControlWord::End, ControlOf::Theirs(_)) => ControlOf::Nobody,
            _ => return false,
        };
        self.become_(of, now);
        true
    }

    fn stop(&mut self, now: Duration) -> Vec<Word> {
        let word = match &self.of {
            ControlOf::Asked(who) | ControlOf::Theirs(who) => Some((who.clone(), ControlWord::End)),
            ControlOf::Nobody | ControlOf::Refused(_) => None,
        };
        self.become_(ControlOf::Nobody, now);
        word.into_iter().collect()
    }

    fn ask(&mut self, who: ParticipantId, now: Duration) -> Vec<Word> {
        let mut words = self.stop(now);
        words.push((who.clone(), ControlWord::Ask));
        self.become_(ControlOf::Asked(who), now);
        words
    }

    fn batch(&self, acts: Vec<ScreenAct>, now: Duration) -> Option<Batch> {
        let ControlOf::Theirs(to) = &self.of else {
            return None;
        };
        let at = now.saturating_sub(self.since);
        Some(Batch {
            to: to.clone(),
            grant: self.grant,
            at: u64::try_from(at.as_millis()).unwrap_or(u64::MAX),
            acts,
        })
    }

    fn act(&mut self, mut acts: Vec<ScreenAct>, now: Duration) -> Option<Batch> {
        acts.retain(|act| self.down.follow(*act));
        (!acts.is_empty()).then(|| self.batch(acts, now)).flatten()
    }

    fn let_go(&mut self, now: Duration) -> Option<Batch> {
        let acts = self.down.let_go();
        (!acts.is_empty()).then(|| self.batch(acts, now)).flatten()
    }

    /// Ends what no longer holds, `watched` being the devices whose shares show here.
    fn tick(&mut self, watched: &[ParticipantId], now: Duration) -> (bool, Vec<Word>) {
        let lasted = now.saturating_sub(self.since);
        let over = match &self.of {
            ControlOf::Nobody => false,
            ControlOf::Asked(who) => lasted >= ASK_FOR || !watched.contains(who),
            ControlOf::Refused(_) => lasted >= SHOW_NO_FOR,
            ControlOf::Theirs(who) => !watched.contains(who),
        };
        (over, if over { self.stop(now) } else { Vec::new() })
    }

    /// Says that keys are still held, while any are.
    fn still_holds(&self, now: Duration) -> Option<Batch> {
        self.down
            .any()
            .then(|| self.batch(Vec::new(), now))
            .flatten()
    }
}

/// Acts on their way to the device `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Batch {
    to: ParticipantId,
    grant: u64,
    at: u64,
    acts: Vec<ScreenAct>,
}

/// Who may control what, for the GUI.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ControlStatus {
    /// Who asks to control this device's shared screen: user ids, the first to ask first.
    pub asking: Vec<String>,
    /// The user id of who controls it.
    pub controlled_by: Option<String>,
    pub of: ControlOf,
}

/// Whose shared screen shows at `on`; `None` when none of the others' does.
#[must_use]
pub fn shared_at(detail: &CallDetail, on: &FrameTarget) -> Option<ParticipantId> {
    let sharing = detail.remote.is_sharing(on.user.as_str());
    (sharing && on.track == VideoTrack::Screen).then(|| ParticipantId {
        user_id: on.user.as_str().to_owned(),
        device_id: on.device.as_str().to_owned(),
    })
}

/// `status` as a GUI shows it.
#[must_use]
pub fn vm(status: &ControlStatus) -> ScreenControlVm {
    let at = |who| target(who, VideoTrack::Screen);
    ScreenControlVm {
        asking: status
            .asking
            .iter()
            .map(|user| UserId::new(user.as_str()))
            .collect(),
        controlled_by: status.controlled_by.as_deref().map(UserId::new),
        of: match &status.of {
            ControlOf::Nobody => screen_control::ControlOf::Nobody,
            ControlOf::Asked(who) => screen_control::ControlOf::Asked(at(who)),
            ControlOf::Refused(who) => screen_control::ControlOf::Refused(at(who)),
            ControlOf::Theirs(who) => screen_control::ControlOf::Theirs(at(who)),
        },
    }
}

/// What the user wants of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlRequest {
    /// Ask to control the screen this device shares.
    Ask(ParticipantId),
    /// Stop controlling somebody's screen, or take the ask back.
    Stop,
    /// Let this user, by their id, control the screen shared here.
    Allow(String),
    Refuse(String),
    /// Nobody controls the screen shared here any more.
    TakeBack,
    /// Do this on the screen controlled.
    Act(Vec<ScreenAct>),
    /// Let go of every key and button held on the screen controlled.
    LetGo,
}

/// Both sides, and where their messages go.
pub(super) struct ScreenControl {
    room_id: String,
    host: Host,
    guest: Guest,
    words: UnboundedSender<ToDeviceMessage>,
    acts: UnboundedSender<Batch>,
}

impl ScreenControl {
    pub(super) fn new(
        room_id: String,
        words: UnboundedSender<ToDeviceMessage>,
        acts: UnboundedSender<Batch>,
    ) -> Self {
        Self {
            room_id,
            host: Host::default(),
            guest: Guest::default(),
            words,
            acts,
        }
    }

    pub(super) fn status(&self) -> ControlStatus {
        let mut asking: Vec<String> = Vec::new();
        for (who, _) in &self.host.asks {
            if !asking.contains(&who.user_id) {
                asking.push(who.user_id.clone());
            }
        }
        ControlStatus {
            asking,
            controlled_by: self
                .host
                .hands
                .as_ref()
                .map(|hands| hands.who.user_id.clone()),
            of: self.guest.of.clone(),
        }
    }

    /// Takes in a word another device sent, `input` being what this device's share offers;
    /// `true` when what shows changed. Dropped is one of anybody not in the call.
    pub(super) fn heard(
        &mut self,
        event: &ReceivedToDevice,
        in_call: &[ParticipantId],
        input: Option<&Arc<dyn ScreenInput>>,
        now: Duration,
    ) -> bool {
        let known = in_call.iter().find(|participant| {
            participant.user_id == event.user_id && participant.device_id == event.device_id
        });
        let (Some(from), Some(word)) = (known, ControlWord::read(&event.content)) else {
            tracing::warn!(
                known = known.is_some(),
                "dropped a word about controlling a screen"
            );
            return false;
        };
        if let ControlWord::Acts(_) = word {
            self.host.heard(from, &word, input.is_some(), now);
            return false;
        }
        let before = self.status();
        let answer = self.host.heard(from, &word, input.is_some(), now);
        self.tell(answer);
        let heard = self.guest.heard(from, &word, now);
        if !heard && matches!(word, ControlWord::Allow(_)) {
            // The ask was taken back, or had waited too long.
            self.tell([(from.clone(), ControlWord::End)]);
        }
        self.status() != before
    }

    /// Does what the user wants; `true` when what shows changed. `grant` names a permission no
    /// other had.
    pub(super) fn apply(
        &mut self,
        request: ControlRequest,
        input: Option<&Arc<dyn ScreenInput>>,
        grant: u64,
        now: Duration,
    ) -> bool {
        let words = match request {
            ControlRequest::Act(acts) => {
                let batch = self.guest.act(acts, now);
                self.send(batch);
                return false;
            }
            ControlRequest::LetGo => {
                let batch = self.guest.let_go(now);
                self.send(batch);
                return false;
            }
            ControlRequest::Ask(who) => self.guest.ask(who, now),
            ControlRequest::Stop => self.guest.stop(now),
            ControlRequest::Allow(user_id) => input
                .map(|input| self.host.allow(&user_id, &**input, grant, now))
                .unwrap_or_default(),
            ControlRequest::Refuse(user_id) => self.host.refuse(&user_id, now),
            ControlRequest::TakeBack => self.host.take_back(),
        };
        self.tell(words);
        true
    }

    /// Run at least once a second while the call is up: ends what no longer holds. `true` when
    /// what shows changed.
    pub(super) fn tick(
        &mut self,
        input: Option<&Arc<dyn ScreenInput>>,
        in_call: &[ParticipantId],
        watched: &[ParticipantId],
        now: Duration,
    ) -> bool {
        let (changed, words) = self.host.tick(input.is_some(), in_call, now);
        self.tell(words);
        let (ended, words) = self.guest.tick(watched, now);
        self.tell(words);
        self.send(self.guest.still_holds(now));
        changed || ended
    }

    /// The call is cut off: nobody is there to let go of a key.
    pub(super) fn cut_off(&mut self) {
        if let Some(hands) = &mut self.host.hands {
            hands.let_go();
        }
    }

    // The receivers live as long as the call.
    fn tell(&self, words: impl IntoIterator<Item = Word>) {
        for (to, word) in words {
            let _ = self.words.unbounded_send(message(&self.room_id, to, &word));
        }
    }

    fn send(&self, batch: Option<Batch>) {
        if let Some(batch) = batch {
            let _ = self.acts.unbounded_send(batch);
        }
    }
}

fn message(room_id: &str, to: ParticipantId, word: &ControlWord) -> ToDeviceMessage {
    ToDeviceMessage {
        event_type: ControlWord::event_type(),
        user_id: to.user_id,
        device_id: to.device_id,
        content: word.content(room_id),
    }
}

/// Adds `more` to what waits in `acts`: of pointer moves in a row only the last matters, and
/// scrolls in a row are one.
fn add(acts: &mut Vec<ScreenAct>, more: Vec<ScreenAct>) {
    for act in more {
        match (acts.last_mut(), act) {
            (Some(ScreenAct::Move(x, y)), ScreenAct::Move(to_x, to_y)) => (*x, *y) = (to_x, to_y),
            (Some(ScreenAct::Scroll(x, y)), ScreenAct::Scroll(by_x, by_y)) => {
                (*x, *y) = (x.saturating_add(by_x), y.saturating_add(by_y));
            }
            _ => acts.push(act),
        }
    }
}

/// Sends the acts, one message at a time: what is done while one is on its way goes together
/// with the next. One that does not arrive is not sent again, as it would be late; its number
/// is missing, which tells the other side to let go.
pub(super) async fn send_acts<T: ToDevicePort>(
    port: Arc<T>,
    clock: Arc<dyn KeyClock>,
    room_id: String,
    mut batches: UnboundedReceiver<Batch>,
) {
    let port = Timed::new(&*port, &*clock);
    let mut waiting: Option<Batch> = None;
    let mut sent = (0, 0_u64);
    loop {
        let mut batch = match waiting.take() {
            Some(batch) => batch,
            None => match batches.next().await {
                Some(batch) => batch,
                None => return,
            },
        };
        while let Ok(more) = batches.try_recv() {
            if (more.grant, &more.to) == (batch.grant, &batch.to) {
                add(&mut batch.acts, more.acts);
            } else {
                // The earlier permission is over.
                batch = more;
            }
        }
        if batch.acts.len() > MOST_ACTS {
            let acts = batch.acts.split_off(MOST_ACTS);
            waiting = Some(Batch {
                acts,
                ..batch.clone()
            });
        }
        let number = if sent.0 == batch.grant { sent.1 } else { 0 };
        sent = (batch.grant, number.saturating_add(1));
        let word = ControlWord::Acts(Acts {
            grant: batch.grant,
            number,
            at: batch.at,
            acts: batch.acts,
        });
        if let Err(error) = port.send(message(&room_id, batch.to, &word)).await {
            tracing::warn!(%error, "what was done on a shared screen did not arrive");
        }
        clock.sleep(APART_MS).await;
    }
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    reason = "small numbers, in tests"
)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    const NOW: Duration = Duration::from_secs(100);
    const A: ScreenAct = ScreenAct::Key {
        code: 30,
        down: true,
    };
    const A_UP: ScreenAct = ScreenAct::Key {
        code: 30,
        down: false,
    };
    const PRESS: ScreenAct = ScreenAct::Button {
        button: PointerButton::Left,
        down: true,
    };
    const RELEASE: ScreenAct = ScreenAct::Button {
        button: PointerButton::Left,
        down: false,
    };

    /// A desktop that notes what is done to it.
    #[derive(Default, Clone)]
    struct Desktop {
        done: Arc<Mutex<Vec<ScreenAct>>>,
        gone: Arc<AtomicBool>,
    }

    impl Desktop {
        fn done(&self) -> Vec<ScreenAct> {
            std::mem::take(&mut self.done.lock().unwrap())
        }
    }

    impl ScreenInput for Desktop {
        fn take(&self) -> Box<dyn HeldInput> {
            Box::new(self.clone())
        }
    }

    impl HeldInput for Desktop {
        fn act(&mut self, acts: &[ScreenAct]) {
            self.done.lock().unwrap().extend(acts);
        }

        fn works(&self) -> bool {
            !self.gone.load(Ordering::Relaxed)
        }
    }

    fn who(name: &str) -> ParticipantId {
        ParticipantId {
            user_id: format!("@{name}:x"),
            device_id: "PC".to_owned(),
        }
    }

    fn acts(grant: u64, number: u64, at: u64, acts: &[ScreenAct]) -> ControlWord {
        ControlWord::Acts(Acts {
            grant,
            number,
            at,
            acts: acts.to_vec(),
        })
    }

    /// Amy controls the desktop, let by grant 7.
    fn let_amy() -> (Host, Desktop) {
        let (mut host, desktop) = (Host::default(), Desktop::default());
        assert_eq!(host.heard(&who("amy"), &ControlWord::Ask, true, NOW), None);
        let words = host.allow("@amy:x", &desktop, 7, NOW);
        assert_eq!(words, [(who("amy"), ControlWord::Allow(7))]);
        (host, desktop)
    }

    #[test]
    fn only_the_device_that_was_let_acts_and_only_by_its_permission() {
        let (mut host, desktop) = let_amy();
        let phone = ParticipantId {
            device_id: "PHONE".to_owned(),
            ..who("amy")
        };
        host.heard(&who("amy"), &acts(7, 0, 0, &[A]), false, NOW);
        assert_eq!(desktop.done(), [], "the screen is not shown");
        for (from, grant) in [(who("eve"), 7), (phone, 7), (who("amy"), 6)] {
            host.heard(&from, &acts(grant, 0, 0, &[A]), true, NOW);
            assert_eq!(desktop.done(), [], "{from:?} with {grant}");
        }
        host.heard(&who("amy"), &acts(7, 0, 0, &[A, A_UP]), true, NOW);
        assert_eq!(desktop.done(), [A, A_UP]);
        host.heard(&who("amy"), &acts(7, 0, 0, &[A]), true, NOW);
        assert_eq!(desktop.done(), [], "the same message twice");
    }

    #[test]
    fn nobody_acts_without_being_let() {
        let (mut host, desktop) = (Host::default(), Desktop::default());
        host.heard(&who("amy"), &acts(0, 0, 0, &[A]), true, NOW);
        host.heard(&who("amy"), &ControlWord::Ask, true, NOW);
        host.heard(&who("amy"), &acts(0, 0, 0, &[A]), true, NOW);
        host.heard(&who("amy"), &ControlWord::Allow(1), true, NOW);
        host.heard(&who("amy"), &acts(1, 0, 0, &[A]), true, NOW);
        assert_eq!(desktop.done(), []);
        assert_eq!(
            host.allow("@eve:x", &desktop, 1, NOW),
            [],
            "she never asked"
        );
        assert!(host.hands.is_none());
    }

    #[test]
    fn whatever_ends_it_lets_go_of_what_is_held() {
        type End = fn(&mut Host, &Desktop);
        let ends: [(&str, End); 6] = [
            ("the user takes it back", |host, _| {
                assert_eq!(host.take_back(), [(who("amy"), ControlWord::End)]);
            }),
            ("she stops", |host, _| {
                host.heard(&who("amy"), &ControlWord::End, true, NOW);
            }),
            ("she left", |host, _| {
                assert!(host.tick(true, &[who("bob")], NOW).0);
            }),
            ("the share ended", |host, _| {
                let (changed, words) = host.tick(false, &[who("amy")], NOW);
                assert!(changed);
                assert_eq!(words, [(who("amy"), ControlWord::End)]);
            }),
            ("the desktop refused", |host, desktop| {
                desktop.gone.store(true, Ordering::Relaxed);
                assert!(host.tick(true, &[who("amy")], NOW).0);
            }),
            ("somebody else is let", |host, desktop| {
                host.heard(&who("bob"), &ControlWord::Ask, true, NOW);
                let words = host.allow("@bob:x", desktop, 8, NOW);
                assert_eq!(
                    words,
                    [
                        (who("amy"), ControlWord::End),
                        (who("bob"), ControlWord::Allow(8))
                    ]
                );
            }),
        ];
        for (why, end) in ends {
            let (mut host, desktop) = let_amy();
            host.heard(&who("amy"), &acts(7, 0, 0, &[A, PRESS]), true, NOW);
            assert_eq!(desktop.done(), [A, PRESS]);
            end(&mut host, &desktop);
            assert_eq!(desktop.done(), [RELEASE, A_UP], "{why}");
            host.heard(&who("amy"), &acts(7, 1, 0, &[A]), true, NOW);
            assert_eq!(desktop.done(), [], "{why}");
        }
    }

    #[test]
    fn a_missing_message_or_silence_lets_go_and_a_late_one_is_dropped() {
        let (mut host, desktop) = let_amy();
        host.heard(&who("amy"), &acts(7, 0, 1_000, &[A]), true, NOW);
        desktop.done();
        host.heard(&who("amy"), &acts(7, 2, 1_100, &[PRESS]), true, NOW);
        assert_eq!(desktop.done(), [A_UP, PRESS], "one went missing");

        let later = NOW + Duration::from_secs(4);
        host.heard(&who("amy"), &acts(7, 3, 1_200, &[A]), true, later);
        assert_eq!(desktop.done(), [RELEASE], "what is late is not done");
        host.heard(&who("amy"), &acts(7, 4, 4_900, &[A]), true, later);
        assert_eq!(desktop.done(), [A], "in time again");

        assert!(!host.tick(true, &[who("amy")], later + SILENT).0);
        assert_eq!(desktop.done(), []);
        host.tick(
            true,
            &[who("amy")],
            later + SILENT + Duration::from_millis(1),
        );
        assert_eq!(desktop.done(), [A_UP], "nothing came for long");
        assert!(host.hands.is_some(), "she may go on");
    }

    #[test]
    fn a_key_goes_down_once_and_up_only_after_it() {
        let (mut host, desktop) = let_amy();
        host.heard(
            &who("amy"),
            &acts(7, 0, 0, &[A_UP, A, A, RELEASE]),
            true,
            NOW,
        );
        assert_eq!(desktop.done(), [A]);
    }

    #[test]
    fn an_ask_waits_for_a_while_and_a_no_holds_for_a_while() {
        let mut host = Host::default();
        let no = Some((who("amy"), ControlWord::Refuse));
        assert_eq!(
            host.heard(&who("amy"), &ControlWord::Ask, false, NOW),
            no,
            "nothing to control"
        );
        host.heard(&who("amy"), &ControlWord::Ask, true, NOW);
        host.heard(&who("amy"), &ControlWord::Ask, true, NOW);
        assert_eq!(host.asks.len(), 1);
        assert!(!host.tick(true, &[who("amy")], NOW + ASK_FOR / 2).0);
        assert!(host.tick(true, &[who("amy")], NOW + ASK_FOR).0);

        host.heard(&who("amy"), &ControlWord::Ask, true, NOW);
        assert_eq!(
            host.refuse("@amy:x", NOW),
            [(who("amy"), ControlWord::Refuse)]
        );
        assert_eq!(host.heard(&who("amy"), &ControlWord::Ask, true, NOW), no);
        let later = NOW + QUIET_FOR;
        assert_eq!(
            host.heard(&who("amy"), &ControlWord::Ask, true, later),
            None
        );

        for name in 0..100 {
            host.heard(&who(&name.to_string()), &ControlWord::Ask, true, later);
        }
        assert_eq!(host.asks.len(), MOST_ASKS);
        let (_, words) = host.tick(false, &[who("amy")], later);
        assert_eq!(
            words,
            [(who("amy"), ControlWord::Refuse)],
            "the share ended"
        );
    }

    #[test]
    fn a_guest_acts_only_once_let_and_lets_go() {
        let mut guest = Guest::default();
        assert_eq!(guest.ask(who("bob"), NOW), [(who("bob"), ControlWord::Ask)]);
        assert_eq!(guest.act(vec![A], NOW), None, "not let yet");
        assert!(!guest.heard(&who("eve"), &ControlWord::Allow(1), NOW));
        assert!(guest.heard(&who("bob"), &ControlWord::Allow(7), NOW));
        assert_eq!(guest.of, ControlOf::Theirs(who("bob")));

        let later = NOW + Duration::from_millis(1_500);
        assert_eq!(guest.still_holds(later), None);
        let batch = guest.act(vec![A, A], later).unwrap();
        assert_eq!((batch.grant, batch.at, batch.acts), (7, 1_500, vec![A]));
        assert_eq!(
            guest.act(vec![A], later),
            None,
            "a key that repeats is still down"
        );
        assert_eq!(guest.still_holds(later).unwrap().acts, []);
        assert_eq!(guest.let_go(later).unwrap().acts, [A_UP]);
        assert_eq!(guest.let_go(later), None);

        assert!(guest.heard(&who("bob"), &ControlWord::End, later));
        assert_eq!(guest.act(vec![A], later), None);
    }

    #[test]
    fn a_guest_stops_waiting_and_stops_with_the_share() {
        let bob = || vec![who("bob")];
        let mut guest = Guest::default();
        guest.ask(who("bob"), NOW);
        assert_eq!(guest.tick(&bob(), NOW), (false, Vec::new()));
        let end = vec![(who("bob"), ControlWord::End)];
        assert_eq!(guest.tick(&bob(), NOW + ASK_FOR), (true, end.clone()));

        guest.ask(who("bob"), NOW);
        guest.heard(&who("bob"), &ControlWord::Refuse, NOW);
        assert_eq!(guest.of, ControlOf::Refused(who("bob")));
        assert_eq!(guest.tick(&bob(), NOW + SHOW_NO_FOR), (true, Vec::new()));

        guest.ask(who("bob"), NOW);
        guest.heard(&who("bob"), &ControlWord::Allow(7), NOW);
        assert_eq!(guest.tick(&bob(), NOW + ASK_FOR), (false, Vec::new()));
        assert_eq!(
            guest.tick(&[], NOW),
            (true, end),
            "the share is not watched any more"
        );
        assert_eq!(guest.of, ControlOf::Nobody);
    }

    #[test]
    fn what_waits_keeps_its_order_and_only_the_last_of_the_moves() {
        let mut waiting = vec![ScreenAct::Move(1, 1)];
        add(
            &mut waiting,
            vec![
                ScreenAct::Move(2, 2),
                PRESS,
                ScreenAct::Move(3, 3),
                ScreenAct::Move(4, 4),
                RELEASE,
                ScreenAct::Scroll(0, 100),
                ScreenAct::Scroll(5, 100),
            ],
        );
        assert_eq!(
            waiting,
            [
                ScreenAct::Move(2, 2),
                PRESS,
                ScreenAct::Move(4, 4),
                RELEASE,
                ScreenAct::Scroll(5, 200),
            ]
        );
    }
}
