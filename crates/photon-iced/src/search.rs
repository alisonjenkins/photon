//! The message search (spec 015 US11): a page of the side panel with a field, the filters it
//! takes, and the messages that match. Choosing one goes to it in the timeline.
//!
//! The core searches ([`photon_api::search::SearchApi`]) and says what could be typed next;
//! what is kept here is the text in the field.

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::font;
use iced::widget::Column;
use iced::widget::column;
use iced::widget::rich_text;
use iced::widget::row;
use iced::widget::span;
use iced::widget::text;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::search::HitRow;
use photon_api::search::MENTIONS_ME;
use photon_api::search::REACTIONS_TO_ME;
use photon_api::search::REPLIES_TO_ME;
use photon_api::search::SearchScope;
use photon_api::search::SearchVm;
use photon_api::search::Suggestion;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::side;
use crate::trust;

/// The search field.
pub const FIELD_ID: &str = "search.text";
/// The button that searches the open room only.
pub const THIS_ROOM: &str = "This room";
/// The button that searches every room.
pub const ALL_ROOMS: &str = "All rooms";
/// The button that gets older results.
pub const MORE: &str = "Search older messages";
/// The button that closes the page.
pub const CLOSE: &str = "Close search";
/// The button at the top of the room list that lists what mentions the user.
pub const MENTIONS: &str = "Mentions";
/// The button over the user's mentions that lists them.
pub const TO_ME: &str = "Mentions";
/// The button beside it that lists the reactions to the user's messages.
pub const REACTIONS: &str = "Reactions";
/// The button beside those that lists the answers to the user's messages.
pub const REPLIES: &str = "Replies";

/// Something on the search page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchMsg {
    /// A message that matched was chosen.
    Chosen(RoomId, EventId),
    Close,
    /// A search ended; the core has published what it found.
    Found,
    /// List what mentions the user, in every room.
    Mentions,
    /// Get the results after the last one shown.
    More,
    /// Open the search, or put the cursor in its field when it is open.
    Open,
    Scope(SearchScope),
    /// Enter was pressed in the field.
    Submit,
    /// What could be typed next was chosen: the field's new text.
    Suggested(String),
    /// Text typed in the field.
    Typed(String),
}

/// The open search as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct SearchArea {
    typed: String,
    search: Option<SearchVm>,
}

impl SearchArea {
    /// Take the core's search.
    pub fn show(&mut self, search: Option<&SearchVm>) {
        if search.is_none() {
            self.typed.clear();
        }
        self.search = search.cloned();
    }

    /// Take the field's new text.
    pub fn edit(&mut self, typed: String) {
        self.typed = typed;
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.search.is_some()
    }

    /// The open search, or nothing when it is closed.
    #[must_use]
    pub fn view(&self) -> Option<Element<'_, Message>> {
        let search = self.search.as_ref()?;
        let field = text_input(tr!("Search, or from: in: has:"), &self.typed)
            .id(FIELD_ID)
            .on_input(|typed| send(SearchMsg::Typed(typed)))
            .on_submit(send(SearchMsg::Submit))
            .style(look::field);
        let mut head = column![field].spacing(6);
        if let Some(kinds) = about_me(&search.text) {
            head = head.push(kinds);
        }
        if let Some(room) = &search.room_name {
            head = head.push(scopes(search.scope, room));
        }

        let mut lines = Column::<Element<'_, Message>>::new().spacing(6);
        if !search.suggestions.is_empty() {
            let rows = search.suggestions.iter().map(suggestion);
            lines = lines.push(iced::widget::column(rows).spacing(2).boxed());
        }
        if let Some(problem) = &search.problem {
            lines = lines.push(text(problem.as_ref()).size(look::size::SMALL).boxed());
        }
        if let Some(status) = search.status() {
            lines = lines.push(quiet(status));
        }
        lines = lines.extend(search.hits.iter().map(|hit| hit_view(hit, search)));
        if search.more && !search.searching {
            let more = focusable_button(
                text(tr(MORE)).size(look::size::SMALL),
                send(SearchMsg::More),
            );
            lines = lines.push(more.style(look::ghost).boxed());
        }
        Some(side::page_under(
            tr!("Search").to_owned(),
            tr(CLOSE),
            send(SearchMsg::Close),
            Some(head.boxed()),
            lines.boxed(),
        ))
    }
}

const fn send(message: SearchMsg) -> Message {
    Message::Search(message)
}

fn quiet(line: &str) -> Element<'_, Message> {
    text(line)
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .boxed()
}

