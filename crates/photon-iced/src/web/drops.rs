//! Files dropped on the page. iced tells of a drop on a desktop only.

use iced::Subscription;
use photon_iced::send_files::SendFilesMsg;
use photon_iced::shell::Message;
use photon_native::files::Drops;

/// Files dropped on the page go to the open room, as those dropped on a window do.
pub fn dropped() -> Subscription<Message> {
    Subscription::run(Drops::listen).map(|path| Message::SendFiles(SendFilesMsg::Dropped(path)))
}
