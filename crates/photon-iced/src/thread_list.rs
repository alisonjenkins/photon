//! The list of the open room's threads, a page of the side panel ([`crate::side`]).

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::font;
use iced::widget::Column;
use iced::widget::row;
use iced::widget::text;
use photon_api::thread_list::ThreadListVm;
use photon_api::thread_list::ThreadRow;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::side;
use crate::timeline::TimelineMsg;
use crate::trust;

/// The button that lists every thread of the room.
pub const EVERYONES: &str = "All";
/// The button that lists the threads this account took part in.
pub const MINE: &str = "Mine";
/// The button after the last thread, when there are older ones.
pub const MORE_THREADS: &str = "Show older threads";
/// The button in its place when they could not be read.
pub const RETRY_THREADS: &str = "Try again";
/// What marks a thread with replies not read yet.
pub const NEW_REPLIES: &str = "New replies";
/// What an empty list says.
pub const NO_THREADS: &str = "No threads here yet. Reply in thread, in a message's menu, starts one.";
/// The button that closes the list.
pub const CLOSE_THREADS: &str = "Close threads";

/// Something about the list of the open room's threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadListMsg {
    Close,
    /// List every thread, or with `true` only this account's.
    List(bool),
    /// Get the threads after the last one, or try the page that failed again.
    More,
    /// A page was read, or could not be.
    Read,
    /// Open the list, or close it.
    Toggle,
}

/// The list as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct ThreadListArea {
    list: Option<ThreadListVm>,
}

impl ThreadListArea {
    pub fn show(&mut self, list: Option<&ThreadListVm>) {
        self.list = list.cloned();
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.list.is_some()
    }

    /// The open list, or nothing when it is closed.
    #[must_use]
    pub fn view(&self) -> Option<Element<'_, Message>> {
        let list = self.list.as_ref()?;
        let mut lines = Column::<Element<'_, Message>>::new()
            .spacing(6)
            .extend(list.threads.iter().map(thread));
        if list.loading {
            lines = lines.push(quiet(tr!("Loading threads…")));
        } else if list.failed {
            lines = lines
                .push(quiet(tr!("The threads could not be loaded.")))
                .push(more(tr(RETRY_THREADS)));
        } else if list.more {
            lines = lines.push(more(tr(MORE_THREADS)));
        } else if list.threads.is_empty() {
            lines = lines.push(quiet(tr(NO_THREADS)));
        }
        let which = |label: &'static str, mine: bool| {
            focusable_button(
                text(label).size(look::size::SMALL),
                Message::ThreadList(ThreadListMsg::List(mine)),
            )
            .padding([3, 8])
            .style(look::row(mine == list.mine))
        };
        let head = row![which(tr(EVERYONES), false), which(tr(MINE), true)].spacing(4);
        Some(side::page_under(
            tr!("Threads").to_owned(),
            tr(CLOSE_THREADS),
            Message::ThreadList(ThreadListMsg::Close),
            Some(head.boxed()),
            lines.boxed(),
        ))
    }
}

fn quiet<'a>(words: &'static str) -> Element<'a, Message> {
    text(words)
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .boxed()
}

fn more<'a>(label: &'static str) -> Element<'a, Message> {
    focusable_button(
        text(label).size(look::size::SMALL),
        Message::ThreadList(ThreadListMsg::More),
    )
    .style(look::ghost)
    .boxed()
}

/// One thread: what it starts from, its newest reply, and how many there are. A press opens it.
fn thread(thread: &ThreadRow) -> Element<'_, Message> {
    let small = |words: String| {
        text(words)
            .size(look::size::SMALL)
            .style(look::quiet_text)
            .boxed()
    };
    let bold = iced::Font {
        weight: font::Weight::Bold,
        ..iced::Font::DEFAULT
    };
    let sender = text(thread.sender.to_string()).size(look::size::BODY);
    let sender = if thread.unread {
        sender.font(bold)
    } else {
        sender
    };
    let mut lines = Column::<Element<'_, Message>>::new()
        .push(sender.boxed())
        .push(
            text(thread.text.to_string())
                .size(look::size::BODY)
                .boxed(),
        )
        .spacing(2);
    lines = lines.extend(thread.trust.map(trust::mark));
    if let Some(latest) = &thread.latest {
        lines = lines
            .push(small(latest.to_string()))
            .extend(thread.latest_trust.map(trust::mark));
    }
    lines = lines.push(small(format!("{}, {}", thread.replies, thread.when)));
    if thread.unread {
        lines = lines.push(
            text(tr(NEW_REPLIES))
                .size(look::size::SMALL)
                .style(look::accent_text)
                .boxed(),
        );
    }
    focusable_button(
        lines,
        Message::Timeline(TimelineMsg::OpenThread(thread.root.clone())),
    )
    .width(Fill)
    .padding([6, 8])
    .style(look::plain_row)
    .boxed()
}
