//! The open room as a forum, served through `ForumApi`.
//!
//! A post with answers is a thread, and the homeserver lists those with the last answered
//! first. One nobody answered yet is only a message of the room, so those come from the
//! timeline. A post's tags are part of its title, so every Matrix client shows them. Following another room bumps a generation, so an answer for the room before is
//! dropped, and aborts its wait for news.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use futures_util::future::AbortHandle;
use futures_util::future::AbortRegistration;
use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::forum::ForumPost;
use photon_api::forum::ForumVm;
use photon_api::pins::PinnedVm;
use photon_api::rooms::RoomsFailure;
use photon_api::timeline::TrustIssue;
use photon_client::Decryption;
use photon_client::EventItem;
use photon_client::EventRef;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::RoomForum;
use photon_client::RoomThread;
use photon_client::ThreadMessage;
use photon_client::ThreadsPage;
use photon_client::TimelineItem;
use photon_text::tr;

use crate::client_port::ClientPortError;
use crate::local_time::Clock;
use crate::present::doubt_about;
use crate::present::is_deleted;
use crate::present::preview;
use crate::present::replies_label;
use crate::present::said;
use crate::request_ui_wake;
use crate::settings::sections::time::TimePrefs;

/// The longest title, in characters.
const TITLE_CHARS: usize = 120;
/// The longest tag, in characters; longer words in brackets are part of the title.
const TAG_CHARS: usize = 24;
/// The most tags a post has.
const MOST_TAGS: usize = 5;
/// How much of the rest of a post, or of its newest answer, the list is given.
const TEXT_CHARS: usize = 160;

/// The followed room, and its posts.
#[derive(Debug)]
pub struct ForumShared {
    vm: Observable<Option<ForumVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent fact about what was read"
)]
struct State {
    generation: u64,
    room: Option<RoomId>,
    /// What was last read, which the next news differs from.
    read: Option<RoomForum>,
    /// Stops the read or the wait that runs.
    following: Option<AbortHandle>,
    /// The threads of every page read.
    threads: Vec<RoomThread>,
    /// What the next page is asked for with; `None` after the last.
    next: Option<String>,
    /// Pages after the first were read.
    older: bool,
    /// The room's messages that start a post, from its timeline.
    messages: Vec<Post>,
    /// The version of the timeline they were read from.
    seen: Option<u64>,
    loading: bool,
    failed: bool,
    changing: bool,
    failure: Option<RoomsFailure>,
    /// What is pinned, in whichever room that was last read for.
    pins: Option<PinnedVm>,
    time: TimePrefs,
}

#[derive(Debug, Clone)]
struct Post {
    thread: RoomThread,
    /// The homeserver has it.
    sent: bool,
}

/// A read of the room, or a wait for news of it.
pub struct Follow {
    pub generation: u64,
    pub known: Option<RoomForum>,
    pub stop: AbortRegistration,
}

