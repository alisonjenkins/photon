//! A preview of the iced GUI on made-up data, for screenshots of the look (spec 017, T094).
//!
//! Signs in to the in-memory homeserver, which holds the same rooms, messages and people as
//! Bevy's `preview_chat`, and opens General. `PREVIEW_MANY_ROOMS=1` adds more rooms than the
//! list can show; `PREVIEW_ROOM` names another room to open (`!releases:example.org` has
//! pictures and files).
//! `PREVIEW_FORMATTED=1` ends General with a message that has formatting of every kind.
//! `PREVIEW_OWN_CARD=1` opens one's own profile card.
//! `PREVIEW_GROUPS=1` offers groups to put Ada in, and `=type` offers them in the composer.
//! `PREVIEW_TIMEOUT=1` asks how long to time Ada out of General.
//! `PREVIEW_LOCK=1` sets the PIN 2468 and locks the window; `PREVIEW_PIN=1` opens its card.
//! `PREVIEW_RESET=1` opens the card that resets the account's identity.
//! `PREVIEW_ACCOUNTS=1` signs a second account in on this device, with something new, and opens the
//! list of both.
//! `PREVIEW_SESSIONS=1` opens the list of the account's sessions.
//! `PREVIEW_LINK=1` opens the card that signs another device in with a QR code.
//! `PREVIEW_STICKERS=1` opens the stickers of General's pack, and `=emoji` its custom emoji.
//! `PREVIEW_PACKS=1` opens General's pack to change it, and `=list` the list of its packs.
//! `PREVIEW_FORUM=1` makes General a forum, and lets this account change that.
//! `PREVIEW_DELETE=1` asks before old messages of General are deleted.
//! `PREVIEW_OFFLINE=1` loses the homeserver.
//! `PREVIEW_IDENTITY=1` says that Ada, who had been verified, has a new identity.
//! `PREVIEW_NEW_SESSION=1` says that someone signed in to the account on another session.
//! `PREVIEW_ROOM_CODE=1` shows the link of Random as a QR code.
//! `PREVIEW_KEYS=1` turns key backup on, for the encryption panel (Settings, Account, Manage).
//! `PREVIEW_SIGN_IN=1` stays on the sign-in form instead of signing in.
//! `PREVIEW_TRUST=1` ends General with messages whose sender is in doubt.
//! `PREVIEW_UNSENT=1` ends General with a message that could not be sent.
//! `PREVIEW_LINK=1` ends General with a link and what it leads to.
//! `PREVIEW_POLL=1` ends General with a poll of Ada's, this account.
//! `PREVIEW_PLAN=1` ends General with a planned call, and `=card` opens the card that plans one.
//! `PREVIEW_GIF=1` ends General with an animated picture.
//! `PREVIEW_VIDEO=clip.mp4` ends General with that video, or that song.
//! `PREVIEW_LONG=1` ends General with a very long message.
//! `PREVIEW_PINS=1` pins two messages in General.
//! `PREVIEW_LOOK=1` draws in the second look on the appearance page, and so on.
//! `PREVIEW_LANGUAGE=de` is on a computer set to German.
//! `PREVIEW_MESSAGE_SIZE=5` draws messages at the sixth size on the appearance page.
//! `PREVIEW_OWN_MESSAGES=1` makes this account's own messages stand out, and has one of them.
//! `PREVIEW_CALL_LOCK=1` joins a locked call where people wait to be let in, and `=out` waits.
//! `PREVIEW_CAMERA=30` joins a made-up call and shows 720p camera pictures at that rate, to
//! measure what drawing video costs (`top -H`).
//!
//! `cargo run -p photon-iced --features fake --example preview`

use std::sync::Arc;
use std::time::Duration;

use iced::Task;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi as _;
use iced::widget::text_editor;
use photon_api::RoomId;
use photon_api::edit_room::RoomEdit;
use photon_api::keeping::KeepFor;
use photon_api::app_lock::AppLockApi;
use photon_api::app_lock::PinChange;
use photon_api::app_lock::PinEntry;
use photon_api::moderation::ModerationStep;
use photon_api::moderation::TimeoutLength;
use photon_api::ringing::CallKind;
use photon_api::session::Password;
use photon_client::Poll;
use photon_client::PollAnswer;
use photon_api::UserId;
use photon_client::Reactor;
use photon_client::Reader;
use photon_client::fake::FakeClient;
use photon_client::{
    AccountDevice, Decryption, DeviceTrust, EventItem, EventRef, ItemBody, ItemContent, Membership,
    QuotedEvent, Reaction, ReplyQuote, RoomMember, RoomSummary, SendFailure, SendState, Sender,
    TimelineItem, Trust, TrustDoubt, UnreadCounts,
};
use photon_core::call::door::DoorState;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::settings::SettingsService;
use photon_core::settings::sections::language::speak_as_chosen;
use photon_core::{CallShared, Core, FakeCore, FakePort};
use photon_iced::planned_calls::PlannedCallMsg;
use photon_iced::translations::TranslationMsg;
use photon_iced::app_lock::AppLockMsg;
use photon_iced::call_bar::CallBarMsg;
use photon_iced::composer::ComposerMsg;
use photon_iced::emoji_picker::EmojiPickerMsg;
use photon_iced::emoji_picker::Page;
use photon_iced::groups::GroupsMsg;
use photon_iced::identity_reset::IdentityResetMsg;
use photon_iced::accounts::AccountsMsg;
use photon_iced::link_device::LinkMsg;
use photon_iced::pack_editor::PackEditorMsg;
use photon_iced::room_menu::RoomMenuMsg;
use photon_iced::sessions::SessionsMsg;
use photon_iced::moderation::ModerationMsg;
use photon_iced::shell::{Message, Shell};
use photon_iced::sign_in::Field;
use photon_iced::room_access::AccessList;
use photon_iced::room_access::AccessMsg;
use photon_iced::room_info::RoomInfoMsg;
use photon_platform::call_media::TrackKind;
use photon_platform::fake::FakeSecretStore;
use photon_types::I420Frame;

