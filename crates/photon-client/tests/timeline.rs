#![recursion_limit = "256"]
//! Timeline mapping, diff application, local echo and sent state.

#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use std::sync::Arc;

use common::{event, next_batch, text_item};
use photon_client::MediaDetails;
use photon_client::MissedKeys;
use photon_client::Poster;
use photon_client::Replies;
use photon_client::{
    AccountSession, AuthKind, CallIntent, CorrelationId, Decryption, EventRef, HistoryVisibility,
    ItemBody, ItemContent, JoinRule, ListDiff, ListDiffError, ListMirror, MemberChange, Mention,
    MentionTarget, NameChange, RoomChange, SendFailure, SendQueueWatch, SendState, SessionMeta, SessionSecrets,
    SignedIn, SyncStatus, TimelineError, TimelineHandle, TimelineItem, Trust, TrustDoubt, apply_diffs,
    map_content, map_membership_change, map_profile_change, map_room_change, map_send_state,
    map_sent_in_clear, map_trust,
};
use matrix_sdk::ThreadingSupport;
use matrix_sdk::ruma::events::Mentions;
use matrix_sdk::send_queue::AbstractProgress;
use matrix_sdk::ruma::{event_id, room_id, user_id};
use matrix_sdk::test_utils::mocks::{
    MatrixMockServer, RoomContextResponseTemplate, RoomMessagesResponseTemplate,
    RoomRelationsResponseTemplate,
};
use matrix_sdk_test::{JoinedRoomBuilder, event_factory::EventFactory};
use matrix_sdk_ui::eyeball_im::VectorDiff;
use matrix_sdk_ui::timeline::MediaUploadProgress;
use matrix_sdk_ui::timeline::{EventSendState, TimelineEventShieldState, TimelineItemContent};

#[test]
fn send_state_maps_each_sdk_state() {
    assert_eq!(
        map_send_state(&EventSendState::NotSentYet { progress: None }),
        SendState::Sending
    );
    assert_eq!(
        map_send_state(&EventSendState::Sent {
            event_id: event_id!("$e").to_owned()
        }),
        SendState::Sent
    );
    let error = matrix_sdk::Error::UnknownError("boom".into());
    assert_eq!(
        map_send_state(&EventSendState::SendingFailed {
            error: Arc::new(error),
            is_recoverable: false,
        }),
        SendState::Failed {
            reason: SendFailure::Other
        }
    );
}

#[test]
fn a_file_on_its_way_says_how_much_of_it_has_gone() {
    let gone = |current, total| {
        map_send_state(&EventSendState::NotSentYet {
            progress: Some(MediaUploadProgress {
                index: 0,
                progress: AbstractProgress { current, total },
            }),
        })
    };
    assert_eq!(gone(0, 3000), SendState::Uploading { percent: 0 });
    assert_eq!(gone(1279, 3000), SendState::Uploading { percent: 42 });
    assert_eq!(gone(2999, 3000), SendState::Uploading { percent: 99 });
    // All of it is there: the message that names it is what is being sent now.
    assert_eq!(gone(3000, 3000), SendState::Sending);
    assert_eq!(gone(0, 0), SendState::Sending);
}

#[test]
fn shield_states_map_to_trust() {
    use matrix_sdk_ui::timeline::TimelineEventShieldStateCode as Code;
    assert_eq!(map_trust(TimelineEventShieldState::None), Trust::Trusted);
    assert_eq!(
        map_trust(TimelineEventShieldState::Grey {
            code: Code::AuthenticityNotGuaranteed
        }),
        Trust::Doubted(TrustDoubt::KeySource)
    );
    for (code, doubt) in [
        (Code::UnknownDevice, TrustDoubt::UnknownDevice),
        (Code::UnsignedDevice, TrustDoubt::UnsignedDevice),
        (Code::UnverifiedIdentity, TrustDoubt::UnverifiedSender),
        (Code::VerificationViolation, TrustDoubt::IdentityChanged),
        (Code::MismatchedSender, TrustDoubt::WrongSender),
    ] {
        assert_eq!(
            map_trust(TimelineEventShieldState::Red { code }),
            Trust::Doubted(doubt)
        );
    }
}

#[test]
fn a_plain_event_in_an_encrypted_room_was_sent_in_clear() {
    use matrix_sdk_ui::timeline::TimelineEventShieldStateCode as Code;
    let clear = TimelineEventShieldState::Red {
        code: Code::SentInClear,
    };
    assert_eq!(
        map_sent_in_clear(Decryption::Plain, clear),
        Decryption::SentInClear
    );
    assert_eq!(
        map_sent_in_clear(Decryption::Plain, TimelineEventShieldState::None),
        Decryption::Plain
    );
    let decrypted = Decryption::Decrypted {
        trust: Trust::Trusted,
    };
    assert_eq!(map_sent_in_clear(decrypted.clone(), clear), decrypted);
}

#[test]
fn unsupported_content_names_its_event_type() {
    let (content, decryption) = map_content(&TimelineItemContent::CallInvite, None);
    assert_eq!(
        content,
        ItemContent::Unsupported {
            event_type: "m.call.invite".into()
        }
    );
    assert_eq!(decryption, Decryption::Plain);
}

#[test]
fn a_call_notification_is_a_call_notice_with_its_intent() {
    use matrix_sdk::ruma::events::rtc::notification::CallIntent as SdkIntent;
    let notification = |call_intent| TimelineItemContent::RtcNotification {
        call_intent,
        declined_by: Vec::new(),
        active_call_info: None,
    };

    let cases = [
        (Some(SdkIntent::Video), CallIntent::Video),
        (Some(SdkIntent::Audio), CallIntent::Audio),
        (None, CallIntent::Unspecified),
    ];
    for (sdk, intent) in cases {
        let (content, decryption) = map_content(&notification(sdk), None);
        assert_eq!(content, ItemContent::call_notice(intent));
        assert_eq!(decryption, Decryption::Plain);
    }
}

#[test]
fn a_legacy_call_notify_is_a_call_notice_too() {
    use matrix_sdk::ruma::events::MessageLikeEventType;
    use matrix_sdk_ui::timeline::{MsgLikeContent, MsgLikeKind, OtherMessageLike};
    for event_type in ["m.call.notify", "org.matrix.msc4075.call.notify"] {
        let content = TimelineItemContent::MsgLike(MsgLikeContent {
            kind: MsgLikeKind::Other(OtherMessageLike::from_event_type(
                MessageLikeEventType::from(event_type),
            )),
            in_reply_to: None,
            thread_root: None,
            thread_summary: None,
        });

        let (content, _) = map_content(&content, None);

        assert_eq!(
            content,
            ItemContent::call_notice(CallIntent::Unspecified),
            "{event_type}"
        );
    }
}

#[test]
fn membership_transitions_map_to_member_changes() {
    use matrix_sdk_ui::timeline::MembershipChange as Sdk;
    let cases = [
        (Sdk::Joined, MemberChange::Joined),
        (Sdk::Left, MemberChange::Left),
        (Sdk::Invited, MemberChange::Invited),
        (Sdk::Kicked, MemberChange::Kicked),
        (Sdk::Banned, MemberChange::Banned),
        (Sdk::KickedAndBanned, MemberChange::Banned),
        (Sdk::Unbanned, MemberChange::Unbanned),
        (Sdk::InvitationAccepted, MemberChange::InviteAccepted),
        (Sdk::InvitationRejected, MemberChange::InviteRejected),
        (Sdk::InvitationRevoked, MemberChange::InviteRevoked),
        (Sdk::Knocked, MemberChange::Knocked),
        (Sdk::KnockAccepted, MemberChange::KnockAccepted),
        (Sdk::KnockRetracted, MemberChange::KnockRetracted),
        (Sdk::KnockDenied, MemberChange::KnockDenied),
        (Sdk::None, MemberChange::Other),
        (Sdk::Error, MemberChange::Other),
        (Sdk::NotImplemented, MemberChange::Other),
    ];
    for (sdk, ours) in cases {
        assert_eq!(map_membership_change(sdk), ours, "{sdk:?}");
    }
}

#[test]
fn a_profile_change_keeps_the_names_and_whether_the_picture_changed() {
    use matrix_sdk::ruma::events::room::member::Change;
    let renamed = Change {
        old: Some("Ali".to_owned()),
        new: Some("Alison".to_owned()),
    };
    let same = Change {
        old: Some("Ali".to_owned()),
        new: Some("Ali".to_owned()),
    };

    assert_eq!(
        map_profile_change(Some(&renamed), false),
        MemberChange::Profile {
            name: Some(NameChange {
                old: Some("Ali".to_owned()),
                new: Some("Alison".to_owned()),
            }),
            avatar: false,
        }
    );
    assert_eq!(
        map_profile_change(Some(&same), true),
        MemberChange::Profile {
            name: None,
            avatar: true
        }
    );
    assert_eq!(map_profile_change(Some(&same), false), MemberChange::Other);
    assert_eq!(map_profile_change(None, false), MemberChange::Other);
}