impl ForumShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<ForumVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, vm: Option<ForumVm>) {
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
    }

    /// Tell times as `prefs` says.
    pub fn use_time(&self, prefs: &TimePrefs) {
        let mut state = self.state();
        state.time = prefs.clone();
        let vm = state.vm();
        drop(state);
        self.publish(vm);
    }

    /// `pins` were read, of this room or of one about to be followed.
    pub fn use_pins(&self, pins: Option<PinnedVm>) {
        let mut state = self.state();
        state.pins = pins;
        let vm = state.vm();
        drop(state);
        self.publish(vm);
    }

    /// Follow `room`. `None` while it is followed.
    pub fn follow(&self, room: &RoomId) -> Option<Follow> {
        let mut state = self.state();
        if state.room.as_ref() != Some(room) {
            state.leave();
            state.room = Some(room.clone());
        } else if state.following.is_some() {
            return None;
        }
        let (handle, stop) = AbortHandle::new_pair();
        state.following = Some(handle);
        let follow = Follow {
            generation: state.generation,
            known: state.read.clone(),
            stop,
        };
        let vm = state.vm();
        drop(state);
        self.publish(vm);
        Some(follow)
    }

    /// The room followed as `generation` was read, or could not be. Whether to go on.
    pub fn arrived(&self, generation: u64, answer: Result<RoomForum, ClientPortError>) -> bool {
        let mut state = self.state();
        if state.generation != generation {
            return false;
        }
        state.following = None;
        match answer {
            Ok(read) => {
                state.take_first_page(&read);
                tracing::debug!(on = read.on, threads = state.threads.len(), "forum read");
                state.read = Some(read);
                // A chat becomes a forum: its messages were not looked at.
                state.seen = None;
                let vm = state.vm();
                drop(state);
                self.publish(vm);
                true
            }
            Err(error) => {
                // What was read stays on show; opening the room again reads it anew.
                tracing::debug!(%error, "whether the room is a forum was not read");
                false
            }
        }
    }

    /// Whether the messages of `room` at `version` are still to be read.
    pub fn wants(&self, room: Option<&RoomId>, version: u64) -> bool {
        let state = self.state();
        state.on() && state.room.as_ref() == room && state.seen != Some(version)
    }

    /// `items` are the room's messages at `version`.
    pub fn messages(&self, version: u64, items: &[TimelineItem]) {
        let mut state = self.state();
        state.seen = Some(version);
        state.messages = items.iter().filter_map(post).collect();
        let vm = state.vm();
        drop(state);
        self.publish(vm);
    }

    /// The generation and the room to change; `None` when the account may not, or a change is
    /// under way.
    pub fn change(&self) -> Option<(u64, RoomId)> {
        let mut state = self.state();
        let may = state.read.as_ref().is_some_and(|read| read.may_change);
        if !may || state.changing {
            return None;
        }
        state.changing = true;
        state.failure = None;
        let change = (state.generation, state.room.clone()?);
        let vm = state.vm();
        drop(state);
        self.publish(vm);
        Some(change)
    }

    /// The change was made, or not.
    pub fn changed(&self, generation: u64, failure: Option<RoomsFailure>) {
        let mut state = self.state();
        if state.generation == generation {
            state.changing = false;
            state.failure = failure;
            let vm = state.vm();
            drop(state);
            self.publish(vm);
        }
    }

    /// The generation, the room and the page to ask for.
    pub fn more(&self) -> Option<(u64, RoomId, String)> {
        let mut state = self.state();
        if state.loading {
            return None;
        }
        let ask = (state.generation, state.room.clone()?, state.next.clone()?);
        state.loading = true;
        state.failed = false;
        let vm = state.vm();
        drop(state);
        self.publish(vm);
        Some(ask)
    }

    /// The page asked for as `generation` arrived, or could not be read.
    pub fn page(&self, generation: u64, answer: Result<ThreadsPage, ClientPortError>) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        state.loading = false;
        match answer {
            Ok(page) => {
                state.older = true;
                state.next = page.next;
                for thread in page.threads {
                    // One answered while the pages were read moves up, so it can come twice.
                    if !state
                        .threads
                        .iter()
                        .any(|known| known.root_id == thread.root_id)
                    {
                        state.threads.push(thread);
                    }
                }
            }
            Err(error) => {
                tracing::debug!(%error, "older posts not read");
                state.failed = true;
            }
        }
        let vm = state.vm();
        drop(state);
        self.publish(vm);
    }

    /// The thread of `root` was opened, so nothing in it is unread.
    pub fn opened(&self, root: &EventId) {
        let mut state = self.state();
        let opened = state
            .threads
            .iter_mut()
            .find(|thread| thread.root_id == root.as_str());
        if let Some(thread) = opened {
            thread.unread = false;
            let vm = state.vm();
            drop(state);
            self.publish(vm);
        }
    }

    /// Follow no room.
    pub fn close(&self) {
        let mut state = self.state();
        state.leave();
        state.pins = None;
        let vm = state.vm();
        drop(state);
        self.publish(vm);
    }
}

impl State {
    fn on(&self) -> bool {
        self.read.as_ref().is_some_and(|read| read.on)
    }

    /// Forget the room; answers still on their way for it are dropped.
    fn leave(&mut self) {
        if let Some(following) = self.following.take() {
            following.abort();
        }
        *self = Self {
            generation: self.generation.wrapping_add(1),
            pins: self.pins.take(),
            time: self.time.clone(),
            ..Self::default()
        };
    }

    /// Put the threads answered last before the older ones read already.
    fn take_first_page(&mut self, read: &RoomForum) {
        let first = &read.threads;
        let is_known = |thread: &RoomThread| {
            let mut known = self.threads.iter();
            known.any(|known| known.root_id == thread.root_id)
        };
        // With none known among them, some between them and the older ones are missing.
        if !self.older || !first.threads.iter().any(is_known) {
            self.older = false;
            self.next.clone_from(&first.next);
            self.threads.clone_from(&first.threads);
            return;
        }
        let older = std::mem::take(&mut self.threads);
        self.threads.clone_from(&first.threads);
        for thread in older {
            if !first
                .threads
                .iter()
                .any(|new| new.root_id == thread.root_id)
            {
                self.threads.push(thread);
            }
        }
    }

