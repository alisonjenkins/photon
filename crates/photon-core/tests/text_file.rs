//! Reading a text file in the chat, over the fake client.
#![cfg(feature = "fake")]

mod support;

use photon_api::media::MediaKey;
use photon_api::session::SessionApi;
use photon_api::text_file::TextFileApi;
use photon_api::text_file::TextFileState;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::signed_in_core;

const A: &str = "mxc://example.org/a";
const B: &str = "mxc://example.org/b";

fn card(core: &FakeCore) -> Option<(String, TextFileState)> {
    let card = core.text_file().snapshot().as_ref().clone()?;
    Some((card.name.to_string(), card.state))
}

fn holds(name: &str, text: &str) -> Option<(String, TextFileState)> {
    let state = TextFileState::Ready {
        text: text.into(),
        more: false,
    };
    Some((name.to_owned(), state))
}

#[test]
fn a_late_answer_does_not_open_a_closed_card_or_replace_another() {
    let client = fake_client();
    client.set_media(A, b"one".to_vec());
    client.set_media(B, b"two".to_vec());
    let (core, _session) = signed_in_core(&client);

    let a = core.open_text_file(&MediaKey::new(A), "a.txt");
    assert_eq!(card(&core), Some(("a.txt".to_owned(), TextFileState::Loading)));
    core.close_text_file();
    block_on(a);
    assert_eq!(card(&core), None);

    let a = core.open_text_file(&MediaKey::new(A), "a.txt");
    let b = core.open_text_file(&MediaKey::new(B), "b.txt");
    block_on(a);
    assert_eq!(card(&core), Some(("b.txt".to_owned(), TextFileState::Loading)));
    block_on(b);
    assert_eq!(card(&core), holds("b.txt", "two"));
}

#[test]
fn signing_out_closes_the_card() {
    let client = fake_client();
    client.set_media(A, b"one".to_vec());
    let (core, session) = signed_in_core(&client);
    block_on(core.open_text_file(&MediaKey::new(A), "a.txt"));
    assert_eq!(card(&core), holds("a.txt", "one"));
    drop(block_on(core.sign_out(session)));
    assert_eq!(card(&core), None);
}
