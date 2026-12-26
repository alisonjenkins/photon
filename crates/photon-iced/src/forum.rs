//! The open room as a forum: its posts in place of its messages (spec 021 B90).
//!
//! A press on a post opens its thread, and the message box starts a post. Whoever wants to see
//! the plain messages, with who joined and what was not sent, can show the room as a chat.

use std::sync::Arc;

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::font;
use iced::widget::Column;
use iced::widget::Row;
use iced::widget::column;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::forum::ForumPost;
use photon_api::forum::ForumVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::thread_list::NEW_REPLIES;
use crate::timeline::TimelineMsg;
use crate::trust;

/// Makes the room a forum, in its panel.
pub const MAKE_FORUM: &str = "Use as a forum";
/// Makes it a chat again.
pub const MAKE_CHAT: &str = "Use as a chat";
/// What being a forum means, under the buttons.
pub const WHAT_IT_IS: &str = "In a forum each message starts a post, and answers go in its thread. A title can start with tags, as in [Help] No sound. Everyone in the room with Photon sees it so.";
/// Shows the messages of a forum, on this screen only.
pub const AS_CHAT: &str = "Show as a chat";
/// Goes back to its posts.
pub const AS_POSTS: &str = "Show the posts";
/// What the empty message box says in a forum.
pub const START_A_POST: &str = "Start a post, title first";
pub const OLDER_POSTS: &str = "Show older posts";
pub const RETRY_POSTS: &str = "Older posts could not be loaded. Try again";
/// The button that shows the posts of every tag.
pub const EVERY_TAG: &str = "All";
/// What a pinned post says.
pub const PINNED: &str = "Pinned";
pub const NO_POSTS: &str = "No posts yet. Write the first one below.";

/// The room the scrollbar takes.
const SCROLLBAR: f32 = 14.0;

/// Something about the room as a forum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForumMsg {
    /// Show the messages in place of the posts, or with `false` the posts again.
    AsChat(bool),
    /// The change of what the room is was made, or not.
    Changed,
    /// News of the room came, and whether to wait for more.
    Followed(bool),
    /// Get older posts.
    More,
    /// They came, or did not.
    Read,
    /// Make the room a forum, or a chat again.
    Set(bool),
    /// Show only the posts with this tag, or with `None` all of them.
    Tag(Option<Arc<str>>),
}

/// The open room as a forum.
#[derive(Debug, Default)]
pub struct ForumArea {
    forum: Option<ForumVm>,
    /// The forum whose messages show in place of its posts.
    as_chat: Option<RoomId>,
    /// The one tag whose posts show.
    tag: Option<Arc<str>>,
}

impl ForumArea {
    pub fn show(&mut self, forum: Option<&ForumVm>) {
        let room = |forum: Option<&ForumVm>| forum.map(|forum| forum.room.clone());
        if room(forum) != room(self.forum.as_ref()) {
            self.tag = None;
        }
        self.forum = forum.cloned();
        // The same tag may be spelled by another post now.
        let tags = self.forum.iter().flat_map(|forum| forum.tags.iter());
        let known = self.tag.as_ref().and_then(|tag| {
            let tag = tag.to_lowercase();
            tags.into_iter().find(|known| known.to_lowercase() == tag)
        });
        self.tag = known.cloned();
    }

    /// Show the messages of `room` if it is a forum, or with `None` the posts of whichever is
    /// open.
    pub fn show_as_chat(&mut self, room: Option<RoomId>) {
        self.as_chat = room;
    }

    /// Show only the posts with `tag`, or all of them.
    pub fn show_tag(&mut self, tag: Option<Arc<str>>) {
        self.tag = tag;
    }

