//! Screen shares in a call (parity rows 67 to 71): the prompt that names a person sharing with
//! its Watch button, what the user's own share sends, and why a share is not live.
//!
//! [`ShareArea`] is the GUI's `ScreenShareView`: it keeps the user's own share and its prompt
//! as the core last showed them. Starting, stopping, the share's audio and "Follow active tab"
//! are the call bar's buttons and shortcuts ([`crate::call_bar`]).

use iced::Element;
use iced::Widget as _;
use iced::widget::{column, container, row, shader, text};
use photon_api::UserId;
use photon_api::calls::CallVm;
use photon_api::frames::VideoTrack;
use photon_api::frontend::ScreenShareView;
use photon_api::share::{RemoteShareVm, ShareFlow, SharePromptVm, ShareVm, SharedAudio, SharedVideo};
use photon_api::share_cut::ShareSends;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::shell::Message;
use crate::tile::VideoTile;
use crate::video::VideoFrames;

/// The size a previewed share is drawn in on its card: enough to tell what is shared.
const PREVIEW_SIZE: (f32, f32) = (400.0, 225.0);

/// What the user pressed in a share prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareMsg {
    /// Look at the share of this person before watching it, or stop.
    Preview(UserId, bool),
    /// Start or stop watching the share of this person.
    Watch(UserId, bool),
}

/// The screen-share area: the user's own share and why it is not live, as the core showed them.
#[derive(Debug, Default)]
pub struct ShareArea {
    prompt: Option<SharePromptVm>,
    share: Option<ShareVm>,
}

impl ShareArea {
    /// The user's own live share, as last shown; `None` while nothing is shared.
    #[must_use]
    pub const fn shown_share(&self) -> Option<&ShareVm> {
        self.share.as_ref()
    }

    /// Why the user's share is not live, as last shown; `None` when there is nothing to say.
    #[must_use]
    pub const fn shown_prompt(&self) -> Option<&SharePromptVm> {
        self.prompt.as_ref()
    }

    /// A card for each of `call`'s shares to watch, why the user's share is not live, and what
    /// it sends: or nothing at all. `frames` has the picture of a share being previewed.
    #[must_use]
    pub fn view<'a>(&self, call: &CallVm, frames: &VideoFrames) -> Element<'a, Message> {
        let mut area = column![].spacing(8);
        for share in call.remote_shares.iter() {
            let previewed = call.share_preview.as_ref() == Some(&share.user);
            area = area.push(offer(share, previewed.then_some(frames)));
        }
        if let Some(line) = self.prompt.as_ref().map(prompt_line) {
            area = area.push(text(line).boxed());
        }
        if let Some(share) = &self.share {
            area = area.push(text(indicator_line(share)).boxed());
        }
        area.boxed()
    }
}

impl ScreenShareView for ShareArea {
    fn show_share(&mut self, share: Option<&ShareVm>) {
        self.share = share.cloned();
    }

    fn show_share_prompt(&mut self, prompt: Option<&SharePromptVm>) {
        self.prompt = prompt.copied();
    }
}

/// A card above the stage, because a new share must not be missed. `preview` has the share's
/// picture while it is previewed.
fn offer<'a>(share: &RemoteShareVm, preview: Option<&VideoFrames>) -> Element<'a, Message> {
    let (line, label, watch) = if share.sound_only {
        sound_offer(share)
    } else if share.watching {
        (
            tr!("Watching {name}'s screen", name = share.user),
            tr!("Stop watching"),
            false,
        )
    } else {
        (
            tr!("{name} is sharing their screen", name = share.user),
            tr!("Watch"),
            true,
        )
    };
    let watch_button = focusable_button(
        text(label),
        Message::Share(ShareMsg::Watch(share.user.clone(), watch)),
    )
    .padding([6, 14])
    .style(crate::look::primary);
    let mut line = row![text(line).size(crate::look::size::TITLE)]
        .spacing(16)
        .align_y(iced::Alignment::Center);
    // A share that is only sound has no picture to preview.
    if !(share.watching || share.sound_only) {
        let (label, on) = if preview.is_some() {
            (tr!("Stop preview"), false)
        } else {
            (tr!("Preview"), true)
        };
        let press = Message::Share(ShareMsg::Preview(share.user.clone(), on));
        line = line.push(
            focusable_button(text(label), press)
                .padding([6, 14])
                .style(crate::look::secondary)
                .boxed(),
        );
    }
    let mut card = column![line.push(watch_button.boxed())].spacing(12);
    if let Some(frames) = preview {
        card = card.push(preview_picture(&share.user, frames));
    }
    container(card)
        .padding(12)
        .style(crate::look::raised)
        .boxed()
}

