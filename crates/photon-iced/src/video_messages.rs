//! A video in its row: its picture with a button to play it, and below that a bar to move
//! through it and its time. A song has just the button, the bar and the time.
//!
//! The core holds what plays ([`photon_api::videos`]) and lends its pictures, which are drawn
//! as those of a call are.

use std::sync::Arc;
use std::time::Duration;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Size;
use iced::Subscription;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::image;
use iced::widget::responsive;
use iced::widget::row;
use iced::widget::shader;
use iced::widget::slider;
use iced::widget::stack;
use iced::widget::text;
use photon_api::EventId;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::timeline::Attachment;
use photon_api::videos::VideoPlaying;
use photon_api::videos::target;
use photon_api::voice_messages::VoiceState;
use photon_api::voice_messages::clock;

use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::icons::tinted;
use crate::image_viewer::fit_within;
use crate::look;
use crate::media::Pictures;
use crate::media::Shown;
use crate::shell::Message;
use crate::tile::VideoTile;
use crate::timeline::THUMBNAIL_BOX;
use crate::video::VideoFrames;
use crate::watch_together::SHOW;
use crate::watch_together::TogetherMsg;

/// Said of one that would not play.
pub const FAILED: &str =
    "This can't be played here. Save it to open it elsewhere, or press play to try again.";

/// Said while it is fetched.
pub const LOADING: &str = "Loading…";

/// The shape of a video whose sender did not say.
const USUAL: (u32, u32) = (1280, 720);
/// However odd the shape the sender gave, its button and bar fit.
const LEAST: Size = Size::new(240.0, 120.0);

/// Moved by the keyboard or the wheel, the bar is never let go. It plays from there after this.
const SETTLES: Duration = Duration::from_millis(500);

/// As high as the button beside the bar, which comes and goes.
const BAR_HEIGHT: f32 = 28.0;

/// How wide the bar of a song is, with its button and time.
const SONG_WIDTH: f32 = 360.0;

/// How far one press of an arrow key moves, in seconds.
const STEP: f32 = 0.1;

/// What a video reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoMsg {
    /// Play this one, from where it was paused or else from its start.
    Play(MediaKey),
    /// What was asked to play does, or cannot.
    Asked,
    Pause,
    /// The bar is moved to this far into this one.
    Move { key: MediaKey, to: Duration },
    /// The bar was let go: play from there.
    Moved,
}

const fn send(message: VideoMsg) -> Message {
    Message::Video(message)
}

/// The videos as the iced GUI draws them.
#[derive(Debug, Default)]
pub struct VideosArea {
    /// They can play here. Otherwise each is drawn as a file.
    pub can_play: bool,
    /// This user is in the call of the open room, and can show it a video.
    pub to_call: bool,
    playing: Option<VideoPlaying>,
    /// Where the bar is held, and of which video.
    moving: Option<(MediaKey, Duration)>,
    /// The picture of the one that plays.
    pub frames: VideoFrames,
}

impl VideosArea {
    pub fn show(&mut self, playing: Option<&VideoPlaying>) {
        self.playing = playing.cloned();
    }

    /// The bar is held at `to` in the video `key`.
    pub fn hold(&mut self, key: MediaKey, to: Duration) {
        self.moving = Some((key, to));
    }

    /// The bar was let go: where it was held, if it was.
    pub const fn let_go(&mut self) -> Option<(MediaKey, Duration)> {
        self.moving.take()
    }

    /// Lets the bar go once it was held for [`SETTLES`].
    pub fn subscription(&self) -> Subscription<Message> {
        if self.moving.is_none() {
            return Subscription::none();
        }
        iced::time::every(SETTLES).map(|_| send(VideoMsg::Moved))
    }

    /// How the video `key` is doing, if it is the one in hand.
    fn of(&self, key: &str) -> Option<&VideoPlaying> {
        self.playing
            .as_ref()
            .filter(|playing| playing.key.as_str() == key)
    }

    /// What the height of the row of `key` hangs on besides its message.
    #[must_use]
    pub fn sight(&self, key: &str) -> (bool, bool, bool) {
        let failed = self
            .of(key)
            .is_some_and(|playing| playing.state == VoiceState::Failed);
        (self.can_play, failed, self.to_call)
    }

