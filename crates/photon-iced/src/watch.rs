//! The watch party around a watched screen (spec 017, rows 74 to 76).
//!
//! As Bevy's `chat_fold` has it, while a screen fills the stage the chat folds away, and a pill
//! at the stage's top right (or Ctrl+.) shows it again. The choice holds across watch parties
//! until the app closes. While it is folded each new message from someone else shows as a card
//! at the stage's bottom left for a few seconds, as Bevy's `chat_cards`; pressing a card shows
//! the chat.
//!
//! In a call without a watched screen the chat shows until the user folds it, to give the call
//! the whole window. That button sits beside the room list's, as tiles have a control of their
//! own in the corner, and the next call starts with the chat again.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use iced::Widget as _;
use iced::mouse::Interaction;
use iced::time::Instant;
use iced::widget::tooltip::Position;
use iced::widget::{button, column, container, mouse_area, stack, text};
use iced::{Color, Element, Fill};
use photon_api::Millis;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::keymap::Action;
use photon_api::keymap::KeymapVm;
use photon_api::timeline::{RowKind, TimelineRow, TimelineVm};
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::shell::Message;
use crate::tool;

/// How far the pill sits in from the stage's edges, as Bevy's `PILL_INSET`.
const PILL_INSET: f32 = 16.0;
/// The most cards shown at once.
const MAX_CARDS: usize = 3;
/// How long a card shows, fade included.
const CARD_FOR: Duration = Duration::from_secs(8);
/// How long the fade at the end takes.
const FADE_FOR: Duration = Duration::from_millis(600);
/// How long after it arrives a card starts to fade.
const FADE_STARTS: Duration = CARD_FOR.saturating_sub(FADE_FOR);
/// The longest body a card shows before it is cut short.
const BODY_CHARS: usize = 140;
const CARD_WIDTH: f32 = 300.0;
const CARD_INSET: f32 = 16.0;
/// How opaque a card's fill is before it fades.
const CARD_ALPHA: f32 = 0.62;
/// How often a moving mouse is told to the core while the controls show: often enough that
/// the wait for calm starts at most this late, rarely enough not to wake it for every move.
const INPUT_EVERY: Duration = Duration::from_millis(500);

/// What the watch party reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchMsg {
    /// The core asked to be told again by now whether the controls should step aside.
    Due,
    /// A frame or a clock tick while cards show: drop the cards that faded out.
    Frame(Instant),
    /// Pointer or key input while a screen is watched: the controls come back.
    Input(Instant),
    /// A card was pressed: show the chat.
    ShowChat,
    /// The pill or Ctrl+.: fold the chat away, or show it.
    ToggleChat,
}

/// One new message on a card.
#[derive(Clone, PartialEq, Eq)]
pub struct MessageCard {
    id: Arc<str>,
    sender: Arc<str>,
    body: String,
}

// By hand: message text stays out of logs.
impl std::fmt::Debug for MessageCard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MessageCard")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// The messages already seen in the open room, so only new ones make cards.
#[derive(Debug, Default)]
struct Seen {
    room: Option<RoomId>,
    ids: HashSet<Arc<str>>,
}

/// What the cards need from the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardClock {
    /// A card is fading: every frame.
    Frames,
    /// The next fade starts after this long.
    After(Duration),
}

/// The chat of a call in which no screen is watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CallChat {
    NoCall,
    /// The user has not chosen yet, so the width of the window does.
    Unchosen {
        phone: bool,
    },
    Shown,
    /// The user gave the call the whole window.
    Folded,
}

/// The watch party's state: whether a screen is watched and whether the user folded the chat.
#[derive(Debug)]
pub struct WatchArea {
    /// The controls stepped aside, as the core said.
    calm: bool,
    /// The cards shown now, oldest first, with when each arrived.
    cards: Vec<(MessageCard, Instant)>,
    /// How long until the core wants to hear again, from its last answer.
    due: Option<Duration>,
    /// The fixed start the core's clock counts from.
    epoch: Instant,
    /// The user's choice for a watch party; it only takes effect while [`Self::watching`].
    folded: bool,
    call_chat: CallChat,
    /// When input was last told to the core, so a moving mouse is told only now and then.
    input_told: Option<Instant>,
    /// The time the cards were last drawn for.
    now: Instant,
    seen: Seen,
    watching: bool,
}

