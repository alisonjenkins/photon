//! The previews of links in the open room, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::link_previews::LinkPreviewsApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::timeline::TimelineApi;
use photon_client::ItemBody;
use photon_client::LinkedPage;
use photon_client::RoomSummary;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::room_summary;
use support::signed_in_core;

const PLAIN: &str = "!plain:example.org";
const SECRET: &str = "!secret:example.org";

fn page(title: &str) -> LinkedPage {
    LinkedPage {
        title: title.to_owned(),
        site: Some("Example".to_owned()),
        description: None,
        picture: Some("mxc://example.org/poster".to_owned()),
    }
}

/// Six messages that each link to a page of their own.
fn linking() -> Vec<TimelineItem> {
    (0..6)
        .map(|at| message_from_other(&format!("m{at}"), &format!("see https://example.org/{at} now")))
        .collect()
}

fn signed_in() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let secret = RoomSummary {
        encrypted: true,
        ..room_summary(SECRET)
    };
    let client = fake_client()
        .with_room(room_summary(PLAIN), linking())
        .with_room(secret, linking());
    for at in 0..5 {
        client.set_page(&format!("https://example.org/{at}"), page(&format!("Page {at}")));
    }
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, session, client)
}

/// Open `room` and show it.
fn show_room(core: &FakeCore, room: &str) {
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");
    core.show_room(Some(room));
    core.pump();
}

fn switch(core: &FakeCore, row: &str, on: bool) {
    core.edit_setting("privacy", row, Edit::Toggle(on))
        .expect("the page takes it");
}

/// Look links up until none is left, and count the rounds.
fn load(core: &FakeCore, session: &Session<SignedIn>) -> usize {
    let mut rounds = 0_usize;
    while let Some(next) = core.load_link_previews(session) {
        assert!(core.load_link_previews(session).is_none(), "two at a time");
        block_on(next);
        rounds = rounds.saturating_add(1);
        assert!(rounds < 10, "it never ends");
    }
    rounds
}

/// The titles shown under the open room's messages.
fn titles(core: &FakeCore) -> Vec<String> {
    let (timeline, previews) = (core.timeline().snapshot(), core.link_previews().snapshot());
    timeline
        .rows
        .iter()
        .filter_map(|row| previews.of(timeline.room.as_ref(), row))
        .map(|(_, preview)| preview.title.to_string())
        .collect()
}

#[test]
fn every_link_is_looked_up_once_a_few_at_a_time() {
    let (core, session, _client) = signed_in();
    show_room(&core, PLAIN);
    drop(core.port().take_requests());
    assert_eq!(load(&core, &session), 2, "six links, four at a time");
    // The sixth page has nothing to show.
    assert_eq!(titles(&core), ["Page 0", "Page 1", "Page 2", "Page 3", "Page 4"]);
    let asked = core.port().take_requests();
    assert_eq!(asked.iter().filter(|request| **request == "link_preview").count(), 6);
    assert_eq!(load(&core, &session), 0);
}

#[test]
fn a_link_that_cannot_be_looked_up_gets_no_card_and_is_not_asked_again() {
    let (core, session, client) = signed_in();
    show_room(&core, PLAIN);
    client.set_page("https://example.org/5", page("Page 5"));
    client.fail_next(Operation::LinkPreview, "no previews here");
    load(&core, &session);
    assert_eq!(titles(&core).len(), 5, "one of six could not be looked up");
    assert_eq!(load(&core, &session), 0);
}

#[test]
fn an_encrypted_room_tells_the_homeserver_nothing_until_that_is_turned_on() {
    let (core, session, _client) = signed_in();
    show_room(&core, SECRET);
    drop(core.port().take_requests());
    assert_eq!(load(&core, &session), 0);
    assert!(!core.port().take_requests().contains(&"link_preview"));
    switch(&core, "link_previews_encrypted", true);
    load(&core, &session);
    assert_eq!(titles(&core).len(), 5);
}

#[test]
fn turning_previews_off_takes_the_cards_away() {
    let (core, session, _client) = signed_in();
    show_room(&core, PLAIN);
    load(&core, &session);
    switch(&core, "link_previews", false);
    assert_eq!(load(&core, &session), 0);
    assert!(titles(&core).is_empty());
}

#[test]
fn another_room_starts_with_none_and_drops_a_late_answer() {
    let (core, session, _client) = signed_in();
    show_room(&core, PLAIN);
    let late = core.load_link_previews(&session).expect("links to look up");
    show_room(&core, SECRET);
    assert!(titles(&core).is_empty());
    assert_eq!(load(&core, &session), 0);
    block_on(late);
    assert!(core.link_previews().snapshot().cards.is_empty());
    assert_ne!(core.link_previews().snapshot().room, Some(RoomId::new(PLAIN)));
}

/// The page shown under a message whose plain body links to `0`, and its formatting is `html`.
fn opens(html: &str) -> Option<(String, String)> {
    let mut item = message_from_other("m0", "see https://example.org/0");
    if let ItemBody::Event(event) = &mut item.body {
        event.formatted = Some(html.to_owned());
    }
    let client = fake_client().with_room(room_summary(PLAIN), vec![item]);
    for at in 0..2 {
        client.set_page(&format!("https://example.org/{at}"), page(&format!("Page {at}")));
    }
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    show_room(&core, PLAIN);
    load(&core, &session);
    let (timeline, previews) = (core.timeline().snapshot(), core.link_previews().snapshot());
    let row = timeline.rows.last().expect("a message");
    previews
        .of(timeline.room.as_ref(), row)
        .map(|(href, preview)| (href.to_string(), preview.opens.to_string()))
}

#[test]
fn a_formatted_message_gets_the_card_of_a_link_it_shows() {
    let shown = Some(("https://example.org/1".to_owned(), "example.org".to_owned()));
    assert_eq!(opens("see <a href=\"https://example.org/1\">this</a>"), shown);
    assert_eq!(opens("nothing to <b>see</b>"), None, "only its plain body links");
}

#[test]
fn a_link_that_names_another_site_or_is_hidden_gets_no_card() {
    let link = "<a href=\"https://example.org/1\">bank.com</a>";
    assert_eq!(opens(link), None, "the card would open it unasked");
    let hidden = "<span data-mx-spoiler><a href=\"https://example.org/1\">this</a></span>";
    assert_eq!(opens(hidden), None, "the card would show what is hidden");
}

#[test]
fn signing_out_forgets_them() {
    let (core, session, _client) = signed_in();
    show_room(&core, PLAIN);
    load(&core, &session);
    drop(core.sign_out(session));
    assert!(core.link_previews().snapshot().cards.is_empty());
}