#[tokio::test]
async fn a_join_reaches_the_timeline_as_a_member_change() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!members:example.org");
    let factory = EventFactory::new().room(room_id);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(
                factory
                    .member(user_id!("@lace:example.org"))
                    .display_name("Lace")
                    .membership(matrix_sdk::ruma::events::room::member::MembershipState::Join),
            ),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    let mut contents = Vec::new();
    while contents.is_empty() {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
        contents = items
            .iter()
            .filter_map(|item| match &item.body {
                ItemBody::Event(event) if matches!(event.content, ItemContent::Member { .. }) => {
                    Some(event.content.clone())
                }
                _ => None,
            })
            .collect();
    }

    assert_eq!(
        contents,
        [ItemContent::Member {
            user_id: "@lace:example.org".to_owned(),
            name: Some("Lace".to_owned()),
            change: MemberChange::Joined,
        }]
    );
}

#[test]
fn room_state_changes_map_to_room_changes() {
    use matrix_sdk::ruma::events::StateEventContentChange;
    use matrix_sdk::ruma::events::room::{
        create::{PreviousRoom, RoomCreateEventContent},
        encryption::RoomEncryptionEventContent, join_rules::RoomJoinRulesEventContent,
        name::RoomNameEventContent, tombstone::RoomTombstoneEventContent,
        topic::RoomTopicEventContent,
    };
    use matrix_sdk_ui::timeline::AnyOtherStateEventContentChange as Any;
    fn original<C>(content: C) -> StateEventContentChange<C>
    where
        C: matrix_sdk::ruma::events::StaticStateEventContent
            + matrix_sdk::ruma::events::RedactContent,
        C::Redacted: matrix_sdk::ruma::events::RedactedStateEventContent,
    {
        StateEventContentChange::Original {
            content,
            prev_content: None,
        }
    }

    let mut create = RoomCreateEventContent::new_v11();
    create.predecessor = Some(PreviousRoom::new(room_id!("!old:example.org").to_owned()));
    let cases = [
        (
            Any::RoomName(original(RoomNameEventContent::new("Selfies".to_owned()))),
            RoomChange::Name(Some("Selfies".to_owned())),
        ),
        (
            Any::RoomName(original(RoomNameEventContent::new(String::new()))),
            RoomChange::Name(None),
        ),
        (
            Any::RoomTopic(original(RoomTopicEventContent::new("pics".to_owned()))),
            RoomChange::Topic(Some("pics".to_owned())),
        ),
        (
            Any::RoomTombstone(original(RoomTombstoneEventContent::new(
                "Moved".to_owned(),
                room_id!("!new:example.org").to_owned(),
            ))),
            RoomChange::Upgraded {
                to: Some("!new:example.org".to_owned()),
            },
        ),
        (Any::RoomCreate(original(create)), RoomChange::Created {
            from: Some("!old:example.org".to_owned()),
        }),
        (
            Any::RoomEncryption(original(
                RoomEncryptionEventContent::with_recommended_defaults(),
            )),
            RoomChange::Encryption,
        ),
        (
            Any::RoomJoinRules(original(RoomJoinRulesEventContent::new(
                matrix_sdk::ruma::events::room::join_rules::JoinRule::Invite,
            ))),
            RoomChange::JoinRule(JoinRule::Invite),
        ),
    ];
    for (sdk, ours) in cases {
        assert_eq!(map_room_change(&sdk), ours);
    }
}

#[tokio::test]
async fn room_state_reaches_the_timeline_as_room_changes() {
    use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility as Sdk;
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!state:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alison:example.org"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.room_name("Selfies"))
                .add_timeline_event(f.room_history_visibility(Sdk::Shared)),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    let mut changes = Vec::new();
    while changes.len() < 2 {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
        changes = items
            .iter()
            .filter_map(|item| match &item.body {
                ItemBody::Event(event) => match &event.content {
                    ItemContent::Room { change } => Some(change.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
    }

    assert_eq!(
        changes,
        [
            RoomChange::Name(Some("Selfies".to_owned())),
            RoomChange::HistoryVisibility(HistoryVisibility::Shared),
        ]
    );
}

#[test]
fn sdk_diffs_convert_one_to_one() {
    let cases = [
        (
            VectorDiff::Append {
                values: [1, 2].into_iter().collect(),
            },
            ListDiff::Append { values: vec![1, 2] },
        ),
        (VectorDiff::Clear, ListDiff::Clear),
        (
            VectorDiff::PushFront { value: 1 },
            ListDiff::PushFront { value: 1 },
        ),
        (
            VectorDiff::PushBack { value: 1 },
            ListDiff::PushBack { value: 1 },
        ),
        (VectorDiff::PopFront, ListDiff::PopFront),
        (VectorDiff::PopBack, ListDiff::PopBack),
        (
            VectorDiff::Insert { index: 2, value: 7 },
            ListDiff::Insert { index: 2, value: 7 },
        ),
        (
            VectorDiff::Set { index: 2, value: 7 },
            ListDiff::Set { index: 2, value: 7 },
        ),
        (
            VectorDiff::Remove { index: 3 },
            ListDiff::Remove { index: 3 },
        ),
        (
            VectorDiff::Truncate { length: 4 },
            ListDiff::Truncate { length: 4 },
        ),
        (
            VectorDiff::Reset {
                values: std::iter::once(9).collect(),
            },
            ListDiff::Reset { values: vec![9] },
        ),
    ];
    for (sdk, ours) in cases {
        assert_eq!(ListDiff::from(sdk.clone()), ours, "{sdk:?}");
    }
}

#[test]
fn applying_every_diff_kind_matches_the_obvious_result() {
    let mut list = vec![1, 2, 3];
    let steps: [(ListDiff<i32>, Vec<i32>); 10] = [
        (ListDiff::PushBack { value: 4 }, vec![1, 2, 3, 4]),
        (ListDiff::PushFront { value: 0 }, vec![0, 1, 2, 3, 4]),
        (
            ListDiff::Insert { index: 2, value: 9 },
            vec![0, 1, 9, 2, 3, 4],
        ),
        (ListDiff::Set { index: 0, value: 5 }, vec![5, 1, 9, 2, 3, 4]),
        (ListDiff::Remove { index: 1 }, vec![5, 9, 2, 3, 4]),
        (ListDiff::PopFront, vec![9, 2, 3, 4]),
        (ListDiff::PopBack, vec![9, 2, 3]),
        (ListDiff::Append { values: vec![7, 8] }, vec![9, 2, 3, 7, 8]),
        (ListDiff::Truncate { length: 2 }, vec![9, 2]),
        (ListDiff::Reset { values: vec![1] }, vec![1]),
    ];
    for (diff, expected) in steps {
        apply_diffs(&mut list, [diff.clone()]).expect("in range");
        assert_eq!(list, expected, "after {diff:?}");
    }
    apply_diffs(&mut list, [ListDiff::Clear]).expect("clear");
    assert!(list.is_empty());
}

#[test]
fn out_of_range_diffs_are_errors_not_panics() {
    let mut list = vec![1];
    assert_eq!(
        apply_diffs(&mut list, [ListDiff::Set { index: 1, value: 2 }]),
        Err(ListDiffError::OutOfRange {
            op: "set",
            index: 1,
            len: 1
        })
    );
    assert!(apply_diffs(&mut list, [ListDiff::Remove { index: 5 }]).is_err());
    assert!(apply_diffs(&mut list, [ListDiff::Insert { index: 2, value: 0 }]).is_err());
    assert_eq!(list, vec![1], "a failed diff changes nothing");
}

#[test]
fn diffs_at_the_edges_of_the_list_are_applied_or_ignored() {
    let mut empty: Vec<i32> = Vec::new();
    apply_diffs(&mut empty, [ListDiff::PopFront, ListDiff::PopBack]).expect("a no-op");
    assert!(empty.is_empty());

    let mut list = vec![1, 2];
    apply_diffs(&mut list, [ListDiff::Insert { index: 2, value: 3 }]).expect("insert at the end");
    assert_eq!(list, vec![1, 2, 3]);
    apply_diffs(&mut list, [ListDiff::Remove { index: 2 }]).expect("remove the last");
    assert_eq!(list, vec![1, 2]);
}

#[tokio::test]
async fn a_known_sender_profile_gives_the_display_name() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let alice = user_id!("@alice:example.org");
    let f = EventFactory::new().room(room_id).sender(alice);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_state_event(f.member(alice).display_name("Alice Example"))
                .add_timeline_event(f.text_msg("hello").event_id(event_id!("$1"))),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &photon_client::CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    let mut names = Vec::new();
    while names.is_empty() {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
        names = items
            .iter()
            .filter_map(|i| match &i.body {
                ItemBody::Event(e)
                    if e.content
                        == ItemContent::Text {
                            body: "hello".into(),
                        } =>
                {
                    Some(e.sender.display_name.clone())
                }
                _ => None,
            })
            .collect();
    }
    assert_eq!(names, vec![Some("Alice Example".to_owned())]);
}

#[tokio::test]
async fn a_received_mention_reaches_the_timeline_as_spans_of_the_body_beside_its_html() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let bob = user_id!("@bob:example.org");
    let mut mentions = Mentions::with_user_ids([bob.to_owned()]);
    mentions.room = true;
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(
                f.text_html(
                    "hi Bob and @room",
                    "hi <a href=\"https://matrix.to/#/@bob:example.org\">Bob</a> and @room",
                )
                .mentions(mentions)
                .event_id(event_id!("$1")),
            ),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    let mut spans = None;
    while spans.is_none() {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
        spans = items.iter().find_map(|item| match &item.body {
            ItemBody::Event(event) if matches!(event.content, ItemContent::Text { .. }) => {
                Some((event.mentions.clone(), event.formatted.clone()))
            }
            _ => None,
        });
    }

    let (spans, html) = spans.expect("the message arrived");
    assert!(
        html.is_some_and(|html| html.contains("matrix.to/#/@bob:example.org")),
        "the formatted body is lost"
    );
    assert_eq!(
        spans,
        [
            Mention {
                target: MentionTarget::User("@bob:example.org".to_owned()),
                start: 3,
                end: 6,
            },
            Mention {
                target: MentionTarget::Room,
                start: 11,
                end: 16,
            },
        ]
    );
}

#[tokio::test]
async fn a_mention_written_as_a_markdown_link_reads_as_the_name() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(
                f.text_html(
                    "[@bob:example.org](https://matrix.to/#/@bob:example.org) hi",
                    "<a href=\"https://matrix.to/#/@bob:example.org\">@bob:example.org</a> hi",
                )
                .event_id(event_id!("$1")),
            ),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    let mut shown = None;
    while shown.is_none() {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
        shown = items.iter().find_map(|item| match &item.body {
            ItemBody::Event(event) => match &event.content {
                ItemContent::Text { body } => Some((body.clone(), event.mentions.clone())),
                _ => None,
            },
            _ => None,
        });
    }

    let (body, mentions) = shown.expect("the message arrived");
    assert_eq!(body, "@bob:example.org hi");
    assert_eq!(
        mentions,
        [Mention {
            target: MentionTarget::User("@bob:example.org".to_owned()),
            start: 0,
            end: 16,
        }]
    );
}

#[tokio::test]
async fn a_known_sender_profile_gives_the_avatar() {
    use matrix_sdk::ruma::mxc_uri;

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let alice = user_id!("@alice:example.org");
    let f = EventFactory::new().room(room_id).sender(alice);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_state_event(
                    f.member(alice)
                        .display_name("Alice Example")
                        .avatar_url(mxc_uri!("mxc://example.org/alice")),
                )
                .add_timeline_event(f.text_msg("hello").event_id(event_id!("$1"))),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &photon_client::CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    let mut avatars = Vec::new();
    while avatars.is_empty() {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
        avatars = items
            .iter()
            .filter_map(|i| match &i.body {
                ItemBody::Event(e) if e.sender.display_name.is_some() => {
                    Some(e.sender.avatar.clone())
                }
                _ => None,
            })
            .collect();
    }
    assert_eq!(
        avatars,
        vec![Some(photon_client::Media::plain(
            "mxc://example.org/alice"
        ))]
    );
}

/// Open a timeline on a room whose history continues before the synced events, so paginating
/// back must ask the homeserver; `page` is what it answers.
async fn paginate_with(page: RoomMessagesResponseTemplate) -> bool {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .set_timeline_limited()
                .set_timeline_prev_batch("t1")
                .add_timeline_event(f.text_msg("recent").event_id(event_id!("$2"))),
        )
        .await;
    server.mock_room_messages().ok(page).mount().await;
    let handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    handle.paginate_back(10).await.expect("paginates")
}