impl Default for WatchArea {
    /// A watch party starts with the chat folded, as in Bevy.
    fn default() -> Self {
        let now = Instant::now();
        Self {
            calm: false,
            cards: Vec::new(),
            due: None,
            epoch: now,
            folded: true,
            call_chat: CallChat::NoCall,
            input_told: None,
            now,
            seen: Seen::default(),
            watching: false,
        }
    }
}

impl WatchArea {
    /// Whether the chat is folded away now: only during a watch party or a call.
    #[must_use]
    pub const fn chat_folded(&self) -> bool {
        if self.watching {
            self.folded
        } else {
            self.call_folded()
        }
    }

    const fn call_folded(&self) -> bool {
        matches!(self.call_chat, CallChat::Folded | CallChat::Unchosen { phone: true })
    }

    /// Note whether a call is held. Until the user chooses, its chat is shown, or folded away on a
    /// `phone`, which has no room for both.
    pub fn set_in_call(&mut self, in_call: bool, phone: bool) {
        self.call_chat = match (in_call, self.call_chat) {
            (false, _) => CallChat::NoCall,
            (true, CallChat::NoCall | CallChat::Unchosen { .. }) => CallChat::Unchosen { phone },
            (true, kept) => kept,
        };
        if !self.chat_folded() {
            self.cards.clear();
        }
    }

    /// The button that gives a call the whole window, and takes it back. A watch party has the
    /// pill over its stage instead.
    #[must_use]
    pub fn chat_button<'a>(&self, keys: &KeymapVm) -> Option<Element<'a, Message>> {
        (self.call_chat != CallChat::NoCall && !self.watching).then(|| {
            let label = pill_label(self.call_folded());
            let button = tool::tool(Icon::MessageSquare, label, Message::Watch(WatchMsg::ToggleChat));
            let words = keys.with_keys(label, Action::ToggleWatchChat);
            tool::tip(button, words, Position::Bottom)
        })
    }

    /// Whether a screen fills the stage.
    #[must_use]
    pub const fn watching(&self) -> bool {
        self.watching
    }

    /// Note whether a screen fills the stage; whether that changed.
    pub fn set_watching(&mut self, watching: bool) -> bool {
        let changed = self.watching != watching;
        self.watching = watching;
        if !self.chat_folded() {
            self.cards.clear();
        }
        changed
    }

    /// Apply `message`. Outside a watch party and a call there is no chat to fold. The shell tells the
    /// core of input and due times; they change nothing here.
    pub fn update(&mut self, message: WatchMsg) {
        match message {
            WatchMsg::Frame(now) => self.expire(now),
            WatchMsg::ShowChat if self.watching => self.folded = false,
            WatchMsg::ToggleChat if self.watching => self.folded = !self.folded,
            WatchMsg::ShowChat | WatchMsg::ToggleChat if self.call_folded() => {
                self.call_chat = CallChat::Shown;
            }
            WatchMsg::ToggleChat if self.call_chat != CallChat::NoCall => {
                self.call_chat = CallChat::Folded;
            }
            WatchMsg::Due | WatchMsg::Input(_) | WatchMsg::ShowChat | WatchMsg::ToggleChat => {}
        }
        if !self.chat_folded() {
            self.cards.clear();
        }
        tracing::debug!(
            folded = self.chat_folded(),
            cards = self.cards.len(),
            "watch party"
        );
    }

    /// Note the rows of `timeline` not seen before, and while the chat is folded show the
    /// messages among them from others than `me` as cards. A room seen for the first time is
    /// history: it makes no cards.
    pub fn arrived(&mut self, timeline: &TimelineVm, me: Option<&UserId>, now: Instant) {
        let fresh_room = self.seen.room != timeline.room;
        if fresh_room {
            self.seen.room.clone_from(&timeline.room);
            self.seen.ids.clear();
        }
        let folded = self.chat_folded();
        let new: Vec<MessageCard> = timeline
            .rows
            .iter()
            .filter(|row| self.seen.ids.insert(row.id.clone()))
            .filter(|row| folded && !fresh_room && row.kind == RowKind::Message && !own(row, me))
            .map(|row| MessageCard {
                id: row.id.clone(),
                sender: row.sender.clone(),
                body: short(&row.body),
            })
            .collect();
        if new.is_empty() {
            return;
        }
        self.now = now;
        self.cards.extend(new.into_iter().map(|card| (card, now)));
        let over = self.cards.len().saturating_sub(MAX_CARDS);
        self.cards.drain(..over);
        tracing::debug!(cards = self.cards.len(), "watch party message cards");
    }

