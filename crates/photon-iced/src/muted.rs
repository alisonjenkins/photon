//! Muting someone from their profile card: what they write notifies nobody (spec 021 R7).
//!
//! Who is muted is the core's ([`photon_api::account_notify::AccountNotifyApi`]); this area
//! mirrors it.

use iced::Element;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::text;
use photon_api::UserId;
use photon_api::account_notify::MutedVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// The button that mutes someone.
pub const MUTE: &str = "Mute notifications from them";
/// The button that undoes it.
pub const UNMUTE: &str = "Notify me about them again";
const COST: &str = "You still see what they write. It never notifies you, on any device.";
const MUTED: &str = "Nothing they write notifies you, not even a mention.";
const FAILED: &str = "Your homeserver did not save that. Try it again.";

/// Who is muted, as the core last published it.
#[derive(Debug, Default)]
pub struct MutedArea {
    vm: MutedVm,
}

impl MutedArea {
    /// Take the core's list.
    pub fn show(&mut self, vm: &MutedVm) {
        self.vm = vm.clone();
    }

    /// The line on `user`'s profile card: whether they are muted, and the button to change it.
    /// `None` until that is known.
    #[must_use]
    pub fn section(&self, user: &UserId) -> Option<Element<'_, Message>> {
        let muted = self.vm.mutes(user)?;
        let (line, label) = if muted { (tr(MUTED), tr(UNMUTE)) } else { (tr(COST), tr(MUTE)) };
        let press = Message::MutePerson {
            user: user.clone(),
            muted: !muted,
        };
        let mut lines = column![
            text(line).size(12),
            focusable_button(text(label).size(12), press)
        ]
        .spacing(4);
        if self.vm.failed.as_ref() == Some(user) {
            lines = lines.push(text(tr(FAILED)).size(12).boxed());
        }
        Some(lines.boxed())
    }
}