/// What `user` shares now, or that its picture is on the way.
fn preview_picture<'a>(user: &UserId, frames: &VideoFrames) -> Element<'a, Message> {
    let picture = frames
        .pictures()
        .find(|(target, _)| target.track == VideoTrack::Screen && &target.user == user);
    let inside: Element<'a, Message> = picture.map_or_else(
        || {
            text(tr!("Waiting for the picture…"))
                .size(crate::look::size::BODY)
                .style(crate::look::quiet_text)
                .boxed()
        },
        |(target, picture)| {
            let tile = VideoTile::new(target.clone(), picture.clone(), frames.gpu().clone());
            shader(tile)
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .boxed()
        },
    );
    let (width, height) = PREVIEW_SIZE;
    container(inside)
        .center_x(width)
        .center_y(height)
        .style(crate::look::island)
        .boxed()
}

/// The words of [`offer`] for a share with no picture.
fn sound_offer(share: &RemoteShareVm) -> (String, &'static str, bool) {
    if share.watching {
        (
            tr!("Listening to {name}'s sound", name = share.user),
            tr!("Stop listening"),
            false,
        )
    } else {
        (tr!("{name} is sharing sound", name = share.user), tr!("Listen"), true)
    }
}

/// Why the user's share is not live.
#[must_use]
pub fn prompt_line(prompt: &SharePromptVm) -> &'static str {
    match prompt {
        SharePromptVm::WaitingForStream => tr!("Waiting for your stream to send a picture."),
        SharePromptVm::StartFailed => tr!("The screen share did not start."),
    }
}

/// What the user's own live share sends.
#[must_use]
pub fn indicator_line(share: &ShareVm) -> String {
    let sound_only = share.video == SharedVideo::SoundOnly;
    if share.cut.sends == ShareSends::Nothing {
        return tr!("Nothing of your share goes out yet").to_owned();
    }
    if share.flow == ShareFlow::Paused {
        return if sound_only {
            tr!("Your share is paused. The others hear nothing of it.").to_owned()
        } else {
            tr!("Your share is paused. The others keep its last picture.").to_owned()
        };
    }
    if sound_only {
        return match &share.audio {
            SharedAudio::Application { name } => {
                tr!("You are sharing only the sound of {name}", name = name)
            }
            SharedAudio::SystemMix | SharedAudio::Stream { .. } | SharedAudio::None => {
                tr!("You are sharing only sound").to_owned()
            }
        };
    }
    let video = match &share.video {
        SharedVideo::SoundOnly => tr!("sound").to_owned(),
        SharedVideo::Monitor { name } => tr!("monitor {name}", name = name),
        SharedVideo::Window { title } => tr!("window {title}", title = title),
        SharedVideo::Camera { name } => tr!("camera {name}", name = name),
        SharedVideo::Stream { name } => tr!("stream {name}", name = name),
    };
    let audio = match &share.audio {
        SharedAudio::Application { name } => tr!("audio from {name}", name = name),
        SharedAudio::SystemMix => tr!("all desktop audio").to_owned(),
        SharedAudio::Stream { name } => tr!("audio from stream {name}", name = name),
        SharedAudio::None => tr!("no audio").to_owned(),
    };
    let mut line = if matches!(share.cut.sends, ShareSends::Part(_)) {
        tr!(
            "You are sharing a part of {video}, with {audio}",
            video = video,
            audio = audio
        )
    } else {
        tr!("You are sharing {video}, with {audio}", video = video, audio = audio)
    };
    if share.follow_active_tab {
        line.push_str(tr!(", following the active tab"));
    }
    if share.transcoded {
        line.push_str(tr!(" (re-encoded)"));
    }
    line
}