    /// Drop the cards that faded out by `now`.
    fn expire(&mut self, now: Instant) {
        self.now = now;
        self.cards
            .retain(|(_, arrived)| now.saturating_duration_since(*arrived) < CARD_FOR);
    }

    /// Whether the controls stepped aside.
    #[must_use]
    pub const fn calm(&self) -> bool {
        self.calm
    }

    /// How long until the core wants to hear again; `None` when nothing is due.
    #[must_use]
    pub const fn due(&self) -> Option<Duration> {
        self.due
    }

    /// `at` on the core's clock: time since this area's fixed start.
    #[must_use]
    pub fn millis(&self, at: Instant) -> Millis {
        let since = at.saturating_duration_since(self.epoch).as_millis();
        Millis(u64::try_from(since).unwrap_or(u64::MAX))
    }

    /// Whether input at `at` should be told to the core: always while calm, so the controls
    /// come back at once, and otherwise at most every [`INPUT_EVERY`]. Remembers it as told.
    pub fn tell_input(&mut self, at: Instant) -> bool {
        let tell = self.calm
            || self
                .input_told
                .is_none_or(|told| at.saturating_duration_since(told) >= INPUT_EVERY);
        if tell {
            self.input_told = Some(at);
        }
        tell
    }

    /// The core's answer: whether the controls are calm, and how long until it wants to hear
    /// again.
    pub fn show_calm(&mut self, calm: bool, due: Option<Millis>) {
        if self.calm != calm {
            tracing::debug!(calm, "watch party controls");
        }
        self.calm = calm;
        self.due = due.map(|wait| Duration::from_millis(wait.0));
    }

    /// What the cards need from the clock at `now`; `None` with no cards.
    #[must_use]
    pub fn card_clock(&self, now: Instant) -> Option<CardClock> {
        let soonest = self
            .cards
            .iter()
            .map(|(_, arrived)| {
                arrived
                    .checked_add(FADE_STARTS)
                    .map_or(Duration::ZERO, |fade| fade.saturating_duration_since(now))
            })
            .min()?;
        Some(if soonest.is_zero() {
            CardClock::Frames
        } else {
            CardClock::After(soonest)
        })
    }

    /// `stage` with the watch party's controls over it while a screen is watched, and the
    /// message cards while the chat is folded.
    #[must_use]
    pub fn over_stage<'a>(&'a self, stage: Element<'a, Message>) -> Element<'a, Message> {
        if !self.watching && !self.chat_folded() {
            return stage;
        }
        let cards = column(self.cards.iter().map(|(card, arrived)| {
            card_view(card, opacity(self.now.saturating_duration_since(*arrived)))
        }))
        .spacing(8)
        .width(CARD_WIDTH);
        let bottom_left = container(cards)
            .padding(CARD_INSET)
            .width(Fill)
            .height(Fill)
            .align_left(Fill)
            .align_bottom(Fill);
        if self.calm {
            let hidden = mouse_area(stage).interaction(Interaction::Hidden);
            return stack![hidden, bottom_left].boxed();
        }
        if !self.watching {
            return stack![stage, bottom_left].boxed();
        }
        let pill = focusable_button(
            text(pill_label(self.folded)),
            Message::Watch(WatchMsg::ToggleChat),
        );
        let corner = container(pill)
            .padding(PILL_INSET)
            .width(Fill)
            .height(Fill)
            .align_right(Fill)
            .align_top(Fill);
        stack![stage, bottom_left, corner].boxed()
    }
}

/// One card, `alpha` of the way to whole.
fn card_view(card: &MessageCard, alpha: f32) -> Element<'_, Message> {
    let ink = Color {
        a: alpha,
        ..Color::WHITE
    };
    let body = column![
        text(&*card.sender).size(12).color(ink),
        text(&card.body).color(ink),
    ]
    .spacing(2);
    focusable_button(body, Message::Watch(WatchMsg::ShowChat))
        .width(Fill)
        .style(move |_, _| button::Style {
            background: Some(Color::from_rgba(0.0, 0.0, 0.0, CARD_ALPHA * alpha).into()),
            text_color: ink,
            border: iced::border::rounded(8),
            ..button::Style::default()
        })
        .boxed()
}

