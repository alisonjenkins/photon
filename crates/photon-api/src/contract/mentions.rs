//! The contract of the mention list in [`DraftsApi`]: which `@` counts, who is offered and in
//! what order, what a pick does to the draft, and which mentions go out with it.

use super::{Contract, Failures, expect_eq};
use crate::drafts::{
    DraftEdit, DraftsApi, MENTION_ROWS, MentionPick, MentionSpan, MentionTarget, MentionsVm,
    ROOM_MENTION,
};
use crate::session::{BoxFuture, Session, SignedIn};
use crate::{DraftId, UserId};

/// A core to test, plus the rooms and ids only the core's client can make.
pub trait MentionsSubject: DraftsApi {
    /// Run `future` to completion. The subject's futures need no timers or I/O.
    fn block_on<T>(&self, future: BoxFuture<T>) -> T;
    /// A signed-in session as [`Self::own_user_id`].
    fn signed_in(&self) -> Session<SignedIn>;
    /// The signed-in user's Matrix id.
    fn own_user_id(&self) -> String;
    /// Make a room whose members are `members` (user id, display name) and the signed-in user,
    /// whose display name is "Me", and return its Matrix id.
    fn room_with(&self, members: &[(&str, Option<&str>)]) -> String;
    /// A user id the core accepts.
    fn user(&self, id: &str) -> UserId;
    /// Like [`Self::room_with`], in a room where the signed-in user may notify everyone.
    fn room_notifiable_with(&self, members: &[(&str, Option<&str>)]) -> String;
}

/// Run the checks every mention list must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn mentions_contract<C: MentionsSubject>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: MentionsSubject>() -> Contract<C> {
    Contract::new("mentions")
        .check("text_without_an_at_opens_no_list", no_at)
        .check("an_at_inside_a_word_is_not_a_mention", at_inside_word)
        .check("a_space_after_the_at_ends_the_mention", space_ends_query)
        .check("the_list_names_its_draft_and_query", list_names_draft)
        .check("matches_come_best_first", ranking)
        .check("the_signed_in_user_is_not_offered", own_left_out)
        .check(
            "a_shared_display_name_is_shown_as_the_user_id",
            shared_names,
        )
        .check("the_list_is_capped", capped)
        .check("a_draft_outside_a_room_opens_no_list", no_room)
        .check("a_pick_replaces_the_at_with_the_name", pick)
        .check("someone_not_offered_cannot_be_picked", pick_not_offered)
        .check(
            "outgoing_mentions_are_whole_words_longest_first",
            outgoing_whole_words,
        )
        .check("picks_belong_to_their_draft", picks_per_draft)
        .check("an_emptied_draft_forgets_its_picks", emptied_forgets)
        .check("the_room_is_offered_where_it_may_be_notified", room_offered)
        .check(
            "the_room_is_not_offered_without_the_power",
            room_not_offered,
        )
        .check("a_room_pick_goes_out_as_a_room_mention", room_picked)
}

/// Put `text` in draft `id` with the caret at its end, run any members read, and return the list.
fn type_in<C: MentionsSubject>(
    subject: &C,
    id: &DraftId,
    text: &str,
) -> Result<MentionsVm, String> {
    subject
        .edit_draft(id, DraftEdit::ReplaceAll(text.to_owned()))
        .map_err(|error| format!("replace all refused: {error}"))?;
    let session = subject.signed_in();
    if let Some(read) = subject.mention_caret(&session, id, text.len()) {
        subject.block_on(read);
    }
    Ok((*subject.mentions().snapshot()).clone())
}

fn composer<C: MentionsSubject>(subject: &C, members: &[(&str, Option<&str>)]) -> DraftId {
    let room = subject.room_with(members);
    subject.composer_draft_id(&room, None)
}

fn names(list: &MentionsVm) -> Vec<String> {
    list.results
        .iter()
        .map(|candidate| candidate.name.to_string())
        .collect()
}

const ALICE: (&str, Option<&str>) = ("@zed:example.org", Some("Alice Smith"));

fn no_at<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let id = composer(subject, &[ALICE]);
    let list = type_in(subject, &id, "hello Alice")?;
    expect_eq("query", &list.query, &None)?;
    expect_eq("results", &list.results.len(), &0)
}

fn at_inside_word<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let id = composer(subject, &[ALICE]);
    let list = type_in(subject, &id, "mail me at someone@al")?;
    expect_eq("query", &list.query, &None)
}