#[tokio::test]
async fn paginating_back_reports_when_the_start_of_the_room_is_reached() {
    let f = EventFactory::new()
        .room(room_id!("!room:example.org"))
        .sender(user_id!("@alice:example.org"));
    let older = f
        .text_msg("older")
        .event_id(event_id!("$1"))
        .into_raw_timeline();
    let page = RoomMessagesResponseTemplate::default().events(vec![older]);
    assert!(
        paginate_with(page).await,
        "no end token means the start was reached"
    );
}

#[tokio::test]
async fn paginating_back_reports_when_there_is_more_history() {
    let f = EventFactory::new()
        .room(room_id!("!room:example.org"))
        .sender(user_id!("@alice:example.org"));
    let older = f
        .text_msg("older")
        .event_id(event_id!("$1"))
        .into_raw_timeline();
    let page = RoomMessagesResponseTemplate::default()
        .events(vec![older])
        .end_token("t0");
    assert!(
        !paginate_with(page).await,
        "an end token means there is more"
    );
}

#[tokio::test]
async fn debug_names_the_room_and_the_session() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    let id = CorrelationId::new();
    let handle = TimelineHandle::open(&room, &id).await.expect("opens");
    let shown = format!("{handle:?}");
    assert!(shown.contains("TimelineHandle"), "{shown}");
    assert!(shown.contains("!room:example.org"), "{shown}");
    assert!(shown.contains(&id.to_string()), "{shown}");
    let sender = format!("{:?}", handle.sender());
    assert!(sender.contains("TimelineSender"), "{sender}");
    assert!(sender.contains("!room:example.org"), "{sender}");
}

#[tokio::test]
async fn live_timeline_maps_text_and_keeps_order() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let alice = user_id!("@alice:example.org");
    let f = EventFactory::new().room(room_id).sender(alice);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("one").event_id(event_id!("$1")))
                .add_timeline_event(f.notice("two").event_id(event_id!("$2")))
                .add_timeline_event(f.emote("three").event_id(event_id!("$3"))),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &photon_client::CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    let contents = |items: &[TimelineItem]| -> Vec<ItemContent> {
        items
            .iter()
            .filter_map(|i| match &i.body {
                ItemBody::Event(e) => Some(e.content.clone()),
                _ => None,
            })
            .collect()
    };
    while contents(&items).len() < 3 {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
    }
    assert_eq!(
        contents(&items),
        vec![
            ItemContent::Text { body: "one".into() },
            ItemContent::Notice { body: "two".into() },
            ItemContent::Emote {
                body: "three".into()
            },
        ]
    );
    let first = items.iter().find_map(|i| match &i.body {
        ItemBody::Event(e) => Some(e),
        _ => None,
    });
    let first = first.expect("an event");
    assert_eq!(
        first.event_ref,
        EventRef::Remote {
            event_id: "$1".into()
        }
    );
    assert_eq!(first.sender.user_id, "@alice:example.org");
    assert_eq!(first.decryption, Decryption::Plain);
}

#[tokio::test]
async fn the_room_timeline_counts_a_threads_replies_on_its_root_and_leaves_them_out() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let thread_root = event_id!("$root");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let latest = f
        .text_msg("second")
        .event_id(event_id!("$r2"))
        .in_thread(thread_root, event_id!("$r1"))
        .into_raw();
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(
                    f.text_msg("start")
                        .event_id(thread_root)
                        .with_bundled_thread_summary(latest, 2, false),
                )
                .add_timeline_event(
                    f.text_msg("first")
                        .event_id(event_id!("$r1"))
                        .in_thread(thread_root, thread_root),
                ),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    let threads = |items: &[TimelineItem]| -> Vec<(Option<String>, u32)> {
        items
            .iter()
            .filter_map(|i| match &i.body {
                ItemBody::Event(e) => Some((e.thread_root.clone(), e.thread_replies)),
                _ => None,
            })
            .collect()
    };
    while threads(&items).is_empty() {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
    }
    assert_eq!(
        threads(&items),
        vec![(None, 2)],
        "the reply stays in its thread"
    );
}

