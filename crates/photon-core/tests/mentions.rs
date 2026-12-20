//! The mention list through `DraftsApi`, with no Bevy: the contract suite over the fake port.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::cell::Cell;

use elementium_client::RoomMember;
use elementium_client::fake::FakeClient;
use photon_api::contract::mentions::{MentionsSubject, mentions_contract};
use photon_api::drafts::{
    DraftEdit, DraftError, DraftVm, DraftsApi, MentionPick, MentionSpan, MentionTarget, MentionsVm,
};
use photon_api::rooms::RoomsApi;
use photon_api::session::{BoxFuture, Session, SignedIn};
use photon_api::{DraftId, Observable, UserId};
use photon_core::FakeCore;
use support::{USER, block_on, fake_client, fake_core, fresh_signed_in, room_summary};

struct Fake {
    core: FakeCore,
    client: FakeClient,
    rooms: Cell<u32>,
}

impl Fake {
    fn new() -> Self {
        let client = fake_client();
        Self {
            core: fake_core(&client),
            client,
            rooms: Cell::new(0),
        }
    }
}

impl DraftsApi for Fake {
    fn draft(&self, id: &DraftId) -> DraftVm {
        self.core.draft(id)
    }

    fn edit_draft(&self, id: &DraftId, edit: DraftEdit) -> Result<DraftVm, DraftError> {
        self.core.edit_draft(id, edit)
    }

    fn clear_draft(&self, id: &DraftId) {
        self.core.clear_draft(id);
    }

    fn composer_draft_id(&self, room: &str, thread_root: Option<&str>) -> DraftId {
        self.core.composer_draft_id(room, thread_root)
    }

    fn mentions(&self) -> &Observable<MentionsVm> {
        self.core.mentions()
    }

    fn mention_caret(
        &self,
        s: &Session<SignedIn>,
        id: &DraftId,
        caret: usize,
    ) -> Option<BoxFuture<()>> {
        self.core.mention_caret(s, id, caret)
    }

    fn pick_mention(&self, id: &DraftId, target: &MentionTarget) -> Option<MentionPick> {
        self.core.pick_mention(id, target)
    }

    fn outgoing_mentions(&self, id: &DraftId) -> Vec<MentionSpan> {
        self.core.outgoing_mentions(id)
    }

    fn outgoing(&self, id: &DraftId) -> Option<photon_api::drafts::OutgoingDraft> {
        self.core.outgoing(id)
    }

    fn attach(
        &self,
        id: &DraftId,
        attachment: photon_api::drafts::DraftAttachment,
    ) -> photon_api::drafts::DraftVm {
        self.core.attach(id, attachment)
    }

    fn discard_attachment(&self, id: &DraftId) -> photon_api::drafts::DraftVm {
        self.core.discard_attachment(id)
    }

    fn reply_to(
        &self,
        id: &DraftId,
        event: &photon_api::EventId,
    ) -> Option<photon_api::drafts::ReplyVm> {
        self.core.reply_to(id, event)
    }

    fn reply(&self, id: &DraftId) -> Option<photon_api::drafts::ReplyVm> {
        self.core.reply(id)
    }

    fn cancel_reply(&self, id: &DraftId) {
        self.core.cancel_reply(id);
    }

    fn reply_sent(&self, id: &DraftId, answered: &photon_api::EventId) {
        self.core.reply_sent(id, answered);
    }
}

impl MentionsSubject for Fake {
    fn block_on<T>(&self, future: BoxFuture<T>) -> T {
        block_on(future)
    }

    fn signed_in(&self) -> Session<SignedIn> {
        fresh_signed_in(&self.core)
    }

    fn own_user_id(&self) -> String {
        USER.to_owned()
    }

    fn room_with(&self, members: &[(&str, Option<&str>)]) -> String {
        self.room(members, false)
    }

    fn room_notifiable_with(&self, members: &[(&str, Option<&str>)]) -> String {
        let id = self.room(members, true);
        let session = fresh_signed_in(&self.core);
        block_on(self.core.start_room_list(&session)).expect("the room list opens");
        self.core.poll_room_list(&session);
        id
    }

    fn user(&self, id: &str) -> UserId {
        UserId::new(id)
    }
}

impl Fake {
    fn room(&self, members: &[(&str, Option<&str>)], notify_room: bool) -> String {
        let n = self.rooms.get().saturating_add(1);
        self.rooms.set(n);
        let id = format!("!room{n}:example.org");
        let mut list: Vec<RoomMember> = members
            .iter()
            .map(|(user_id, name)| RoomMember {
                power_level: 0,
                user_id: (*user_id).to_owned(),
                display_name: name.map(ToOwned::to_owned),
                avatar: None,
            })
            .collect();
        list.push(RoomMember {
            power_level: 0,
            user_id: USER.to_owned(),
            display_name: Some("Me".to_owned()),
            avatar: None,
        });
        let mut summary = room_summary(&id);
        summary.powers.notify_room = notify_room;
        let _ = self
            .client
            .clone()
            .with_room(summary, Vec::new())
            .with_members(&id, list);
        id
    }
}

#[test]
fn the_fake_core_passes_the_mentions_contract() {
    let result = mentions_contract(Fake::new);
    assert!(
        result.is_ok(),
        "{}",
        result.err().map(|f| f.to_string()).unwrap_or_default()
    );
}
