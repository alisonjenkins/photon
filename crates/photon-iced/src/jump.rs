//! Going to one message, and back to the newest ones: what is drawn, and where it scrolls.
//!
//! The core opens the timeline around the message ([`photon_api::jump`]); here the
//! message's row is lit and brought into view.

use std::time::Duration;

use iced::Length;
use iced::Theme;
use iced::Widget as _;
use iced::alignment::Vertical;
use iced::widget::Id;
use iced::widget::container;
use iced::widget::row;
use iced::widget::sensor;
use iced::widget::text;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::jump::JumpFailed;
use photon_api::jump::Past;
use photon_api::timeline::TimelineVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::timeline::JUMP_MARGIN;
use crate::timeline::LineSpot;

/// The button after the last row of an older part of the room.
pub const LOAD_NEWER: &str = "Show newer messages";
/// The line in its place while they load.
pub const LOADING_NEWER: &str = "Loading newer messages…";
/// The line when they could not be loaded; [`RETRY_NEWER`] tries again.
pub const NEWER_FAILED: &str = "Newer messages could not be loaded.";
/// The label of the button that asks for them again.
pub const RETRY_NEWER: &str = "Try again";
/// The pill while the newest messages are out of view.
pub const SHOW_LATEST: &str = "↓  Jump to latest";
/// The pill beside it after a press on a reply's quote.
pub const BACK_TO_REPLY: &str = "↩  Back to the reply";
/// The pill while a message is being looked for.
pub const FINDING: &str = "Looking for the message…";

/// The room under the last line of an older part of the room, where the pill lies.
const UNDER_PILL: f32 = 34.0;

/// Rows not here so long after they were loaded are none to show.
const ROWS_COME_WITHIN: Duration = Duration::from_secs(1);

/// Something about going to a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JumpMsg {
    /// An answer written in a notice of `room` was `sent`, or not.
    Answered { room: RoomId, sent: bool },
    /// Go back to the reply that the message shown was gone to from.
    BackToReply,
    /// The row to bring into view is there.
    Landed,
    /// Load the messages after the newest one shown.
    LoadNewer,
    /// Go back to the room's newest messages.
    ShowLatest,
    /// Go to the message `answered` of the open room, from the message `reply` that answers it.
    ShowAnswered { reply: EventId, answered: EventId },
    /// Go to this message of the open room.
    ShowMessage(EventId),
    /// Going to a message ended.
    Shown(Result<(), JumpFailed>),
}

/// The id of the open thread's scrolling messages.
#[must_use]
pub const fn thread_scroll_id() -> Id {
    Id::new("timeline.thread")
}

/// A row to bring into view.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    event: EventId,
    place: Place,
}

/// Where in the view a row goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// With what was said before it above: a message gone to.
    Middle,
    /// Where it is if all of it shows, or else just inside the nearer edge.
    Nearest,
    /// At the foot: the last row before newer ones came in, which stood there.
    Foot,
    /// At the top: where the user left the room, or a long message read on from its start.
    Top,
}

/// The rows the room's timeline and the open thread still have to scroll to.
#[derive(Debug, Default)]
pub struct Landing {
    /// The jump last taken from the core.
    seen: Option<u64>,
    room: Option<Target>,
    thread: Option<Target>,
    /// The newest row when newer messages were asked for.
    kept: Option<EventId>,
}

/// One scroll that is due.
#[derive(Debug, Clone)]
pub struct Land {
    pub scroll: Id,
    in_thread: bool,
    place: Place,
}

impl Land {
    /// The offset that brings the row found at `spot` into place. The room's timeline counts
    /// from its foot, a thread from its top.
    #[must_use]
    pub fn offset(&self, spot: &LineSpot) -> f32 {
        let room = (spot.content - spot.view).max(0.0);
        let above = match self.place {
            Place::Middle => spot.view / 3.0,
            Place::Foot => spot.view - spot.height - JUMP_MARGIN - JUMP_MARGIN,
            Place::Top => 0.0,
            Place::Nearest => {
                // The view may start anywhere from the row's foot at its foot to its top at
                // its top. A row taller than the view shows its top.
                let lowest = spot.from_top + spot.height + JUMP_MARGIN + JUMP_MARGIN - spot.view;
                let start = spot.seen_from.max(lowest).min(spot.from_top);
                spot.from_top - start
            }
        };
        let from_top = (spot.from_top - above).clamp(0.0, room);
        if self.in_thread { from_top } else { room - from_top }
    }
}