    /// The tags to pick one of; `None` when no post has any.
    fn tags(&self) -> Option<Element<'_, Message>> {
        let forum = self.forum.as_ref()?;
        if forum.tags.is_empty() {
            return None;
        }
        let tag = |label: &str, tag: Option<Arc<str>>| {
            let picked = self.tag == tag;
            let label = text(label.to_owned()).size(look::size::SMALL);
            focusable_button(label, Message::Forum(ForumMsg::Tag(tag)))
                .padding([4, 10])
                .style(if picked { look::primary } else { look::secondary })
                .boxed()
        };
        let tags = forum.tags.iter();
        let tags = tags.map(|name| tag(name, Some(Arc::clone(name))));
        let all = std::iter::once(tag(tr(EVERY_TAG), None));
        Some(Row::with_children(all.chain(tags)).spacing(6).wrap().boxed())
    }

    /// `room`, when it is a forum.
    fn of(&self, room: Option<&RoomId>) -> Option<&ForumVm> {
        let forum = self.forum.as_ref()?;
        (forum.on && Some(&forum.room) == room).then_some(forum)
    }

    /// Whether `room` shows its posts.
    #[must_use]
    pub fn shows_posts(&self, room: Option<&RoomId>) -> bool {
        self.of(room).is_some() && self.as_chat.as_ref() != room
    }

    /// The line over `room`'s messages that goes back to its posts; `None` for a chat.
    #[must_use]
    pub fn back(&self, room: Option<&RoomId>) -> Option<Element<'_, Message>> {
        self.of(room)?;
        Some(small(tr(AS_POSTS), ForumMsg::AsChat(false)))
    }

    /// Whether the message at `event` is one of the posts.
    #[must_use]
    pub fn lists(&self, event: &EventId) -> bool {
        let mut posts = self.forum.iter().flat_map(|forum| forum.posts.iter());
        posts.any(|post| post.root.as_ref() == Some(event))
    }

    /// The posts, under `head`. `more_messages` says the room has older messages to look for
    /// posts in, `loading` that they are on their way.
    #[must_use]
    pub fn view<'a>(
        &'a self,
        head: Element<'a, Message>,
        more_messages: bool,
        loading: bool,
    ) -> Element<'a, Message> {
        let mut lines = Column::<Element<'_, Message>>::new().spacing(6);
        if let Some(forum) = &self.forum {
            lines = lines.extend(forum.posts.iter().filter(|post| {
                // One on its way shows, so that what was just written does not seem lost.
                let tag = self.tag.as_ref();
                post.root.is_none() || tag.is_none_or(|tag| post.tags.contains(tag))
            }).map(post));
            if forum.loading || loading {
                lines = lines.push(quiet(tr!("Loading older posts…")));
            } else if forum.failed {
                lines = lines.push(small(tr(RETRY_POSTS), ForumMsg::More));
            } else if forum.more || more_messages {
                lines = lines.push(small(tr(OLDER_POSTS), ForumMsg::More));
            } else if forum.posts.is_empty() {
                lines = lines.push(quiet(tr(NO_POSTS)));
            }
        }
        // Beside the posts, not over them.
        let lines = lines
            .width(Fill)
            .padding(iced::Padding::ZERO.right(SCROLLBAR));
        // Where a chat has the button back.
        let other = small(tr(AS_CHAT), ForumMsg::AsChat(true));
        column![other, head]
            .extend(self.tags())
            .push(scrollable(lines).height(Fill).boxed())
            .spacing(4)
            .boxed()
    }

    /// What `room` is, and the button that changes it, for the room's panel. `None` for a chat
    /// that this account may not change.
    #[must_use]
    pub fn choice(&self, room: &RoomId) -> Option<Element<'_, Message>> {
        let forum = self.forum.as_ref().filter(|forum| forum.room == *room)?;
        if !forum.may_change {
            return None;
        }
        let label = if forum.on { tr(MAKE_CHAT) } else { tr(MAKE_FORUM) };
        let button = focusable_button(
            text(label).size(look::size::SMALL),
            Message::Forum(ForumMsg::Set(!forum.on)),
        )
        .style(look::secondary);
        let said = if forum.changing {
            Some(quiet(tr!("Saving…")))
        } else {
            forum.failure.as_ref().map(|failure| {
                text(failure.to_string())
                    .size(look::size::SMALL)
                    .style(look::alarm_text)
                    .boxed()
            })
        };
        let words = said.unwrap_or_else(|| quiet(tr(WHAT_IT_IS)));
        Some(column![button, words].spacing(4).boxed())
    }
}

fn quiet<'a>(words: &'static str) -> Element<'a, Message> {
    text(words)
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .boxed()
}

fn small<'a>(label: &'static str, message: ForumMsg) -> Element<'a, Message> {
    focusable_button(text(label).size(look::size::SMALL), Message::Forum(message))
        .style(look::ghost)
        .boxed()
}

/// One post. A press opens it, once the homeserver has it.
fn post(post: &ForumPost) -> Element<'_, Message> {
    let line = |words: &str| {
        text(words.to_owned())
            .size(look::size::SMALL)
            .style(look::quiet_text)
            .boxed()
    };
    let bold = iced::Font {
        weight: font::Weight::Bold,
        ..iced::Font::DEFAULT
    };
    let mut lines = Column::<Element<'_, Message>>::new()
        .push(
            text(post.title.to_string())
                .size(look::size::MESSAGE)
                .font(bold)
                .boxed(),
        )
        .spacing(3)
        .width(Fill);
    lines = lines.extend(
        post.text
            .as_deref()
            .map(|words| text(words.to_owned()).size(look::size::BODY).boxed()),
    );
    lines = lines.extend(post.trust.map(trust::mark));
    if let Some(latest) = &post.latest {
        lines = lines
            .push(line(latest))
            .extend(post.latest_trust.map(trust::mark));
    }
    let Some(root) = &post.root else {
        let lines = lines.push(line(tr!("Sending…")));
        return iced::widget::container(lines).padding([10, 12]).boxed();
    };
    let facts = format!(
        "{} \u{b7} {} \u{b7} {}",
        post.sender, post.replies, post.when
    );
    lines = lines.push(line(&facts));
    let marks = post.tags.iter().map(ToString::to_string);
    let marks: Vec<String> = post.pinned.then(|| tr(PINNED).to_owned()).into_iter().chain(marks).collect();
    if !marks.is_empty() {
        lines = lines.push(line(&marks.join(" \u{b7} ")));
    }
    if post.unread {
        lines = lines.push(
            text(tr(NEW_REPLIES))
                .size(look::size::SMALL)
                .style(look::accent_text)
                .boxed(),
        );
    }
    focusable_button(
        lines,
        Message::Timeline(TimelineMsg::OpenThread(root.clone())),
    )
    .width(Fill)
    .padding([10, 12])
    .style(look::secondary)
    .boxed()
}
