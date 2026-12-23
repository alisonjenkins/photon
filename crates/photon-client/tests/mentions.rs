//! The content of a message that mentions people: the name in the body, a `matrix.to` link in
//! the formatted body, and the user ids in `m.mentions`.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

use photon_client::{Mention, MentionTarget, mention_content};
use serde_json::{Value, json};

fn content(body: &str, mentions: &[Mention]) -> Value {
    serde_json::to_value(mention_content(body, mentions)).unwrap()
}

fn mention(user_id: &str, body: &str, name: &str) -> Mention {
    let start = body.find(name).unwrap();
    Mention {
        target: MentionTarget::User(user_id.to_owned()),
        start,
        end: start + name.len(),
    }
}

#[test]
fn a_message_without_mentions_is_plain_text_with_empty_mentions() {
    let sent = content("hello there", &[]);
    assert_eq!(sent["msgtype"], "m.text");
    assert_eq!(sent["body"], "hello there");
    assert!(sent.get("formatted_body").is_none(), "{sent}");
    assert_eq!(sent["m.mentions"], json!({}));
}

#[test]
fn a_mention_links_the_name_and_lists_the_user() {
    let body = "hi Alice Smith, look";
    let sent = content(body, &[mention("@alice:example.org", body, "Alice Smith")]);
    assert_eq!(sent["body"], body);
    assert_eq!(sent["format"], "org.matrix.custom.html");
    let html = sent["formatted_body"].as_str().unwrap();
    assert!(
        html.starts_with("hi <a href=\"https://matrix.to/#/")
            && html.contains("example.org\">Alice Smith</a>, look"),
        "{html}"
    );
    assert_eq!(
        sent["m.mentions"],
        json!({ "user_ids": ["@alice:example.org"] })
    );
}

#[test]
fn the_rest_of_the_text_is_escaped_with_line_breaks() {
    let body = "<b>&\"x'\nBob";
    let sent = content(body, &[mention("@bob:example.org", body, "Bob")]);
    let html = sent["formatted_body"].as_str().unwrap();
    assert!(
        html.starts_with("&lt;b&gt;&amp;&quot;x&#39;<br><a href="),
        "{html}"
    );
}

