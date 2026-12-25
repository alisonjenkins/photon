//! The room features of spec 021 against a real homeserver, with nothing faked but the keyring:
//! what one person does is looked at from another's client, or from a second device.
//!
//! It needs the homeserver of `test-env`, so it is ignored by default: run
//! `just test-homeserver`.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::panic)]

mod homeserver;

use std::time::Duration;

use homeserver::Person;
use photon_api::RoomId;
use photon_api::addresses::AddressEdit;
use photon_api::addresses::AddressFailure;
use photon_api::edit_room::RoomEdit;
use photon_api::explore::ExploreApi;
use photon_api::ignore::IgnoreApi;
use photon_api::invite::InviteApi;
use photon_api::invite_block::InviteBlockApi;
use photon_api::join::JoinApi;
use photon_api::join::Requests;
use photon_api::join_requests::Answer;
use photon_api::join_requests::JoinRequestsApi;
use photon_api::jump::JumpApi;
use photon_api::leave::LeaveApi;
use photon_api::moderation::ModerationStep;
use photon_api::moderation::RoomRole;
use photon_api::moderation::RoomStanding;
use photon_api::people::PeopleApi;
use photon_api::removed::RemovedApi;
use photon_api::room_access::JoinChoice;
use photon_api::room_access::WhoJoins;
use photon_api::room_info::RoomInfoApi;
use photon_api::room_menu::DropAt;
use photon_api::room_menu::RoomMenuApi;
use photon_api::room_menu::RoomTag;
use photon_api::rooms::Membership;
use photon_api::rooms::RoomKind;
use photon_api::rooms::RoomPrivacy;
use photon_api::rooms::RoomRow;
use photon_api::rooms::RoomsApi;
use photon_api::rooms::UnreadBadge;
use photon_api::space_folders::RailPart;
use photon_api::space_folders::SpaceFoldersApi;
use photon_api::timeline::OutgoingMessage;
use photon_api::timeline::TimelineApi;
use photon_api::unread_from::UnreadFromApi;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn favourites_dragged_into_an_order_have_it_on_every_device() {
    let ana = Person::new("ana").await;
    let mut rooms = Vec::new();
    for name in ["One", "Two", "Three"] {
        let room = ana.make(name, RoomPrivacy::Private, &[]).await;
        ana.tag(&room, RoomTag::Favourite).await;
        rooms.push(room);
    }
    let [one, two, three] = rooms.as_slice() else {
        panic!("three rooms");
    };
    let all = [one, two, three];
    let before = ana.order(&all);
    let (first, last) = (
        before.first().expect("three"),
        before.last().expect("three"),
    );

    ana.core
        .drop_room(&ana.session, last, first, DropAt::Above)
        .expect("it can go there")
        .await
        .expect("the order is saved");

    let after = [last, first, before.get(1).expect("three")].map(Clone::clone);
    let done = |me: &Person| (me.order(&all) == after).then_some(());
    ana.sees("the new order", done).await;
    ana.elsewhere().await.sees("the new order", done).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_heading_and_the_archive_are_the_same_on_every_device() {
    let ana = Person::new("ana").await;
    let plans = ana.make("Plans", RoomPrivacy::Private, &[]).await;
    let old = ana.make("Old", RoomPrivacy::Private, &[]).await;
    ana.core.open_room_menu(&plans);
    ana.core
        .set_own_section(&ana.session, Some("Holidays"))
        .expect("the heading changes")
        .await;
    ana.core.open_room_menu(&old);
    ana.core
        .archive_room(&ana.session, true)
        .expect("the room is archived")
        .await;

    let other = ana.elsewhere().await;
    for device in [&ana, &other] {
        device
            .sees_room("the heading", &plans, |row| {
                row.own_section.as_deref() == Some("Holidays")
            })
            .await;
        device
            .sees_room("the archived room", &old, |row| row.archived)
            .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn spaces_dragged_into_an_order_have_it_on_every_device() {
    let ana = Person::new("ana").await;
    let work = ana.make_space("Work", RoomPrivacy::Private, &[]).await;
    let games = ana.make_space("Games", RoomPrivacy::Private, &[]).await;
    let club = ana.make_space("Club", RoomPrivacy::Private, &[]).await;
    let all = [&work, &games, &club];
    let before = ana.order(&all);
    let (first, last) = (
        before.first().expect("three"),
        before.last().expect("three"),
    );
    let part = |space: &RoomId| RailPart::Space(space.clone());
    let running = ana.elsewhere().await;
    for space in all {
        running.joined(space).await;
    }

    ana.core
        .drop_on_rail(&ana.session, &part(last), &part(first), DropAt::Above)
        .expect("it can go there")
        .await
        .expect("the order is saved");

    let after = [last, first, before.get(1).expect("three")].map(Clone::clone);
    let done = |me: &Person| (me.order(&all) == after).then_some(());
    ana.sees("the new order", done).await;
    running.sees("the new order", done).await;
    ana.elsewhere().await.sees("the new order", done).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn members_of_a_space_find_its_rooms_and_join_them_all() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let space = ana.make_space("Club", RoomPrivacy::Private, &[&bo]).await;
    let chat = ana.make("Chat", RoomPrivacy::Private, &[]).await;
    let news = ana.make("News", RoomPrivacy::Private, &[]).await;
    for room in [&chat, &news] {
        ana.put_in(&space, room).await;
        ana.edit(room, vec![RoomEdit::JoinsFrom(vec![space.clone()])])
            .await;
        ana.sees_info("the space's members", room, |info| {
            let access = info.access.as_ref();
            access.is_some_and(|access| access.joins == WhoJoins::SpaceMembers)
        })
        .await;
    }
    bo.accept(&space).await;
    bo.sees("both rooms in the space", |bo| {
        let row = bo.row(&space)?;
        let RoomKind::Space { children } = &row.kind else {
            return None;
        };
        (children.len() == 2).then_some(())
    })
    .await;

    bo.core
        .explore_space(&bo.session, space.clone())
        .expect("the space's rooms are listed")
        .await;
    let listed = bo.core.exploring().snapshot();
    let names: Vec<_> = listed
        .as_ref()
        .as_ref()
        .expect("the list is open")
        .rooms
        .iter()
        .map(|room| room.name.to_string())
        .collect();
    assert_eq!(names, ["Chat", "News"]);
    bo.core
        .join_listed(&bo.session)
        .expect("there are rooms to join")
        .await;

    bo.joined(&chat).await;
    bo.joined(&news).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn an_invite_says_who_sent_it_and_their_invites_can_be_refused_for_good() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let shared = ana.make("Garden", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&shared).await;
    let first = ana.make("Shed", RoomPrivacy::Private, &[&bo]).await;
    let second = ana.make("Pond", RoomPrivacy::Private, &[&bo]).await;
    let invited = |row: &RoomRow| row.membership == Membership::Invited;
    bo.sees_room("the first invite", &first, invited).await;
    bo.sees_room("the second invite", &second, invited).await;

    bo.core
        .open_room(&bo.session, first.clone())
        .await
        .expect("the invite opens");
    let from = bo
        .core
        .rooms()
        .snapshot()
        .inviter
        .clone()
        .expect("who sent it");
    assert_eq!(from.user, ana.user);
    let rooms: Vec<_> = from.shared.iter().map(ToString::to_string).collect();
    assert_eq!(rooms, ["Garden"]);

    bo.core.read_ignored(&bo.session).await;
    bo.core
        .refuse_invites_from(&bo.session, ana.user.clone())
        .await
        .expect("the invites are refused");
    let gone = |me: &Person| (me.row(&first).is_none() && me.row(&second).is_none()).then_some(());
    bo.sees("the invites gone", gone).await;
    assert_eq!(bo.core.ignored().snapshot().ignores(&ana.user), Some(true));
    let third = ana.make("Fence", RoomPrivacy::Private, &[&bo]).await;
    let other = bo.elsewhere().await;
    other.joined(&shared).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    for device in [&bo, &other] {
        device.core.poll_room_list(&device.session);
        assert_eq!(device.row(&third), None, "an ignored person's invite shows");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn someone_who_asks_is_let_in() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Quiet", RoomPrivacy::Private, &[]).await;
    ana.edit(&room, vec![RoomEdit::Joins(JoinChoice::Asking)])
        .await;
    let name = format!("quiet{}", ana.name);
    ana.info(&room).await;
    let added = ana.change_address(AddressEdit::Add(name.clone())).await;
    assert!(added, "{:?}", ana.core.room_info().snapshot());
    let address = format!("#{name}:localhost");

    let card = |bo: &Person| {
        bo.core
            .joining()
            .snapshot()
            .as_ref()
            .clone()
            .expect("the card")
    };
    bo.core
        .look_up_room(&bo.session, &address)
        .expect("it is an address")
        .await;
    let found = card(&bo).room.unwrap_or_else(|| panic!("{:?}", card(&bo)));
    assert_eq!((found.room, found.requests), (room.clone(), Requests::Open));
    bo.core
        .ask_to_join(&bo.session, "Hello, it's me")
        .expect("they can ask")
        .await;
    assert!(card(&bo).can_take_back(), "{:?}", card(&bo));

    let mut asked = Vec::new();
    for _ in 0..40 {
        asked = ana.info(&room).await.requests.people.to_vec();
        if !asked.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(asked.len(), 1, "the request does not show");
    ana.core
        .answer_request(&ana.session, &bo.user, Answer::LetIn)
        .expect("ana may answer")
        .await;

    bo.accept(&room).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_public_room_is_found_and_joined_and_people_are_found_by_name() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let name = format!("Square {}", ana.name);
    let room = ana.make(&name, RoomPrivacy::Public, &[]).await;
    ana.sees_info("the name", &room, |info| *info.name == *name)
        .await;
    // The homeserver lists a room only once it has such an address.
    let failed = || {
        let info = ana.core.room_info().snapshot();
        info.as_ref()
            .as_ref()
            .and_then(|info| info.addresses.failure)
    };
    assert!(!ana.change_address(AddressEdit::List(true)).await);
    assert_eq!(failed(), Some(AddressFailure::Refused));
    let address = AddressEdit::Add(format!("listed-{}", ana.name));
    assert!(ana.change_address(address).await, "{:?}", failed());
    assert!(
        ana.change_address(AddressEdit::List(true)).await,
        "{:?}",
        failed()
    );

    bo.core.browse_rooms(&bo.session, &ana.name).await;
    let found = bo.core.exploring().snapshot();
    let found = found.as_ref().as_ref().expect("the list is open");
    assert_eq!(found.rooms.len(), 1, "{found:?}");
    let address = found.rooms.first().expect("one").address.to_string();
    bo.core
        .look_up_room(&bo.session, &address)
        .expect("it is an address")
        .await;
    let joined = bo.core.confirm_join(&bo.session).expect("anyone can join");
    assert_eq!(joined.await, Some(room.clone()));
    bo.joined(&room).await;

    bo.core
        .find_people(&bo.session, &ana.name)
        .expect("a search")
        .await;
    let people = bo.core.people().snapshot();
    assert!(
        people.people.iter().any(|person| person.user == ana.user),
        "{people:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_ban_from_a_whole_space_reaches_its_rooms_and_can_be_lifted() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let space = ana.make_space("Club", RoomPrivacy::Private, &[&bo]).await;
    let chat = ana.make("Chat", RoomPrivacy::Private, &[&bo]).await;
    let news = ana.make("News", RoomPrivacy::Private, &[&bo]).await;
    for room in [&chat, &news] {
        ana.put_in(&space, room).await;
    }
    for room in [&space, &chat, &news] {
        bo.accept(room).await;
    }
    ana.sees("both rooms in the space", |ana| {
        let row = ana.row(&space)?;
        matches!(&row.kind, RoomKind::Space { children } if children.len() == 2).then_some(())
    })
    .await;

    ana.moderate(&bo.user, &chat, ModerationStep::BanEverywhere)
        .await;
    bo.sees("every room gone", |bo| {
        [&chat, &news]
            .iter()
            .all(|room| bo.row(room).is_none())
            .then_some(())
    })
    .await;
    assert_eq!(
        ana.place_of(&bo.user, &news).await.standing,
        RoomStanding::Banned
    );

    ana.moderate(&bo.user, &chat, ModerationStep::UnbanEverywhere)
        .await;
    for room in [&chat, &news] {
        assert_eq!(
            ana.place_of(&bo.user, room).await.standing,
            RoomStanding::Away
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_role_is_given_and_a_room_handed_over_before_leaving() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Boat", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;
    let role = ModerationStep::SetRole(RoomRole::Moderator);
    ana.moderate(&bo.user, &room, role).await;
    bo.sees_room("the powers of a moderator", &room, |row| {
        row.moderate.is_some()
    })
    .await;

    ana.core
        .ask_leave(&ana.session, room.clone())
        .expect("the card opens")
        .await;
    ana.core
        .hand_over(&ana.session, &bo.user)
        .expect("bo can be the next admin")
        .await;
    let card = ana.core.leaving().snapshot();
    let card = card.as_ref().as_ref().expect("the card is open");
    assert_eq!(card.failure, None);
    assert!(card.new_admin.is_some(), "{card:?}");
    ana.core
        .confirm_leave(&ana.session)
        .expect("ana may leave")
        .await
        .expect("ana leaves");
    ana.sees("the room gone", |ana| {
        ana.row(&room).is_none().then_some(())
    })
    .await;
    let standing = bo.place_of(&bo.user, &room).await.standing;
    assert_eq!(standing, RoomStanding::Role(RoomRole::Admin));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn an_invite_from_the_room_panel_arrives() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Kitchen", RoomPrivacy::Private, &[]).await;
    ana.info(&room).await;
    let sent = ana
        .core
        .invite(&ana.session, bo.user.clone(), "")
        .expect("ana may invite");
    assert!(sent.await, "{:?}", ana.core.room_info().snapshot());
    bo.accept(&room).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_room_marked_unread_from_a_message_is_unread_everywhere_until_it_is_read() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Notes", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;
    ana.opens(&room).await;
    for words in ["one", "two", "three"] {
        ana.says(words).await;
    }
    let other = bo.elsewhere().await;
    bo.opens(&room).await;
    bo.reads("three").await;
    let from = bo.reads("two").await;
    let read = |row: &RoomRow| row.unread == UnreadBadge::None;
    bo.core.open_room_menu(&room);
    if let Some(marked) = bo.core.mark_room_read(&bo.session) {
        marked.await;
    }
    for device in [&bo, &other] {
        device.sees_room("the room read", &room, read).await;
    }

    let marked = bo
        .core
        .mark_unread_from(&bo.session, &from)
        .expect("the message is on screen");
    assert!(marked.await);
    for device in [&bo, &other] {
        device
            .sees_room("the room unread", &room, |row| !read(row))
            .await;
    }

    other.core.open_room_menu(&room);
    other
        .core
        .mark_room_read(&other.session)
        .expect("it is unread")
        .await;
    for device in [&other, &bo] {
        device.sees_room("the room read again", &room, read).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn someone_removed_hears_why_and_their_messages_can_go() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Boat", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;
    ana.opens(&room).await;
    bo.opens(&room).await;
    for words in ["buy this", "and this"] {
        bo.says(words).await;
        ana.reads(words).await;
    }

    ana.moderate(&bo.user, &room, ModerationStep::DeleteMessages)
        .await;
    ana.sees("the messages gone", |ana| {
        let timeline = ana.core.timeline().snapshot();
        let left = timeline.rows.iter().any(|row| row.body.contains("this"));
        (!left).then_some(())
    })
    .await;

    ana.moderate(&bo.user, &room, ModerationStep::Remove).await;
    let told = bo
        .sees("that they were removed", |bo| {
            bo.core.removed().snapshot().first().cloned()
        })
        .await;
    assert_eq!(told.room, room);
    assert_eq!(told.reason.as_deref(), Some("a test"));
    assert!(told.line.contains("Boat"), "{}", told.line);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn an_account_that_refuses_invites_gets_none() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Kitchen", RoomPrivacy::Private, &[]).await;
    let invite = || async {
        ana.info(&room).await;
        let sent = ana.core.invite(&ana.session, bo.user.clone(), "");
        sent.expect("ana may invite").await
    };
    bo.core.read_invite_block(&bo.session).await;
    bo.core
        .block_invites(&bo.session, true)
        .expect("nothing else is changing it")
        .await;
    assert!(!invite().await, "the homeserver took the invite");

    bo.core
        .block_invites(&bo.session, false)
        .expect("nothing else is changing it")
        .await;
    assert!(invite().await, "{:?}", ana.core.room_info().snapshot());
    bo.accept(&room).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn an_answered_message_far_back_is_shown_and_left_again_for_its_reply() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Notes", RoomPrivacy::Public, &[&bo]).await;
    ana.opens(&room).await;
    ana.says("the question").await;
    let question = ana.reads("the question").await;
    for nth in 0..60 {
        ana.says(&format!("message {nth}")).await;
    }
    let answer = OutgoingMessage {
        in_reply_to: Some(question.clone()),
        ..OutgoingMessage::text("the answer")
    };
    ana.core
        .send(&ana.session, answer)
        .await
        .expect("it is sent");
    bo.accept(&room).await;
    bo.opens(&room).await;
    let reply = bo.reads("the answer").await;
    let shows = |words: &str| {
        let timeline = bo.core.timeline().snapshot();
        timeline.rows.iter().any(|row| *row.body == *words)
    };
    assert!(!shows("the question"), "too few messages are in between");

    bo.core
        .show_answered(&bo.session, room.clone(), &reply, &question)
        .await
        .expect("it is found");
    assert_eq!(bo.reads("the question").await, question);
    assert!(!shows("the answer"), "too few messages are in between");

    bo.core
        .back_to_reply(&bo.session)
        .expect("there is a way back")
        .await
        .expect("it is found");
    assert_eq!(bo.reads("the answer").await, reply);
}