#[tokio::test]
async fn a_thread_shows_its_root_and_replies_and_sends_into_the_thread() {
    let server = MatrixMockServer::new().await;
    let client = server
        .client_builder()
        .on_builder(|builder| {
            builder.with_threading_support(ThreadingSupport::Enabled {
                with_subscriptions: false,
            })
        })
        .build()
        .await;
    let room_id = room_id!("!room:example.org");
    let thread_root = event_id!("$root");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    server
        .mock_room_event()
        .match_event_id()
        .ok(f.text_msg("start").event_id(thread_root).into())
        .mount()
        .await;
    server
        .mock_room_relations()
        .match_target_event(thread_root.to_owned())
        .ok(RoomRelationsResponseTemplate::default().events(vec![
            f.text_msg("first")
                .event_id(event_id!("$r1"))
                .in_thread(thread_root, thread_root)
                .into_raw(),
        ]))
        .mount()
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;
    let room = server.sync_joined_room(&client, room_id).await;

    let mut handle =
        TimelineHandle::open_thread(&room, thread_root.as_str(), &CorrelationId::new())
            .await
            .expect("opens the thread");
    handle.send_text("second").await.expect("queued");
    let mut mirror = ListMirror::default();
    for _ in 0..500 {
        mirror.sync(&mut handle.updates).expect("fits");
        let events: Vec<_> = mirror
            .items()
            .iter()
            .filter_map(|i| match &i.body {
                ItemBody::Event(e) => Some((e.content.clone(), e.thread_root.clone())),
                _ => None,
            })
            .collect();
        if events.len() == 3 {
            let text = |body: &str| ItemContent::Text { body: body.into() };
            let in_root = Some("$root".to_owned());
            assert_eq!(
                events,
                vec![
                    (text("start"), None),
                    (text("first"), in_root.clone()),
                    (text("second"), in_root),
                ]
            );
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the thread never showed its root, its reply and the sent reply");
}

/// A room's own timeline leaves out the replies in its threads, so whoever changes one must ask
/// the thread's.
#[tokio::test]
async fn a_reply_in_a_thread_is_reacted_to_through_the_threads_own_timeline() {
    let server = MatrixMockServer::new().await;
    let client = server
        .client_builder()
        .on_builder(|builder| {
            builder.with_threading_support(ThreadingSupport::Enabled {
                with_subscriptions: false,
            })
        })
        .build()
        .await;
    let room_id = room_id!("!room:example.org");
    let thread_root = event_id!("$root");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let start = f.text_msg("start").event_id(thread_root).into();
    let reply = f
        .text_msg("first")
        .event_id(event_id!("$r1"))
        .in_thread(thread_root, thread_root)
        .into_raw();
    let page = RoomRelationsResponseTemplate::default().events(vec![reply]);
    server.mock_room_event().match_event_id().ok(start).mount().await;
    let relations = server.mock_room_relations();
    relations.match_target_event(thread_root.to_owned()).ok(page).mount().await;
    server.mock_room_state_encryption().plain().mount().await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;
    let room = server.sync_joined_room(&client, room_id).await;
    let id = CorrelationId::new();
    let of_room = TimelineHandle::open(&room, &id).await.expect("opens");
    let of_thread = TimelineHandle::open_thread(&room, thread_root.as_str(), &id)
        .await
        .expect("opens the thread");
    let (of_room, of_thread) = (of_room.sender(), of_thread.sender());

    assert!(!of_room.has("$r1").await);
    assert!(of_thread.has("$r1").await);
    assert!(!of_thread.has("not an id").await);
    of_room
        .toggle_reaction("$r1", "👍")
        .await
        .expect_err("not in the room's timeline");
    of_thread.toggle_reaction("$r1", "👍").await.expect("reacts");
}

#[tokio::test]
async fn opening_a_thread_names_a_bad_event_id() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    let error = TimelineHandle::open_thread(&room, "not-an-event", &CorrelationId::new())
        .await
        .expect_err("refused");
    assert!(
        matches!(&error, TimelineError::InvalidEventId { event_id, .. } if event_id == "not-an-event"),
        "{error:?}"
    );
}

#[tokio::test]
async fn sent_message_is_a_local_echo_then_sent_under_one_item_id() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let room = server.sync_joined_room(&client, room_id).await;
    server.mock_room_state_encryption().plain().mount().await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;

    let mut handle = TimelineHandle::open(&room, &photon_client::CorrelationId::new())
        .await
        .expect("opens");
    let mut mirror = ListMirror::default();
    handle.send_text("hello there").await.expect("queued");

    let mut echo_id: Option<String> = None;
    let mut last_state = None;
    for _ in 0..500 {
        mirror.sync(&mut handle.updates).expect("fits");
        if let Some(item) = mirror.items().iter().find(|i| {
            matches!(&i.body, ItemBody::Event(e)
                if e.content == ItemContent::Text { body: "hello there".into() })
        }) {
            echo_id.get_or_insert_with(|| item.id.clone());
            assert_eq!(
                Some(&item.id),
                echo_id.as_ref(),
                "the item id never changes"
            );
            last_state = event(item).send_state.clone();
            if last_state == Some(SendState::Sent) {
                assert_eq!(
                    event(item).event_ref,
                    EventRef::Remote {
                        event_id: "$sent".into()
                    }
                );
                return;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the message never reached Sent; last state {last_state:?}");
}

/// The send state of the message `body`, once the timeline shows it.
fn send_state_of(mirror: &ListMirror<TimelineItem>, body: &str) -> Option<SendState> {
    mirror.items().iter().find_map(|item| match &item.body {
        ItemBody::Event(e) if e.content == (ItemContent::Text { body: body.into() }) => {
            e.send_state.clone()
        }
        _ => None,
    })
}

/// The transaction id of the message `body` once its send has failed, and why it did.
async fn failed(handle: &mut TimelineHandle, mirror: &mut ListMirror<TimelineItem>, body: &str) -> (String, SendFailure) {
    for _ in 0..500 {
        mirror.sync(&mut handle.updates).expect("fits");
        let found = mirror.items().iter().find_map(|item| match &item.body {
            ItemBody::Event(e) if e.content == (ItemContent::Text { body: body.into() }) => {
                match (&e.event_ref, &e.send_state) {
                    (
                        EventRef::LocalEcho { transaction_id },
                        Some(SendState::Failed { reason }),
                    ) => Some((transaction_id.clone(), *reason)),
                    _ => None,
                }
            }
            _ => None,
        });
        if let Some(found) = found {
            return found;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("{body:?} never showed Failed");
}

/// A client whose homeserver refuses the first message, "too big", for its size and takes the
/// rest as `$sent`, with that failure already showing. The transaction id is the message's.
async fn with_a_refused_message() -> (
    MatrixMockServer,
    matrix_sdk::Client,
    TimelineHandle,
    ListMirror<TimelineItem>,
    String,
) {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_room_send()
        .error_too_large()
        .up_to_n_times(1)
        .mount()
        .await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut mirror = ListMirror::default();
    handle.send_text("too big").await.expect("queued");
    let (transaction_id, reason) = failed(&mut handle, &mut mirror, "too big").await;
    assert_eq!(reason, SendFailure::TooLarge);
    (server, client, handle, mirror, transaction_id)
}

/// The bodies of the sends the homeserver was asked for, in order.
async fn sends(server: &MatrixMockServer) -> Vec<String> {
    server
        .server()
        .received_requests()
        .await
        .expect("requests are recorded")
        .iter()
        .filter(|request| request.url.path().contains("/send/m.room.message/"))
        .map(|request| {
            let body: serde_json::Value = request.body_json().expect("JSON");
            body["body"].as_str().expect("a body").to_owned()
        })
        .collect()
}

#[tokio::test]
async fn a_retried_message_goes_out_once_before_the_ones_written_after_it() {
    let (server, _client, mut handle, mut mirror, transaction_id) = with_a_refused_message().await;
    handle.send_text("later").await.expect("queued");

    handle
        .sender()
        .retry_send(&transaction_id)
        .await
        .expect("tried again");

    all_sent_in(&mut handle, &mut mirror, &["too big", "later"]).await;
    assert_eq!(sends(&server).await, ["too big", "too big", "later"]);
    let again = handle.sender().retry_send(&transaction_id).await;
    assert!(
        matches!(again, Err(TimelineError::NotQueued { .. })),
        "{again:?}"
    );
}

#[tokio::test]
async fn a_deleted_unsent_message_is_gone_and_lets_the_next_one_out() {
    let (server, _client, mut handle, mut mirror, transaction_id) = with_a_refused_message().await;
    handle.send_text("later").await.expect("queued");

    handle
        .sender()
        .delete_unsent(&transaction_id)
        .await
        .expect("deleted");

    for _ in 0..500 {
        mirror.sync(&mut handle.updates).expect("fits");
        if send_state_of(&mirror, "later") == Some(SendState::Sent) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(send_state_of(&mirror, "too big"), None);
    assert_eq!(sends(&server).await, ["too big", "later"]);
}

/// A room opened afresh finds the message in the store, as after a restart: the error is then
/// the SDK's stored summary, and the new timeline has its own handles.
#[tokio::test]
async fn a_timeline_opened_later_still_says_why_and_can_retry() {
    let (server, client, handle, _, _) = with_a_refused_message().await;
    drop(handle);
    let room = client
        .get_room(room_id!("!room:example.org"))
        .expect("the room");
    let mut reopened = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut mirror = ListMirror::default();

    let (transaction_id, reason) = failed(&mut reopened, &mut mirror, "too big").await;
    assert_eq!(reason, SendFailure::TooLarge);
    reopened
        .sender()
        .retry_send(&transaction_id)
        .await
        .expect("tried again");
    all_sent_in(&mut reopened, &mut mirror, &["too big"]).await;
    assert_eq!(sends(&server).await, ["too big", "too big"]);
}

#[tokio::test]
async fn an_unsent_file_can_be_retried_and_deleted() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_authenticated_media_config()
        .ok_default()
        .mount()
        .await;
    server.mock_upload().error_too_large().mount().await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut mirror = ListMirror::default();
    handle
        .sender()
        .send_file("notes.txt", b"hello".to_vec(), MediaDetails::default(), Some("From today"), None)
        .await
        .expect("queued");

    let mut last = None;
    for attempt in 0..2 {
        for _ in 0..500 {
            mirror.sync(&mut handle.updates).expect("fits");
            last = mirror.items().iter().find_map(|item| match &item.body {
                ItemBody::Event(e) if matches!(e.content, ItemContent::File { .. }) => {
                    Some((e.event_ref.clone(), e.send_state.clone()))
                }
                _ => None,
            });
            if matches!(&last, Some((_, Some(SendState::Failed { .. })))) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let Some((EventRef::LocalEcho { transaction_id }, Some(SendState::Failed { reason }))) =
            last.clone()
        else {
            panic!("the file never showed Failed on try {attempt}: {last:?}");
        };
        assert_eq!(reason, SendFailure::TooLarge);
        let sender = handle.sender();
        if attempt == 0 {
            sender.retry_send(&transaction_id).await.expect("tried again");
            // The row says it is being sent before the second refusal arrives.
            mirror.sync(&mut handle.updates).expect("fits");
        } else {
            sender.delete_unsent(&transaction_id).await.expect("deleted");
        }
    }
    for _ in 0..500 {
        mirror.sync(&mut handle.updates).expect("fits");
        if !mirror.items().iter().any(|item| matches!(&item.body, ItemBody::Event(_))) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the deleted file is still shown");
}

/// The percents the timeline showed for the only file in `diffs`, in order.
fn upload_steps(diffs: &[ListDiff<TimelineItem>]) -> Vec<u8> {
    let step = |diff: &ListDiff<TimelineItem>| match diff {
        ListDiff::Set { value, .. } => match &value.body {
            ItemBody::Event(event) => match event.send_state {
                Some(SendState::Uploading { percent }) => Some(percent),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    diffs.iter().filter_map(step).collect()
}

#[tokio::test]
async fn a_large_file_is_shown_going_up_once_for_each_percent() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    client.send_queue().enable_upload_progress(true);
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_authenticated_media_config()
        .ok_default()
        .mount()
        .await;
    server
        .mock_upload()
        .ok(matrix_sdk::ruma::mxc_uri!("mxc://example.org/large"))
        .mount()
        .await;
    server.mock_room_send().ok(event_id!("$file")).mount().await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    handle
        .sender()
        .send_file("large.bin", vec![0; 8_000_000], MediaDetails::default(), None, None)
        .await
        .expect("queued");

    let mut diffs = Vec::new();
    let sent = |diff: &ListDiff<TimelineItem>| {
        matches!(diff, ListDiff::Set { value, .. }
            if matches!(&value.body, ItemBody::Event(event)
                if event.send_state == Some(SendState::Sent)))
    };
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while !diffs.iter().any(sent) {
            while let Some(batch) = handle.updates.try_next() {
                diffs.extend(batch);
            }
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the file is sent");
    let steps = upload_steps(&diffs);
    assert!(!steps.is_empty(), "the upload never showed how far it was");
    assert!(
        steps.is_sorted_by(|step, next| step < next),
        "a step was repeated: {steps:?}"
    );
}

/// Queue `first` while the homeserver answers every send with a 500, and wait until the SDK
/// has given up on it: after its own retries it disables the room's send queue.
async fn send_during_an_outage(
    server: &MatrixMockServer,
    client: &matrix_sdk::Client,
    handle: &TimelineHandle,
    first: &str,
) {
    let mut errors = client.send_queue().subscribe_errors();
    let outage = server.mock_room_send().error500().mount_as_scoped().await;
    handle.send_text(first).await.expect("queued");
    let error = tokio::time::timeout(std::time::Duration::from_mins(1), errors.recv())
        .await
        .expect("the send queue reports the failed send")
        .expect("the error channel is open");
    assert!(
        error.is_recoverable,
        "a 500 is a passing failure: {error:?}"
    );
    drop(outage);
}

/// Wait until every message in `bodies` shows as sent.
async fn all_sent(handle: &mut TimelineHandle, bodies: &[&str]) {
    all_sent_in(handle, &mut ListMirror::default(), bodies).await;
}

/// [`all_sent`] for a timeline whose earlier updates are already in `mirror`.
async fn all_sent_in(
    handle: &mut TimelineHandle,
    mirror: &mut ListMirror<TimelineItem>,
    bodies: &[&str],
) {
    let mut states = Vec::new();
    for _ in 0..1500 {
        mirror.sync(&mut handle.updates).expect("fits");
        states = bodies
            .iter()
            .map(|body| send_state_of(mirror, body))
            .collect();
        if states.iter().all(|state| *state == Some(SendState::Sent)) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("{bodies:?} never all reached Sent; last states {states:?}");
}

#[tokio::test]
async fn messages_stuck_by_an_outage_are_sent_once_sync_is_back() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let room = server.sync_joined_room(&client, room_id).await;
    server.mock_room_state_encryption().plain().mount().await;
    let (status, sync_status) = tokio::sync::watch::channel(SyncStatus::Offline);
    let _watch = SendQueueWatch::start(&client, sync_status, &CorrelationId::new());
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");

    send_during_an_outage(&server, &client, &handle, "during the outage").await;
    server
        .mock_room_send()
        .ok(event_id!("$first"))
        .up_to_n_times(1)
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(event_id!("$second"))
        .mount()
        .await;
    handle.send_text("after it").await.expect("queued");
    status.send(SyncStatus::Running).expect("the watch listens");

    all_sent(&mut handle, &["during the outage", "after it"]).await;
}

#[tokio::test]
async fn a_send_that_failed_while_sync_kept_running_is_tried_again_after_a_wait() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let room = server.sync_joined_room(&client, room_id).await;
    server.mock_room_state_encryption().plain().mount().await;
    // Sync never notices: only sending hit the bad moment.
    let (_status, sync_status) = tokio::sync::watch::channel(SyncStatus::Running);
    let _watch = SendQueueWatch::start(&client, sync_status, &CorrelationId::new());
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");

    send_during_an_outage(&server, &client, &handle, "hiccup").await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;

    all_sent(&mut handle, &["hiccup"]).await;
}

fn signed_in(client: matrix_sdk::Client) -> SignedIn {
    SignedIn {
        session: AccountSession::new(
            SessionMeta {
                user_id: "@me:example.org".into(),
                device_id: "DEVICE".into(),
                homeserver: "https://example.org".into(),
                auth_kind: AuthKind::Password,
                oauth_client_id: None,
            },
            SessionSecrets {
                access_token: "token".into(),
                refresh_token: None,
                store_passphrase: Vec::new(),
            },
        ),
        client,
        session_id: CorrelationId::new(),
        missed_keys: photon_client::MissedKeys::default(),
        push_rules: photon_client::PushRules::default(),
    }
}

#[tokio::test]
async fn open_by_id_opens_a_joined_room_and_sends() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("hi").event_id(event_id!("$1"))),
        )
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;
    let account = signed_in(client);

    let mut handle = TimelineHandle::open_by_id(&account, room_id.as_str(), &account.session_id, photon_client::Replies::default())
        .await
        .expect("opens by id");
    handle.send_text("yo").await.expect("queued");
    let mut mirror = ListMirror::default();
    for _ in 0..500 {
        mirror.sync(&mut handle.updates).expect("fits");
        let bodies: Vec<_> = mirror
            .items()
            .iter()
            .filter_map(|i| match &i.body {
                ItemBody::Event(e) => Some(e.content.clone()),
                _ => None,
            })
            .collect();
        if bodies.len() == 2 {
            assert_eq!(bodies[0], ItemContent::Text { body: "hi".into() });
            assert_eq!(bodies[1], ItemContent::Text { body: "yo".into() });
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the timeline never showed both messages");
}

#[tokio::test]
async fn open_by_id_names_a_missing_room_and_a_bad_id() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let account = signed_in(client);
    let missing = TimelineHandle::open_by_id(&account, "!nope:example.org", &account.session_id, photon_client::Replies::default())
        .await
        .expect_err("no such room");
    assert!(
        matches!(&missing, TimelineError::UnknownRoom { room_id } if room_id == "!nope:example.org"),
        "{missing:?}"
    );
    let bad = TimelineHandle::open_by_id(&account, "not a room id", &account.session_id, photon_client::Replies::default())
        .await
        .expect_err("not an id");
    assert!(
        matches!(bad, TimelineError::InvalidRoomId { .. }),
        "{bad:?}"
    );
}

#[tokio::test]
async fn open_by_id_within_waits_for_a_room_the_first_sync_brings() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!late:example.org");
    server.mock_room_state_encryption().plain().mount().await;
    let account = signed_in(client.clone());

    let open = TimelineHandle::open_by_id_within(
        &account,
        room_id.as_str(),
        &account.session_id,
        photon_client::Replies::default(),
        std::time::Duration::from_secs(30),
    );
    let sync = async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        server
            .sync_room(&client, JoinedRoomBuilder::new(room_id))
            .await;
    };
    let (opened, ()) = tokio::join!(open, sync);
    opened.expect("opens once the room has synced");
}

#[tokio::test]
async fn open_by_id_within_gives_up_on_a_room_that_never_comes() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let account = signed_in(client);
    let missing = TimelineHandle::open_by_id_within(
        &account,
        "!nope:example.org",
        &account.session_id,
        photon_client::Replies::default(),
        std::time::Duration::from_millis(100),
    )
    .await
    .expect_err("no such room");
    assert!(
        matches!(&missing, TimelineError::UnknownRoom { room_id } if room_id == "!nope:example.org"),
        "{missing:?}"
    );
}

#[test]
fn text_item_helper_is_plain() {
    assert_eq!(event(&text_item("x", "y")).decryption, Decryption::Plain);
}

#[tokio::test]
async fn a_reply_names_the_message_it_answers() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new().room(room_id);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(
                    f.text_msg("lunch?")
                        .sender(user_id!("@bob:example.org"))
                        .event_id(event_id!("$ask")),
                )
                .add_timeline_event(
                    f.text_msg("yes")
                        .sender(user_id!("@alice:example.org"))
                        .event_id(event_id!("$answer"))
                        .reply_to(event_id!("$ask")),
                ),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut mirror = ListMirror::default();
    for _ in 0..500 {
        mirror.sync(&mut handle.updates).expect("fits");
        let reply = mirror.items().iter().find_map(|i| match &i.body {
            ItemBody::Event(e) if e.content == ItemContent::Text { body: "yes".into() } => {
                Some(e.in_reply_to.clone())
            }
            _ => None,
        });
        if let Some(Some(quote)) = reply
            && quote.quoted.is_some()
        {
            assert_eq!(quote.event_id, "$ask");
            let quoted = quote.quoted.expect("checked");
            assert_eq!(quoted.sender.user_id, "@bob:example.org");
            assert_eq!(
                quoted.content,
                ItemContent::Text {
                    body: "lunch?".into()
                }
            );
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the reply never named the message it answers");
}

#[tokio::test]
async fn a_sent_reply_answers_the_message_it_was_sent_to() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@bob:example.org"));
    server.mock_room_state_encryption().plain().mount().await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("lunch?").event_id(event_id!("$ask"))),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    handle
        .sender()
        .send_reply("yes", "$ask")
        .await
        .expect("queued");
    let mut mirror = ListMirror::default();
    for _ in 0..500 {
        mirror.sync(&mut handle.updates).expect("fits");
        let reply = mirror.items().iter().find_map(|i| match &i.body {
            ItemBody::Event(e) if e.content == ItemContent::Text { body: "yes".into() } => {
                e.in_reply_to.clone()
            }
            _ => None,
        });
        if let Some(quote) = reply {
            assert_eq!(quote.event_id, "$ask");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the sent reply never named the message it answers");
}

#[tokio::test]
async fn a_reply_to_something_that_is_not_an_event_id_is_refused() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    let handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let error = handle
        .sender()
        .send_reply("yes", "not an id")
        .await
        .expect_err("refused");
    assert!(
        matches!(error, TimelineError::InvalidEventId { .. }),
        "{error:?}"
    );
}

/// Syncs `events` into one joined room and waits until `found` picks something out of the
/// mapped timeline.
async fn first_mapped<T>(
    builder: JoinedRoomBuilder,
    mut found: impl FnMut(&photon_client::EventItem) -> Option<T>,
) -> T {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server.sync_room(&client, builder).await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut mirror = ListMirror::default();
    for _ in 0..500 {
        mirror.sync(&mut handle.updates).expect("fits");
        let hit = mirror.items().iter().find_map(|i| match &i.body {
            ItemBody::Event(e) => found(e),
            _ => None,
        });
        if let Some(hit) = hit {
            return hit;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the timeline never showed the item");
}

#[tokio::test]
async fn an_image_keeps_the_size_its_sender_gave() {
    use matrix_sdk::ruma::events::room::ImageInfo;
    use matrix_sdk::ruma::events::room::message::{
        ImageMessageEventContent, MessageType, RoomMessageEventContent,
    };
    use matrix_sdk::ruma::{UInt, mxc_uri};

    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@bob:example.org"));
    let mut info = ImageInfo::new();
    info.width = Some(UInt::from(640_u32));
    info.height = Some(UInt::from(480_u32));
    let image = ImageMessageEventContent::plain(
        "cat.png".to_owned(),
        mxc_uri!("mxc://example.org/cat").to_owned(),
    )
    .info(Some(Box::new(info)));
    let builder = JoinedRoomBuilder::new(room_id).add_timeline_event(
        f.event(RoomMessageEventContent::new(MessageType::Image(image)))
            .event_id(event_id!("$cat")),
    );

    let size = first_mapped(builder, |e| match &e.content {
        ItemContent::Image { width, height, .. } => Some((*width, *height)),
        _ => None,
    })
    .await;

    assert_eq!(size, (Some(640), Some(480)));
}

#[tokio::test]
async fn an_edited_message_shows_its_new_text_marked_edited() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;

    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@bob:example.org"));
    let builder = JoinedRoomBuilder::new(room_id)
        .add_timeline_event(f.text_msg("helo").event_id(event_id!("$first")))
        .add_timeline_event(
            f.text_msg("* hello")
                .edit(
                    event_id!("$first"),
                    RoomMessageEventContentWithoutRelation::text_plain("hello"),
                )
                .event_id(event_id!("$fix")),
        );

    let edited = first_mapped(builder, |e| {
        (e.content
            == ItemContent::Text {
                body: "hello".into(),
            })
        .then_some(e.edited)
    })
    .await;

    assert!(edited);
}

#[tokio::test]
async fn an_unedited_message_is_not_marked_edited() {
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@bob:example.org"));
    let builder = JoinedRoomBuilder::new(room_id)
        .add_timeline_event(f.text_msg("hello").event_id(event_id!("$first")));

    let edited = first_mapped(builder, |e| {
        (e.content
            == ItemContent::Text {
                body: "hello".into(),
            })
        .then_some(e.edited)
    })
    .await;

    assert!(!edited);
}

#[tokio::test]
async fn a_reply_names_the_quoted_senders_display_name() {
    let room_id = room_id!("!room:example.org");
    let bob = user_id!("@bob:example.org");
    let f = EventFactory::new().room(room_id);
    let builder = JoinedRoomBuilder::new(room_id)
        .add_state_event(f.member(bob).sender(bob).display_name("Bob Example"))
        .add_timeline_event(f.text_msg("lunch?").sender(bob).event_id(event_id!("$ask")))
        .add_timeline_event(
            f.text_msg("yes")
                .sender(user_id!("@alice:example.org"))
                .event_id(event_id!("$answer"))
                .reply_to(event_id!("$ask")),
        );

    let name = first_mapped(builder, |e| {
        e.in_reply_to
            .as_ref()
            .and_then(|quote| quote.quoted.as_ref())
            .and_then(|quoted| quoted.sender.display_name.clone())
    })
    .await;

    assert_eq!(name, "Bob Example");
}

#[tokio::test]
async fn reacting_editing_or_deleting_an_event_not_in_the_timeline_fails() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    let handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let sender = handle.sender();

    let reaction = sender
        .toggle_reaction("$missing", "👍")
        .await
        .expect_err("not in the timeline");
    let edit = sender
        .edit("$missing", "new text")
        .await
        .expect_err("not in the timeline");
    let redact = sender
        .redact("$missing", None)
        .await
        .expect_err("not in the timeline");

    assert!(
        matches!(reaction, TimelineError::React { .. }),
        "{reaction:?}"
    );
    assert!(matches!(edit, TimelineError::Edit { .. }), "{edit:?}");
    assert!(matches!(redact, TimelineError::Redact { .. }), "{redact:?}");
}

#[tokio::test]
async fn the_pager_debug_names_its_room() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    let handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");

    let shown = format!("{:?}", handle.pager());

    assert!(shown.starts_with("TimelinePager"), "{shown}");
    assert!(shown.contains("!room:example.org"), "{shown}");
}

/// Mirror `handle`'s updates until `done` holds for the items, or panic with `what`.
async fn mirror_until(
    handle: &mut TimelineHandle,
    what: &str,
    done: impl Fn(&[TimelineItem]) -> bool,
) -> Vec<TimelineItem> {
    let mut mirror = ListMirror::default();
    for _ in 0..500 {
        mirror.sync(&mut handle.updates).expect("fits");
        if done(mirror.items()) {
            return mirror.items().to_vec();
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("{what}");
}

#[tokio::test]
async fn a_message_that_mentions_this_account_is_highlighted() {
    use matrix_sdk::ruma::events::Mentions;
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                // Push rules need this account's own membership to judge a mention.
                .add_state_event(EventFactory::new().room(room_id).member(me.clone()))
                .add_timeline_event(f.text_msg("lunch?").event_id(event_id!("$plain")))
                .add_timeline_event(
                    f.text_msg("over to you")
                        .mentions(Mentions::with_user_ids([me]))
                        .event_id(event_id!("$mention")),
                ),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let highlights = |items: &[TimelineItem]| -> Vec<(String, bool)> {
        items
            .iter()
            .filter_map(|i| match &i.body {
                ItemBody::Event(e) => match &e.event_ref {
                    EventRef::Remote { event_id } => Some((event_id.clone(), e.highlighted)),
                    EventRef::LocalEcho { .. } => None,
                },
                _ => None,
            })
            .collect()
    };
    let items = mirror_until(&mut handle, "both messages never showed", |items| {
        highlights(items).len() == 2
    })
    .await;
    assert_eq!(
        highlights(&items),
        vec![("$plain".to_owned(), false), ("$mention".to_owned(), true)]
    );
}

#[tokio::test]
async fn the_read_marker_sits_where_the_user_stopped_reading() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("read").event_id(event_id!("$1")))
                .add_timeline_event(f.text_msg("new").event_id(event_id!("$2")))
                .add_account_data(f.fully_read(event_id!("$1"))),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let shape = |items: &[TimelineItem]| -> Vec<String> {
        items
            .iter()
            .filter_map(|i| match &i.body {
                ItemBody::Event(e) => match &e.event_ref {
                    EventRef::Remote { event_id } => Some(event_id.clone()),
                    EventRef::LocalEcho { .. } => None,
                },
                ItemBody::ReadMarker => Some("marker".to_owned()),
                _ => None,
            })
            .collect()
    };
    let items = mirror_until(&mut handle, "the read marker never showed", |items| {
        shape(items).len() == 3
    })
    .await;
    assert_eq!(shape(&items), vec!["$1", "marker", "$2"]);
}

#[tokio::test]
async fn marking_read_moves_the_receipt_and_the_fully_read_marker_in_one_request() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("one").event_id(event_id!("$1")))
                .add_timeline_event(f.text_msg("two").event_id(event_id!("$2"))),
        )
        .await;
    server
        .mock_send_read_markers()
        .ok()
        .mock_once()
        .mount()
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    mirror_until(&mut handle, "the messages never showed", |items| {
        items
            .iter()
            .filter(|i| matches!(i.body, ItemBody::Event(_)))
            .count()
            == 2
    })
    .await;

    assert!(
        handle.sender().mark_read(false).await.expect("sent"),
        "a receipt went out"
    );

    let requests = server
        .server()
        .received_requests()
        .await
        .expect("requests are recorded");
    let markers = requests
        .iter()
        .find(|request| request.url.path().ends_with("/read_markers"))
        .expect("one read_markers request");
    let body: serde_json::Value = serde_json::from_slice(&markers.body).expect("json");
    assert_eq!(body["m.fully_read"], "$2", "{body}");
    assert_eq!(body["m.read"], "$2", "{body}");
}