fn space_ends_query<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let id = composer(subject, &[ALICE]);
    let list = type_in(subject, &id, "@al ice")?;
    expect_eq("query", &list.query, &None)
}

fn list_names_draft<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let id = composer(subject, &[ALICE]);
    let list = type_in(subject, &id, "hi (@Al")?;
    expect_eq("draft", &list.draft.as_ref(), &Some(&id))?;
    let query = list.query.ok_or("no query for \"(@Al\"")?;
    expect_eq(
        "query",
        &(query.start, query.end, &*query.text),
        &(4, 7, "Al"),
    )?;
    expect_eq("results", &names_of(&list.results), &vec!["Alice Smith"])
}

fn user<C: MentionsSubject>(subject: &C, id: &str) -> MentionTarget {
    MentionTarget::User(subject.user(id))
}

fn names_of(results: &[crate::drafts::MentionCandidate]) -> Vec<&str> {
    results.iter().map(|candidate| &*candidate.name).collect()
}

fn ranking<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let id = composer(
        subject,
        &[
            ("@cal:example.org", Some("Calice")),
            ("@bob:example.org", Some("Bob Alton")),
            ("@nope:example.org", Some("Nope")),
            ALICE,
            ("@alfred:example.org", None),
        ],
    );
    let list = type_in(subject, &id, "@aL")?;
    // A name starting with the query, then a word in a name, ties alphabetically (a name that
    // is a user id sorts by its local part), then a name holding it.
    expect_eq(
        "order",
        &names(&list),
        &vec![
            "Alice Smith".to_owned(),
            "@alfred:example.org".to_owned(),
            "Bob Alton".to_owned(),
            "Calice".to_owned(),
        ],
    )?;
    let first = list.results.first().ok_or("no results")?;
    expect_eq(
        "first user",
        &first.target,
        &MentionTarget::User(subject.user("@zed:example.org")),
    )
}

fn own_left_out<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let id = composer(subject, &[("@meg:example.org", Some("Meg"))]);
    let list = type_in(subject, &id, "@m")?;
    expect_eq("names", &names(&list), &vec!["Meg".to_owned()])?;
    let own = subject.user(&subject.own_user_id());
    expect_eq(
        "own account offered",
        &list
            .results
            .iter()
            .any(|candidate| candidate.target == MentionTarget::User(own.clone())),
        &false,
    )
}

fn shared_names<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let id = composer(
        subject,
        &[
            ("@sam1:example.org", Some("Sam")),
            ("@sam2:example.org", Some("Sam")),
            ("@samuel:example.org", Some("Samuel")),
        ],
    );
    let list = type_in(subject, &id, "@sam")?;
    expect_eq(
        "names",
        &names(&list),
        &vec![
            "Samuel".to_owned(),
            "@sam1:example.org".to_owned(),
            "@sam2:example.org".to_owned(),
        ],
    )
}

fn capped<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let ids: Vec<String> = (0..MENTION_ROWS + 3)
        .map(|n| format!("@user{n}:example.org"))
        .collect();
    let members: Vec<(&str, Option<&str>)> = ids.iter().map(|id| (id.as_str(), None)).collect();
    let id = composer(subject, &members);
    let list = type_in(subject, &id, "@user")?;
    expect_eq("results", &list.results.len(), &MENTION_ROWS)
}

fn no_room<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let list = type_in(subject, &DraftId::SearchQuery, "@al")?;
    expect_eq("results", &list.results.len(), &0)
}

fn pick<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let id = composer(subject, &[ALICE]);
    type_in(subject, &id, "hi @al")?;
    let picked = subject.pick_mention(&id, &user(subject, "@zed:example.org"));
    expect_eq(
        "pick",
        &picked,
        &Some(MentionPick {
            start: 3,
            end: 6,
            text: "Alice Smith ".to_owned(),
        }),
    )?;
    expect_eq("draft", &&*subject.draft(&id).text, &"hi Alice Smith ")?;
    expect_eq("list closed", &subject.mentions().snapshot().query, &None)
}

fn pick_not_offered<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let id = composer(subject, &[ALICE, ("@bob:example.org", Some("Bob"))]);
    type_in(subject, &id, "@al")?;
    let picked = subject.pick_mention(&id, &user(subject, "@bob:example.org"));
    expect_eq("pick", &picked, &None)?;
    expect_eq("draft", &&*subject.draft(&id).text, &"@al")
}

