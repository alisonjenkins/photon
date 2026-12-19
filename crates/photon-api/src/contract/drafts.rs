//! The contract of [`DraftsApi`]: edits, mention spans that follow them, one draft per
//! field, and an attachment that waits on a draft and is sent before its text.

use super::{Contract, Failures, expect_eq};
use std::sync::Arc;

use crate::drafts::{DraftAttachment, DraftEdit, DraftError, DraftsApi, MentionSpan, MentionTarget};
use crate::{DraftId, UserId};

/// A core to test, plus the user ids only the core can build.
pub trait DraftsSubject: DraftsApi {
    /// A user the core accepts in a mention.
    fn user(&self, name: &str) -> UserId;
}

/// Run the checks every `DraftsApi` must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn drafts_contract<C: DraftsSubject>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: DraftsSubject>() -> Contract<C> {
    Contract::new("drafts")
        .check("a_new_draft_is_empty", new_draft_is_empty)
        .check("insert_and_delete_edit_the_text", insert_and_delete)
        .check("replace_all_replaces_the_text", replace_all)
        .check("an_edit_outside_the_text_is_refused", out_of_range)
        .check("an_edit_inside_a_character_is_refused", inside_character)
        .check(
            "a_refused_edit_leaves_the_draft_as_it_was",
            refused_edit_changes_nothing,
        )
        .check(
            "each_field_and_room_keeps_its_own_draft",
            drafts_are_per_field,
        )
        .check("clearing_forgets_text_and_mentions", clear)
        .check("a_mention_follows_text_inserted_before_it", mention_shifts)
        .check("text_inserted_inside_a_mention_drops_it", mention_split)
        .check("deleting_part_of_a_mention_drops_it", mention_deleted)
        .check("mentions_may_not_overlap", mention_overlap)
        .check("replace_all_drops_the_mentions", replace_drops_mentions)
        .check(
            "an_attachment_is_sent_before_the_text",
            attachment_goes_first,
        )
        .check(
            "an_attachment_alone_is_something_to_send",
            attachment_alone,
        )
        .check(
            "an_attachment_outlives_edits_to_the_text",
            attachment_outlives_edits,
        )
        .check(
            "discarding_the_attachment_keeps_the_text",
            discard_keeps_text,
        )
        .check(
            "an_attachment_stays_with_its_own_draft",
            attachment_per_draft,
        )
        .check(
            "a_thread_drafts_attachment_goes_to_its_thread",
            attachment_to_thread,
        )
        .check("clearing_forgets_the_attachment", clear_attachment)
        .check("an_empty_draft_sends_nothing", empty_sends_nothing)
}

fn picture(name: &str) -> DraftAttachment {
    DraftAttachment {
        filename: name.into(),
        bytes: Arc::from(&b"png"[..]),
        preview: None,
    }
}

fn attachment_goes_first<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = subject.composer_draft_id("!a:example.org", None);
    set(subject, &id, " look ")?;
    let shown = subject.attach(&id, picture("shot.png"));
    expect_eq("text kept", &&*shown.text, &" look ")?;
    expect_eq("attached", &shown.attachment, &Some(picture("shot.png")))?;
    let out = subject.outgoing(&id).ok_or("nothing to send")?;
    let file = out.file.ok_or("no file to send")?;
    expect_eq("file name", &file.filename.as_str(), &"shot.png")?;
    expect_eq("file bytes", &file.bytes.as_slice(), &&b"png"[..])?;
    expect_eq("file thread", &file.thread_root, &None)?;
    let message = out.message.ok_or("no text to send")?;
    expect_eq("text", &message.body.as_str(), &"look")
}

fn attachment_alone<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = subject.composer_draft_id("!a:example.org", None);
    let _ = subject.attach(&id, picture("shot.png"));
    let out = subject.outgoing(&id).ok_or("nothing to send")?;
    expect_eq("file", &out.file.is_some(), &true)?;
    expect_eq("no text", &out.message, &None)
}

fn attachment_outlives_edits<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = subject.composer_draft_id("!a:example.org", None);
    let _ = subject.attach(&id, picture("shot.png"));
    set(subject, &id, "hi")?;
    set(subject, &id, "")?;
    expect_eq(
        "after the text emptied",
        &subject.draft(&id).attachment,
        &Some(picture("shot.png")),
    )?;
    let _ = subject.attach(&id, picture("other.png"));
    expect_eq(
        "a second replaces the first",
        &subject.draft(&id).attachment,
        &Some(picture("other.png")),
    )
}

