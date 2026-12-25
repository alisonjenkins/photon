//! A voice message in its row: a button to play it, its shape in bars, and its time.
//!
//! Pressing a bar plays from there. The core holds what plays
//! ([`photon_api::voice_messages`]).

use std::sync::Arc;
use std::time::Duration;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Theme;
use iced::Widget as _;
use iced::border;
use iced::widget::Row;
use iced::widget::container;
use iced::widget::mouse_area;
use iced::widget::row;
use iced::widget::text;
use photon_api::media::MediaKey;
use photon_api::voice_messages::Loudness;
use photon_api::voice_messages::VoicePlaying;
use photon_api::voice_messages::VoiceSpeed;
use photon_api::voice_messages::VoiceState;
use photon_api::voice_messages::clock;

use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::icons::tinted;
use crate::look;
use crate::shell::Message;

/// Said of one that would not play.
pub const FAILED: &str = "This voice message can't be played. Press play to try again.";

/// Said while it is fetched.
pub const LOADING: &str = "Loading…";

/// How many bars its shape is drawn in.
const BARS: u16 = 48;
const BAR_WIDTH: f32 = 3.0;
/// The room a bar takes with the gap to the next; all of it can be pressed.
const BAR_STEP: f32 = 5.0;
const SHAPE_HEIGHT: f32 = 28.0;
/// A silent step is still seen.
const LEAST_BAR: f32 = 3.0;

/// What a voice message reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceMessageMsg {
    /// Play this one, from this far into it or else from where it was paused.
    Play {
        key: MediaKey,
        from: Option<Duration>,
    },
    /// What was asked to play does, or cannot.
    Asked,
    Pause,
    /// Play them all at this speed.
    Speed(VoiceSpeed),
}

const fn send(message: VoiceMessageMsg) -> Message {
    Message::VoiceMessage(message)
}

/// The voice messages as the iced GUI draws them.
#[derive(Debug, Default)]
pub struct VoiceMessagesArea {
    /// They can play here. Otherwise each is drawn as a file.
    pub can_play: bool,
    playing: Option<VoicePlaying>,
    /// How fast they play.
    pub speed: VoiceSpeed,
}

/// What the row of a voice message looks like, by which it is drawn anew.
pub type Sight = (bool, VoiceSpeed, Option<(u8, Duration, Option<Duration>)>);

impl VoiceMessagesArea {
    pub fn show(&mut self, playing: Option<&VoicePlaying>) {
        self.playing = playing.cloned();
    }

    /// How the message `key` is doing, if it is the one in hand.
    fn of(&self, key: &str) -> Option<&VoicePlaying> {
        self.playing
            .as_ref()
            .filter(|playing| playing.key.as_str() == key)
    }

    /// What the row of `key` hangs on besides its message.
    #[must_use]
    pub fn sight(&self, key: &str) -> Sight {
        let playing = self.of(key).map(|playing| {
            let state = match playing.state {
                VoiceState::Loading => 0,
                VoiceState::Playing => 1,
                VoiceState::Paused => 2,
                VoiceState::Failed => 3,
            };
            (state, playing.at, playing.length)
        });
        (self.can_play, self.speed, playing)
    }

    /// The message `key`, which the sender says is `length` long and `loudness` loud.
    #[must_use]
    pub fn view<'a>(
        &self,
        key: &Arc<str>,
        length: Option<Duration>,
        loudness: &[Loudness],
    ) -> Element<'a, Message> {
        let playing = self.of(key);
        let state = playing.map(|playing| playing.state);
        let at = playing.map_or(Duration::ZERO, |playing| playing.at);
        let length = playing.and_then(|playing| playing.length).or(length);
        let media = MediaKey::new(Arc::clone(key));
        let goes = matches!(state, Some(VoiceState::Playing | VoiceState::Loading));
        let (sign, press) = if goes {
            (Icon::Pause, VoiceMessageMsg::Pause)
        } else {
            let play = VoiceMessageMsg::Play {
                key: media.clone(),
                from: None,
            };
            (Icon::Play, play)
        };
        let button = focusable_button(tinted(sign, 16.0, look::main), send(press))
            .padding(8)
            .style(look::secondary);
        let time = match (state, length) {
            (Some(VoiceState::Loading), _) => LOADING.to_owned(),
            (Some(_), Some(length)) => format!("{} / {}", clock(at), clock(length)),
            (None, Some(length)) => clock(length),
            (_, None) => String::new(),
        };
        let line = row![
            button,
            shape(&media, at, length, loudness),
            text(time).size(12).style(look::quiet_text),
            speed_button(self.speed),
        ]
        .spacing(10)
        .align_y(Center);
        if state == Some(VoiceState::Failed) {
            let failed = text(FAILED).size(12).style(look::alarm_text);
            return iced::widget::column![line, failed].spacing(4).boxed();
        }
        line.boxed()
    }
}

