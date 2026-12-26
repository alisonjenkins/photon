//! A voice message in its row: a button to play it, its shape in bars, and its time.
//!
//! Pressing a bar plays from there. The core holds what plays
//! ([`photon_api::voice_messages`]).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Theme;
use iced::Widget as _;
use iced::border;
use iced::widget::Column;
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
use photon_api::voice_texts::VoiceText;
use photon_api::voice_texts::VoiceTextsVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::icons::tinted;
use crate::look;
use crate::shell::Message;

/// Said of one that would not play.
pub const FAILED: &str = "This voice message can't be played. Press play to try again.";

/// Said while it is fetched.
pub const LOADING: &str = "Loading…";

/// Said before the speech model is fetched.
const EXPLAINED: &str = "Writes out what is said, in English. This computer does it: the \
    message is sent nowhere. It needs a speech model first, which it fetches once from \
    huggingface.co.";

/// Said while there are no words yet.
pub const WRITING: &str = "Writing it out…";

/// Said when there never were any.
pub const NO_WORDS: &str = "No English words were heard in it.";

/// How wide the words may get.
const WIDEST: u32 = 480;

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
    /// Write this one out as text; `fetch` says the speech model may be fetched for it.
    WriteOut {
        key: MediaKey,
        fetch: bool,
    },
    /// Hide its text again.
    HideText(MediaKey),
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
    /// They can be written out here.
    writes: bool,
    texts: HashMap<MediaKey, VoiceText>,
}

/// What the row of a voice message looks like, by which it is drawn anew.
pub type Sight = (
    [bool; 2],
    VoiceSpeed,
    Option<(u8, Duration, Option<Duration>)>,
    Option<VoiceText>,
);

impl VoiceMessagesArea {
    pub fn show(&mut self, playing: Option<&VoicePlaying>) {
        self.playing = playing.cloned();
    }

    pub fn show_texts(&mut self, texts: &VoiceTextsVm) {
        self.writes = texts.offered;
        self.texts.clone_from(&texts.texts);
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
        let text = self.texts.get(&MediaKey::new(key)).cloned();
        ([self.can_play, self.writes], self.speed, playing, text)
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
        let name = if goes { tr!("Pause") } else { tr!("Play") };
        let button = focusable_button(tinted(sign, 16.0, look::main), send(press))
            .named(name)
            .padding(8)
            .style(look::secondary);
        let time = match (state, length) {
            (Some(VoiceState::Loading), _) => tr(LOADING).to_owned(),
            (Some(_), Some(length)) => format!("{} / {}", clock(at), clock(length)),
            (None, Some(length)) => clock(length),
            (_, None) => String::new(),
        };
        let written = self.texts.get(&media);
        let line = row![
            button,
            shape(&media, at, length, loudness),
            text(time).size(12).style(look::quiet_text),
            speed_button(self.speed),
        ]
        .extend(self.writes.then(|| write_button(&media, written)))
        .spacing(10)
        .align_y(Center);
        let failed = (state == Some(VoiceState::Failed))
            .then(|| text(tr(FAILED)).size(12).style(look::alarm_text).boxed());
        Column::new()
            .push(line.boxed())
            .extend(failed)
            .extend(written.map(|text| words(&media, text)))
            .spacing(4)
            .boxed()
    }
}

/// Writes the message out, or hides its text.
fn write_button<'a>(key: &MediaKey, written: Option<&VoiceText>) -> Element<'a, Message> {
    let again = matches!(written, None | Some(VoiceText::Failed { .. }));
    let (label, press) = if again {
        let write = VoiceMessageMsg::WriteOut {
            key: key.clone(),
            fetch: false,
        };
        (tr!("Show as text"), write)
    } else {
        (tr!("Hide text"), VoiceMessageMsg::HideText(key.clone()))
    };
    focusable_button(text(label).size(12), send(press))
        .padding([4, 8])
        .style(look::ghost)
        .boxed()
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

/// What is under the message: its words, or what they wait for.
fn words<'a>(key: &MediaKey, written: &VoiceText) -> Element<'a, Message> {
    let small = |words: String| text(words).size(12).style(look::quiet_text).boxed();
    let body = |words: String| {
        text(words)
            .size(look::size::BODY)
            .style(look::main_text)
            .selectable(true)
            .boxed()
    };
    let shown = match written {
        VoiceText::NeedsModel { bytes } => {
            let fetch = VoiceMessageMsg::WriteOut {
                key: key.clone(),
                fetch: true,
            };
            let label = tr!("Fetch {size} MB", size = bytes.div_ceil(1_000_000));
            let fetch = focusable_button(text(label).size(look::size::SMALL), send(fetch))
                .padding([6, 12])
                .style(look::primary);
            iced::widget::column![small(tr(EXPLAINED).to_owned()), fetch]
                .spacing(8)
                .boxed()
        }
        VoiceText::Fetching { percent } => small(tr!("Fetching the speech model: {percent} %", percent = percent)),
        VoiceText::Writing(words) if words.is_empty() => small(tr(WRITING).to_owned()),
        VoiceText::Writing(words) => body(format!("{words}…")),
        VoiceText::Written(words) if words.is_empty() => small(tr(NO_WORDS).to_owned()),
        VoiceText::Written(words) => body(words.to_string()),
        VoiceText::Failed { reason } => text(tr!("It could not be written out: {reason}.", reason = reason))
            .size(12)
            .style(look::alarm_text)
            .boxed(),
    };
    container(shown).width(Fit.max(WIDEST)).boxed()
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