const USER: &str = "@preview:example.org";
const PASSWORD: &str = "preview";

/// A minute apart, from a fixed start, so the preview looks the same every run.
const START_MS: u64 = 1_700_000_000_000;
const MINUTE_MS: u64 = 60_000;

fn room(id: &str, name: &str, unread: u64) -> RoomSummary {
    RoomSummary {
        powers: photon_client::RoomPowers {
            moderate: std::env::var_os("PREVIEW_CALL_LOCK").is_some(),
            ..photon_client::RoomPowers::default()
        },
        marks: photon_client::RoomMarks::default(),
        topic: (name == "General").then(|| "Everything about the lighthouse, and plans for the weekend".to_owned()),
        versions: photon_client::RoomVersions::default(),
        public: false,
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: name.to_owned(),
        encrypted: true,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts {
            messages: 0,
            notifications: unread,
            highlights: 0,
        },
        membership: Membership::Joined,
        kind: photon_client::RoomKind::Room,
    }
}

fn with_kind(summary: RoomSummary, kind: photon_client::RoomKind) -> RoomSummary {
    RoomSummary { kind, ..summary }
}

/// The pictures some preview rooms carry, as `(mxc, base colour)`.
const AVATARS: [(&str, [u8; 3]); 3] = [
    ("mxc://example.org/space-avatar", [120, 90, 255]),
    ("mxc://example.org/design-avatar", [255, 140, 60]),
    ("mxc://example.org/sam-avatar", [40, 190, 150]),
];

fn with_avatar(summary: RoomSummary, mxc: &str) -> RoomSummary {
    RoomSummary {
        avatar: Some(photon_client::Media::plain(mxc)),
        ..summary
    }
}

/// A square picture of soft rings in `colour`, so a picture is easy to tell from an initial.
const VIDEO: &str = "mxc://example.org/clip";
const GIF: &str = "mxc://example.org/ball";
const GIF_SIDE: u32 = 160;

/// A ball that crosses the picture in eight frames.
fn ball_gif() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
    for step in 1..=8_u32 {
        let centre = step.saturating_mul(18);
        let frame = image::RgbaImage::from_fn(GIF_SIDE, GIF_SIDE, |x, y| {
            if x.abs_diff(centre) < 14 && y.abs_diff(80) < 14 {
                image::Rgba([250, 200, 60, 255])
            } else {
                image::Rgba([40, 60, 110, 255])
            }
        });
        let delay = image::Delay::from_numer_denom_ms(150, 1);
        if let Err(error) = encoder.encode_frame(image::Frame::from_parts(frame, 0, 0, delay)) {
            eprintln!("the preview GIF was not made: {error}");
        }
    }
    drop(encoder);
    bytes
}

fn avatar_bytes(colour: [u8; 3]) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(128, 128, |x, y| {
        let (dx, dy) = (x.abs_diff(64), y.abs_diff(64));
        let ring = (dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy)) / 96) % 2;
        let [r, g, b] = colour.map(|c| {
            if ring == 0 {
                c
            } else {
                (c / 2).saturating_add(40)
            }
        });
        image::Rgba([r, g, b, 255])
    });
    let mut bytes = Vec::new();
    if let Err(error) = image.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    ) {
        tracing::warn!(%error, "preview avatar not encoded");
    }
    bytes
}

/// People this account has no chat with yet, for the people search to find.
fn directory() -> Vec<photon_client::FoundUser> {
    [("Grace", Some(AVATARS[2].0)), ("Graham", None), ("Linus", None)]
        .into_iter()
        .map(|(name, avatar)| photon_client::FoundUser {
            user_id: format!("@{}:example.org", name.to_lowercase()),
            display_name: Some(name.to_owned()),
            avatar: avatar.map(ToOwned::to_owned),
        })
        .collect()
}

/// The Releases room's pictures and files, for its Files page.
fn files() -> Vec<TimelineItem> {
    let picture = |index, from, name: &str, avatar: usize| {
        let mut item = message(index, from, "");
        if let (ItemBody::Event(event), Some((key, _))) = (&mut item.body, AVATARS.get(avatar)) {
            event.content = ItemContent::Image {
                body: name.to_owned(),
                media: photon_client::Media::plain(key),
                width: Some(64),
                height: Some(64),
                moves: false,
            };
        }
        item
    };
    let mut notes = message(42, "Ada", "");
    if let ItemBody::Event(event) = &mut notes.body {
        event.content = ItemContent::File {
            name: "Release notes, second draft.pdf".to_owned(),
            size: Some(2_400_000),
            caption: None,
            media: photon_client::Media::plain("mxc://example.org/notes"),
        };
    }
    vec![
        picture(41, "Linus", "icon-dark.png", 0),
        notes,
        picture(43, "Grace", "panels-with-the-new-glass.png", 1),
    ]
}

/// The space the preview opens on: it holds the first three rooms.
const SPACE: &str = "!photon:example.org";

fn message(index: u64, from: &str, body: &str) -> TimelineItem {
    TimelineItem {
        id: index.to_string(),
        body: ItemBody::Event(Box::new(EventItem {
            event_ref: EventRef::Remote {
                event_id: format!("$preview{index}"),
            },
            sender: Sender {
                // Grace has a picture; the others keep their initials.
                avatar: (from == "Grace").then(|| photon_client::Media::plain(AVATARS[2].0)),
                user_id: format!("@{}:example.org", from.to_lowercase()),
                display_name: Some(from.to_owned()),
            },
            timestamp_ms: START_MS.saturating_add(index.saturating_mul(MINUTE_MS)),
            content: ItemContent::Text {
                body: body.to_owned(),
            },
            decryption: Decryption::Plain,
            send_state: Some(SendState::Sent),
            thread_root: None,
            thread_replies: 0,
            in_reply_to: None,
            reactions: Vec::new(),
            edited: false,
            highlighted: false,
            formatted: None,
            readers: Vec::new(),
            mentions: Vec::new(),
        })),
    }
}

