//! Screen shares in a call: the prompt that names a person sharing with its Watch button, what
//! the user's own share sends, and why a share is not live (parity rows 67 and 71).

use iced::Element;
use iced::Widget as _;
use iced::widget::{column, container, row, text};
use photon_api::UserId;
use photon_api::calls::CallVm;
use photon_api::share::{RemoteShareVm, SharePromptVm, ShareVm, SharedAudio, SharedVideo};

use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// What the user pressed in a share prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareMsg {
    /// Start or stop watching the share of this person.
    Watch(UserId, bool),
}

/// The share area for `call`: a card for each share to watch, the state of the user's own
/// share, or nothing at all.
#[must_use]
pub fn view<'a>(call: &CallVm) -> Element<'a, Message> {
    let mut area = column![].spacing(8);
    for share in call.remote_shares.iter() {
        area = area.push(offer(share));
    }
    if let Some(line) = call.share_prompt.as_ref().map(prompt_line) {
        area = area.push(text(line).boxed());
    }
    if let Some(share) = &call.local_share {
        area = area.push(text(indicator_line(share)).boxed());
    }
    area.boxed()
}

/// A card above the stage, because a new share must not be missed.
fn offer<'a>(share: &RemoteShareVm) -> Element<'a, Message> {
    let (line, label, watch) = if share.watching {
        (
            format!("Watching {}'s screen", share.user),
            "Stop watching",
            false,
        )
    } else {
        (
            format!("{} is sharing their screen", share.user),
            "Watch",
            true,
        )
    };
    let button = focusable_button(
        text(label),
        Message::Share(ShareMsg::Watch(share.user.clone(), watch)),
    );
    container(row![text(line).size(20), button].spacing(16))
        .padding(12)
        .style(container::bordered_box)
        .boxed()
}

/// Why the user's share is not live.
#[must_use]
pub const fn prompt_line(prompt: &SharePromptVm) -> &'static str {
    match prompt {
        SharePromptVm::WaitingForStream => "Waiting for your stream to send a picture.",
        SharePromptVm::StartFailed => "The screen share did not start.",
    }
}

/// What the user's own live share sends.
#[must_use]
pub fn indicator_line(share: &ShareVm) -> String {
    let video = match &share.video {
        SharedVideo::Monitor { name } => format!("monitor {name}"),
        SharedVideo::Window { title } => format!("window {title}"),
        SharedVideo::Stream { name } => format!("stream {name}"),
    };
    let audio = match &share.audio {
        SharedAudio::Application { name } => format!("audio from {name}"),
        SharedAudio::SystemMix => "all desktop audio".to_owned(),
        SharedAudio::Stream { name } => format!("audio from stream {name}"),
        SharedAudio::None => "no audio".to_owned(),
    };
    let mut line = format!("You are sharing {video}, with {audio}");
    if share.follow_active_tab {
        line.push_str(", following the active tab");
    }
    if share.transcoded {
        line.push_str(" (re-encoded)");
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(audio: SharedAudio) -> ShareVm {
        ShareVm {
            video: SharedVideo::Window {
                title: "Notes".into(),
            },
            audio,
            follow_active_tab: false,
            transcoded: true,
            audio_can_change: false,
        }
    }

    #[test]
    fn the_indicator_names_the_picture_the_audio_and_a_re_encode() {
        assert_eq!(
            indicator_line(&share(SharedAudio::SystemMix)),
            "You are sharing window Notes, with all desktop audio (re-encoded)"
        );
    }

    #[test]
    fn each_prompt_has_its_own_words() {
        assert_ne!(
            prompt_line(&SharePromptVm::WaitingForStream),
            prompt_line(&SharePromptVm::StartFailed)
        );
    }
}
