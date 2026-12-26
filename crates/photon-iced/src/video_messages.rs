//! A video in its row: its picture with a button to play it, and below that a bar to move
//! through it and its time.
//!
//! A song has just the button, the bar and the time. A video can also be looked at larger, on a
//! card over the window, which has the same controls and keys for them.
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
use photon_api::timeline::TimelineRow;
use photon_api::videos::VideoPlaying;
use photon_api::videos::target;
use photon_api::voice_messages::VoiceState;
use photon_api::voice_messages::clock;
use photon_text::tr;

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

/// Between the picture on the card and its bar.
const GAP: f32 = 8.0;

/// How wide the bar of a song is, with its button and time.
const SONG_WIDTH: f32 = 360.0;

/// The button that shows a video larger, and the one that ends that.
pub const LARGER: &str = "Larger";
pub const CLOSE: &str = "Close";

/// How far Left and Right go on the card.
const SKIP: Duration = Duration::from_secs(5);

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
    /// Look at this one larger, playing.
    Larger(MediaKey),
    /// Back to the chat, where it goes on.
    Close,
    /// Play or pause the one shown larger.
    Toggle,
    /// Go this many steps on, or back, in the one shown larger.
    Skip { back: bool },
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
    /// The video shown larger.
    large: Option<Attachment>,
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

    /// Look at `video` larger.
    pub fn enlarge(&mut self, video: Attachment) {
        self.large = Some(video);
    }

    pub fn close(&mut self) {
        self.large = None;
    }

    /// The video shown larger.
    #[must_use]
    pub fn enlarged(&self) -> Option<MediaKey> {
        key_of(self.large.as_ref()?).map(|key| MediaKey::new(Arc::clone(key)))
    }

    /// Take the messages on screen. The video shown larger goes with its message.
    pub fn keep_shown<'a>(&mut self, mut rows: impl Iterator<Item = &'a TimelineRow>) {
        let Some(key) = self.large.as_ref().and_then(key_of) else {
            return;
        };
        if !rows.any(|row| row.attachment.as_ref().and_then(key_of) == Some(key)) {
            self.large = None;
        }
    }

    /// Whether the video `key` goes on by itself: it plays, or will once it is here.
    #[must_use]
    pub fn goes(&self, key: &MediaKey) -> bool {
        self.of(key.as_str())
            .is_some_and(|playing| goes(Some(playing.state)))
    }

    /// Where one skip leads in the video `key`.
    #[must_use]
    pub fn skip(&self, key: &MediaKey, back: bool) -> Option<Duration> {
        let playing = self.of(key.as_str())?;
        Some(if back {
            playing.at.saturating_sub(SKIP)
        } else {
            let to = playing.at.saturating_add(SKIP);
            playing.length.map_or(to, |length| to.min(length))
        })
    }

    /// Lets the bar go once it was held for [`SETTLES`].
    pub fn subscription(&self) -> Subscription<Message> {
        let settles = if self.moving.is_some() {
            iced::time::every(SETTLES).map(|_| send(VideoMsg::Moved))
        } else {
            Subscription::none()
        };
        let keys = if self.large.is_some() {
            iced::keyboard::listen().filter_map(video_key)
        } else {
            Subscription::none()
        };
        Subscription::batch([settles, keys])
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
            let line = self.controls(&key, state, *length, SONG_WIDTH, Kind::Song);
            return Some(with_failure(line, state, SONG_WIDTH));
        }
        let Attachment::Video { width, height, .. } = video else {
            return None;
        };
        let room = area(width.zip(*height));
        let mut row = self.sized(video, room, pictures)?;
        if let Some(event) = event.filter(|_| self.to_call) {
            let show = Message::Together(TogetherMsg::Show(event.clone()));
            let button = focusable_button(text(tr(SHOW)).size(look::size::SMALL), show)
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
            let room = Size::new(room.width, (room.height - BAR_HEIGHT - 4.0).max(0.0));
            let shown = self.sized(video, filled(said.unwrap_or(USUAL), room), pictures);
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
        let in_hand = self.of(key);
        let state = in_hand.map(|playing| playing.state);
        // Its pictures are on the card while that is open.
        let here = in_hand.is_some() && self.enlarged().is_none_or(|large| large.as_str() != &**key);
        let key = MediaKey::new(Arc::clone(key));
        let poster = pictured.then(|| pictures.get(&key, PictureSize::Thumbnail));
        let shown = self.screen(&key, here, poster.flatten(), area);
        let controls = self.controls(&key, state, *length, area.width, Kind::Video);
        let lines = column![shown, controls].spacing(4).boxed();
        Some(with_failure(lines, state, area.width))
    }

    /// The card with the video shown larger. Nothing while there is none.
    #[must_use]
    pub fn card<'a>(&'a self, pictures: &'a Pictures) -> Option<Element<'a, Message>> {
        let video = self.large.as_ref()?;
        let Attachment::Video {
            name,
            key,
            width,
            height,
            length,
            ..
        } = video
        else {
            return None;
        };
        let state = self.of(key).map(|playing| playing.state);
        let key = MediaKey::new(Arc::clone(key));
        let said = width.zip(*height).unwrap_or(USUAL);
        let close = focusable_button(text(tr(CLOSE)), send(VideoMsg::Close)).style(look::secondary);
        let bar = row![text(name.to_string()).size(14).width(Fill), close]
            .spacing(12)
            .align_y(Center);
        let body = responsive(move |room| {
            let poster = pictures.get(&key, PictureSize::Thumbnail);
            let below = if state == Some(VoiceState::Failed) {
                BAR_HEIGHT * 2.0
            } else {
                BAR_HEIGHT
            };
            let left = Size::new(room.width, (room.height - below - GAP).max(0.0));
            let area = filled(said, left);
            let shown = self.screen(&key, self.of(key.as_str()).is_some(), poster, area);
            let controls = self.controls(&key, state, *length, room.width, Kind::Large);
            let lines = column![container(shown).center(Fill).height(left.height), controls]
                .spacing(GAP)
                .boxed();
            with_failure(lines, state, room.width)
        });
        Some(
            column![bar, body]
                .spacing(12)
                .width(Fill)
                .height(Fill)
                .boxed(),
        )
    }

    /// The video's picture, with a button over it to play it while it does not.
    fn screen<'a>(
        &self,
        key: &MediaKey,
        in_hand: bool,
        poster: Option<&Shown>,
        area: Size,
    ) -> Element<'a, Message> {
        let under = self.picture(in_hand, poster, area);
        if self.goes(key) {
            return under;
        }
        // Seen on a picture of any colour.
        let play = icons::icon(Icon::Play, 28.0, look::TEXT);
        let play = focusable_button(play, send(VideoMsg::Play(key.clone())))
            .named(tr!("Play"))
            .padding(14)
            .style(look::over_video);
        stack![under, container(play).center(Fill)]
            .width(area.width)
            .height(area.height)
            .boxed()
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
        kind: Kind,
    ) -> Element<'a, Message> {
        let playing = self.of(key.as_str());
        let length = playing.and_then(|playing| playing.length).or(length);
        let held = self.moving.as_ref().filter(|(moving, _)| moving == key);
        let at = held.map_or_else(
            || playing.map_or(Duration::ZERO, |playing| playing.at),
            |(_, to)| *to,
        );
        let mut line = row![].spacing(10).align_y(Center).width(width).height(BAR_HEIGHT);
        // A video has the button to play it on its picture.
        let button = match (goes(state), kind) {
            (true, _) => Some((Icon::Pause, VideoMsg::Pause)),
            (false, Kind::Song) => Some((Icon::Play, VideoMsg::Play(key.clone()))),
            (false, Kind::Video | Kind::Large) => None,
        };
        if let Some((sign, press)) = button {
            let name = if sign == Icon::Play { tr!("Play") } else { tr!("Pause") };
            let button = focusable_button(tinted(sign, 14.0, look::main), send(press))
                .named(name)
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
            (Some(VoiceState::Loading), _) => tr(LOADING).to_owned(),
            (Some(_), Some(length)) => format!("{} / {}", clock(at), clock(length)),
            (None, Some(length)) => clock(length),
            (_, None) => String::new(),
        };
        line = line.push(text(time).size(12).style(look::quiet_text).boxed());
        if kind == Kind::Video {
            let larger = focusable_button(text(tr(LARGER)).size(12), send(VideoMsg::Larger(key.clone())));
            line = line.push(larger.padding([4, 6]).style(look::ghost).boxed());
        }
        line.boxed()
    }
}