impl Landing {
    /// Take what `now`, shown in place of `before`, says to scroll to.
    pub fn follow(&mut self, before: &TimelineVm, now: &TimelineVm) {
        if before.room != now.room {
            *self = Self::default();
        }
        let seq = now.jump.as_ref().map(|jump| jump.seq);
        if seq != self.seen {
            self.seen = seq;
            self.kept = None;
            let resumed = now.jump.as_ref().is_some_and(|jump| jump.resumed);
            let place = if resumed { Place::Top } else { Place::Middle };
            let target = |event: &EventId| Target {
                event: event.clone(),
                place,
            };
            self.room = now.jump.as_ref().map(|jump| target(jump.in_room()));
            self.thread = now
                .jump
                .as_ref()
                .filter(|jump| jump.thread.is_some())
                .map(|jump| target(&jump.event));
        }
        let Some(kept) = &self.kept else {
            return;
        };
        let newest = now.rows.iter().rev().find_map(|row| row.event_id.as_ref());
        // The rows can come after the core says that loading is over.
        if newest == Some(kept) {
            return;
        }
        self.room = Some(Target {
            event: kept.clone(),
            place: Place::Foot,
        });
        if !now.past.is_some_and(|past| past.loading) {
            self.kept = None;
        }
    }

    /// Bring the message `event` of the room into view, moving no more than it takes.
    pub fn show(&mut self, event: EventId) {
        self.room = Some(Target {
            event,
            place: Place::Nearest,
        });
    }

    /// Newer messages are asked for: `newest`, the last row now, stays in view.
    pub fn keep(&mut self, newest: Option<EventId>) {
        self.kept = newest;
    }

    /// How long the end of an older part of the room is in view before the next messages are asked
    /// for. `None` while the timeline still has to scroll: the end is in view only until then.
    /// Those asked for last can come a moment after loading ended, so they get some time.
    #[must_use]
    pub const fn ask_newer_after(&self) -> Option<Duration> {
        if self.room.is_some() {
            None
        } else if self.kept.is_some() {
            Some(ROWS_COME_WITHIN)
        } else {
            Some(Duration::ZERO)
        }
    }

    /// The user goes to the room's newest messages, wherever they were.
    pub fn let_go(&mut self) {
        self.kept = None;
    }

    /// `event`'s row, in the open thread or else in the room, grew or shrank: read on from its
    /// first line.
    pub fn read_from(&mut self, in_thread: bool, event: EventId) {
        let target = Some(Target {
            event,
            place: Place::Top,
        });
        if in_thread {
            self.thread = target;
        } else {
            self.room = target;
        }
    }

    /// The message to scroll to in the open thread, or else in the room.
    #[must_use]
    pub fn target(&self, in_thread: bool) -> Option<&EventId> {
        let target = if in_thread { &self.thread } else { &self.room };
        target.as_ref().map(|target| &target.event)
    }

    /// The scroll that is due in the open thread, or else in the room, whose timeline
    /// `room_scroll` scrolls.
    #[must_use]
    pub fn due(&self, in_thread: bool, room_scroll: Id) -> Option<Land> {
        let target = if in_thread { &self.thread } else { &self.room };
        target.as_ref().map(|target| Land {
            scroll: if in_thread {
                thread_scroll_id()
            } else {
                room_scroll
            },
            in_thread,
            place: target.place,
        })
    }

    /// The scroll that was due is done.
    pub fn landed(&mut self, in_thread: bool) {
        if in_thread {
            self.thread = None;
        } else {
            self.room = None;
        }
    }
}

/// Whether `event` is the message last gone to, or the root of its thread, which are lit.
#[must_use]
pub fn is_target(vm: &TimelineVm, event: Option<&EventId>) -> bool {
    vm.jump
        .as_ref()
        .filter(|jump| !jump.resumed)
        .zip(event)
        .is_some_and(|(jump, event)| jump.event == *event || jump.in_room() == event)
}

/// The line after the newest row of an older part of the room.
///
/// After `ask_after` in view it asks for the next messages by itself, see
/// [`Landing::ask_newer_after`]. `shown` counts the timelines shown, so that a page with nothing
/// to show brings the next.
#[must_use]
pub fn newer_line<'a>(past: Past, ask_after: Option<Duration>, shown: u64) -> iced::Element<'a, Message> {
    let words = |words| text(words).size(look::size::SMALL).style(look::faint_text);
    let load = |label| {
        focusable_button(
            text(label).size(look::size::SMALL),
            Message::Jump(JumpMsg::LoadNewer),
        )
        .style(look::ghost)
    };
    let line = if past.loading {
        words(tr(LOADING_NEWER)).boxed()
    } else if past.failed {
        row![words(tr(NEWER_FAILED)), load(tr(RETRY_NEWER))]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .boxed()
    } else if let Some(delay) = ask_after {
        sensor(load(tr(LOAD_NEWER)))
            .key(shown)
            .delay(delay)
            .on_show(|_| Message::Jump(JumpMsg::LoadNewer))
            .boxed()
    } else {
        load(tr(LOAD_NEWER)).boxed()
    };
    container(line)
        .center_x(Length::Fill)
        .padding(iced::Padding::ZERO.bottom(UNDER_PILL))
        .boxed()
}

