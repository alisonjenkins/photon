//! The breakout rooms of a call (spec 021 B25), beside the line that says where the call stands:
//! a host splits the call there, sees the rooms, visits them and brings everybody back.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::UserId;
use photon_api::calls::CallVm;
use photon_api::breakout::FEWEST_GROUPS;
use photon_api::breakout::BreakoutVm;
use photon_api::breakout::MOST_GROUPS;
use photon_api::breakout::group_name;
use photon_text::tr;
use photon_text::trn;

use crate::call_bar;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::menu;
use crate::shell::Message;
use crate::stage::StageMsg;

/// Opens the choice of how to split the call.
pub const OPEN: &str = "Breakout rooms";
/// Splits the call.
pub const SPLIT: &str = "Split";
/// Brings everybody back.
pub const END: &str = "Bring everyone back";
/// As tall as the buttons, so that opening the choice moves nothing.
const HEIGHT: f32 = 26.0;
/// The times a host can choose from, in minutes; `None` lasts until they are brought back.
const TIMES: [Option<u64>; 6] = [None, Some(5), Some(10), Some(15), Some(30), Some(60)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakoutMsg {
    Open,
    Cancel,
    Fewer,
    More,
    /// The next of the times to choose from.
    NextTime,
    Split,
    /// Go to a room oneself, or to the main room.
    Visit(Option<usize>),
    End,
}

/// What a host asks for: how many rooms, and for how many minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    pub groups: usize,
    pub minutes: Option<u64>,
}

/// The groups, and the choice of how to split the call while it is open.
#[derive(Debug, Default)]
pub struct Breakout {
    groups: BreakoutVm,
    choosing: Option<Split>,
}

impl Breakout {
    pub fn show(&mut self, groups: &BreakoutVm) {
        self.groups.clone_from(groups);
        if groups.split() || !groups.hosting {
            self.choosing = None;
        }
    }

    #[must_use]
    pub const fn groups(&self) -> &BreakoutVm {
        &self.groups
    }

    /// Apply `message` to the choice; how to split the call, if that was asked.
    pub fn update(&mut self, message: BreakoutMsg) -> Option<Split> {
        match (message, &mut self.choosing) {
            (BreakoutMsg::Open, choosing) => {
                *choosing = Some(Split {
                    groups: FEWEST_GROUPS,
                    minutes: None,
                });
            }
            (BreakoutMsg::Fewer, Some(split)) => {
                split.groups = split.groups.saturating_sub(1).max(FEWEST_GROUPS);
            }
            (BreakoutMsg::More, Some(split)) => {
                split.groups = split.groups.saturating_add(1).min(MOST_GROUPS);
            }
            (BreakoutMsg::NextTime, Some(split)) => split.minutes = after(split.minutes),
            (BreakoutMsg::Split, choosing) => return choosing.take(),
            (BreakoutMsg::Cancel, choosing) => *choosing = None,
            _ => {}
        }
        None
    }

    /// The line needs its room for the host's choice or the rooms; its other buttons wait.
    pub(crate) const fn fills_the_line(&self) -> bool {
        self.choosing.is_some() || self.groups.hosting && self.groups.split()
    }

    /// The line of the call's menu that opens the choice of how to split `call`, for a host.
    pub(crate) fn menu_line(&self, call: &CallVm) -> Option<Element<'_, Message>> {
        let offered = self.groups.hosting
            && !self.groups.split()
            && self.choosing.is_none()
            && call.participants.len() > FEWEST_GROUPS;
        offered.then(|| menu::line(Icon::Users, tr(OPEN), Message::Breakout(BreakoutMsg::Open)))
    }

    /// What the line of `call` says of the rooms, or the choice of how to make them.
    pub(crate) fn view(&self, call: &CallVm) -> Option<Element<'_, Message>> {
        if !call_bar::is_up(&call.status) {
            return None;
        }
        let content = if self.groups.split() {
            return Some(self.rooms());
        } else {
            choice(self.choosing?)
        };
        Some(container(content).center_y(Fill).height(HEIGHT).boxed())
    }

    /// The rooms, for a host to visit and to end; for anybody else, the one they are in.
    fn rooms(&self) -> Element<'_, Message> {
        let left = self
            .groups
            .minutes_left
            .map(|minutes| quiet(tr!("{minutes} min left", minutes = minutes)));
        if !self.groups.hosting {
            let mine = quiet(group_name(self.groups.mine));
            return row![mine].extend(left).spacing(8).align_y(Center).boxed();
        }
        let rooms = std::iter::once(None).chain((0..self.groups.groups.len()).map(Some));
        row(rooms.map(|room| {
            let people = room
                .and_then(|room| self.groups.groups.get(room))
                .map_or(0, Vec::len);
            let name = group_name(room);
            let label = if room.is_some() {
                format!("{name} ({people})")
            } else {
                name
            };
            let label = text(label).size(look::size::SMALL);
            let here = self.groups.mine == room;
            focusable_button(label, Message::Breakout(BreakoutMsg::Visit(room)))
                .padding([2, 8])
                .style(if here {
                    look::selected_row
                } else {
                    look::ghost
                })
                .boxed()
        }))
        .extend(left)
        .push(press(tr(END).to_owned(), BreakoutMsg::End))
        .spacing(4)
        .align_y(Center)
        // Eight rooms are more than fit in one line.
        .wrap()
        .boxed()
    }
}