/// The bodies of the messages the client sent, oldest first.
async fn sent_bodies(server: &MatrixMockServer) -> Vec<serde_json::Value> {
    server
        .server()
        .received_requests()
        .await
        .expect("recording is on")
        .iter()
        .filter(|received| {
            received.method.as_str() == "PUT" && received.url.path().contains("/send/")
        })
        .map(|received| received.body_json().expect("a JSON body"))
        .collect()
}

/// The bodies of the messages sent, once there are `count`.
async fn sent_once(server: &MatrixMockServer, count: usize) -> Vec<serde_json::Value> {
    for _ in 0..500 {
        let sent = sent_bodies(server).await;
        if sent.len() >= count {
            return sent;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("{count} messages were not sent");
}

#[tokio::test]
async fn a_room_link_goes_by_the_rooms_alias_or_the_servers_of_its_members() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let sender = user_id!("@bob:example.org");
    let named = room_id!("!named:example.org");
    let bare = room_id!("!bare:example.org");
    let events = EventFactory::new().sender(sender);
    server.mock_room_state_encryption().plain().mount().await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(named).add_state_event(
                events.canonical_alias(
                    Some(matrix_sdk::ruma::room_alias_id!("#general:example.org").to_owned()),
                    Vec::new(),
                ),
            ),
        )
        .await;
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(bare)
                .add_state_event(events.member(user_id!("@ann:far.example"))),
        )
        .await;
    let handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");

    let body = "#General or #Bare";
    let link = |id: &str, start, end| Mention {
        target: MentionTarget::RoomLink(format!("https://matrix.to/#/{id}")),
        start,
        end,
    };
    handle
        .sender()
        .send_mentioning(body, &[link(named.as_str(), 0, 8), link(bare.as_str(), 12, 17)])
        .await
        .expect("queued");

    let sent = sent_once(&server, 1).await;
    let html = sent[0]["formatted_body"].as_str().expect("html");
    assert!(
        html.contains("general:example.org\">#General</a>") && !html.contains("!named"),
        "{html}"
    );
    assert!(
        html.contains("!bare:example.org?via=far.example\">#Bare</a>"),
        "{html}"
    );
}

