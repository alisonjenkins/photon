//! Notices on Android, shown through the system's notification manager. Show only.
//!
//! Each kind of notice has its own channel, created once. A notice is posted under its room's id
//! as the tag, so a newer one for the room replaces the older. Its tap opens the app's launch
//! activity through a `PendingIntent`. The tap does not say which room, so no room is opened yet:
//! `onNewIntent` would need the room id as an extra on that `PendingIntent`. Replies and mark-read
//! buttons need a broadcast receiver, which is Java, so `can_reply` and `can_mark_read` are not
//! offered; `can_mark_read` only picks the channel.

#[cfg(target_os = "android")]
use photon_text::tr;

use super::Notice;

/// The kind of a notice: each has its own channel, which the person tunes in the system settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Messages,
    Other,
}

impl Kind {
    const ALL: [Self; 2] = [Self::Messages, Self::Other];

    /// The channel's id. The system keeps channels by it, so it does not change.
    const fn id(self) -> &'static str {
        match self {
            Self::Messages => "messages",
            Self::Other => "other",
        }
    }

    #[cfg(target_os = "android")]
    fn name(self) -> &'static str {
        match self {
            Self::Messages => tr!("Messages"),
            Self::Other => tr!("Other notices"),
        }
    }
}

/// Messages are the notices that offer to mark a room read; the rest are other things.
const fn kind_of(notice: &Notice) -> Kind {
    if notice.can_mark_read {
        Kind::Messages
    } else {
        Kind::Other
    }
}

/// The tag a notice is posted under: one notice per room.
fn tag_of(notice: &Notice) -> &str {
    &notice.room_id
}

/// The JNI side: channels, the permission, and posting.
#[cfg(target_os = "android")]
mod post {
    use std::sync::atomic::{AtomicBool, Ordering};

    use jni::Env;
    use jni::errors::Error;

    use super::{Kind, Notice, kind_of, tag_of};
    use crate::java::{
        ACharSequence, AContext, ANotificationBuilder, ANotificationChannel, ANotificationManager,
        notification_manager, open_the_app, small_icon,
    };
    use crate::phone::{Permission, ask_for, is_allowed, with_activity};

    /// `NotificationManager.IMPORTANCE_DEFAULT`: a sound, and it shows in the shade.
    const IMPORTANCE_DEFAULT: i32 = 3;
    /// The id every notice is posted with; the tag is the room.
    const NOTICE_ID: i32 = 0;

    static CHANNELS_MADE: AtomicBool = AtomicBool::new(false);
    static ASKED: AtomicBool = AtomicBool::new(false);

    /// Posts `notice`. Asks for the notification permission first, at most once a run.
    pub(super) fn post(notice: &Notice) -> Result<(), Error> {
        ask_if_needed();
        with_activity(|env, activity| {
            let context = env.as_cast::<AContext>(activity)?;
            let context: &AContext = &context;
            let manager = notification_manager(env, context)?;
            ensure_channels(env, &manager)?;

            let kind = kind_of(notice);
            let icon = small_icon(env, context)?;
            let tap = open_the_app(env, context)?;

            let channel = env.new_string(kind.id())?;
            let builder = ANotificationBuilder::new_builder(env, context, &channel)?;
            let title = env.new_string(&notice.title)?;
            let title = env.cast_local::<ACharSequence>(title)?;
            let text = env.new_string(&notice.body)?;
            let text = env.cast_local::<ACharSequence>(text)?;
            let builder = builder.set_small_icon(env, icon)?;
            let builder = builder.set_content_title(env, &title)?;
            let builder = builder.set_content_text(env, &text)?;
            let builder = builder.set_content_intent(env, &tap)?;
            let builder = builder.set_auto_cancel(env, true)?;
            let built = builder.build(env)?;

            let tag = env.new_string(tag_of(notice))?;
            manager.notify(env, &tag, NOTICE_ID, &built)
        })
    }

    /// Creates each kind's channel, once a run.
    fn ensure_channels(env: &mut Env<'_>, manager: &ANotificationManager<'_>) -> Result<(), Error> {
        if CHANNELS_MADE.load(Ordering::Acquire) {
            return Ok(());
        }
        for kind in Kind::ALL {
            let id = env.new_string(kind.id())?;
            let name = env.new_string(kind.name())?;
            let name = env.cast_local::<ACharSequence>(name)?;
            let channel = ANotificationChannel::new_channel(env, &id, &name, IMPORTANCE_DEFAULT)?;
            manager.create_notification_channel(env, &channel)?;
        }
        CHANNELS_MADE.store(true, Ordering::Release);
        Ok(())
    }

    /// Asks for the notification permission, the first time a notice is due and it is not allowed.
    fn ask_if_needed() {
        if ASKED.load(Ordering::Acquire) {
            return;
        }
        match is_allowed(Permission::Notifications) {
            Ok(true) => {}
            Ok(false) => {
                if ASKED
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                    && let Err(error) = ask_for(Permission::Notifications)
                {
                    tracing::warn!(%error, "could not ask for the notification permission");
                }
            }
            Err(error) => tracing::warn!(%error, "could not check the notification permission"),
        }
    }
}

/// Shows notices through the Android notification manager.
#[cfg(target_os = "android")]
#[derive(Debug)]
pub struct AndroidNotifier;

#[cfg(target_os = "android")]
impl super::Notifier for AndroidNotifier {
    fn show(&self, notice: Notice) {
        let spawned = std::thread::Builder::new()
            .name("notification".to_owned())
            .spawn(move || {
                if let Err(error) = post::post(&notice) {
                    tracing::warn!(%error, room_id = %notice.room_id, "showing a notification failed");
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the notification thread");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(room_id: &str, can_mark_read: bool) -> Notice {
        Notice {
            room_id: room_id.to_owned(),
            title: String::new(),
            body: String::new(),
            can_mark_read,
            can_reply: false,
        }
    }

    #[test]
    fn a_message_goes_to_the_messages_channel() {
        assert_eq!(kind_of(&notice("!a:example.test", true)), Kind::Messages);
        assert_eq!(kind_of(&notice("!a:example.test", false)), Kind::Other);
    }

    #[test]
    fn every_channel_has_its_own_id() {
        let ids: Vec<&str> = Kind::ALL.iter().map(|kind| kind.id()).collect();
        assert!(ids.iter().all(|id| !id.is_empty()));
        assert_eq!(
            ids.len(),
            ids.iter().collect::<std::collections::BTreeSet<_>>().len()
        );
    }

    #[test]
    fn the_tag_is_the_room() {
        assert_eq!(tag_of(&notice("!a:example.test", true)), "!a:example.test");
    }
}