#[test]
fn several_mentions_keep_body_order_and_each_user_once() {
    let body = "Bob and Alice and Bob";
    let alice = mention("@alice:example.org", body, "Alice");
    let first_bob = mention("@bob:example.org", body, "Bob");
    let last_bob = Mention {
        target: MentionTarget::User("@bob:example.org".to_owned()),
        start: body.rfind("Bob").unwrap(),
        end: body.len(),
    };
    let sent = content(body, &[alice, last_bob, first_bob]);
    let html = sent["formatted_body"].as_str().unwrap();
    assert_eq!(html.matches("<a href=").count(), 3, "{html}");
    assert!(html.ends_with(">Bob</a>"), "{html}");
    let mut ids: Vec<&str> = sent["m.mentions"]["user_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["@alice:example.org", "@bob:example.org"]);
}

#[test]
fn bad_mentions_stay_plain_text() {
    let body = "hi Alice";
    let not_a_user = Mention {
        target: MentionTarget::User("alice".to_owned()),
        start: 3,
        end: 8,
    };
    let past_the_end = Mention {
        target: MentionTarget::User("@alice:example.org".to_owned()),
        start: 3,
        end: 99,
    };
    let empty = Mention {
        target: MentionTarget::User("@alice:example.org".to_owned()),
        start: 3,
        end: 3,
    };
    let sent = content(body, &[not_a_user, past_the_end, empty]);
    assert!(sent.get("formatted_body").is_none(), "{sent}");
    assert_eq!(sent["m.mentions"], json!({}));
}

#[test]
fn overlapping_mentions_keep_the_first() {
    let body = "hi Alice Smith";
    let whole = mention("@alice:example.org", body, "Alice Smith");
    let inner = mention("@smith:example.org", body, "Smith");
    let sent = content(body, &[inner, whole]);
    assert_eq!(
        sent["m.mentions"],
        json!({ "user_ids": ["@alice:example.org"] })
    );
}

#[test]
fn a_range_inside_a_character_stays_plain_text() {
    let body = "hé";
    let split = Mention {
        target: MentionTarget::User("@e:example.org".to_owned()),
        start: 1,
        end: 2,
    };
    let sent = content(body, &[split]);
    assert!(sent.get("formatted_body").is_none(), "{sent}");
}

fn room_at(body: &str) -> Mention {
    let start = body.find("@room").unwrap();
    Mention {
        target: MentionTarget::Room,
        start,
        end: start + "@room".len(),
    }
}

#[test]
fn a_room_mention_notifies_the_room_and_links_nothing() {
    let body = "hey @room, lunch";
    let sent = content(body, &[room_at(body)]);
    assert_eq!(sent["body"], body);
    assert!(sent.get("formatted_body").is_none(), "{sent}");
    assert_eq!(sent["m.mentions"], json!({ "room": true }));
}

#[test]
fn a_room_mention_beside_a_person_keeps_its_text_unlinked() {
    let body = "@room and Bob";
    let sent = content(
        body,
        &[room_at(body), mention("@bob:example.org", body, "Bob")],
    );
    let html = sent["formatted_body"].as_str().unwrap();
    assert!(html.starts_with("@room and <a href="), "{html}");
    assert_eq!(
        sent["m.mentions"],
        json!({ "user_ids": ["@bob:example.org"], "room": true })
    );
}

#[test]
fn markdown_is_sent_formatted_with_the_plain_body_as_typed() {
    let sent = content("**bold** and `code`", &[]);
    assert_eq!(sent["body"], "**bold** and `code`");
    assert_eq!(sent["format"], "org.matrix.custom.html");
    assert_eq!(
        sent["formatted_body"],
        "<strong>bold</strong> and <code>code</code>"
    );
}

#[test]
fn a_mention_in_markdown_is_a_link_whatever_its_name() {
    let body = "**hi al_ex_<b>**";
    let sent = content(body, &[mention("@alex:example.org", body, "al_ex_<b>")]);
    let html = sent["formatted_body"].as_str().unwrap();
    assert!(
        html.starts_with("<strong>hi <a href=\"https://matrix.to/#/")
            && html.ends_with("\">al_ex_&lt;b&gt;</a></strong>"),
        "{html}"
    );
    assert_eq!(
        sent["m.mentions"],
        json!({ "user_ids": ["@alex:example.org"] })
    );
}

/// `body` as sent with its first `#General` linked to `href`.
fn linking(body: &str, href: &str) -> Value {
    let start = body.find("#General").unwrap();
    let link = Mention {
        target: MentionTarget::RoomLink(href.to_owned()),
        start,
        end: start + "#General".len(),
    };
    content(body, &[link])
}

#[test]
fn a_room_link_links_the_name_and_notifies_nobody() {
    let sent = linking(
        "**see** #General",
        "https://matrix.to/#/!a:b.org?via=b.org&via=c.org",
    );
    assert_eq!(sent["body"], "**see** #General");
    let html = sent["formatted_body"].as_str().unwrap();
    assert!(
        html.starts_with("<strong>see</strong> <a href=\"https://matrix.to/#/!a:b.org?via=b.org&amp;via=c.org\">")
            && html.ends_with(">#General</a>"),
        "{html}"
    );
    assert_eq!(sent["m.mentions"], json!({}));
    let alone = linking("#General", "https://matrix.to/#/%23general:b.org");
    assert_eq!(alone["format"], "org.matrix.custom.html", "{alone}");
}

#[test]
fn a_room_link_that_leads_elsewhere_stays_plain_text() {
    for href in [
        "https://example.org/",
        "https://matrix.to/#/@bob:b.org",
        "javascript:alert(1)",
        "",
    ] {
        let sent = linking("#General", href);
        assert!(sent.get("formatted_body").is_none(), "{sent}");
    }
}