#[tokio::test]
async fn an_edit_keeps_the_room_links_still_in_its_text() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let own = client.user_id().expect("signed in").to_owned();
    let original = || {
        EventFactory::new()
            .room(room_id)
            .sender(&own)
            .text_html(
                "see #General and #Old",
                "see <a href=\"https://matrix.to/#/!g:example.org?via=a.org\">#General</a> and \
                 <a href=\"https://matrix.to/#/!o:example.org\">#Old</a>",
            )
            .event_id(event_id!("$orig"))
    };
    server
        .mock_room_event()
        .match_event_id()
        .ok(original().into())
        .mount()
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    server.mock_room_send().ok(event_id!("$edit")).mount().await;
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(original()),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    while !items
        .iter()
        .any(|item| matches!(&item.body, ItemBody::Event(_)))
    {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
    }

    handle
        .sender()
        .edit("$orig", "go to #General")
        .await
        .expect("edit sent");

    let sent = sent_once(&server, 1).await;
    assert_eq!(
        sent[0]["m.new_content"]["formatted_body"],
        "go to <a href=\"https://matrix.to/#/!g:example.org?via=a.org\">#General</a>"
    );
}

#[tokio::test]
async fn an_edit_keeps_the_mentions_still_in_its_text_and_pings_nobody_again() {
    use matrix_sdk::ruma::events::Mentions;

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let own = client.user_id().expect("signed in").to_owned();
    let alice = user_id!("@alice:example.org");
    let bob = user_id!("@bob:example.org");
    let original = || {
        EventFactory::new()
            .room(room_id)
            .sender(&own)
            .text_html(
                "hi Alice and Bob",
                "hi <a href=\"https://matrix.to/#/@alice:example.org\">Alice</a> and \
             <a href=\"https://matrix.to/#/@bob:example.org\">Bob</a>",
            )
            .mentions(Mentions::with_user_ids([alice.to_owned(), bob.to_owned()]))
            .event_id(event_id!("$orig"))
    };
    server
        .mock_room_event()
        .match_event_id()
        .ok(original().into())
        .mount()
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    server.mock_room_send().ok(event_id!("$edit")).mount().await;
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(original()),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    while !items
        .iter()
        .any(|item| matches!(&item.body, ItemBody::Event(_)))
    {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
    }

    handle
        .sender()
        .edit("$orig", "hi Bob, Alicea")
        .await
        .expect("edit sent");
    let mut sent = Vec::new();
    for _ in 0..500 {
        sent = sent_bodies(&server).await;
        if !sent.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    let [edit] = sent.as_slice() else {
        panic!("one edit is sent: {sent:?}");
    };
    let new_content = &edit["m.new_content"];
    assert_eq!(new_content["body"], "hi Bob, Alicea");
    assert_eq!(
        new_content["m.mentions"],
        serde_json::json!({ "user_ids": ["@bob:example.org"] }),
        "{edit}"
    );
    let html = new_content["formatted_body"].as_str().expect("html");
    assert!(
        html.contains(">Bob</a>") && !html.contains("alice"),
        "{html}"
    );
    assert_eq!(edit["m.mentions"], serde_json::json!({}), "{edit}");
}

/// The first text message's body and mentioned texts in a room where Alice wrote Bob's bare
/// user id, once `done` holds for the body. Bob's member event arrives by `known` or by fetch.
async fn bare_id_mention(known: bool, done: &str) -> (Vec<String>, Vec<String>) {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let bob = user_id!("@bob:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let bob_joined = || f.member(bob).display_name("Bob B");
    server
        .mock_get_members()
        .ok(if known { vec![] } else { vec![bob_joined().into()] })
        .mount()
        .await;
    let mut joined = JoinedRoomBuilder::new(room_id).add_timeline_event(
        f.text_html(
            "hi @bob:example.org!",
            "hi <a href=\"https://matrix.to/#/@bob:example.org\">@bob:example.org</a>!",
        )
        .event_id(event_id!("$1")),
    );
    if known {
        joined = joined.add_state_event(bob_joined());
    }
    let room = server.sync_room(&client, joined).await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    let mut bodies: Vec<String> = Vec::new();
    loop {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
        let shown = items.iter().find_map(|item| match &item.body {
            ItemBody::Event(event) => match &event.content {
                ItemContent::Text { body } => Some((body.clone(), event.mentions.clone())),
                _ => None,
            },
            _ => None,
        });
        let Some((body, mentions)) = shown else {
            continue;
        };
        bodies.push(body.clone());
        if body == done {
            let texts = mentions
                .iter()
                .map(|m| body.get(m.start..m.end).expect("on the text").to_owned())
                .collect();
            return (bodies, texts);
        }
    }
}

#[tokio::test]
async fn a_mention_written_as_a_user_id_shows_the_known_members_name() {
    let (bodies, mentions) = bare_id_mention(true, "hi Bob B!").await;
    assert_eq!(bodies, ["hi Bob B!"]);
    assert_eq!(mentions, ["Bob B"]);
}

#[tokio::test]
async fn a_mention_of_someone_not_loaded_yet_is_named_once_the_members_are_fetched() {
    let (bodies, mentions) = bare_id_mention(false, "hi Bob B!").await;
    assert_eq!(
        bodies.first().map(String::as_str),
        Some("hi @bob:example.org!")
    );
    assert_eq!(mentions, ["Bob B"]);
}

#[tokio::test]
async fn an_edit_keeps_a_mention_shown_by_name_that_was_sent_as_a_user_id() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let own = client.user_id().expect("signed in").to_owned();
    let bob = user_id!("@bob:example.org");
    let f = EventFactory::new().room(room_id).sender(&own);
    let original = || {
        f.text_html(
            "hi @bob:example.org",
            "hi <a href=\"https://matrix.to/#/@bob:example.org\">@bob:example.org</a>",
        )
        .mentions(Mentions::with_user_ids([bob.to_owned()]))
        .event_id(event_id!("$orig"))
    };
    server
        .mock_room_event()
        .match_event_id()
        .ok(original().into())
        .mount()
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    server.mock_room_send().ok(event_id!("$edit")).mount().await;
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_state_event(f.member(bob).display_name("Bob B"))
                .add_timeline_event(original()),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items: Vec<TimelineItem> = Vec::new();
    while !items
        .iter()
        .any(|item| matches!(&item.body, ItemBody::Event(_)))
    {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
    }

    handle
        .sender()
        .edit("$orig", "hello Bob B")
        .await
        .expect("edit sent");
    let mut sent = Vec::new();
    for _ in 0..500 {
        sent = sent_bodies(&server).await;
        if !sent.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let edit = sent.first().expect("the edit went out");
    assert_eq!(
        edit["m.new_content"]["m.mentions"]["user_ids"][0], "@bob:example.org",
        "{edit}"
    );
}

/// The bodies of the texts in `items`, in order.
fn texts(items: &[TimelineItem]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Event(event) => match &event.content {
                ItemContent::Text { body } => Some(body.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_timeline_opened_at_an_event_shows_it_among_its_neighbours_and_pages_on() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    server.sync_joined_room(&client, room_id).await;
    let target = f
        .text_msg("target")
        .event_id(event_id!("$target"))
        .into_event();
    server
        .mock_room_event()
        .match_event_id()
        .ok(target.clone())
        .mount()
        .await;
    server
        .mock_room_event_context()
        .match_event_id()
        .ok(RoomContextResponseTemplate::new(target)
            .events_before(vec![f.text_msg("before").event_id(event_id!("$before")).into_event()])
            .events_after(vec![f.text_msg("after").event_id(event_id!("$after")).into_event()])
            .start("older")
            .end("newer"))
        .mount()
        .await;
    server
        .mock_room_messages()
        .match_from("newer")
        .ok(RoomMessagesResponseTemplate::default()
            .events(vec![f.text_msg("newest").event_id(event_id!("$newest"))]))
        .mock_once()
        .mount()
        .await;
    let signed_in = signed_in(client);

    let (mut handle, thread_root) = TimelineHandle::open_at(
        &signed_in,
        room_id.as_str(),
        "$target",
        &signed_in.session_id,
    )
    .await
    .expect("opens");

    assert_eq!(thread_root, None);
    let mut items: Vec<TimelineItem> = Vec::new();
    apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
    assert_eq!(texts(&items), ["before", "target", "after"]);

    let reached_end = handle.pager().paginate_forward(10).await.expect("pages");
    assert!(reached_end, "the last page has no token for more");
    while texts(&items).len() < 4 {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
    }
    assert_eq!(texts(&items), ["before", "target", "after", "newest"]);
}

#[tokio::test]
async fn a_timeline_opened_at_a_thread_reply_is_around_the_threads_root() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    server.sync_joined_room(&client, room_id).await;
    let reply = f
        .text_msg("reply")
        .event_id(event_id!("$reply"))
        .in_thread(event_id!("$root"), event_id!("$root"));
    server
        .mock_room_event()
        .match_event_id()
        .ok(reply.into_event())
        .mount()
        .await;
    server
        .mock_room_event_context()
        .match_event_id()
        .ok(RoomContextResponseTemplate::new(
            f.text_msg("root").event_id(event_id!("$root")).into_event(),
        ))
        .mount()
        .await;
    let signed_in = signed_in(client);

    let (mut handle, thread_root) = TimelineHandle::open_at(
        &signed_in,
        room_id.as_str(),
        "$reply",
        &signed_in.session_id,
    )
    .await
    .expect("opens");

    assert_eq!(thread_root.as_deref(), Some("$root"));
    let mut items: Vec<TimelineItem> = Vec::new();
    apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
    assert_eq!(texts(&items), ["root"]);
}

#[tokio::test]
async fn a_timeline_is_not_opened_at_an_event_the_homeserver_does_not_give() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    server.sync_joined_room(&client, room_id).await;
    let signed_in = signed_in(client);
    let open = async |event_id: &str| {
        TimelineHandle::open_at(
            &signed_in,
            room_id.as_str(),
            event_id,
            &signed_in.session_id,
        )
        .await
        .map(drop)
    };

    assert!(matches!(
        open("$nowhere").await,
        Err(TimelineError::FindEvent { .. })
    ));
    assert!(matches!(
        open("not an event").await,
        Err(TimelineError::InvalidEventId { .. })
    ));
}

#[tokio::test]
async fn a_sent_file_answers_the_message_it_was_sent_to() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@bob:example.org"));
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_authenticated_media_config()
        .ok_default()
        .mount()
        .await;
    server
        .mock_upload()
        .ok(matrix_sdk::ruma::mxc_uri!("mxc://example.org/notes"))
        .mount()
        .await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("the notes?").event_id(event_id!("$ask"))),
        )
        .await;
    let handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let sender = handle.sender();

    sender
        .send_file("notes.txt", b"hello".to_vec(), MediaDetails::default(), None, Some("$ask"))
        .await
        .expect("queued");

    for _ in 0..500 {
        let requests = server
            .server()
            .received_requests()
            .await
            .expect("requests are recorded");
        if let Some(sent) = requests
            .iter()
            .find(|request| request.url.path().contains("/send/m.room.message/"))
        {
            let body: serde_json::Value = sent.body_json().expect("JSON");
            assert_eq!(body["msgtype"], "m.file");
            assert_eq!(body["m.relates_to"]["m.in_reply_to"]["event_id"], "$ask");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the file was never sent");
}

#[tokio::test]
async fn a_picture_and_a_video_say_what_they_are_before_they_are_loaded() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_authenticated_media_config()
        .ok_default()
        .mount()
        .await;
    server
        .mock_upload()
        .ok(matrix_sdk::ruma::mxc_uri!("mxc://example.org/sent"))
        .mount()
        .await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;
    let handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let sender = handle.sender();
    let details = MediaDetails {
        size: Some((640, 480)),
        length: Some(std::time::Duration::from_millis(2500)),
        poster: None,
    };
    for name in ["cat.png", "trip.mp4", "song.mp3", "notes.txt"] {
        let still = Poster {
            jpeg: vec![7; 9],
            width: 64,
            height: 48,
        };
        let details = MediaDetails {
            poster: (name == "trip.mp4").then_some(still),
            ..details.clone()
        };
        sender
            .send_file(name, b"hello".to_vec(), details, None, None)
            .await
            .expect("queued");
    }

    let mut infos = Vec::new();
    for _ in 0..500 {
        let requests = server.server().received_requests().await;
        infos = requests
            .expect("requests are recorded")
            .iter()
            .filter(|request| request.url.path().contains("/send/m.room.message/"))
            .map(|request| request.body_json::<serde_json::Value>().expect("JSON")["info"].clone())
            .collect();
        if infos.len() == 4 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        infos,
        [
            serde_json::json!({"mimetype": "image/png", "size": 5, "w": 640, "h": 480}),
            serde_json::json!({
                "mimetype": "video/mp4", "size": 5, "w": 640, "h": 480, "duration": 2500,
                "thumbnail_url": "mxc://example.org/sent",
                "thumbnail_info": {"mimetype": "image/jpeg", "size": 9, "w": 64, "h": 48},
            }),
            serde_json::json!({"mimetype": "audio/mpeg", "size": 5, "duration": 2500}),
            serde_json::json!({"mimetype": "text/plain", "size": 5}),
        ]
    );
}