    fn vm(&self) -> Option<ForumVm> {
        let read = self.read.as_ref()?;
        let (posts, tags) = if read.on {
            self.posts()
        } else {
            (Arc::from([]), Arc::from([]))
        };
        Some(ForumVm {
            room: self.room.clone()?,
            on: read.on,
            may_change: read.may_change,
            posts,
            tags,
            loading: self.loading,
            failed: self.failed,
            more: self.next.is_some(),
            changing: self.changing,
            failure: self.failure.clone(),
        })
    }

    /// The place of the post at `root` among the pinned messages; `None` when it is not one.
    fn pin_of(&self, root: &str) -> Option<usize> {
        let pins = self.pins.as_ref();
        let pins = pins.filter(|pins| Some(&pins.room) == self.room.as_ref())?;
        let mut messages = pins.messages.iter();
        messages.position(|pinned| pinned.event.as_str() == root)
    }

    /// The posts, and the tags they have.
    fn posts(&self) -> (Arc<[ForumPost]>, Arc<[Arc<str>]>) {
        let clock = self.time.clock();
        let mut posts: Vec<Post> = self
            .threads
            .iter()
            .map(|thread| Post {
                thread: thread.clone(),
                sent: true,
            })
            .collect();
        let known: HashMap<String, usize> = posts
            .iter()
            .enumerate()
            .map(|(at, post)| (post.thread.root_id.clone(), at))
            .collect();
        for message in &self.messages {
            let listed = known
                .get(&message.thread.root_id)
                .and_then(|at| posts.get_mut(*at));
            if let Some(listed) = listed {
                // The timeline has the newest words of an edited post, and counts answers as
                // they come.
                listed.thread.root = message.thread.root.clone();
                listed.thread.replies = listed.thread.replies.max(message.thread.replies);
            } else {
                posts.push(message.clone());
            }
        }
        posts.retain(|post| post.thread.replies > 0 || !is_deleted(&post.thread.root.content));
        posts.sort_by_key(|post| {
            // Those that are not pinned come after any that is.
            let pin = self.pin_of(&post.thread.root_id).unwrap_or(usize::MAX);
            (pin, std::cmp::Reverse(newest(&post.thread).sent_ms))
        });
        let mut tags = Tags::default();
        let posts = posts.iter().map(|post| ForumPost {
            pinned: self.pin_of(&post.thread.root_id).is_some(),
            ..shown(post, &clock, &mut tags)
        });
        let posts = posts.collect();
        (posts, tags.0.into_values().collect())
    }
}

/// Every tag, as first spelled, by its name in small letters: `[raid]` is `[Raid]`.
#[derive(Default)]
struct Tags(BTreeMap<String, Arc<str>>);

impl Tags {
    fn spelled(&mut self, tag: &str) -> Arc<str> {
        let known = self.0.entry(tag.to_lowercase());
        Arc::clone(known.or_insert_with(|| Arc::from(tag)))
    }
}

fn newest(thread: &RoomThread) -> &ThreadMessage {
    thread.latest.as_ref().unwrap_or(&thread.root)
}

/// The post `item` starts: `None` for what is not a message, such as someone joining.
fn post(item: &TimelineItem) -> Option<Post> {
    let ItemBody::Event(event) = &item.body else {
        return None;
    };
    if event.thread_root.is_some() || !starts_a_post(event) {
        return None;
    }
    let (root_id, sent) = match &event.event_ref {
        EventRef::Remote { event_id } => (event_id, true),
        EventRef::LocalEcho { transaction_id } => (transaction_id, false),
    };
    Some(Post {
        thread: RoomThread {
            root_id: root_id.clone(),
            root: ThreadMessage {
                sender: event.sender.clone(),
                content: event.content.clone(),
                decryption: event.decryption.clone(),
                sent_ms: event.timestamp_ms,
            },
            latest: None,
            replies: event.thread_replies,
            unread: false,
        },
        sent,
    })
}

fn starts_a_post(event: &EventItem) -> bool {
    match &event.content {
        ItemContent::Member { .. } | ItemContent::CallNotice { .. } => false,
        ItemContent::Unsupported { .. } => {
            matches!(event.decryption, Decryption::UnableToDecrypt { .. })
                || (is_deleted(&event.content) && event.thread_replies > 0)
        }
        _ => true,
    }
}