/// The pill over the foot of the timeline, `None` when there is nothing to say.
///
/// It goes back to the newest messages, and to the reply the user came from, or says that a message is being looked for. `away` is
/// whether the view is scrolled up from the newest row shown.
#[must_use]
pub fn pill<'a>(vm: &TimelineVm, away: bool) -> Option<iced::Element<'a, Message>> {
    let pill = if vm.finding {
        container(text(tr(FINDING)).size(look::size::SMALL).style(look::main_text))
            .padding([4, 10])
            .style(finding_style)
            .boxed()
    } else if away || vm.past.is_some() {
        let latest = focusable_button(
            text(tr(SHOW_LATEST)).size(look::size::SMALL),
            Message::Jump(JumpMsg::ShowLatest),
        )
        .style(look::primary);
        let back = vm.back.then(|| {
            focusable_button(
                text(tr(BACK_TO_REPLY)).size(look::size::SMALL),
                Message::Jump(JumpMsg::BackToReply),
            )
            .style(look::primary)
            .boxed()
        });
        row(back.into_iter().chain([latest.boxed()]))
            .spacing(6)
            .boxed()
    } else {
        return None;
    };
    Some(
        container(pill)
            .center_x(Length::Fill)
            .height(Length::Fill)
            .align_y(Vertical::Bottom)
            .padding(6)
            .boxed(),
    )
}

fn finding_style(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(look::badge(theme).into()),
        border: iced::Border::default().rounded(look::radius::ROW),
        ..container::Style::default()
    }
}

