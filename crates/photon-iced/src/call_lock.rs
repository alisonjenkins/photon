//! Locking the call, and who waits to be let in (spec 021 B27).

use iced::Center;
use iced::Element;
use iced::Widget as _;
use iced::widget::row;
use iced::widget::text;
use photon_api::UserId;
use photon_api::call_lock::CallLockVm;
use photon_text::tr;
use photon_text::trn;

use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::menu;
use crate::shell::Message;
use crate::tile_chrome::fallback_name;

/// What the call's lock reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallLockMsg {
    /// Let somebody who waits in.
    LetIn(UserId),
    /// Lock the call, or open it.
    Lock(bool),
}

pub const LOCK: &str = "Lock call";
pub const UNLOCK: &str = "Unlock call";
pub const LOCKED: &str = "Locked.";
pub const LET_IN: &str = "Let in";
pub const HELD_OUT: &str = "This call is locked. You hear and see people once a moderator lets you in.";
pub const REFUSED: &str = "The lock could not be changed. The log has details.";

/// How many of those who wait are listed; the rest are counted.
const LISTED: usize = 4;

/// That the call is locked, for whoever is in it.
pub fn state(lock: &CallLockVm) -> Option<Element<'static, Message>> {
    let locked = text(tr(LOCKED)).size(look::size::SMALL).style(look::quiet_text);
    (lock.locked && !lock.held_out).then(|| locked.boxed())
}

/// The line of the call's menu that locks it or opens it, for a user who `may`.
#[must_use]
pub fn menu_line(lock: &CallLockVm, may: bool) -> Option<Element<'static, Message>> {
    let (icon, words) = if lock.locked {
        (Icon::LockOpen, tr(UNLOCK))
    } else {
        (Icon::Lock, tr(LOCK))
    };
    let pick = Message::CallLock(CallLockMsg::Lock(!lock.locked));
    (may && !lock.held_out).then(|| menu::line(icon, words, pick))
}

/// What the lock does now, a line for each: that this user waits, or who else does.
pub fn lines(lock: &CallLockVm, may: bool) -> Vec<Element<'static, Message>> {
    let mut lines = Vec::new();
    if lock.refused {
        let refused = text(tr(REFUSED)).size(look::size::SMALL);
        lines.push(refused.style(look::alarm_text).boxed());
    }
    if lock.held_out {
        lines.push(text(tr(HELD_OUT)).size(look::size::BODY).boxed());
        return lines;
    }
    for user in lock.waiting.iter().take(LISTED) {
        let words = tr!("{name} is waiting to be let in.", name = fallback_name(user));
        let let_in = may.then(|| {
            press(tr(LET_IN), CallLockMsg::LetIn(user.clone()))
                .style(look::primary)
                .boxed()
        });
        let line = row![text(words).size(look::size::BODY)].extend(let_in);
        lines.push(line.spacing(8).align_y(Center).boxed());
    }
    let more = lock.waiting.len().saturating_sub(LISTED);
    if more > 0 {
        let words = trn!(more, "One more is waiting.", "{n} more are waiting.");
        lines.push(text(words).size(look::size::SMALL).style(look::quiet_text).boxed());
    }
    lines
}

fn press(
    label: &'static str,
    message: CallLockMsg,
) -> crate::focusable_button::FocusableButton<'static, Message> {
    focusable_button(
        text(label).size(look::size::SMALL),
        Message::CallLock(message),
    )
    .padding([2, 8])
}
