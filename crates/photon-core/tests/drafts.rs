//! Drafts through `DraftsApi`, with no Bevy: the contract suite over the fake port, and the
//! edge cases of editing text with mentions in it.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

use elementium_client::fake::FakeClient;
use photon_api::contract::drafts::{DraftsSubject, drafts_contract};
use photon_api::drafts::{
    DraftEdit, DraftError, DraftVm, DraftsApi, MentionPick, MentionSpan, MentionTarget, MentionsVm,
};
use photon_api::session::{BoxFuture, Session, SignedIn};
use photon_api::{DraftId, Observable, UserId};
use photon_core::{Core, FakeCore, FakePort};

struct Fake(FakeCore);

impl Fake {
    fn new() -> Self {
        let (core, _entry) = Core::new(FakePort::new(FakeClient::new()));
        Self(core)
    }
}

impl DraftsApi for Fake {
    fn draft(&self, id: &DraftId) -> DraftVm {
        self.0.draft(id)
    }

    fn edit_draft(&self, id: &DraftId, edit: DraftEdit) -> Result<DraftVm, DraftError> {
        self.0.edit_draft(id, edit)
    }

    fn clear_draft(&self, id: &DraftId) {
        self.0.clear_draft(id);
    }

    fn composer_draft_id(&self, room: &str, thread_root: Option<&str>) -> DraftId {
        self.0.composer_draft_id(room, thread_root)
    }

    fn mentions(&self) -> &Observable<MentionsVm> {
        self.0.mentions()
    }

    fn mention_caret(
        &self,
        s: &Session<SignedIn>,
        id: &DraftId,
        caret: usize,
    ) -> Option<BoxFuture<()>> {
        self.0.mention_caret(s, id, caret)
    }

    fn pick_mention(&self, id: &DraftId, target: &MentionTarget) -> Option<MentionPick> {
        self.0.pick_mention(id, target)
    }

    fn outgoing_mentions(&self, id: &DraftId) -> Vec<MentionSpan> {
        self.0.outgoing_mentions(id)
    }

    fn outgoing(&self, id: &DraftId) -> Option<photon_api::drafts::OutgoingDraft> {
        self.0.outgoing(id)
    }

    fn attach(
        &self,
        id: &DraftId,
        attachment: photon_api::drafts::DraftAttachment,
    ) -> photon_api::drafts::DraftVm {
        self.0.attach(id, attachment)
    }

    fn discard_attachment(&self, id: &DraftId) -> photon_api::drafts::DraftVm {
        self.0.discard_attachment(id)
    }

    fn reply_to(
        &self,
        id: &DraftId,
        event: &photon_api::EventId,
    ) -> Option<photon_api::drafts::ReplyVm> {
        self.0.reply_to(id, event)
    }

    fn reply(&self, id: &DraftId) -> Option<photon_api::drafts::ReplyVm> {
        self.0.reply(id)
    }

    fn cancel_reply(&self, id: &DraftId) {
        self.0.cancel_reply(id);
    }

    fn reply_sent(&self, id: &DraftId, answered: &photon_api::EventId) {
        self.0.reply_sent(id, answered);
    }
}

impl DraftsSubject for Fake {
    fn user(&self, name: &str) -> UserId {
        UserId::new(format!("@{name}:example.org"))
    }
}

#[test]
fn the_fake_core_passes_the_drafts_contract() {
    let result = drafts_contract(Fake::new);
    assert!(
        result.is_ok(),
        "{}",
        result.err().map(|f| f.to_string()).unwrap_or_default()
    );
}

#[test]
fn a_thread_keeps_its_own_draft_apart_from_its_room() {
    let core = Fake::new();
    let room = core.composer_draft_id("!a:example.org", None);
    let thread = core.composer_draft_id("!a:example.org", Some("$1"));
    core.edit_draft(&room, DraftEdit::ReplaceAll("for the room".into()))
        .expect("edit");
    assert_eq!(
        &*core.draft(&thread).text,
        "",
        "the room's draft must not enter the thread"
    );
    core.edit_draft(&thread, DraftEdit::ReplaceAll("for the thread".into()))
        .expect("edit");
    assert_eq!(&*core.draft(&room).text, "for the room");
    assert_eq!(&*core.draft(&thread).text, "for the thread");
}

#[test]
fn an_unsent_draft_stays_with_its_room() {
    let core = Fake::new();
    let (a, b) = (
        core.composer_draft_id("!a:example.org", None),
        core.composer_draft_id("!b:example.org", None),
    );
    core.edit_draft(&a, DraftEdit::ReplaceAll("half a thought".into()))
        .expect("edit");
    assert_eq!(&*core.draft(&b).text, "");
    core.edit_draft(&b, DraftEdit::ReplaceAll("release notes".into()))
        .expect("edit");
    assert_eq!(&*core.draft(&a).text, "half a thought");
    assert_eq!(&*core.draft(&b).text, "release notes");
}

#[test]
fn multibyte_text_edits_on_character_boundaries() {
    let core = Fake::new();
    let id = DraftId::CreateRoomTopic;
    core.edit_draft(&id, DraftEdit::ReplaceAll("日本語".into()))
        .expect("edit");
    let draft = core
        .edit_draft(&id, DraftEdit::DeleteRange { start: 3, end: 6 })
        .expect("delete the middle character");
    assert_eq!(&*draft.text, "日語");
}

#[test]
fn debug_output_never_shows_the_text() {
    let core = Fake::new();
    core.edit_draft(
        &DraftId::SearchQuery,
        DraftEdit::ReplaceAll("a private sentence".into()),
    )
    .expect("edit");
    let shown = format!("{:?}", core.0);
    assert!(!shown.contains("private"), "{shown}");
}

#[test]
fn a_mention_may_sit_beside_another() {
    let core = Fake::new();
    let id = DraftId::SearchQuery;
    core.edit_draft(&id, DraftEdit::ReplaceAll("ab".into()))
        .expect("edit");
    for (start, end, who) in [(1, 2, "b"), (0, 1, "a")] {
        core.edit_draft(
            &id,
            DraftEdit::Mention(MentionSpan {
                start,
                end,
                target: MentionTarget::User(core.user(who)),
            }),
        )
        .expect("mention");
    }
    let starts: Vec<usize> = core.draft(&id).mentions.iter().map(|m| m.start).collect();
    assert_eq!(starts, [0, 1], "spans stay sorted");
}