/// What a bar with controls is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Song,
    /// A video in its row.
    Video,
    /// A video on the card.
    Large,
}

const fn goes(state: Option<VoiceState>) -> bool {
    matches!(state, Some(VoiceState::Playing | VoiceState::Loading))
}

/// The key of a video.
const fn key_of(attachment: &Attachment) -> Option<&Arc<str>> {
    match attachment {
        Attachment::Video { key, .. } => Some(key),
        _ => None,
    }
}

/// The keys of the card: Space plays and pauses, Left and Right skip.
#[must_use]
// Subscription::filter_map hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn video_key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::Event;
    use iced::keyboard::Key;
    use iced::keyboard::key::Named;
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if !modifiers.is_empty() {
        return None;
    }
    Some(send(match key {
        Key::Named(Named::Space) => VideoMsg::Toggle,
        Key::Named(Named::ArrowLeft) => VideoMsg::Skip { back: true },
        Key::Named(Named::ArrowRight) => VideoMsg::Skip { back: false },
        _ => return None,
    }))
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
    let failed = text(tr(FAILED)).size(12).style(look::alarm_text).width(width);
    column![lines, failed].spacing(4).boxed()
}

/// As large as a picture of the shape `said` can be inside `room`, small ones made larger too.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a side in pixels fits f32"
)]
fn filled(said: (u32, u32), room: Size) -> Size {
    let (width, height) = (f64::from(said.0.max(1)), f64::from(said.1.max(1)));
    let scale = (f64::from(room.width) / width).min(f64::from(room.height) / height);
    Size::new((width * scale) as f32, (height * scale) as f32)
}

/// How large a video is drawn whose pictures its sender says are `said` large. The size stays
/// as it plays, so nothing around it moves.
fn area(said: Option<(u32, u32)>) -> Size {
    let fitted = fit_within(said.unwrap_or(USUAL), THUMBNAIL_BOX);
    Size::new(fitted.width.max(LEAST.width), fitted.height.max(LEAST.height))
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
    fn on_the_card_a_video_fills_the_room_there_is() {
        let room = Size::new(800.0, 600.0);
        assert_eq!(filled((64, 48), room), room);
        assert_eq!(filled((160, 90), room), Size::new(800.0, 450.0));
        assert_eq!(filled((100, 200), room), Size::new(300.0, 600.0));
        assert_eq!(filled((0, 0), room), Size::new(600.0, 600.0));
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