fn pick_named<C: MentionsSubject>(
    subject: &C,
    id: &DraftId,
    query: &str,
    user: &str,
) -> Result<(), String> {
    type_in(subject, id, query)?;
    subject
        .pick_mention(id, &self::user(subject, user))
        .map(drop)
        .ok_or_else(|| format!("{user} not offered for {query}"))
}

fn outgoing_whole_words<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let id = composer(subject, &[ALICE, ("@al:example.org", Some("Alice"))]);
    pick_named(subject, &id, "@Alice", "@zed:example.org")?;
    pick_named(subject, &id, "@Alice", "@al:example.org")?;
    let text = "Alice Smith met Alice, not Alicex";
    subject
        .edit_draft(&id, DraftEdit::ReplaceAll(text.to_owned()))
        .map_err(|error| error.to_string())?;
    expect_eq(
        "mentions",
        &subject.outgoing_mentions(&id),
        &vec![
            MentionSpan {
                start: 0,
                end: 11,
                target: user(subject, "@zed:example.org"),
            },
            MentionSpan {
                start: 16,
                end: 21,
                target: user(subject, "@al:example.org"),
            },
        ],
    )
}

fn picks_per_draft<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let room = subject.room_with(&[ALICE]);
    let id = subject.composer_draft_id(&room, None);
    let thread = subject.composer_draft_id(&room, Some("$root"));
    pick_named(subject, &id, "@al", "@zed:example.org")?;
    let text = "Alice Smith ";
    subject
        .edit_draft(&thread, DraftEdit::ReplaceAll(text.to_owned()))
        .map_err(|error| error.to_string())?;
    expect_eq("thread", &subject.outgoing_mentions(&thread).len(), &0)?;
    expect_eq("composer", &subject.outgoing_mentions(&id).len(), &1)?;
    subject.clear_draft(&id);
    subject
        .edit_draft(&id, DraftEdit::ReplaceAll(text.to_owned()))
        .map_err(|error| error.to_string())?;
    expect_eq("after clear", &subject.outgoing_mentions(&id).len(), &0)
}

/// Deleting every character, as after a send, leaves no name behind to mean anyone: a name
/// typed afresh is plain text until picked again.
fn emptied_forgets<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let room = subject.room_with(&[ALICE]);
    let id = subject.composer_draft_id(&room, None);
    pick_named(subject, &id, "@al", "@zed:example.org")?;
    for text in ["", "Alice Smith "] {
        subject
            .edit_draft(&id, DraftEdit::ReplaceAll(text.to_owned()))
            .map_err(|error| error.to_string())?;
    }
    expect_eq("after emptying", &subject.outgoing_mentions(&id).len(), &0)
}

fn room_offered<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let room = subject.room_notifiable_with(&[("@rob:example.org", Some("Robin"))]);
    let id = subject.composer_draft_id(&room, None);
    let list = type_in(subject, &id, "@ro")?;
    expect_eq(
        "names",
        &names(&list),
        &vec![ROOM_MENTION.to_owned(), "Robin".to_owned()],
    )?;
    let first = list.results.first().ok_or("no results")?;
    expect_eq("first", &first.target, &MentionTarget::Room)?;
    let other = type_in(subject, &id, "@rob")?;
    expect_eq("past \"room\"", &names(&other), &vec!["Robin".to_owned()])
}

fn room_not_offered<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let id = composer(subject, &[("@rob:example.org", Some("Robin"))]);
    let list = type_in(subject, &id, "@ro")?;
    expect_eq("names", &names(&list), &vec!["Robin".to_owned()])?;
    expect_eq(
        "pick",
        &subject.pick_mention(&id, &MentionTarget::Room),
        &None,
    )
}

fn room_picked<C: MentionsSubject>(subject: &C) -> Result<(), String> {
    let room = subject.room_notifiable_with(&[ALICE]);
    let id = subject.composer_draft_id(&room, None);
    type_in(subject, &id, "hi @r")?;
    let picked = subject.pick_mention(&id, &MentionTarget::Room);
    expect_eq(
        "pick",
        &picked,
        &Some(MentionPick {
            start: 3,
            end: 5,
            text: "@room ".to_owned(),
        }),
    )?;
    expect_eq(
        "mentions",
        &subject.outgoing_mentions(&id),
        &vec![MentionSpan {
            start: 3,
            end: 8,
            target: MentionTarget::Room,
        }],
    )
}