/// The buttons that go between what is about the user, while one of those is what is searched
/// for.
fn about_me<'a>(searched: &str) -> Option<Element<'a, Message>> {
    let button = |label: &'static str, words: &'static str| {
        focusable_button(
            text(label).size(look::size::SMALL),
            send(SearchMsg::Suggested(words.to_owned())),
        )
        .padding([3, 8])
        .style(look::row(searched.trim() == words.trim()))
        .boxed()
    };
    let kinds = [
        (tr(TO_ME), MENTIONS_ME),
        (tr(REPLIES), REPLIES_TO_ME),
        (tr(REACTIONS), REACTIONS_TO_ME),
    ];
    let shown = kinds
        .iter()
        .any(|(_, words)| searched.trim() == words.trim());
    shown.then(|| {
        row(kinds.map(|(label, words)| button(label, words)))
            .spacing(4)
            .wrap()
            .vertical_spacing(4)
            .boxed()
    })
}

/// The buttons that choose where to search.
fn scopes<'a>(chosen: SearchScope, room: &str) -> Element<'a, Message> {
    let button = |label: String, scope: SearchScope| {
        focusable_button(
            text(label).size(look::size::SMALL),
            send(SearchMsg::Scope(scope)),
        )
        .padding([3, 8])
        .style(look::row(scope == chosen))
        .boxed()
    };
    column![
        row![
            button(tr(THIS_ROOM).to_owned(), SearchScope::Room),
            button(tr(ALL_ROOMS).to_owned(), SearchScope::Everywhere),
        ]
        .spacing(4),
        text(match chosen {
            SearchScope::Room => tr!("In {room}", room = room),
            SearchScope::Everywhere => tr!("In every room you are in").to_owned(),
        })
        .size(look::size::SMALL)
        .style(look::quiet_text),
    ]
    .spacing(4)
    .boxed()
}

fn suggestion(offered: &Suggestion) -> Element<'_, Message> {
    let line = row![
        text(offered.label.as_ref()).size(look::size::BODY),
        text(offered.hint.as_ref())
            .size(look::size::SMALL)
            .style(look::quiet_text),
    ]
    .spacing(8)
    .align_y(iced::Center);
    focusable_button(line, send(SearchMsg::Suggested(offered.text.to_string())))
        .width(Fill)
        .padding([3, 8])
        .style(look::plain_row)
        .boxed()
}

