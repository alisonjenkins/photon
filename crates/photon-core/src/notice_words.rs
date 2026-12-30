//! Who wrote a message, and what, in the notification about it.
//!
//! The room list says that a room has something new before the message itself is heard, and an
//! encrypted one can come before its key. [`NoticeWords`] holds the notice for that moment. When
//! the words do not come, the notice goes out without them.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use photon_api::timeline::{NotificationKind, NotificationVm};
use photon_client::{NoticeSaid, NoticeWords as Words};
use photon_text::tr;
use web_time::Instant;

use crate::hidden_words::HiddenWords;
use crate::present::content_text;
use crate::read_aloud::written_unopened;
use crate::settings::SettingsService;
use crate::settings::sections::notifications::NotificationPrefs;

/// How long a notice waits for its words: a little more than the client tries to read them.
pub const WAIT: Duration = Duration::from_secs(3);

/// The most of a message that a notification shows, in characters.
const LONGEST: usize = 300;

#[derive(Debug)]
struct Held {
    notice: NotificationVm,
    until: Instant,
}

/// The notices that wait for their words.
#[derive(Debug, Default)]
pub struct NoticeWords {
    held: Mutex<Vec<Held>>,
}

impl NoticeWords {
    /// Hold `notice`, which is about messages. One that already waits in the same room is told
    /// with it, and no later than it would have been.
    pub fn hold(&self, mut notice: NotificationVm, now: Instant) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let mut until = now.checked_add(WAIT).unwrap_or(now);
        if let Some(at) = held.iter().position(|held| held.notice.room == notice.room) {
            let earlier = held.remove(at);
            until = until.min(earlier.until);
            if earlier.notice.kind == NotificationKind::Mention {
                notice = earlier.notice;
            }
        }
        held.push(Held { notice, until });
    }

    /// The notices to show at `now`, with their words when `take` has them. One of the room the
    /// user is `reading` is dropped, and so are the words of what they read there.
    pub fn release(
        &self,
        now: Instant,
        reading: Option<&str>,
        settings: &SettingsService,
        take: impl Fn(&str, bool) -> Words,
    ) -> Vec<NotificationVm> {
        if let Some(room) = reading {
            take(room, true);
            take(room, false);
        }
        let mut out = Vec::new();
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain_mut(|held| {
                let room = held.notice.room.as_str();
                if reading == Some(room) {
                    return false;
                }
                match take(room, held.notice.kind == NotificationKind::Mention) {
                    Words::Said(said) => {
                        let room = held.notice.title.clone();
                        say(settings, &mut held.notice, &said, &room);
                    }
                    Words::NotYet if now < held.until => return true,
                    Words::NotYet | Words::NotKept => {}
                }
                out.push(held.notice.clone());
                false
            });
        out
    }

    /// Forget every notice, so the next account starts clean.
    pub fn clear(&self) {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

/// Whether the user wants notifications to say what a message says.
pub fn wanted(settings: &SettingsService) -> bool {
    let prefs = settings.value::<NotificationPrefs>();
    prefs.unwrap_or_default().message_text
}

/// Put `said`, written in the room called `room`, into `notice`, whose title names the room.
/// Nothing changes when the user does not want that, or hides one of its words.
pub fn say(settings: &SettingsService, notice: &mut NotificationVm, said: &NoticeSaid, room: &str) {
    if !wanted(settings) {
        return;
    }
    let plain = content_text(&said.content, &said.by);
    let formatted = said
        .formatted
        .as_deref()
        .and_then(|html| crate::formatted::parse(html, false, ""));
    let text = formatted.map_or_else(|| plain.clone(), |formatted| written_unopened(&formatted.blocks));
    let hidden = settings.value::<HiddenWords>().unwrap_or_default();
    if hidden.are_in(&plain) || hidden.are_in(&text) {
        return;
    }
    let text = shortened(text.trim());
    if text.is_empty() {
        return;
    }
    notice.body = text;
    // In a chat with one person, the room has their name.
    if said.by != room {
        let (by, room) = (&said.by, &notice.title);
        notice.title = if notice.kind == NotificationKind::Mention {
            tr!("{by} mentioned you in {room}", by = by, room = room)
        } else {
            tr!("{by} in {room}", by = by, room = room)
        };
    }
}

fn shortened(text: &str) -> String {
    text.char_indices().nth(LONGEST).map_or_else(
        || text.to_owned(),
        |(end, _)| format!("{}…", text.get(..end).unwrap_or_default().trim_end()),
    )
}

#[cfg(test)]
mod tests {
    use photon_api::RoomId;

    use super::*;

    fn notice(kind: NotificationKind) -> NotificationVm {
        NotificationVm {
            room: RoomId::new("!games:example.org"),
            title: "Games".to_owned(),
            body: "New".to_owned(),
            kind,
        }
    }

    fn release(words: &NoticeWords, now: Instant, reading: Option<&str>) -> Vec<NotificationVm> {
        let settings = SettingsService::in_memory(|| {});
        words.release(now, reading, &settings, |_, _| Words::NotYet)
    }

    #[test]
    fn a_notice_whose_words_never_come_goes_out_without_them() {
        let words = NoticeWords::default();
        let start = Instant::now();
        words.hold(notice(NotificationKind::Mention), start);
        assert_eq!(release(&words, start, None), []);

        // One more message neither puts it off nor hides that there was a mention.
        words.hold(notice(NotificationKind::Messages(2)), start + WAIT / 2);
        assert_eq!(
            release(&words, start + WAIT, None),
            [notice(NotificationKind::Mention)]
        );
        assert_eq!(release(&words, start + WAIT, None), []);
    }

    #[test]
    fn a_notice_of_the_room_being_read_is_dropped() {
        let words = NoticeWords::default();
        let start = Instant::now();
        words.hold(notice(NotificationKind::Messages(1)), start);
        assert_eq!(release(&words, start, Some("!games:example.org")), []);
        assert_eq!(release(&words, start + WAIT, None), []);
    }
}