    /// `video`, or a song, without its name and caption, which the row's text says; `None` for another kind of attachment.
    #[must_use]
    pub fn view<'a>(
        &self,
        video: &Attachment,
        event: Option<&EventId>,
        pictures: &Pictures,
    ) -> Option<Element<'a, Message>> {
        if let Attachment::Audio { key, length, .. } = video {
            let state = self.of(key).map(|playing| playing.state);
            let key = MediaKey::new(Arc::clone(key));
            let line = self.controls(&key, state, *length, SONG_WIDTH, true);
            return Some(with_failure(line, state, SONG_WIDTH));
        }
        let Attachment::Video { width, height, .. } = video else {
            return None;
        };
        let room = area(width.zip(*height));
        let mut row = self.sized(video, room, pictures)?;
        if let Some(event) = event.filter(|_| self.to_call) {
            let show = Message::Together(TogetherMsg::Show(event.clone()));
            let button = focusable_button(text(SHOW).size(look::size::SMALL), show)
                .padding([4, 10])
                .style(look::secondary);
            row = column![row, button.boxed()].spacing(4).boxed();
        }
        Some(row)
    }

    /// The video as large as its place lets it, for the people of a call who watch it together.
    #[must_use]
    pub fn large<'a>(&'a self, video: &'a Attachment, pictures: &'a Pictures) -> Element<'a, Message> {
        responsive(move |room| {
            let said = match video {
                Attachment::Video { width, height, .. } => width.zip(*height),
                _ => None,
            };
            // Below the video are its bar and a gap.
            let room = Size::new(room.width, room.height - BAR_HEIGHT - 4.0);
            let shown = self.sized(video, filling(said, room), pictures);
            container(shown.unwrap_or_else(|| iced::widget::Space::new().boxed()))
                .center_x(Fill)
                .boxed()
        })
        .boxed()
    }

    /// A video on `area`, over the controls that go with it.
    fn sized<'a>(
        &self,
        video: &Attachment,
        area: Size,
        pictures: &Pictures,
    ) -> Option<Element<'a, Message>> {
        let Attachment::Video {
            key,
            length,
            pictured,
            ..
        } = video
        else {
            return None;
        };
        let playing = self.of(key);
        let state = playing.map(|playing| playing.state);
        let key = MediaKey::new(Arc::clone(key));
        let poster = pictured.then(|| pictures.get(&key, PictureSize::Thumbnail));
        let under = self.picture(playing.is_some(), poster.flatten(), area);
        let goes = matches!(state, Some(VoiceState::Playing | VoiceState::Loading));
        let shown = if goes {
            under
        } else {
            // Seen on a picture of any colour.
            let play = icons::icon(Icon::Play, 28.0, look::TEXT);
            let play = focusable_button(play, send(VideoMsg::Play(key.clone())))
                .padding(14)
                .style(look::over_video);
            stack![under, container(play).center(Fill)]
                .width(area.width)
                .height(area.height)
                .boxed()
        };
        let controls = self.controls(&key, state, *length, area.width, false);
        let lines = column![shown, controls].spacing(4).boxed();
        Some(with_failure(lines, state, area.width))
    }

    /// The newest picture of the one `in_hand`, or else the one its sender gave, on black.
    fn picture<'a>(
        &self,
        in_hand: bool,
        poster: Option<&Shown>,
        area: Size,
    ) -> Element<'a, Message> {
        let target = target();
        let newest = self.frames.picture(&target).filter(|_| in_hand);
        let drawn: Element<'a, Message> = match (newest, poster) {
            (Some(picture), _) => {
                let picture = Arc::clone(picture);
                shader(VideoTile::new(target, picture, self.frames.gpu().clone()))
                    .width(Fill)
                    .height(Fill)
                    .boxed()
            }
            (None, Some(Shown::Ready { handle, .. })) => {
                image(handle.clone()).width(Fill).height(Fill).boxed()
            }
            _ => iced::widget::Space::new().boxed(),
        };
        container(drawn)
            .width(area.width)
            .height(area.height)
            .style(look::video)
            .clip(true)
            .boxed()
    }

    fn controls<'a>(
        &self,
        key: &MediaKey,
        state: Option<VoiceState>,
        length: Option<Duration>,
        width: f32,
        song: bool,
    ) -> Element<'a, Message> {
        let playing = self.of(key.as_str());
        let length = playing.and_then(|playing| playing.length).or(length);
        let held = self.moving.as_ref().filter(|(moving, _)| moving == key);
        let at = held.map_or_else(
            || playing.map_or(Duration::ZERO, |playing| playing.at),
            |(_, to)| *to,
        );
        let mut line = row![].spacing(10).align_y(Center).width(width).height(BAR_HEIGHT);
        let goes = matches!(state, Some(VoiceState::Playing | VoiceState::Loading));
        // A video has the button to play it on its picture.
        let button = match (goes, song) {
            (true, _) => Some((Icon::Pause, VideoMsg::Pause)),
            (false, true) => Some((Icon::Play, VideoMsg::Play(key.clone()))),
            (false, false) => None,
        };
        if let Some((sign, press)) = button {
            let button = focusable_button(tinted(sign, 14.0, look::main), send(press))
                .padding(6)
                .style(look::secondary);
            line = line.push(button.boxed());
        }
        if let Some(length) = length {
            let key = key.clone();
            let bar = slider(0.0..=length.as_secs_f32(), at.as_secs_f32(), move |to| {
                let to = Duration::try_from_secs_f32(to).unwrap_or_default();
                send(VideoMsg::Move { key: key.clone(), to })
            })
            .step(STEP)
            .on_release(send(VideoMsg::Moved));
            line = line.push(bar.boxed());
        }
        let time = match (state, length) {
            (Some(VoiceState::Loading), _) => LOADING.to_owned(),
            (Some(_), Some(length)) => format!("{} / {}", clock(at), clock(length)),
            (None, Some(length)) => clock(length),
            (_, None) => String::new(),
        };
        line.push(text(time).size(12).style(look::quiet_text).boxed())
            .boxed()
    }
}