fn discard_keeps_text<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = subject.composer_draft_id("!a:example.org", None);
    set(subject, &id, "hi")?;
    let _ = subject.attach(&id, picture("shot.png"));
    let shown = subject.discard_attachment(&id);
    expect_eq("returned", &shown.attachment, &None)?;
    expect_eq("returned text", &&*shown.text, &"hi")?;
    let draft = subject.draft(&id);
    expect_eq("attachment", &draft.attachment, &None)?;
    expect_eq("text", &&*draft.text, &"hi")?;
    let out = subject.outgoing(&id).ok_or("nothing to send")?;
    expect_eq("no file", &out.file, &None)
}

fn attachment_per_draft<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let a = subject.composer_draft_id("!a:example.org", None);
    let b = subject.composer_draft_id("!b:example.org", None);
    let _ = subject.attach(&a, picture("shot.png"));
    expect_eq("other room", &subject.draft(&b).attachment, &None)?;
    expect_eq(
        "same room again",
        &subject
            .draft(&subject.composer_draft_id("!a:example.org", None))
            .attachment,
        &Some(picture("shot.png")),
    )
}

fn attachment_to_thread<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = subject.composer_draft_id("!a:example.org", Some("$root"));
    let _ = subject.attach(&id, picture("shot.png"));
    let file = subject
        .outgoing(&id)
        .and_then(|out| out.file)
        .ok_or("no file to send")?;
    expect_eq(
        "thread",
        &file.thread_root.as_ref().map(crate::EventId::as_str),
        &Some("$root"),
    )
}

fn clear_attachment<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = subject.composer_draft_id("!a:example.org", None);
    let _ = subject.attach(&id, picture("shot.png"));
    subject.clear_draft(&id);
    expect_eq("attachment", &subject.draft(&id).attachment, &None)?;
    expect_eq("nothing to send", &subject.outgoing(&id), &None)
}

fn empty_sends_nothing<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = subject.composer_draft_id("!a:example.org", None);
    set(subject, &id, "  \n")?;
    expect_eq("nothing to send", &subject.outgoing(&id), &None)
}

fn insert(at: usize, text: &str) -> DraftEdit {
    DraftEdit::Insert {
        at,
        text: text.to_owned(),
    }
}

fn set<C: DraftsApi>(subject: &C, id: &DraftId, text: &str) -> Result<(), String> {
    subject
        .edit_draft(id, DraftEdit::ReplaceAll(text.to_owned()))
        .map(drop)
        .map_err(|error| format!("replace all refused: {error}"))
}

fn mention<C: DraftsSubject>(subject: &C, start: usize, end: usize) -> MentionSpan {
    MentionSpan {
        start,
        end,
        target: MentionTarget::User(subject.user("bob")),
    }
}

fn new_draft_is_empty<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let draft = subject.draft(&DraftId::SearchQuery);
    expect_eq("text", &&*draft.text, &"")?;
    expect_eq("mentions", &draft.mentions.len(), &0)
}

fn insert_and_delete<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = DraftId::SearchQuery;
    let after_insert = subject
        .edit_draft(&id, insert(0, "helo"))
        .map_err(|e| e.to_string())?;
    expect_eq("after insert", &&*after_insert.text, &"helo")?;
    subject
        .edit_draft(&id, insert(3, "l"))
        .map_err(|e| e.to_string())?;
    let after_delete = subject
        .edit_draft(&id, DraftEdit::DeleteRange { start: 0, end: 1 })
        .map_err(|e| e.to_string())?;
    expect_eq("after delete", &&*after_delete.text, &"ello")?;
    expect_eq("read back", &&*subject.draft(&id).text, &"ello")
}

fn replace_all<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = DraftId::CreateRoomName;
    set(subject, &id, "one")?;
    set(subject, &id, "two")?;
    expect_eq("text", &&*subject.draft(&id).text, &"two")
}