#[cfg(test)]
mod tests {
    use iced_test::simulator;
    use photon_api::share_cut::ShareCut;
    use photon_api::share_cut::SharePart;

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
            cut: ShareCut::default(),
            flow: ShareFlow::Running,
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

    #[test]
    fn the_area_keeps_and_draws_what_it_was_shown_until_cleared() {
        let mut area = ShareArea::default();
        let call = CallVm::default();
        let live = share(SharedAudio::SystemMix);
        area.show_share(Some(&live));
        area.show_share_prompt(Some(&SharePromptVm::StartFailed));
        assert_eq!(area.shown_share(), Some(&live));
        assert_eq!(area.shown_prompt(), Some(&SharePromptVm::StartFailed));
        {
            let mut ui = simulator(area.view(&call, &VideoFrames::default()));
            assert!(ui.find(indicator_line(&live).as_str()).is_ok());
            assert!(ui.find(prompt_line(&SharePromptVm::StartFailed)).is_ok());
        }
        area.show_share(None);
        area.show_share_prompt(None);
        assert_eq!(area.shown_share(), None);
        assert_eq!(area.shown_prompt(), None);
        let mut ui = simulator(area.view(&call, &VideoFrames::default()));
        assert!(ui.find(indicator_line(&live).as_str()).is_err());
        assert!(ui.find(prompt_line(&SharePromptVm::StartFailed)).is_err());
    }

    #[test]
    fn the_line_says_when_only_a_part_or_nothing_goes_out() {
        let cut = |sends| {
            let mut live = share(SharedAudio::None);
            live.cut.sends = sends;
            indicator_line(&live)
        };
        assert!(cut(ShareSends::Whole).starts_with("You are sharing window Notes"));
        assert!(
            cut(ShareSends::Part(SharePart::LEFT_HALF))
                .starts_with("You are sharing a part of window Notes")
        );
        assert!(cut(ShareSends::Nothing).starts_with("Nothing of your share goes out"));
    }

    #[test]
    fn another_persons_share_comes_from_the_call() {
        let area = ShareArea::default();
        let call = CallVm {
            remote_shares: vec![RemoteShareVm {
                user: UserId::new("@bob:example.org"),
                watching: false,
                sound_only: false,
            }]
            .into(),
            ..CallVm::default()
        };
        let mut ui = simulator(area.view(&call, &VideoFrames::default()));
        assert!(ui.find("@bob:example.org is sharing their screen").is_ok());
        assert!(ui.find("Watch").is_ok());
    }

    /// Sound with no picture is something to listen to, not to watch.
    #[test]
    fn a_share_of_sound_only_is_listened_to() {
        let bob = |watching| RemoteShareVm {
            user: UserId::new("@bob:example.org"),
            watching,
            sound_only: true,
        };
        let words = |share: &RemoteShareVm| {
            let (line, label, watch) = sound_offer(share);
            (line, label.to_owned(), watch)
        };
        assert_eq!(
            words(&bob(false)),
            ("@bob:example.org is sharing sound".to_owned(), "Listen".to_owned(), true)
        );
        assert_eq!(
            words(&bob(true)),
            ("Listening to @bob:example.org's sound".to_owned(), "Stop listening".to_owned(), false)
        );
    }

    #[test]
    fn the_line_of_a_share_of_sound_names_the_application() {
        let mut sound = share(SharedAudio::Application {
            name: "Player".into(),
        });
        sound.video = SharedVideo::SoundOnly;
        assert_eq!(indicator_line(&sound), "You are sharing only the sound of Player");
    }
}