/// The message that starts the room's thread, and its replies.
const THREAD_ROOT: u64 = 5;
const THREAD_REPLIES: [(&str, &str); 2] = [
    ("Linus", "I can do three, I'll bring the headset."),
    ("Ada", "Three works. I'll share my screen."),
];

/// A reply in the room, and the message it answers.
const REPLY: u64 = 7;
const REPLIED_TO: u64 = 4;

/// The message that carries reactions, one of them this account's.
const REACTED: u64 = 4;

/// A message shown as edited.
const EDITED: u64 = 6;

fn reactions() -> Vec<Reaction> {
    [
        ("🎉", true, vec!["Grace", "Linus"]),
        ("👍", false, vec!["Ada", "Grace"]),
        ("😂", false, vec!["Linus"]),
        ("❤️", false, vec!["Ada"]),
    ]
    .into_iter()
    .map(|(key, mine, others)| Reaction {
        key: key.to_owned(),
        count: u32::from(mine).saturating_add(u32::try_from(others.len()).unwrap_or(u32::MAX)),
        mine,
        others: others
            .into_iter()
            .map(|name| Reactor {
                user_id: format!("@{}:example.org", name.to_lowercase()),
                display_name: Some(name.to_owned()),
            })
            .collect(),
    })
    .collect()
}

fn reader(name: &str) -> Reader {
    Reader {
        user_id: format!("@{}:example.org", name.to_lowercase()),
        display_name: Some(name.to_owned()),
        avatar: None,
    }
}

fn quote_of(index: u64) -> ReplyQuote {
    let quoted = conversation_line(index);
    ReplyQuote {
        event_id: format!("$preview{index}"),
        quoted: quoted.map(|(from, body)| QuotedEvent {
            sender: Sender {
                avatar: None,
                user_id: format!("@{}:example.org", from.to_lowercase()),
                display_name: Some(from.to_owned()),
            },
            content: ItemContent::Text {
                body: body.to_owned(),
            },
            decryption: Decryption::Plain,
        }),
    }
}

/// Who said the room's message at `index`, and what.
fn conversation_line(index: u64) -> Option<(&'static str, &'static str)> {
    (index == REPLIED_TO).then_some((
        "Linus",
        "Screen sharing with audio worked first time for me, which is a pleasant surprise \
         after last week.",
    ))
}

fn in_thread(mut item: TimelineItem) -> TimelineItem {
    if let ItemBody::Event(event) = &mut item.body {
        event.thread_root = Some(format!("$preview{THREAD_ROOT}"));
    }
    item
}

fn conversation() -> Vec<TimelineItem> {
    let day = TimelineItem {
        id: "day".to_owned(),
        body: ItemBody::DateDivider {
            timestamp_ms: START_MS,
        },
    };
    let messages = [
        ("Ada", "Morning! Is the new build up yet?"),
        ("Grace", "Yes, it went out an hour ago."),
        ("Ada", "Nice. The panels look much better with the glass."),
        (
            "Linus",
            "Screen sharing with audio worked first time for me, which is a pleasant surprise \
             after last week.",
        ),
        ("Grace", "Shall we try a call later?"),
        ("Ada", "Sounds good, after lunch."),
        ("Grace", "Same here, mine came through clean."),
    ]
    .into_iter()
    .zip(1_u64..)
    .map(|((from, body), index)| {
        let mut item = message(index, from, body);
        if let ItemBody::Event(event) = &mut item.body {
            if index == THREAD_ROOT {
                event.thread_replies = u32::try_from(THREAD_REPLIES.len()).unwrap_or(u32::MAX);
            }
            if index == REPLY {
                event.in_reply_to = Some(quote_of(REPLIED_TO));
            }
            if index == REACTED {
                event.reactions = reactions();
            }
            event.edited = index == EDITED;
            if index == EDITED && std::env::var_os("PREVIEW_OWN_MESSAGES").is_some() {
                USER.clone_into(&mut event.sender.user_id);
            }
            if index == REPLY {
                event.readers = ["Ada", "Linus"].map(reader).to_vec();
            }
        }
        item
    });
    let replies = THREAD_REPLIES
        .into_iter()
        .zip(20_u64..)
        .map(|((from, body), index)| in_thread(message(index, from, body)));
    let formatted = std::env::var_os("PREVIEW_FORMATTED").map(|_| {
        let mut item = message(31, "Ada", "Release notes");
        if let ItemBody::Event(event) = &mut item.body {
            event.formatted = Some(FORMATTED.to_owned());
        }
        item
    });
    let doubted = std::env::var_os("PREVIEW_TRUST").map(|_| {
        let mark = |index, from, body, decryption| {
            let mut item = message(index, from, body);
            if let ItemBody::Event(event) = &mut item.body {
                event.decryption = decryption;
            }
            item
        };
        let doubted = |doubt| Decryption::Decrypted {
            trust: Trust::Doubted(doubt),
        };
        [
            mark(32, "Grace", "Sent from my new laptop.", doubted(TrustDoubt::UnsignedDevice)),
            mark(33, "Linus", "An old one from the backup.", doubted(TrustDoubt::KeySource)),
            mark(34, "Grace", "This one was not encrypted.", Decryption::SentInClear),
        ]
    });
    let linked = std::env::var_os("PREVIEW_LINK")
        .map(|_| message(35, "Linus", &format!("This is the one I meant: {LINK}")));
    let unsent = std::env::var_os("PREVIEW_UNSENT").map(|_| {
        let mut item = message(30, "Ada", "Here is the recording.");
        if let ItemBody::Event(event) = &mut item.body {
            event.event_ref = EventRef::LocalEcho {
                transaction_id: "unsent".to_owned(),
            };
            event.send_state = Some(SendState::Failed {
                reason: SendFailure::TooLarge,
            });
        }
        item
    });
    let poll = std::env::var_os("PREVIEW_POLL").map(|_| {
        let mut item = message(32, "Ada", "");
        if let ItemBody::Event(event) = &mut item.body {
            event.send_state = Some(SendState::Sent);
            event.content = ItemContent::Poll(lunch_poll());
        }
        item
    });
    let plan = std::env::var_os("PREVIEW_PLAN").map(|_| {
        let mut item = message(37, "Linus", "");
        if let ItemBody::Event(event) = &mut item.body {
            event.content = ItemContent::PlannedCall(photon_client::PlannedCall {
                title: "Release planning".to_owned(),
                starts_ms: 4_102_477_200_000,
                minutes: 30,
            });
        }
        item
    });
    let video = std::env::var_os("PREVIEW_VIDEO").map(|path| {
        let mut item = message(34, "Linus", "");
        let song = ["flac", "m4a", "mp3", "oga", "ogg", "wav"].into_iter().any(|kind| {
            std::path::Path::new(&path).extension().is_some_and(|extension| extension == kind)
        });
        let media = photon_client::Media::plain(VIDEO);
        let caption = Some("From this morning".to_owned());
        if let ItemBody::Event(event) = &mut item.body {
            event.content = if song {
                ItemContent::Audio {
                    name: "song.mp3".to_owned(),
                    caption,
                    size: None,
                    media,
                    length: None,
                }
            } else {
                ItemContent::Video {
                    name: "clip.mp4".to_owned(),
                    caption,
                    size: None,
                    media,
                    width: Some(640),
                    height: Some(360),
                    length: None,
                }
            };
        }
        item
    });
    let gif = std::env::var_os("PREVIEW_GIF").map(|_| {
        let mut item = message(33, "Linus", "");
        if let ItemBody::Event(event) = &mut item.body {
            event.content = ItemContent::Image {
                body: "ball.gif".to_owned(),
                media: photon_client::Media::plain(GIF),
                width: Some(GIF_SIDE),
                height: Some(GIF_SIDE),
                moves: true,
            };
        }
        item
    });
    let long = std::env::var_os("PREVIEW_LONG").map(|_| {
        let lines: Vec<String> = (1..=70).map(|n| format!("Line {n} of the log")).collect();
        message(36, "Linus", &lines.join("\n"))
    });
    let foreign = std::env::var("PREVIEW_TRANSLATE").ok().map(|said| message(38, "Linus", &said));
    std::iter::once(day)
        .chain(messages)
        .chain(replies)
        .chain(poll)
        .chain(plan)
        .chain(gif)
        .chain(video)
        .chain(formatted)
        .chain(doubted.into_iter().flatten())
        .chain(linked)
        .chain(unsent)
        .chain(long)
        .chain(foreign)
        .collect()
}