fn shown(post: &Post, clock: &Clock, known: &mut Tags) -> ForumPost {
    let thread = &post.thread;
    let (sender, words) = said(&thread.root);
    let (title, text) = title_and_text(&words);
    let (tags, title) = tags_and_title(&title);
    let title = preview(title, TITLE_CHARS);
    let mut spelled: Vec<Arc<str>> = Vec::with_capacity(tags.len());
    for tag in tags {
        let tag = known.spelled(tag);
        if !spelled.contains(&tag) {
            spelled.push(tag);
        }
    }
    let at = newest(thread).sent_ms;
    ForumPost {
        root: post.sent.then(|| EventId::new(thread.root_id.as_str())),
        sender: Arc::from(sender),
        title: Arc::from(title),
        tags: Arc::from(spelled),
        text: text.map(Arc::from),
        replies: if thread.replies == 0 {
            Arc::from(tr!("No replies yet"))
        } else {
            Arc::from(replies_label(thread.replies))
        },
        latest: thread.latest.as_ref().map(|latest| {
            let (sender, text) = said(latest);
            Arc::from(format!("{sender}: {}", preview(&text, TEXT_CHARS)))
        }),
        when: Arc::from(format!("{}, {}", clock.day(at), clock.time(at))),
        unread: thread.unread,
        pinned: false,
        trust: doubt(&thread.root),
        latest_trust: thread.latest.as_ref().and_then(doubt),
    }
}

/// The first line of `words` with something on it, without the marks of a Markdown heading, and
/// what follows on one line.
fn title_and_text(words: &str) -> (String, Option<String>) {
    let mut lines = words.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or_default();
    let heading = first.trim_start_matches('#');
    let title = if heading.starts_with(' ') {
        heading.trim_start()
    } else {
        first
    };
    let rest = lines.collect::<Vec<_>>().join(" ");
    let text = (!rest.is_empty()).then(|| preview(&rest, TEXT_CHARS));
    (title.to_owned(), text)
}

/// The tags `title` starts with, as `[Raid]`, and what is left of it. A title that is nothing
/// but them stays as it is.
fn tags_and_title(title: &str) -> (Vec<&str>, &str) {
    let mut tags = Vec::new();
    let mut rest = title;
    while tags.len() < MOST_TAGS
        && let Some((tag, after)) = rest.strip_prefix('[').and_then(|rest| rest.split_once(']'))
    {
        let tag = tag.trim();
        // `[words](address)` is a link.
        let link = after.starts_with('(');
        if tag.is_empty() || link || tag.contains('[') || tag.chars().count() > TAG_CHARS {
            break;
        }
        tags.push(tag);
        rest = after.trim_start();
    }
    if rest.is_empty() {
        (Vec::new(), title)
    } else {
        (tags, rest)
    }
}

/// What to say of where `message` came from. A deleted one has nothing left to doubt.
fn doubt(message: &ThreadMessage) -> Option<TrustIssue> {
    if is_deleted(&message.content) {
        None
    } else {
        doubt_about(&message.decryption)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_starts_with_its_tags() {
        let cases: [(&str, &[&str], &str); 8] = [
            ("[Raid] Friday", &["Raid"], "Friday"),
            ("[Raid][ Help ]  Friday [8 pm]", &["Raid", "Help"], "Friday [8 pm]"),
            ("Friday", &[], "Friday"),
            ("[Raid]", &[], "[Raid]"),
            ("[] Friday", &[], "[] Friday"),
            ("[the rules](https://example.org) changed", &[], "[the rules](https://example.org) changed"),
            ("[Raid Friday", &[], "[Raid Friday"),
            ("[words that go on for far too long] Friday", &[], "[words that go on for far too long] Friday"),
        ];
        for (title, tags, rest) in cases {
            assert_eq!(tags_and_title(title), (tags.to_vec(), rest), "{title:?}");
        }
    }

    #[test]
    fn the_first_line_is_the_title() {
        let cases = [
            ("lunch?", "lunch?", None),
            (
                "Raid on Friday\n\nWho comes?\nAt 8.",
                "Raid on Friday",
                Some("Who comes? At 8."),
            ),
            ("## Raid on Friday\nWho?", "Raid on Friday", Some("Who?")),
            ("#general is quiet", "#general is quiet", None),
            ("", "", None),
        ];
        for (words, title, text) in cases {
            let wanted = (title.to_owned(), text.map(str::to_owned));
            assert_eq!(title_and_text(words), wanted, "{words:?}");
        }
    }
}