fn after(minutes: Option<u64>) -> Option<u64> {
    let mut times = TIMES.iter().cycle().skip_while(|time| **time != minutes);
    times.nth(1).copied().flatten()
}

fn choice<'a>(split: Split) -> Element<'a, Message> {
    let time = split.minutes.map_or_else(
        || tr!("No time limit").to_owned(),
        |minutes| tr!("For {minutes} min", minutes = minutes),
    );
    row![
        step("\u{2212}", tr!("One room fewer"), BreakoutMsg::Fewer),
        text(trn!(split.groups, "One room", "{n} rooms")).size(look::size::SMALL),
        step("+", tr!("One room more"), BreakoutMsg::More),
        press(time, BreakoutMsg::NextTime),
        press(tr(SPLIT).to_owned(), BreakoutMsg::Split),
        press(tr!("Cancel").to_owned(), BreakoutMsg::Cancel),
    ]
    .spacing(4)
    .align_y(Center)
    .boxed()
}

fn quiet<'a>(words: String) -> Element<'a, Message> {
    text(words)
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .boxed()
}

/// A button that shows only a `sign`, and is called `name` by a screen reader.
fn step<'a>(sign: &'static str, name: &'static str, message: BreakoutMsg) -> Element<'a, Message> {
    focusable_button(
        text(sign).size(look::size::SMALL),
        Message::Breakout(message),
    )
    .named(name)
    .padding([2, 8])
    .style(look::ghost)
    .boxed()
}

fn press<'a>(label: String, message: BreakoutMsg) -> Element<'a, Message> {
    focusable_button(
        text(label).size(look::size::SMALL),
        Message::Breakout(message),
    )
    .padding([2, 8])
    .style(look::ghost)
    .boxed()
}

/// In the menu of `user`'s tile: the rooms a host can put them in.
pub(crate) fn moves<'a>(groups: &BreakoutVm, user: &UserId) -> Option<Element<'a, StageMsg>> {
    if !groups.hosting || !groups.split() {
        return None;
    }
    let now = groups.group_of(user);
    let rooms = std::iter::once(None).chain((0..groups.groups.len()).map(Some));
    let rooms = rooms.map(|room| {
        let label = text(group_name(room)).size(look::size::SMALL);
        focusable_button(label, StageMsg::MoveTo(user.clone(), room))
            .padding([4, 8])
            .style(if room == now {
                look::selected_row
            } else {
                look::ghost
            })
            .boxed()
    });
    Some(row(rooms).spacing(4).wrap().boxed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_chooses_rooms_and_a_time_within_bounds() {
        let mut breakout = Breakout::default();
        assert_eq!(breakout.update(BreakoutMsg::Split), None, "nothing chosen");
        breakout.update(BreakoutMsg::Open);
        breakout.update(BreakoutMsg::Fewer);
        breakout.update(BreakoutMsg::NextTime);
        let split = breakout.update(BreakoutMsg::Split);
        assert_eq!(
            split,
            Some(Split {
                groups: 2,
                minutes: Some(5)
            })
        );

        breakout.update(BreakoutMsg::Open);
        for _ in 0..20 {
            breakout.update(BreakoutMsg::More);
        }
        for _ in TIMES {
            breakout.update(BreakoutMsg::NextTime);
        }
        let split = breakout.update(BreakoutMsg::Split);
        assert_eq!(
            split,
            Some(Split {
                groups: MOST_GROUPS,
                minutes: None
            })
        );
    }
}