/// The page `PREVIEW_LINK` links to.
const LINK: &str = "https://films.example.org/the-long-way-round";

fn lunch_poll() -> Poll {
    let answers = [("Noodles", 3, true), ("Soup", 1, false), ("Out somewhere", 0, false)];
    Poll {
        question: "Where shall we have lunch on Friday?".to_owned(),
        answers: answers
            .into_iter()
            .zip(1_u32..)
            .map(|((text, votes, mine), id)| PollAnswer {
                id: id.to_string(),
                text: text.to_owned(),
                votes,
                mine,
                others: ["Grace", "Linus", "Margaret"]
                    .into_iter()
                    .take(usize::try_from(votes).unwrap_or_default().saturating_sub(usize::from(mine)))
                    .map(|name| Reactor {
                        user_id: format!("@{}:example.org", name.to_lowercase()),
                        display_name: Some(name.to_owned()),
                    })
                    .collect(),
            })
            .collect(),
        max_choices: 1,
        disclosed: true,
        voters: 4,
        ended: false,
    }
}

/// Formatting of every kind the timeline draws.
const FORMATTED: &str = "<h2>Release notes</h2>\
<p>Calls are <strong>much</strong> <em>smoother</em>, \
<a href=\"https://matrix.to/#/@grace:example.org\">Grace</a>. \
See <a href=\"https://example.org/notes\">the notes</a> or run <code>just dev-hot</code>; \
<del>no restart needed</del> <u>restart once</u>.</p>\
<ul><li>Pictures load faster</li><li>Threads:<ol><li>open beside the room</li>\
<li>keep their place</li></ol></li></ul>\
<blockquote><p>It just works now.</p></blockquote>\
<pre><code class=\"language-rust\">fn main() {\n    println!(\"hello, a line long enough that it \
has to scroll sideways in the block instead of wrapping, however wide the window may be\");\n}\n\
</code></pre><hr><p>The film: <span data-mx-spoiler=\"the ending\">they get home</span></p>\
<table><thead><tr><th>Build</th><th>Time</th><th>What changed</th></tr></thead><tbody>\
<tr><td>41</td><td>2 min</td><td>Smoother calls, and a cell long enough that its text wraps in the \
column</td></tr><tr><td>42</td><td>1 min</td><td><em>Nothing</em></td></tr></tbody></table>\
<p>Thanks to all <img data-mx-emoticon src=\"mxc://example.org/ball\" alt=\"a ball\" title=\"ball\">\
<img data-mx-emoticon src=\"mxc://example.org/ball\" alt=\"a ball\" title=\"ball\"> and to \
<img data-mx-emoticon src=\"mxc://example.org/gone\" alt=\":gone:\"> who tested it!</p>";

/// General's pack of emoji and stickers: the ball and the avatars, a few times over.
fn pack() -> String {
    let pictures = AVATARS.iter().map(|(mxc, _)| *mxc).chain([GIF]);
    let images: serde_json::Map<_, _> = pictures
        .cycle()
        .take(22)
        .enumerate()
        .map(|(at, url)| (format!("party_{at}"), serde_json::json!({ "url": url })))
        .collect();
    serde_json::json!({ "images": images, "pack": { "display_name": "Party" } }).to_string()
}

/// The extra rooms `PREVIEW_MANY_ROOMS` puts in the space, more than the list has room for.
const MANY_ROOMS: [&str; 10] = [
    "Gaming",
    "Art",
    "Hermes",
    "Music",
    "Videos",
    "Food",
    "Watching Stuff",
    "Funny",
    "Advocacy",
    "Last room",
];

fn many_room_id(name: &str) -> String {
    format!("!{}:example.org", name.to_lowercase().replace(' ', "-"))
}