/// Says how fast voice messages play, and goes to the next speed on a press.
fn speed_button<'a>(speed: VoiceSpeed) -> Element<'a, Message> {
    let label = text(format!("{}×", speed.times())).size(12).center();
    // As wide with every speed, so that nothing beside it moves.
    focusable_button(label.width(24), send(VoiceMessageMsg::Speed(speed.next())))
        .padding([4, 6])
        .style(look::ghost)
        .boxed()
}

/// How loud bar `bar` of [`BARS`] is: the loudest of the steps it stands for.
fn height_of(bar: u16, loudness: &[Loudness]) -> f32 {
    let steps = loudness.len();
    let bars = usize::from(BARS);
    let place = |bar: u16| usize::from(bar).saturating_mul(steps).checked_div(bars).unwrap_or(0);
    let from = place(bar);
    let to = place(bar.saturating_add(1)).max(from.saturating_add(1));
    let loudest = loudness
        .get(from..to.min(steps))
        .unwrap_or_default()
        .iter()
        .map(|step| step.share())
        .fold(0.0, f32::max);
    (loudest * SHAPE_HEIGHT).max(LEAST_BAR)
}

/// Where bar `bar` starts in a message `length` long.
fn start_of(bar: u16, length: Duration) -> Duration {
    length
        .saturating_mul(u32::from(bar))
        .checked_div(u32::from(BARS))
        .unwrap_or_default()
}

/// The message's shape, its bars lit as far as it was heard. Pressing one plays from there,
/// once it is known how long the message is.
fn shape<'a>(
    key: &MediaKey,
    at: Duration,
    length: Option<Duration>,
    loudness: &[Loudness],
) -> Element<'a, Message> {
    let bars = (0..BARS).map(|bar| {
        let start = length.map(|length| start_of(bar, length));
        let heard = at > Duration::ZERO && start.is_some_and(|start| start < at);
        let colour = if heard { look::accent } else { look::faint };
        let drawn = container(iced::widget::Space::new())
            .width(BAR_WIDTH)
            .height(height_of(bar, loudness))
            .style(move |theme: &Theme| container::Style {
                background: Some(colour(theme).into()),
                border: border::rounded(BAR_WIDTH / 2.0),
                ..container::Style::default()
            });
        let room = container(drawn).width(BAR_STEP).center_y(Fill);
        let Some(start) = start else {
            return room.boxed();
        };
        mouse_area(room)
            .on_press(send(VoiceMessageMsg::Play {
                key: key.clone(),
                from: Some(start),
            }))
            .interaction(iced::mouse::Interaction::Pointer)
            .boxed()
    });
    Row::with_children(bars).height(SHAPE_HEIGHT).boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_is_as_high_as_the_loudest_step_in_it() {
        let quiet = [Loudness::new(0); 96];
        let mut loud = quiet;
        if let Some(step) = loud.get_mut(3) {
            *step = Loudness::new(1024);
        }
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(near(height_of(1, &loud), SHAPE_HEIGHT));
        assert!(near(height_of(2, &loud), LEAST_BAR));
        assert!(near(height_of(47, &quiet), LEAST_BAR));
        // Fewer steps than bars, and none.
        assert!(near(height_of(47, &[Loudness::new(1024)]), SHAPE_HEIGHT));
        assert!(near(height_of(5, &[]), LEAST_BAR));
    }

    #[test]
    fn a_bar_starts_where_its_share_of_the_message_does() {
        let length = Duration::from_secs(96);
        assert_eq!(start_of(0, length), Duration::ZERO);
        assert_eq!(start_of(24, length), Duration::from_secs(48));
    }
}