/// Any pointer or key input, as a report that the user is there.
#[must_use]
// listen_with hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn input_event(
    event: iced::Event,
    _: iced::event::Status,
    _: iced::window::Id,
) -> Option<Message> {
    matches!(
        event,
        iced::Event::Mouse(
            iced::mouse::Event::CursorMoved { .. }
                | iced::mouse::Event::ButtonPressed(_)
                | iced::mouse::Event::WheelScrolled { .. }
        ) | iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { .. })
    )
    .then(|| Message::Watch(WatchMsg::Input(Instant::now())))
}

/// Whether `row` is the user's own: sent by `me`, or still sending.
fn own(row: &TimelineRow, me: Option<&UserId>) -> bool {
    row.status.is_some() || me == Some(&row.sender_id)
}

/// `body` on one line, cut to [`BODY_CHARS`] with an ellipsis.
#[must_use]
pub fn short(body: &str) -> String {
    let line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= BODY_CHARS {
        return line;
    }
    let mut cut: String = line.chars().take(BODY_CHARS).collect();
    cut.push('\u{2026}');
    cut
}

/// How opaque a card is `age` after it arrived: whole until its fade, then down to nothing.
#[must_use]
pub fn opacity(age: Duration) -> f32 {
    let left = CARD_FOR.saturating_sub(age);
    (left.as_secs_f32() / FADE_FOR.as_secs_f32()).clamp(0.0, 1.0)
}