/// `lines`, with what to say of one that would not play.
fn with_failure(
    lines: Element<'_, Message>,
    state: Option<VoiceState>,
    width: f32,
) -> Element<'_, Message> {
    if state != Some(VoiceState::Failed) {
        return lines;
    }
    let failed = text(FAILED).size(12).style(look::alarm_text).width(width);
    column![lines, failed].spacing(4).boxed()
}

/// How large a video is drawn whose pictures its sender says are `said` large. The size stays
/// as it plays, so nothing around it moves.
fn area(said: Option<(u32, u32)>) -> Size {
    let fitted = fit_within(said.unwrap_or(USUAL), THUMBNAIL_BOX);
    Size::new(fitted.width.max(LEAST.width), fitted.height.max(LEAST.height))
}

/// As large as `room` lets a video be whose pictures its sender says are `said` large.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "the shape of a picture fits f32"
)]
fn filling(said: Option<(u32, u32)>, room: Size) -> Size {
    let said = said.filter(|(width, height)| *width > 0 && *height > 0);
    let (width, height) = said.unwrap_or(USUAL);
    let shape = (f64::from(width) / f64::from(height)) as f32;
    let width = room.width.min(room.height * shape);
    Size::new(width.max(0.0), (width / shape).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_of_any_shape_has_room_for_its_controls() {
        assert_eq!(area(None), Size::new(480.0, 270.0));
        assert_eq!(area(Some((1080, 1920))), Size::new(240.0, 360.0));
        assert_eq!(area(Some((u32::MAX, 1))), Size::new(480.0, 120.0));
        assert_eq!(area(Some((0, 0))), LEAST);
    }

    #[test]
    fn a_large_video_fills_its_room_and_keeps_its_shape() {
        let room = Size::new(1000.0, 500.0);
        assert_eq!(filling(Some((400, 100)), room), Size::new(1000.0, 250.0));
        assert_eq!(filling(Some((100, 100)), room), Size::new(500.0, 500.0));
        assert_eq!(filling(Some((0, 5)), room), filling(None, room));
        assert_eq!(filling(None, Size::ZERO), Size::ZERO);
    }

    #[test]
    fn the_bar_is_let_go_once() {
        let mut videos = VideosArea::default();
        let key = MediaKey::new("mxc://example.org/clip");
        videos.hold(key.clone(), Duration::ZERO);
        videos.hold(key.clone(), SETTLES);
        assert_eq!(videos.let_go(), Some((key, SETTLES)));
        assert_eq!(videos.let_go(), None);
    }
}
