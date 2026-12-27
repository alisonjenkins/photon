//! The room list's filter and order: a button at the end of the list's heading, and the menu it
//! opens, which also hides the spaces rail and brings it back.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::popover::Position;
use iced::widget::row;
use iced::widget::rule;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::mark_all_read::MarkAllReadVm;
use photon_api::navigation::NavVm;
use photon_api::navigation::RoomFilter;
use photon_api::navigation::RoomSection;
use photon_api::navigation::RoomSort;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;

/// What the filter reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterMsg {
    Open,
    Close,
    Pick(RoomFilter),
    /// Hide the spaces rail, or show it again.
    HideSpaces(bool),
    Sort(RoomSort),
    /// Show every favourite on Home and in each space, or only its own.
    FavouritesEverywhere(bool),
    /// Fold a section of the list away under its heading, or show it again.
    Fold(RoomSection, bool),
    /// Mark every room listed read.
    MarkAllRead,
    /// The run that marks them ended.
    Marked,
}

/// The line that shows every favourite in every list, lit while it does.
pub const FAVOURITES_EVERYWHERE: &str = "Favourites in every list";

/// The line that marks every room listed read.
pub const MARK_ALL_READ: &str = "Mark all as read";
/// What stands in its place while it runs.
pub const MARKING: &str = "Marking as read…";

/// The button's id, for the keyboard to come back to it as its menu closes.
pub const BUTTON: &str = "room-filter";

/// What the menu's last line reads while the rail is shown.
pub const HIDE_SPACES: &str = "Hide the spaces bar";
/// What it reads while the rail is hidden.
pub const SHOW_SPACES: &str = "Show the spaces bar";

/// The button, which says the filter while there is one, and under it the menu while `open`.
/// `marking` says how marking the listed rooms read goes.
pub fn view<'a>(nav: &NavVm, open: bool, marking: &MarkAllReadVm) -> Element<'a, Message> {
    let filter = nav.filter;
    let filters = filter != RoomFilter::All;
    let icon = if filters {
        icons::accented(Icon::Sliders, 14.0)
    } else {
        icons::tinted(Icon::Sliders, 14.0, look::faint)
    };
    let mut label = row![icon]
        .spacing(6)
        .align_y(Center);
    if filters {
        label = label.push(
            text(filter.label())
                .size(look::size::SMALL)
                .style(look::main_text)
                .boxed(),
        );
    }
    // A click on the button of an open menu also counts as outside the menu, so both close: a
    // toggle here would open it again.
    let press = if open {
        FilterMsg::Close
    } else {
        FilterMsg::Open
    };
    let button = focusable_button(label, Message::RoomFilter(press))
        .named(tr!("Sort and filter rooms"))
        .id(BUTTON)
        .padding([4, 8])
        .style(look::ghost);
    popover(button, open.then(|| menu(nav, marking)))
        .position(Position::Bottom)
        .gap(2)
        .on_close(Message::RoomFilter(FilterMsg::Close))
        .boxed()
}

/// One line to pick, lit when it is the one `picked`.
fn choice(label: &str, picked: bool, pick: FilterMsg) -> Element<'_, Message> {
    focusable_button(
        text(label).size(look::size::SMALL),
        Message::RoomFilter(pick),
    )
    .width(Fill)
    .padding([5, 10])
    .style(if picked {
        look::selected_row
    } else {
        look::plain_row
    })
    .boxed()
}

fn menu<'a>(nav: &NavVm, marking: &MarkAllReadVm) -> Element<'a, Message> {
    let filters = RoomFilter::ALL.into_iter().map(|filter| {
        choice(filter.label(), filter == nav.filter, FilterMsg::Pick(filter))
    });
    let orders = RoomSort::ALL
        .into_iter()
        .map(|sort| choice(sort.label(), sort == nav.sort, FilterMsg::Sort(sort)));
    let mut lines = column(filters)
        .push(rule::horizontal(1).boxed())
        // Side by side, as the menu is no taller than the list it opens over.
        .push(row(orders).spacing(2).boxed())
        .push(choice(
            tr(FAVOURITES_EVERYWHERE),
            nav.favourites_everywhere,
            FilterMsg::FavouritesEverywhere(!nav.favourites_everywhere),
        ))
        .spacing(2);
    if marking.busy {
        lines = lines.push(note(tr(MARKING).to_owned(), look::faint));
    } else if nav.unread {
        let mark = focusable_button(
            text(tr(MARK_ALL_READ)).size(look::size::SMALL),
            Message::RoomFilter(FilterMsg::MarkAllRead),
        )
        .width(Fill)
        .padding([5, 10])
        .style(look::plain_row);
        lines = lines.push(rule::horizontal(1).boxed()).push(mark.boxed());
    }
    if let Some(failure) = &marking.failure {
        lines = lines.push(note(failure.to_string(), look::alarm));
    }
    let spaces = focusable_button(
        text(if nav.rail_hidden { tr(SHOW_SPACES) } else { tr(HIDE_SPACES) }).size(look::size::SMALL),
        Message::RoomFilter(FilterMsg::HideSpaces(!nav.rail_hidden)),
    )
    .width(Fill)
    .padding([5, 10])
    .style(look::plain_row);
    lines = lines.push(rule::horizontal(1).boxed()).push(spaces.boxed());
    container(scrollable(lines).spacing(look::space::BESIDE_BAR))
        .width(180)
        .padding(4)
        .style(look::raised)
        .boxed()
}

fn note<'a>(words: String, colour: fn(&iced::Theme) -> iced::Color) -> Element<'a, Message> {
    container(text(words).size(look::size::SMALL).style(look::in_colour(colour)))
        .padding([5, 10])
        .boxed()
}