/// What Ada offers to send straight from her computer, for `PREVIEW_DIRECT_FILE`.
fn offered_file() -> photon_client::HeardDirectWord {
    photon_client::HeardDirectWord {
        user_id: "@ada:example.org".to_owned(),
        device_id: "ADA".to_owned(),
        name: "Ada".to_owned(),
        word: photon_client::DirectWord {
            id: "one".to_owned(),
            room_id: "!general:example.org".to_owned(),
            step: photon_client::DirectStep::Offer {
                name: "Holiday film, the long cut.mkv".to_owned(),
                bytes: 2_400_000_000,
            },
        },
    }
}

/// Set the PIN 2468, for `PREVIEW_LOCK`.
fn set_pin(core: &FakeCore) {
    let pin = |text: &str| Password::new(text.to_owned());
    core.ask_pin(PinChange::Set);
    let saving = core.save_pin(PinEntry {
        current: pin(""),
        new: pin("2468"),
        repeat: pin("2468"),
    });
    match (tokio::runtime::Runtime::new(), saving) {
        (Ok(runtime), Some(saving)) => runtime.block_on(saving),
        _ => eprintln!("the preview set no PIN"),
    }
}

/// The sessions `PREVIEW_SESSIONS` lists.
fn devices() -> Vec<AccountDevice> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|now| u64::try_from(now.as_millis()).ok())
        .unwrap_or(START_MS);
    let device = |id: &str, name: &str, minutes_ago, trust| AccountDevice {
        device_id: id.to_owned(),
        name: Some(name.to_owned()),
        last_seen_ms: Some(now - minutes_ago * MINUTE_MS),
        last_seen_ip: None,
        trust,
        current: id == "DESKTOP",
    };
    vec![
        device("DESKTOP", "Photon on Linux", 0, DeviceTrust::Verified),
        device("PHONE", "Element X Android", 25, DeviceTrust::Verified),
        device("BROWSER", "Element Web: Firefox", 9 * 24 * 60, DeviceTrust::Unverified),
    ]
}

fn general_groups() -> Vec<photon_client::Group> {
    let group = |name: &str, members: &[&str]| photon_client::Group {
        name: name.to_owned(),
        members: members.iter().map(|id| (*id).to_owned()).collect(),
    };
    vec![
        group("Cooks", &["@linus:example.org"]),
        group("Raiders", &["@ada:example.org", "@grace:example.org"]),
        group("Readers", &["@grace:example.org"]),
    ]
}

fn client() -> FakeClient {
    let many = std::env::var_os("PREVIEW_MANY_ROOMS").is_some();
    let extra: &[&str] = if many { &MANY_ROOMS } else { &[] };
    let mut children = vec![
        "!general:example.org".to_owned(),
        "!design:example.org".to_owned(),
        "!releases:example.org".to_owned(),
        "!calls:example.org".to_owned(),
    ];
    children.extend(extra.iter().map(|name| many_room_id(name)));
    let client = extra.iter().fold(FakeClient::new(), |client, name| {
        client.with_room(room(&many_room_id(name), name, 0), vec![])
    });
    let forum = std::env::var_os("PREVIEW_FORUM").is_some();
    let pinned: &[&str] = if std::env::var_os("PREVIEW_PINS").is_some() {
        &["$preview2", "$preview4"]
    } else {
        &[]
    };
    let groups = std::env::var_os("PREVIEW_GROUPS").is_some();
    let general = RoomSummary {
        // An encrypted room's links get no previews.
        encrypted: std::env::var_os("PREVIEW_LINK").is_none(),
        powers: photon_client::RoomPowers {
            edit_room: std::env::var_os("PREVIEW_DELETE").is_some()
                || std::env::var_os("PREVIEW_PACKS").is_some()
                || forum,
            moderate: groups,
            ..photon_client::RoomPowers::default()
        },
        ..room("!general:example.org", "General", 0)
    };
    let client = if forum { client.with_forum("!general:example.org") } else { client };
    client
        .with_pinned("!general:example.org", pinned)
        .with_account(USER, PASSWORD)
        .with_devices(devices())
        .with_directory(directory())
        .with_room(general, conversation())
        .with_image_pack("!general:example.org", "", &pack())
        .with_members("!general:example.org", general_members())
        .with_groups("!general:example.org", if groups { general_groups() } else { Vec::new() })
        .with_profile("@ada:example.org", ada_profile())
        .with_profile(USER, own_profile())
        .with_room(
            with_avatar(room("!design:example.org", "Design", 4), AVATARS[1].0),
            vec![],
        )
        .with_room(room("!releases:example.org", "Releases", 0), files())
        .with_room(room("!random:example.org", "Random", 12), vec![])
        .with_room(
            RoomSummary {
                call: vec![
                    photon_client::CallMember {
                        user_id: "@grace:example.org".to_owned(),
                        display_name: Some("Grace".to_owned()),
                        avatar: Some(photon_client::Media::plain(AVATARS[2].0)),
                    },
                    photon_client::CallMember {
                        user_id: "@linus:example.org".to_owned(),
                        display_name: Some("Linus".to_owned()),
                        avatar: None,
                    },
                ],
                ..room("!calls:example.org", "Call testing", 0)
            },
            vec![],
        )
        .with_room(
            with_kind(
                with_avatar(room(SPACE, "Photon", 0), AVATARS[0].0),
                photon_client::RoomKind::Space { children },
            ),
            vec![],
        )
        .with_room(
            with_kind(
                with_avatar(room("!sam:example.org", "Sam", 2), AVATARS[2].0),
                photon_client::RoomKind::Direct,
            ),
            vec![],
        )
        .with_room(
            with_kind(
                room("!robin:example.org", "Robin", 0),
                photon_client::RoomKind::Direct,
            ),
            vec![],
        )
}