/// The tint behind the message last gone to: stronger than a mention's, so it stands out among
/// them.
#[must_use]
pub fn target_style(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(look::accent(theme).scale_alpha(0.24).into()),
        border: iced::Border {
            color: look::accent(theme),
            width: 1.0,
            radius: look::radius::ROW.into(),
        },
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photon_api::RoomId;
    use photon_api::jump::Jump;
    use photon_api::timeline::TimelineRow;

    use super::*;
    use crate::timeline::tests::row_with;

    fn row(event: &str) -> TimelineRow {
        TimelineRow {
            id: Arc::from(event),
            event_id: Some(EventId::new(event)),
            ..row_with("", false)
        }
    }

    fn vm(events: &[&str]) -> TimelineVm {
        TimelineVm {
            room: Some(RoomId::new("!a:example.org")),
            rows: events.iter().map(|event| row(event)).collect(),
            ..TimelineVm::default()
        }
    }

    fn jumped(events: &[&str], event: &str, thread: Option<&str>, seq: u64) -> TimelineVm {
        TimelineVm {
            jump: Some(Jump {
                event: EventId::new(event),
                thread: thread.map(EventId::new),
                seq,
                resumed: false,
            }),
            ..vm(events)
        }
    }

    fn target(landing: &Landing, in_thread: bool) -> Option<&str> {
        landing.target(in_thread).map(EventId::as_str)
    }

    #[test]
    fn a_jump_is_scrolled_to_once_and_again_when_asked_again() {
        let mut landing = Landing::default();
        let first = jumped(&["$1", "$2"], "$1", None, 1);
        landing.follow(&vm(&["$1", "$2"]), &first);
        assert_eq!(target(&landing, false), Some("$1"));
        assert_eq!(target(&landing, true), None);

        landing.landed(false);
        landing.follow(&first, &first);
        assert_eq!(target(&landing, false), None, "scrolled there again");

        landing.follow(&first, &jumped(&["$1", "$2"], "$1", None, 2));
        assert_eq!(target(&landing, false), Some("$1"));
    }

    #[test]
    fn a_room_the_user_is_back_in_reads_on_from_its_top_with_nothing_lit() {
        let mut landing = Landing::default();
        let mut back = jumped(&["$1", "$2"], "$1", None, 1);
        if let Some(jump) = &mut back.jump {
            jump.resumed = true;
        }
        landing.follow(&vm(&[]), &back);
        assert_eq!(landing.room.map(|target| target.place), Some(Place::Top));
        assert!(!is_target(&back, Some(&EventId::new("$1"))));
    }

    #[test]
    fn a_message_in_a_thread_is_scrolled_to_there_and_its_root_in_the_room() {
        let mut landing = Landing::default();
        landing.follow(&vm(&["$1"]), &jumped(&["$1"], "$reply", Some("$1"), 1));
        assert_eq!(target(&landing, false), Some("$1"));
        assert_eq!(target(&landing, true), Some("$reply"));

        landing.landed(true);
        assert_eq!(target(&landing, false), Some("$1"));
        assert_eq!(target(&landing, true), None);
    }

    #[test]
    fn another_room_forgets_what_was_to_be_scrolled_to() {
        let mut landing = Landing::default();
        let here = jumped(&["$1"], "$1", None, 1);
        landing.follow(&vm(&["$1"]), &here);
        let there = TimelineVm {
            room: Some(RoomId::new("!b:example.org")),
            ..vm(&["$9"])
        };
        landing.follow(&here, &there);
        assert_eq!(target(&landing, false), None);
    }

    #[test]
    fn the_newest_row_is_kept_in_view_when_newer_ones_come_in() {
        let past = |loading, events: &[&str]| TimelineVm {
            past: Some(Past {
                loading,
                failed: false,
            }),
            ..vm(events)
        };
        let mut landing = Landing::default();
        landing.keep(Some(EventId::new("$2")));
        let loading = past(true, &["$1", "$2"]);
        landing.follow(&past(false, &["$1", "$2"]), &loading);
        assert_eq!(target(&landing, false), None, "nothing came in yet");

        let loaded = past(false, &["$1", "$2", "$3"]);
        landing.follow(&loading, &loaded);
        assert_eq!(target(&landing, false), Some("$2"));

        landing.landed(false);
        landing.follow(&loaded, &past(false, &["$1", "$2", "$3", "$4"]));
        assert_eq!(target(&landing, false), None, "kept for good");
    }

    #[test]
    fn rows_that_come_after_loading_ended_still_keep_the_newest_in_view() {
        let past = |loading, events: &[&str]| TimelineVm {
            past: Some(Past {
                loading,
                failed: false,
            }),
            ..vm(events)
        };
        let mut landing = Landing::default();
        landing.keep(Some(EventId::new("$2")));
        let ended = past(false, &["$1", "$2"]);
        landing.follow(&past(true, &["$1", "$2"]), &ended);
        assert_eq!(landing.ask_newer_after(), Some(ROWS_COME_WITHIN));
        landing.follow(&ended, &past(false, &["$1", "$2", "$3"]));
        assert_eq!(target(&landing, false), Some("$2"));
        assert_eq!(landing.room.as_ref().map(|target| target.place), Some(Place::Foot));
        assert_eq!(landing.ask_newer_after(), None, "asked with the end in view for a moment");
        landing.landed(false);
        assert_eq!(landing.ask_newer_after(), Some(Duration::ZERO));
    }

    #[test]
    fn going_to_the_newest_messages_keeps_no_row() {
        let mut landing = Landing::default();
        landing.keep(Some(EventId::new("$2")));
        landing.let_go();
        landing.follow(&vm(&["$1", "$2"]), &vm(&["$1", "$2", "$3"]));
        assert_eq!(target(&landing, false), None);
    }

    fn offset(in_thread: bool, place: Place, from_top: f32) -> f32 {
        let land = Land {
            scroll: thread_scroll_id(),
            in_thread,
            place,
        };
        land.offset(&LineSpot {
            above: false,
            jump: 0.0,
            view: 300.0,
            content: 1000.0,
            from_top,
            height: 40.0,
            seen_from: 400.0,
        })
    }

    #[test]
    #[allow(clippy::float_cmp, reason = "whole numbers come out exactly")]
    fn the_row_lands_a_third_down_or_at_the_top_and_never_past_an_end() {
        // The room counts from its foot: 700 pixels are out of view when it is at the top.
        assert_eq!(offset(false, Place::Middle, 500.0), 300.0);
        assert_eq!(offset(false, Place::Top, 500.0), 200.0);
        assert_eq!(offset(false, Place::Middle, 20.0), 700.0);
        assert_eq!(offset(false, Place::Top, 990.0), 0.0);
        // Moved to only as far as it takes: up to the top, not at all, or down to the foot.
        assert_eq!(offset(false, Place::Nearest, 100.0), 600.0);
        assert_eq!(offset(false, Place::Nearest, 500.0), 300.0);
        let foot = 300.0 - (840.0 + JUMP_MARGIN + JUMP_MARGIN - 700.0);
        assert_eq!(offset(false, Place::Nearest, 800.0), foot);
        assert_eq!(offset(false, Place::Foot, 800.0), foot);
        // A thread counts from its top.
        assert_eq!(offset(true, Place::Middle, 500.0), 400.0);
    }

    #[test]
    fn the_message_gone_to_and_the_root_it_is_under_are_lit() {
        let vm = jumped(&["$1"], "$reply", Some("$1"), 1);
        let lit = |event: &str| is_target(&vm, Some(&EventId::new(event)));
        assert!(lit("$1") && lit("$reply"));
        assert!(!lit("$2") && !is_target(&vm, None));
    }
}