fn out_of_range<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = DraftId::SearchQuery;
    set(subject, &id, "abc")?;
    let past_end = subject.edit_draft(&id, insert(4, "x"));
    expect_eq(
        "insert past end",
        &past_end,
        &Err(DraftError::OutOfRange { len: 3 }),
    )?;
    let backwards = subject.edit_draft(&id, DraftEdit::DeleteRange { start: 2, end: 1 });
    expect_eq(
        "backwards",
        &backwards,
        &Err(DraftError::OutOfRange { len: 3 }),
    )?;
    let too_far = subject.edit_draft(&id, DraftEdit::DeleteRange { start: 1, end: 9 });
    expect_eq("too far", &too_far, &Err(DraftError::OutOfRange { len: 3 }))
}

fn inside_character<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = DraftId::SearchQuery;
    set(subject, &id, "é")?;
    let result = subject.edit_draft(&id, insert(1, "x"));
    expect_eq("insert", &result, &Err(DraftError::NotCharBoundary))
}

fn refused_edit_changes_nothing<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = DraftId::SearchQuery;
    set(subject, &id, "keep")?;
    let _ = subject.edit_draft(&id, insert(99, "x"));
    expect_eq("text", &&*subject.draft(&id).text, &"keep")
}

fn drafts_are_per_field<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let a = subject.composer_draft_id("!a:example.org", None);
    let b = subject.composer_draft_id("!b:example.org", None);
    set(subject, &a, "for a")?;
    set(subject, &b, "for b")?;
    set(subject, &DraftId::SearchQuery, "query")?;
    expect_eq("a", &&*subject.draft(&a).text, &"for a")?;
    expect_eq("b", &&*subject.draft(&b).text, &"for b")?;
    expect_eq(
        "same room again",
        &&*subject
            .draft(&subject.composer_draft_id("!a:example.org", None))
            .text,
        &"for a",
    )?;
    expect_eq(
        "query",
        &&*subject.draft(&DraftId::SearchQuery).text,
        &"query",
    )
}

fn clear<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = subject.composer_draft_id("!a:example.org", None);
    set(subject, &id, "hi bob")?;
    subject
        .edit_draft(&id, DraftEdit::Mention(mention(subject, 3, 6)))
        .map_err(|e| e.to_string())?;
    subject.clear_draft(&id);
    let draft = subject.draft(&id);
    expect_eq("text", &&*draft.text, &"")?;
    expect_eq("mentions", &draft.mentions.len(), &0)
}

fn with_mention<C: DraftsSubject>(subject: &C, id: &DraftId) -> Result<(), String> {
    set(subject, id, "hi bob!")?;
    subject
        .edit_draft(id, DraftEdit::Mention(mention(subject, 3, 6)))
        .map(drop)
        .map_err(|e| format!("mention refused: {e}"))
}

fn mention_shifts<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = DraftId::SearchQuery;
    with_mention(subject, &id)?;
    let draft = subject
        .edit_draft(&id, insert(0, ">> "))
        .map_err(|e| e.to_string())?;
    expect_eq(
        "mentions",
        &draft.mentions.to_vec(),
        &vec![mention(subject, 6, 9)],
    )?;
    let at_end = subject
        .edit_draft(&id, insert(9, "?"))
        .map_err(|e| e.to_string())?;
    expect_eq(
        "at the end",
        &at_end.mentions.to_vec(),
        &vec![mention(subject, 6, 9)],
    )
}

fn mention_split<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = DraftId::SearchQuery;
    with_mention(subject, &id)?;
    let draft = subject
        .edit_draft(&id, insert(4, "x"))
        .map_err(|e| e.to_string())?;
    expect_eq("mentions", &draft.mentions.len(), &0)
}

fn mention_deleted<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = DraftId::SearchQuery;
    with_mention(subject, &id)?;
    let draft = subject
        .edit_draft(&id, DraftEdit::DeleteRange { start: 5, end: 7 })
        .map_err(|e| e.to_string())?;
    expect_eq("mentions", &draft.mentions.len(), &0)?;
    expect_eq("text", &&*draft.text, &"hi bo")
}

fn mention_overlap<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = DraftId::SearchQuery;
    with_mention(subject, &id)?;
    let result = subject.edit_draft(&id, DraftEdit::Mention(mention(subject, 5, 7)));
    expect_eq("overlap", &result, &Err(DraftError::OverlapsMention))
}

fn replace_drops_mentions<C: DraftsSubject>(subject: &C) -> Result<(), String> {
    let id = DraftId::SearchQuery;
    with_mention(subject, &id)?;
    set(subject, &id, "hi bob!")?;
    expect_eq("mentions", &subject.draft(&id).mentions.len(), &0)
}