/// What one's own profile holds: a name and a picture.
fn own_profile() -> serde_json::Map<String, serde_json::Value> {
    [
        ("displayname", serde_json::json!("Me")),
        ("avatar_url", serde_json::json!(AVATARS[2].0)),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

/// What Ada's profile holds, so `PREVIEW_PROFILE` shows every field the card draws.
fn ada_profile() -> serde_json::Map<String, serde_json::Value> {
    [
        ("displayname", serde_json::json!("Ada")),
        (
            "org.matrix.msc4426.status",
            serde_json::json!({ "emoji": "🎧", "text": "listening" }),
        ),
        (
            "com.alisonjenkins.photon.about",
            serde_json::json!("Writes the release notes. Ask me about the build."),
        ),
        (
            "com.alisonjenkins.photon.game_accounts",
            serde_json::json!([
                { "service": "Steam", "name": "AdaL" },
                { "service": "Battle.net", "name": "Ada#1815" },
            ]),
        ),
        ("m.tz", serde_json::json!("Europe/London")),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

/// Who is in General, for the `@` mention list.
fn general_members() -> Vec<RoomMember> {
    [
        (USER, Some("Preview")),
        ("@ada:example.org", Some("Ada")),
        ("@grace:example.org", Some("Grace")),
        ("@linus:example.org", Some("Linus")),
        ("@robin:example.org", Some("Robin")),
        ("@alexandra:example.org", Some("Alexandra Hale")),
        ("@quiet:example.org", None),
    ]
    .into_iter()
    .map(|(user_id, name)| RoomMember {
        power_level: if user_id == USER && std::env::var_os("PREVIEW_TIMEOUT").is_some() {
            100
        } else {
            0
        },
        user_id: user_id.to_owned(),
        display_name: name.map(ToOwned::to_owned),
        // Grace has a picture, as in the timeline; the others keep their initials.
        avatar: (user_id == "@grace:example.org").then(|| AVATARS[2].0.to_owned()),
    })
    .collect()
}

/// Joins a call over fake media once the preview has settled, and gives its camera tiles a
/// moving 720p picture `rate` times a second, as a decoder or this user's own camera does.
fn camera_call(calls: &Arc<CallShared>, rate: u32) -> std::io::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let handle = runtime.handle().clone();
    calls.wire(
        Arc::new(FakeCallHarness::with_default_peer()),
        Arc::new(move |task| {
            handle.spawn(task);
        }),
    );
    let calls = Arc::clone(calls);
    let gap = Duration::from_secs(1)
        .checked_div(rate)
        .unwrap_or(Duration::from_secs(1));
    std::thread::Builder::new()
        .name("preview-camera".to_owned())
        .spawn(move || {
            // Holds the fake call's tasks for as long as pictures are made.
            let _runtime = runtime;
            std::thread::sleep(Duration::from_secs(4));
            if let Err(error) = calls.start("!general:example.org") {
                tracing::warn!(%error, "the preview call did not start");
                return;
            }
            let pictures: Vec<_> = (0..16_u8).filter_map(camera_picture).collect();
            // Each camera has its own rhythm: the second's pictures come half way between the
            // first's, which costs the most frames.
            let half = gap.checked_div(2).unwrap_or(gap);
            for (at, picture) in pictures.iter().flat_map(|p| [p, p]).cycle().enumerate() {
                let cameras = calls.detail().1.tiles;
                let cameras = cameras.iter().filter(|tile| tile.kind == TrackKind::Camera);
                for (_, tile) in cameras.enumerate().filter(|(index, _)| index % 2 == at % 2) {
                    // A camera nobody sees is paused, and sends nothing until it is seen.
                    if tile.slot.is_watched() {
                        tile.slot.put(picture.clone());
                    }
                }
                std::thread::sleep(half);
            }
        })?;
    Ok(())
}

/// The call of `calls`, locked, a while after the shell joined it.
fn lock_call(calls: &CallShared, held_out: bool) {
    let mut detail = calls.detail().1;
    detail.door = DoorState {
        locked: true,
        held_out,
        waiting: ["@grace:example.org", "@linus:example.org"]
            .map(ToOwned::to_owned)
            .into(),
        refused: false,
    };
    calls.publish_detail(detail);
}

/// A 720p picture of a soft slope that moves with `step`.
fn camera_picture(step: u8) -> Option<I420Frame> {
    let luma: Vec<u8> = (0..720_u32)
        .flat_map(|y| (0..1280_u32).map(move |x| x.wrapping_add(y) / 8))
        .map(|slope| u8::try_from(slope % 200).unwrap_or(0).wrapping_add(step))
        .collect();
    let chroma = vec![120; 640 * 360];
    I420Frame::from_planes(1280, 720, &luma, &chroma, &chroma, 0)
}

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "linux")]
    if let Some(ended) = photon_native::run_as_decoder_child() {
        return ended;
    }
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("the preview did not run: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// `shell` telling the desktop's screen reader what it shows, as in the app.
#[cfg(target_os = "linux")]
fn with_screen_reader(shell: Shell<FakeCore>) -> Shell<FakeCore> {
    let asks = photon_iced::spoken::ReaderAsks::default();
    let heard = asks.clone();
    let way = photon_native::screen_reader::connect(Arc::new(move |asked| heard.ask(asked)));
    shell.with_screen_reader(way, asks)
}

fn run() -> iced::Result {
    let client = client();
    client.set_media(GIF, ball_gif());
    for (mxc, colour) in AVATARS {
        client.set_media(mxc, avatar_bytes(colour));
    }
    if let Some(path) = std::env::var_os("PREVIEW_VIDEO") {
        match std::fs::read(&path) {
            Ok(file) => client.set_media(VIDEO, file),
            Err(error) => eprintln!("the video was not read: {error}"),
        }
    }
    client.set_page(
        LINK,
        photon_client::LinkedPage {
            title: "The Long Way Round (1987)".to_owned(),
            site: Some("Example Films".to_owned()),
            description: Some(
                "Two people, a small boat, and a year of weather. Restored from the first print, \
                 with the ending the director wanted."
                    .to_owned(),
            ),
            picture: Some(AVATARS[1].0.to_owned()),
        },
    );
    if std::env::var_os("PREVIEW_OFFLINE").is_some() {
        client.set_sync_status(photon_client::SyncStatus::Offline);
    }
    if std::env::var_os("PREVIEW_IDENTITY").is_some() {
        let ada = photon_client::ChangedIdentity {
            user_id: "@ada:example.org".to_owned(),
            name: "Ada".to_owned(),
            was_verified: true,
        };
        client.set_changed_identities("!general:example.org", vec![ada]);
    }
    if std::env::var_os("PREVIEW_NEW_SESSION").is_some() {
        client.sign_in_elsewhere("BROWSER", Some("Element Web: Firefox"));
    }
    if std::env::var_os("PREVIEW_ACCOUNTS").is_some() {
        drop(client.clone().with_other_account("@ada:work.example.com"));
    }
    if std::env::var_os("PREVIEW_KEYS").is_some() {
        client.set_encryption_status(photon_client::EncryptionStatus {
            recovery: photon_client::RecoveryStatus::Enabled,
            backup: photon_client::BackupStatus::Enabled { saved: Some(12_345), left: Some(0) },
            older_history: photon_client::OlderHistory::Available,
        });
    }
    let port = FakePort::new(client);
    if std::env::var_os("PREVIEW_ACCOUNTS").is_some() {
        let news = photon_client::AccountNews {
            room_id: "!work:example.com".to_owned(),
            room_name: "Work".to_owned(),
            kind: photon_client::NewsKind::Mention,
            age_ms: Some(0),
            said: None,
        };
        port.deliver_other_news(photon_api::accounts::AccountId::new(2), news);
    }
    let calls_of = port.call_builder();
    if std::env::var_os("PREVIEW_DIRECT_FILE").is_some() {
        port.deliver_direct_word(offered_file());
    }
    // Before the core is made, as in the app: it writes the names of the keys as it starts.
    let settings = std::env::var("PREVIEW_LANGUAGE").ok().map(|locale| {
        let settings = SettingsService::in_memory(photon_core::request_ui_wake);
        speak_as_chosen(&settings, Some(&locale));
        settings
    });
    let (core, signed_out) = Core::new(port);
    let core = match settings {
        Some(settings) => core.with_settings(settings),
        None => core,
    };
    // Languages fetched by the app are found; nothing is fetched here.
    if let Some(translator) = photon_native::translator::ModelTranslator::for_user() {
        core.use_translator(Arc::new(translator));
    }
    core.use_direct_links(std::sync::Arc::new(photon_native::direct::DirectConnections::default()));
    if let Some(rate) = std::env::var("PREVIEW_CAMERA")
        .ok()
        .and_then(|rate| rate.parse().ok())
        && let Err(error) = camera_call(core.calls(), rate)
    {
        eprintln!("the preview camera did not start: {error}");
    }
    // The place of a look in the list on the appearance page.
    if let Some(at) = std::env::var("PREVIEW_MESSAGE_SIZE").ok().and_then(|at| at.parse().ok())
        && let Err(error) = core.edit_setting("appearance", "message-size", Edit::Choose(at))
    {
        eprintln!("no such size: {error}");
    }
    if std::env::var_os("PREVIEW_OWN_MESSAGES").is_some()
        && let Err(error) = core.edit_setting("appearance", "own-messages", Edit::Toggle(true))
    {
        eprintln!("own messages do not stand out: {error}");
    }
    if let Some(look) = std::env::var("PREVIEW_LOOK").ok().and_then(|look| look.parse().ok())
        && let Err(error) = core.edit_setting("appearance", "look", Edit::Choose(look))
    {
        eprintln!("no such look: {error}");
    }
    let runtime = tokio::runtime::Runtime::new();
    if std::env::var_os("PREVIEW_CALL_LOCK").is_some()
        && let Ok(runtime) = &runtime
    {
        let handle = runtime.handle().clone();
        core.calls().wire(
            Arc::new(calls_of),
            Arc::new(move |task| {
                handle.spawn(task);
            }),
        );
    }
    #[cfg(target_os = "linux")]
    {
        let voice = photon_native::voice_player::SandboxedVoicePlayer::default();
        core.use_video_player(Arc::new(
            photon_native::video_player::SandboxedVideoPlayer::beside(&voice),
        ));
    }
    core.use_lock_store(Arc::new(FakeSecretStore::default()));
    if std::env::var_os("PREVIEW_LOCK").is_some() {
        set_pin(&core);
    }
    let core = Arc::new(core);
    let signed_out = photon_iced::shell::Handoff::new(signed_out);
    let room = std::env::var("PREVIEW_ROOM").unwrap_or_else(|_| "!general:example.org".to_owned());
    photon_iced::fonts::set_up(None);
    iced::daemon(
        move || {
            let session = signed_out.take();
            let mut shell = session.map_or_else(
                || Shell::without_session(Arc::clone(&core)),
                |session| Shell::new(Arc::clone(&core), session),
            );
            #[cfg(target_os = "linux")]
            {
                shell = with_screen_reader(shell);
            }
            let open = shell.open_main();
            let room = RoomId::new(room.as_str());
            let sign_in = Task::batch([
                Task::done(Message::SignIn(Field::Homeserver, "example.org".to_owned())),
                Task::done(Message::SignIn(Field::Username, USER.to_owned())),
                Task::done(Message::SignIn(Field::Password, PASSWORD.to_owned())),
            ])
            .chain(Task::done(Message::SubmitSignIn))
            .chain(Task::perform(
                tokio::time::sleep(Duration::from_secs(2)),
                move |()| Message::OpenRoom(room),
            ))
            .chain(std::env::var_os("PREVIEW_TRANSLATE").map_or_else(Task::none, |_| {
                let wait = tokio::time::sleep(Duration::from_secs(3));
                Task::perform(wait, |()| {
                    Message::Translation(TranslationMsg::Ask(
                        photon_api::EventId::new("$preview38"),
                        photon_api::translations::TranslationAsk::default(),
                    ))
                })
            }))
            .chain(std::env::var("PREVIEW_CALL_LOCK").map_or_else(
                |_| Task::none(),
                |way| {
                    let calls = Arc::clone(core.calls());
                    let wait = tokio::time::sleep(Duration::from_secs(3));
                    let joined = Task::perform(wait, |()| {
                        Message::CallBar(CallBarMsg::Start(CallKind::Voice))
                    });
                    joined.chain(
                        Task::perform(tokio::time::sleep(Duration::from_secs(8)), move |()| {
                            lock_call(&calls, way == "out");
                        })
                        .discard(),
                    )
                },
            ))
            .chain(
                std::env::var_os("PREVIEW_OWN_CARD").map_or_else(Task::none, |_| {
                    Task::done(Message::OpenProfile(UserId::new(USER)))
                }),
            )
            .chain(std::env::var("PREVIEW_GROUPS").map_or_else(
                |_| Task::none(),
                |way| {
                    let typed = "@r".to_owned();
                    let next = if way == "type" {
                        let paste = text_editor::Edit::Paste(Arc::new(typed));
                        Message::Composer(ComposerMsg::Edit(text_editor::Action::Edit(paste)))
                    } else {
                        Message::Groups(GroupsMsg::Offer(true))
                    };
                    let card = if way == "type" {
                        Task::none()
                    } else {
                        Task::done(Message::OpenProfile(UserId::new("@ada:example.org")))
                    };
                    card.chain(Task::perform(
                        tokio::time::sleep(Duration::from_secs(6)),
                        move |()| next.clone(),
                    ))
                },
            ))
            .chain(
                std::env::var_os("PREVIEW_TIMEOUT").map_or_else(Task::none, |_| {
                    let ask = ModerationStep::TimeOut(TimeoutLength::Hour);
                    let ask = Message::Moderation(ModerationMsg::Ask(ask));
                    Task::done(Message::OpenProfile(UserId::new("@ada:example.org"))).chain(
                        Task::perform(tokio::time::sleep(Duration::from_secs(5)), move |()| {
                            ask.clone()
                        }),
                    )
                }),
            )
            .chain(
                std::env::var_os("PREVIEW_ACCOUNTS").map_or_else(Task::none, |_| {
                    Task::done(Message::Accounts(AccountsMsg::Open))
                }),
            )
            .chain(
                std::env::var_os("PREVIEW_PIN").map_or_else(Task::none, |_| {
                    Task::done(Message::AppLock(AppLockMsg::Ask(PinChange::Set)))
                }),
            )
            .chain(
                std::env::var_os("PREVIEW_LOCK")
                    .map_or_else(Task::none, |_| Task::done(Message::AppLock(AppLockMsg::Lock))),
            )
            .chain(
                std::env::var_os("PREVIEW_ROOM_CODE").map_or_else(Task::none, |_| {
                    let room = RoomId::new("!random:example.org");
                    let open = Message::RoomMenu(RoomMenuMsg::Open(room.clone()));
                    let show = Message::RoomMenu(RoomMenuMsg::ShowCode(room));
                    let wait = tokio::time::sleep(Duration::from_secs(3));
                    Task::perform(wait, move |()| open.clone()).chain(Task::done(show))
                }),
            )
            .chain(
                std::env::var("PREVIEW_STICKERS").map_or_else(
                    |_| Task::none(),
                    |which| {
                        let page = if which == "emoji" { Page::Custom } else { Page::Stickers };
                        let page = Message::EmojiPicker(EmojiPickerMsg::Page(page));
                        let wait = tokio::time::sleep(Duration::from_secs(3));
                        Task::perform(wait, |()| Message::Composer(ComposerMsg::Emoji))
                            .chain(Task::done(page))
                    },
                ),
            )
            .chain(
                std::env::var("PREVIEW_PACKS").map_or_else(
                    |_| Task::none(),
                    |which| {
                        let send = |message| Task::done(Message::PackEditor(message));
                        let open = send(PackEditorMsg::Open(RoomId::new("!general:example.org")));
                        let edit = PackEditorMsg::Edit(Arc::from(""));
                        let wait = tokio::time::sleep(Duration::from_secs(3));
                        let edit = Task::perform(wait, move |()| Message::PackEditor(edit.clone()));
                        if which == "list" { open } else { open.chain(edit) }
                    },
                ),
            )
            .chain(
                std::env::var_os("PREVIEW_SESSIONS").map_or_else(Task::none, |_| {
                    Task::done(Message::Sessions(SessionsMsg::Open))
                }),
            )
            .chain(
                std::env::var_os("PREVIEW_DELETE").map_or_else(Task::none, |_| {
                    let access = |message| Message::RoomInfo(RoomInfoMsg::Access(message));
                    let ask = RoomEdit::Keeps(KeepFor::Month);
                    let later = |seconds, message: Message| {
                        let wait = tokio::time::sleep(Duration::from_secs(seconds));
                        Task::perform(wait, move |()| message.clone())
                    };
                    later(3, Message::RoomInfo(RoomInfoMsg::Toggle))
                        .chain(later(6, access(AccessMsg::Toggle(AccessList::Keeps))))
                        .chain(Task::done(access(AccessMsg::Pick(ask))))
                }),
            )
            .chain(
                std::env::var_os("PREVIEW_RESET").map_or_else(Task::none, |_| {
                    Task::done(Message::IdentityReset(IdentityResetMsg::Ask))
                }),
            )
            .chain(
                std::env::var_os("PREVIEW_LINK").map_or_else(Task::none, |_| {
                    Task::done(Message::LinkDevice(LinkMsg::Start))
                }),
            )
            .chain(
                std::env::var_os("PREVIEW_PLAN")
                    .filter(|what| what == "card")
                    .map_or_else(Task::none, |_| {
                        Task::done(Message::PlannedCall(PlannedCallMsg::Open))
                    }),
            );
            if std::env::var_os("PREVIEW_SIGN_IN").is_some() {
                return (shell, open);
            }
            (shell, Task::batch([open, sign_in]))
        },
        Shell::update,
        Shell::view_of,
    )
    .title(Shell::title)
    .scale_factor(|shell, _| shell.scale_factor())
    .theme(|shell: &Shell<_>, _| shell.theme())
    .style(|_, theme| photon_iced::look::window(theme))
    .subscription(Shell::subscription)
    .run()
}