/// The pill's words: what pressing it does.
#[must_use]
pub fn pill_label(folded: bool) -> &'static str {
    if folded { tr!("Show chat") } else { tr!("Hide chat") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chat_folds_only_while_a_screen_is_watched() {
        let mut area = WatchArea::default();
        assert!(!area.chat_folded());
        assert!(area.set_watching(true));
        assert!(area.chat_folded());
        assert!(!area.set_watching(true));
        assert!(area.set_watching(false));
        assert!(!area.chat_folded());
    }

    #[test]
    fn the_choice_holds_into_the_next_watch_party() {
        let mut area = WatchArea::default();
        area.set_watching(true);
        area.update(WatchMsg::ToggleChat);
        assert!(!area.chat_folded());
        area.set_watching(false);
        area.set_watching(true);
        assert!(!area.chat_folded());
    }

    #[test]
    fn a_call_fills_the_window_until_the_chat_is_shown_or_the_call_ends() {
        let now = Instant::now();
        let mut area = WatchArea::default();
        area.set_in_call(true, false);
        assert!(!area.chat_folded(), "a call starts with the chat");
        area.update(WatchMsg::ToggleChat);
        assert!(area.chat_folded());
        area.arrived(&timeline(vec![]), None, now);
        area.arrived(&timeline(vec![row("1", "bob", "hi")]), None, now);
        assert_eq!(senders(&area), ["bob"], "messages show as cards");
        area.update(WatchMsg::ShowChat);
        assert!(!area.chat_folded());
        assert!(area.cards.is_empty());

        area.update(WatchMsg::ToggleChat);
        area.set_in_call(false, false);
        assert!(!area.chat_folded());
        area.set_in_call(true, false);
        assert!(!area.chat_folded(), "the next call starts with it too");
    }

    #[test]
    fn on_a_phone_a_call_starts_without_the_chat() {
        let mut area = WatchArea::default();
        area.set_in_call(true, true);
        assert!(area.chat_folded());
        area.set_in_call(true, false);
        assert!(!area.chat_folded(), "a wider window has room for both");
        area.set_in_call(true, true);
        area.update(WatchMsg::ToggleChat);
        area.set_in_call(true, true);
        assert!(!area.chat_folded(), "the user's choice holds for the call");
        area.set_in_call(false, true);
        area.set_in_call(true, true);
        assert!(area.chat_folded());
    }

    #[test]
    fn a_call_and_its_watch_party_each_keep_their_own_choice() {
        let mut area = WatchArea::default();
        area.set_in_call(true, false);
        assert!(area.chat_button(&KeymapVm::default()).is_some());
        area.set_watching(true);
        assert!(area.chat_folded());
        assert!(area.chat_button(&KeymapVm::default()).is_none(), "the pill does it");
        area.update(WatchMsg::ToggleChat);
        area.set_watching(false);
        assert!(!area.chat_folded());
        area.update(WatchMsg::ToggleChat);
        area.set_watching(true);
        assert!(!area.chat_folded());
        area.set_watching(false);
        assert!(area.chat_folded());
    }

    #[test]
    fn outside_a_watch_party_the_toggle_does_nothing() {
        let mut area = WatchArea::default();
        area.update(WatchMsg::ToggleChat);
        area.set_watching(true);
        assert!(area.chat_folded());
    }

    const HALF_FADE: Duration = Duration::from_millis(300);

    fn after(start: Instant, wait: Duration) -> Instant {
        start.checked_add(wait).unwrap_or(start)
    }

    fn row(id: &str, sender: &str, body: &str) -> TimelineRow {
        TimelineRow {
            id: Arc::from(id),
            event_id: None,
            sender: Arc::from(sender),
            sender_id: UserId::new(format!("@{sender}:example.org")),
            avatar: None,
            time: Arc::from("09:30"),
            body: Arc::from(body),
            status: None,
            cancel: None,
            day: None,
            thread: None,
            quote: None,
            quoted: None,
            reactions: Arc::from([]),
            edited: false,
            edit: None,
            redact: None,
            acts: photon_api::timeline::MessageActs::default(),
            attachment: None,
            poll: None,
            planned_call: None,
            kind: RowKind::Message,
            mentions_me: false,
            mentions: Arc::from([]),
            links: Arc::from([]),
            formatted: None,
            trust: None,
            readers: None,
            continues: false,
        }
    }

    fn timeline(rows: Vec<TimelineRow>) -> TimelineVm {
        TimelineVm {
            room: Some(RoomId::new("!room:example.org")),
            rows: Arc::from(rows),
            ..TimelineVm::default()
        }
    }

    fn watching() -> WatchArea {
        let mut area = WatchArea::default();
        area.set_watching(true);
        area
    }

    fn senders(area: &WatchArea) -> Vec<&str> {
        area.cards.iter().map(|(card, _)| &*card.sender).collect()
    }

    #[test]
    fn only_new_messages_from_others_make_cards_and_history_makes_none() {
        let me = UserId::new("@alice:example.org");
        let now = Instant::now();
        let mut area = watching();
        area.arrived(&timeline(vec![row("1", "bob", "old")]), Some(&me), now);
        assert!(area.cards.is_empty(), "history made a card");
        let mut sending = row("4", "carol", "mine, sending");
        sending.status = Some(photon_api::timeline::SendStatus::Sending);
        let mut joined = row("5", "dave", "joined");
        joined.kind = RowKind::State;
        let rows = vec![
            row("1", "bob", "old"),
            row("2", "bob", "new"),
            row("3", "alice", "mine"),
            sending,
            joined,
        ];
        area.arrived(&timeline(rows), Some(&me), now);
        assert_eq!(senders(&area), ["bob"]);
    }

    #[test]
    fn at_most_three_cards_show_and_the_oldest_goes_first() {
        let now = Instant::now();
        let mut area = watching();
        area.arrived(&timeline(vec![]), None, now);
        let rows = ["a", "b", "c", "d"].map(|name| row(name, name, "hi"));
        area.arrived(&timeline(rows.to_vec()), None, now);
        assert_eq!(senders(&area), ["b", "c", "d"]);
    }

    #[test]
    fn no_cards_while_the_chat_shows_and_showing_it_clears_them() {
        let now = Instant::now();
        let mut area = watching();
        area.arrived(&timeline(vec![]), None, now);
        area.update(WatchMsg::ToggleChat);
        area.arrived(&timeline(vec![row("1", "bob", "hi")]), None, now);
        assert!(area.cards.is_empty(), "a card showed beside the chat");
        area.update(WatchMsg::ToggleChat);
        area.arrived(&timeline(vec![row("2", "bob", "hi")]), None, now);
        assert_eq!(senders(&area), ["bob"]);
        area.update(WatchMsg::ShowChat);
        assert!(area.cards.is_empty());
        assert!(!area.chat_folded());
    }

    #[test]
    fn a_card_fades_at_the_end_and_goes_once_faded() {
        let start = Instant::now();
        let mut area = watching();
        area.arrived(&timeline(vec![]), None, start);
        area.arrived(&timeline(vec![row("1", "bob", "hi")]), None, start);
        assert_eq!(area.card_clock(start), Some(CardClock::After(FADE_STARTS)));
        let fading = after(start, FADE_STARTS + HALF_FADE);
        assert_eq!(area.card_clock(fading), Some(CardClock::Frames));
        area.update(WatchMsg::Frame(fading));
        assert_eq!(area.cards.len(), 1);
        area.update(WatchMsg::Frame(after(start, CARD_FOR)));
        assert!(area.cards.is_empty());
        assert_eq!(area.card_clock(after(start, CARD_FOR)), None);
    }

    #[test]
    fn opacity_holds_then_falls_to_nothing() {
        assert!((opacity(Duration::ZERO) - 1.0).abs() < f32::EPSILON);
        let half = opacity(FADE_STARTS + HALF_FADE);
        assert!((half - 0.5).abs() < 0.01, "{half}");
        assert!(opacity(CARD_FOR).abs() < f32::EPSILON);
    }

    #[test]
    fn a_long_body_is_cut_to_one_short_line() {
        assert_eq!(short("two\n  lines"), "two lines");
        let cut = short(&"x".repeat(BODY_CHARS + 10));
        assert_eq!(cut.chars().count(), BODY_CHARS + 1);
        assert!(cut.ends_with('\u{2026}'));
    }

    #[test]
    fn the_stage_shows_the_pill_and_each_card() {
        let now = Instant::now();
        let mut area = watching();
        area.arrived(&timeline(vec![]), None, now);
        area.arrived(&timeline(vec![row("1", "bob", "look at that")]), None, now);
        let mut ui = iced_test::simulator(area.over_stage(iced::widget::Space::new().boxed()));
        assert!(ui.find("Show chat").is_ok(), "no pill");
        assert!(ui.find("bob").is_ok(), "no sender on the card");
        assert!(ui.find("look at that").is_ok(), "no body on the card");
    }

    #[test]
    fn calm_hides_the_pill_but_keeps_the_cards() {
        let now = Instant::now();
        let mut area = watching();
        area.arrived(&timeline(vec![]), None, now);
        area.arrived(&timeline(vec![row("1", "bob", "still here")]), None, now);
        area.show_calm(true, None);
        let mut ui = iced_test::simulator(area.over_stage(iced::widget::Space::new().boxed()));
        assert!(ui.find("Show chat").is_err(), "the pill stayed while calm");
        assert!(ui.find("still here").is_ok(), "the card went while calm");
    }

    #[test]
    fn a_moving_mouse_is_told_now_and_then_but_always_while_calm() {
        let start = Instant::now();
        let mut area = watching();
        assert!(area.tell_input(start));
        assert!(!area.tell_input(after(start, INPUT_EVERY / 2)));
        assert!(area.tell_input(after(start, INPUT_EVERY)));
        area.show_calm(true, None);
        assert!(
            area.tell_input(after(start, INPUT_EVERY)),
            "calm input was held back"
        );
    }

    #[test]
    fn the_cores_answer_sets_calm_and_when_to_ask_again() {
        let mut area = watching();
        area.show_calm(false, Some(Millis(2_500)));
        assert!(!area.calm());
        assert_eq!(area.due(), Some(Duration::from_millis(2_500)));
        area.show_calm(true, None);
        assert!(area.calm());
        assert_eq!(area.due(), None);
    }

    #[test]
    fn the_cores_clock_counts_from_the_areas_start() {
        let area = WatchArea::default();
        assert_eq!(
            area.millis(after(area.epoch, Duration::from_millis(1_234))),
            Millis(1_234)
        );
    }

    #[test]
    fn a_card_never_prints_its_message() {
        let card = MessageCard {
            id: Arc::from("1"),
            sender: Arc::from("bob"),
            body: "secret plans".to_owned(),
        };
        assert!(!format!("{card:?}").contains("secret"));
    }

    #[test]
    fn the_pill_says_what_it_does() {
        assert_eq!(pill_label(true), "Show chat");
        assert_eq!(pill_label(false), "Hide chat");
    }
}