/// One message that matched: who said it, where and when, and the words around the match.
fn hit_view<'a>(hit: &'a HitRow, search: &SearchVm) -> Element<'a, Message> {
    // The room is named unless every result is in the one being searched.
    let elsewhere = search.scope == SearchScope::Everywhere || Some(&hit.room) != search.room.as_ref();
    let room = &hit.room_name;
    let place = match (elsewhere, hit.in_thread) {
        (true, true) => tr!("in {room}, in a thread", room = room),
        (true, false) => tr!("in {room}", room = room),
        (false, true) => tr!("in a thread").to_owned(),
        (false, false) => String::new(),
    };
    let bold = iced::Font {
        weight: font::Weight::Bold,
        ..iced::Font::DEFAULT
    };
    let words = hit.text.iter().map(|piece| {
        let words = span(piece.text.to_string());
        if piece.matched {
            words.font(bold).background(look::SHADE_STRONG)
        } else {
            words
        }
    });
    let words: Vec<iced::widget::text::Span<'a, ()>> = words.collect();
    let mut lines = column![
        text(hit.who()).size(look::size::BODY),
        text(hit.sent.as_ref())
            .size(look::size::SMALL)
            .style(look::quiet_text),
    ];
    if !place.is_empty() {
        lines = lines.push(
            text(place)
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed(),
        );
    }
    if let Some(issue) = hit.trust {
        lines = lines.push(trust::mark(issue));
    }
    lines = lines.push(rich_text(words)
            .size(look::size::BODY)
            .style(look::accent_text).boxed());
    focusable_button(
        lines.spacing(2),
        send(SearchMsg::Chosen(hit.room.clone(), hit.event.clone())),
    )
    .width(Fill)
    .padding([6, 8])
    .style(look::plain_row)
    .boxed()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use iced_test::simulator;
    use photon_api::search::HitText;
    use photon_api::timeline::TrustIssue;

    use super::*;

    fn hit(room: &str, in_thread: bool) -> HitRow {
        HitRow {
            room: RoomId::new(room),
            event: EventId::new("$1"),
            room_name: Arc::from("Food"),
            sender: Arc::from("Dan"),
            sent: Arc::from("Sunday 15 March 2026 12:00"),
            reaction: None,
            in_thread,
            trust: None,
            text: Arc::from([
                HitText {
                    text: Arc::from("a big "),
                    matched: false,
                },
                HitText {
                    text: Arc::from("lunch"),
                    matched: true,
                },
            ]),
        }
    }

    fn area(search: &SearchVm) -> SearchArea {
        let mut area = SearchArea::default();
        area.show(Some(search));
        area
    }

    fn vm(hits: Vec<HitRow>) -> SearchVm {
        SearchVm {
            room: Some(RoomId::new("!here")),
            room_name: Some(Arc::from("General")),
            text: Arc::from("lunch"),
            hits: hits.into(),
            ..SearchVm::default()
        }
    }

    fn shows(area: &SearchArea, words: &str) -> bool {
        area.view()
            .is_some_and(|page| simulator(page).find(words).is_ok())
    }

    fn click(area: &SearchArea, words: &str) -> Vec<Message> {
        let Some(page) = area.view() else {
            return Vec::new();
        };
        let mut ui = simulator(page);
        let _ = ui.click(words);
        ui.into_messages().collect()
    }

    #[test]
    fn a_result_says_who_when_and_where_and_a_click_goes_there() {
        let area = area(&vm(vec![hit("!food", true)]));
        for words in ["Dan", "Sunday 15 March 2026 12:00", "in Food, in a thread"] {
            assert!(shows(&area, words), "{words:?} is not shown");
        }
        assert_eq!(
            click(&area, "Dan"),
            [send(SearchMsg::Chosen(
                RoomId::new("!food"),
                EventId::new("$1")
            ))]
        );
    }

    #[test]
    fn a_result_that_was_not_encrypted_says_so() {
        let words = trust::words(TrustIssue::NotEncrypted);
        let mut found = hit("!food", false);
        assert!(!shows(&area(&vm(vec![found.clone()])), &words));
        found.trust = Some(TrustIssue::NotEncrypted);
        assert!(shows(&area(&vm(vec![found])), &words));
    }

    #[test]
    fn the_room_searched_is_not_named_on_each_result() {
        let area = area(&vm(vec![hit("!here", false)]));
        assert!(shows(&area, "In General"));
        assert!(!shows(&area, "in Food"));
    }

    #[test]
    fn a_suggestion_becomes_the_text() {
        let area = area(&SearchVm {
            suggestions: Arc::from([Suggestion {
                label: Arc::from("from:"),
                hint: Arc::from("a person"),
                text: Arc::from("lunch from:"),
            }]),
            ..vm(Vec::new())
        });
        assert!(shows(&area, "a person"));
        assert_eq!(
            click(&area, "from:"),
            [send(SearchMsg::Suggested("lunch from:".to_owned()))]
        );
    }

    #[test]
    fn mentions_replies_and_reactions_are_a_click_apart() {
        let mentions = SearchVm {
            text: Arc::from(MENTIONS_ME),
            ..vm(Vec::new())
        };
        assert_eq!(
            click(&area(&mentions), REACTIONS),
            [send(SearchMsg::Suggested(REACTIONS_TO_ME.to_owned()))]
        );
        assert_eq!(
            click(&area(&mentions), REPLIES),
            [send(SearchMsg::Suggested(REPLIES_TO_ME.to_owned()))]
        );
        let reactions = SearchVm {
            text: Arc::from(REACTIONS_TO_ME),
            ..vm(Vec::new())
        };
        assert_eq!(
            click(&area(&reactions), TO_ME),
            [send(SearchMsg::Suggested(MENTIONS_ME.to_owned()))]
        );
        assert!(!shows(&area(&vm(Vec::new())), REACTIONS));
    }

    #[test]
    fn the_scope_can_be_changed_while_a_room_is_open() {
        let mut open = vm(Vec::new());
        assert_eq!(
            click(&area(&open), ALL_ROOMS),
            [send(SearchMsg::Scope(SearchScope::Everywhere))]
        );
        open.room_name = None;
        assert!(!shows(&area(&open), ALL_ROOMS));
    }

    #[test]
    fn older_results_are_offered_while_there_may_be_some() {
        let more = SearchVm {
            more: true,
            ..vm(vec![hit("!here", false)])
        };
        assert_eq!(click(&area(&more), MORE), [send(SearchMsg::More)]);
        let searching = SearchVm {
            searching: true,
            ..more
        };
        assert!(!shows(&area(&searching), MORE));
    }

    #[test]
    fn nothing_found_and_problems_are_said() {
        assert!(shows(&area(&vm(Vec::new())), "Nothing found."));
        let problem = SearchVm {
            problem: Some(Arc::from("Nobody here is called “zed”.")),
            ..vm(Vec::new())
        };
        assert!(shows(&area(&problem), "Nobody here is called “zed”."));
        assert!(
            !shows(&area(&problem), "Nothing found."),
            "a search that never ran did not find nothing"
        );
    }

    #[test]
    fn closing_empties_the_field() {
        let mut area = area(&vm(Vec::new()));
        area.edit("lunch".to_owned());
        area.show(None);
        assert!(!area.is_open() && area.typed.is_empty());
    }
}