#[tokio::test]
async fn a_file_cannot_answer_something_that_is_no_event() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    let handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let sent = handle
        .sender()
        .send_file("notes.txt", b"hello".to_vec(), MediaDetails::default(), None, Some("no event"))
        .await;
    assert!(
        matches!(sent, Err(TimelineError::InvalidEventId { .. })),
        "{sent:?}"
    );
}

#[tokio::test]
async fn reopening_a_held_timeline_starts_it_again_and_follows_the_room() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("before").event_id(event_id!("$1"))),
        )
        .await;
    let first = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");

    let mut again = first
        .reopen(Replies::InTheirThreads, &MissedKeys::default())
        .expect("the same live timeline")
        .await;
    drop(first);

    let batch = next_batch(&mut again.updates).await;
    assert!(
        matches!(batch.first(), Some(ListDiff::Reset { .. })),
        "a view that forgot the room needs all of it: {batch:?}"
    );
    let mut items = Vec::new();
    apply_diffs(&mut items, batch).expect("fits");
    assert_eq!(texts(&items), ["before"]);

    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("after").event_id(event_id!("$2"))),
        )
        .await;
    for _ in 0..500 {
        if texts(&items) == ["before", "after"] {
            break;
        }
        apply_diffs(&mut items, next_batch(&mut again.updates).await).expect("fits");
    }
    assert_eq!(texts(&items), ["before", "after"]);
    assert!(
        again
            .reopen(Replies::InTheirThreads, &MissedKeys::default())
            .is_some(),
        "a reopened timeline can be reopened"
    );
}

#[tokio::test]
async fn only_a_live_timeline_with_the_same_replies_is_reopened() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("root").event_id(event_id!("$1"))),
        )
        .await;
    let keys = MissedKeys::default();
    let live = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    assert!(live.reopen(Replies::InTheRoomToo, &keys).is_none());

    let thread = TimelineHandle::open_thread(&room, "$1", &CorrelationId::new())
        .await
        .expect("opens");
    assert!(thread.reopen(Replies::InTheirThreads, &keys).is_none());
}
