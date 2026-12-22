//! A formatted message in the iced window: its blocks, its links, a code block's Copy and its
//! spoilers.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use iced::Event;
use iced::advanced::widget::Operation as _;
use iced::advanced::widget::operation;
use iced::futures::StreamExt;
use iced::mouse;
use iced_test::core::clipboard::Content;
use iced_test::runtime::Action;
use iced_test::runtime::clipboard;
use iced_test::runtime::task;
use iced_test::simulator;
use photon_client::ItemBody;
use photon_core::FakeCore;
use photon_iced::formatted::COPY_CODE;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::SHOW_SPOILER;
use photon_iced::timeline::TimelineMsg;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// A signed-in shell with General open, showing `html` from Bob, and the links it opened.
fn opened(html: &str) -> (Shell<FakeCore>, Arc<Mutex<Vec<String>>>) {
    let mut item = message_from_bob("m1", "the plain body");
    if let ItemBody::Event(event) = &mut item.body {
        event.formatted = Some(html.to_owned());
    }
    let opened = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&opened);
    let mut shell = support::shell(client().with_room(room(GENERAL, "General"), vec![item]))
        .with_link_opener(Arc::new(move |href: &str| {
            record
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(href.to_owned());
            Ok(())
        }));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    (shell, opened)
}

/// Every message a press on `label` sends. The pointer moves there first: words that can be
/// pressed only learn from that what is under it.
fn pressed(shell: &Shell<FakeCore>, label: &str) -> Vec<Message> {
    let mut ui = simulator(shell.view());
    let position = ui.find(label).expect("something to press").bounds().center();
    ui.point_at(position);
    let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
    ui.click(label).expect("something to press");
    ui.into_messages().collect()
}

/// Press `label`, and do what that asks.
fn press(shell: &mut Shell<FakeCore>, label: &str) {
    for message in pressed(shell, label) {
        send(shell, message);
    }
}

#[test]
fn each_block_is_drawn_without_its_markup() {
    let (shell, _) = opened(
        "<h1>Plan</h1><p>do <strong>this</strong> first</p>\
         <blockquote>she said</blockquote><ol start=\"3\"><li>third</li><li>fourth</li></ol>\
         <pre><code class=\"language-rust\">let a = 1;</code></pre>",
    );
    for text in [
        "Plan",
        "do this first",
        "she said",
        "3.",
        "third",
        "4.",
        "fourth",
        "rust",
        "let a = 1;",
    ] {
        assert!(shows(&shell, text), "{text:?} is not shown");
    }
    assert!(!shows(&shell, "the plain body"), "the plain body shows too");
}

#[test]
fn html_that_cannot_be_drawn_never_shows() {
    let (shell, _) = opened("<p>hi <em>you</em></p><script>steal()</script>");
    assert!(shows(&shell, "hi you"));
    assert!(!shows(&shell, "steal()"));
}

#[test]
fn a_link_opens_its_address() {
    let (mut shell, opened) = opened("<a href=\"https://a.org/x\">the site</a>");
    press(&mut shell, "the site");
    assert_eq!(
        *opened.lock().unwrap_or_else(PoisonError::into_inner),
        ["https://a.org/x"]
    );
}

#[test]
fn copy_puts_the_whole_code_on_the_clipboard() {
    let (mut shell, _) = opened("<pre><code>one\n  two\n</code></pre>");
    let mut writes = Vec::new();
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    for message in pressed(&shell, COPY_CODE) {
        let Some(mut stream) = task::into_stream(shell.update(message)) else {
            continue;
        };
        runtime.block_on(async {
            while let Some(action) = stream.next().await {
                if let Action::Clipboard(clipboard::Action::Write { content, channel }) = action {
                    let _ = channel.send(Ok(()));
                    if let Content::Text(text) = content {
                        writes.push(text);
                    }
                }
            }
        });
    }
    assert_eq!(writes, ["one\n  two"]);
}

#[test]
fn a_spoiler_stays_hidden_until_it_is_pressed() {
    let (mut shell, _) = opened("<span data-mx-spoiler=\"the end\">he did <b>it</b></span>");
    assert!(shows(&shell, "Spoiler: the end"));
    assert!(!shows(&shell, "he did it"));

    press(&mut shell, "Spoiler: the end");

    assert!(shows(&shell, "he did it"));
    assert!(!shows(&shell, "Spoiler: the end"));
}

#[test]
fn opening_one_spoiler_leaves_the_next_closed() {
    let (mut shell, _) = opened(
        "<p><span data-mx-spoiler=\"a\">first</span></p>\
         <p><span data-mx-spoiler=\"b\">second</span></p>",
    );
    press(&mut shell, "Spoiler: a");
    assert!(shows(&shell, "first"));
    assert!(shows(&shell, "Spoiler: b"));
}

#[test]
fn a_hidden_spoiler_cannot_be_copied_out() {
    let (shell, _) = opened("<p>see <span data-mx-spoiler>secret</span></p>");
    let mut ui = simulator(shell.view());
    let mut all = operation::text::select_all();
    ui.operate(&mut operation::black_box(&mut all));
    let mut copy = operation::text::copy();
    ui.operate(&mut operation::black_box(&mut copy));
    let text = match copy.finish() {
        operation::Outcome::Some(text) => text,
        _ => String::new(),
    };
    assert!(!text.contains("secret"));
}

#[test]
fn a_spoiler_opens_from_the_message_s_menu_too() {
    let (mut shell, _) = opened("<span data-mx-spoiler>it was him</span>");
    let row: Arc<str> = Arc::from("m1");
    for open in [
        TimelineMsg::ToggleActions(Arc::clone(&row)),
        TimelineMsg::ToggleMenu(row),
    ] {
        send(&mut shell, Message::Timeline(open));
    }

    click(&mut shell, SHOW_SPOILER);

    assert!(shows(&shell, "it was him"));
    assert!(!shows(&shell, SHOW_SPOILER), "nothing is left to open");
}
