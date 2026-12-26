//! A picture that moves, playing for as long as it is on screen.
//!
//! The widget asks for the window to be drawn again only when the next frame is due, so
//! nothing runs once the picture is gone, and a window that is not drawn plays nothing.

use std::sync::Arc;
use std::sync::LazyLock;
use std::time::Duration;

use iced::ContentFit;
use iced::Event;
use iced::Length;
use iced::Rectangle;
use iced::Renderer;
use iced::Rotation;
use iced::Size;
use iced::Theme;
use iced::advanced::Layout;
use iced::advanced::Shell;
use iced::advanced::Widget;
use iced::advanced::layout::Limits;
use iced::advanced::renderer;
use iced::advanced::widget::Meta;
use iced::advanced::widget::Tree;
use iced::advanced::widget::tree;
use iced::border::Radius;
use iced::mouse;
use iced::time::Instant;
use iced::widget::image;
use iced::widget::image::FilterMethod;
use iced::widget::image::Handle;
use iced::window;
use photon_api::media::MovingPicture;

use crate::media::handle_from;

/// The frames of a moving picture as the window draws them, sharing the core's pixels.
#[derive(Debug, Clone)]
pub struct Frames {
    frames: Arc<[(Handle, Duration)]>,
    /// How long one round of all the frames takes.
    round: Duration,
}

impl Frames {
    #[must_use]
    pub fn new(picture: &MovingPicture) -> Self {
        let frames: Arc<[_]> = picture
            .frames
            .iter()
            .map(|frame| {
                let handle = handle_from(picture.width, picture.height, &frame.rgba);
                (handle, frame.shown)
            })
            .collect();
        let round = frames.iter().map(|(_, shown)| *shown).sum();
        Self { frames, round }
    }

    /// The memory the frames of a picture of `width` by `height` take.
    #[must_use]
    pub fn bytes(&self, width: u32, height: u32) -> usize {
        still_bytes(width, height).saturating_mul(self.frames.len())
    }

    /// The frame on show `played` after the start, and how long until the next.
    fn at(&self, played: Duration) -> (usize, Duration) {
        let into = played
            .as_nanos()
            .checked_rem(self.round.as_nanos())
            .and_then(|nanos| u64::try_from(nanos).ok())
            .map_or(Duration::ZERO, Duration::from_nanos);
        let mut end = Duration::ZERO;
        for (index, (_, shown)) in self.frames.iter().enumerate() {
            end = end.saturating_add(*shown);
            if into < end {
                return (index, end.saturating_sub(into));
            }
        }
        (0, self.round)
    }
}

/// The memory one picture of `width` by `height` takes.
#[must_use]
pub fn still_bytes(width: u32, height: u32) -> usize {
    let bytes = u64::from(width).saturating_mul(u64::from(height)).saturating_mul(4);
    usize::try_from(bytes).unwrap_or(usize::MAX)
}

/// What a moving picture goes by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Clock {
    /// Its own, from when it came on show.
    Own,
    /// One for the whole app, so copies of a picture move together, and all that move are drawn
    /// at the same moments.
    #[default]
    Shared,
    /// It stays at the frame it is at.
    Paused,
    /// Its first frame alone shows, except while it is pointed at.
    Still,
}

impl Clock {
    /// This clock in a window that has the focus, or not.
    #[must_use]
    pub const fn awake(self, awake: bool) -> Self {
        match (self, awake) {
            (Self::Paused, true) => Self::Shared,
            (Self::Shared, false) => Self::Paused,
            (clock, _) => clock,
        }
    }
}

/// The least time between two moments the shared clock draws at.
const TICK: Duration = Duration::from_nanos(33_333_334);

/// What the shared clock counts from.
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// How long until the first tick that is `left` or more from now, `since` the clock's start.
fn until_tick(since: Duration, left: Duration) -> Duration {
    let ticks = since.saturating_add(left).as_nanos().div_ceil(TICK.as_nanos());
    let at = u64::try_from(ticks.saturating_mul(TICK.as_nanos())).unwrap_or(u64::MAX);
    Duration::from_nanos(at).saturating_sub(since)
}

/// `frames` playing in a box of `size`.
#[must_use]
pub const fn playing(frames: Frames, size: Size) -> Playing {
    Playing {
        frames,
        size,
        clock: Clock::Own,
    }
}

/// See [`playing`].
#[derive(Debug)]
pub struct Playing {
    frames: Frames,
    size: Size,
    clock: Clock,
}

impl Playing {
    /// The picture, going by `clock`. By any but its own it also stops while out of view.
    #[must_use]
    pub const fn by(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }
}

#[derive(Debug, Default)]
struct State {
    started: Option<Instant>,
    /// The frame on show.
    at: usize,
    /// The pointer is on it.
    pointed: bool,
}

impl State {
    /// Put the frame of `now` on show for a picture that goes by `clock`, and is in the part in
    /// `view` or not. How long until the next frame, if there is one to wait for.
    fn show(
        &mut self,
        frames: &Frames,
        clock: Clock,
        view: bool,
        now: Instant,
    ) -> Option<Duration> {
        let started = match clock {
            Clock::Own => *self.started.get_or_insert(now),
            Clock::Still if self.pointed && view => *self.started.get_or_insert(now),
            Clock::Shared if view => *START,
            Clock::Shared | Clock::Paused => return None,
            Clock::Still => {
                self.started = None;
                self.at = 0;
                return None;
            }
        };
        let since = now.saturating_duration_since(started);
        let (at, left) = frames.at(since);
        self.at = at;
        Some(if clock == Clock::Shared {
            until_tick(since, left)
        } else {
            left
        })
    }
}

impl Meta for Playing {}

impl<Message> Widget<Message, Theme, Renderer> for Playing {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.size.width.into(), self.size.height.into())
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &Limits) {
        tree.size = limits.resolve(self.size.width, self.size.height, self.size);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        // What stands still wakes nothing until the pointer comes or goes.
        let pointed = self.clock == Clock::Still && cursor.is_over(layout.bounds());
        let changed = std::mem::replace(&mut state.pointed, pointed) != pointed;
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            if changed {
                shell.request_redraw();
            }
            return;
        };
        let view = layout.bounds().intersects(viewport);
        let left = state.show(&self.frames, self.clock, view, *now);
        if let Some(next) = left.and_then(|left| now.checked_add(left)) {
            shell.request_redraw_at(next);
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let Some((handle, _)) = self.frames.frames.get(state.at) else {
            return;
        };
        image::draw(
            renderer,
            layout,
            handle,
            None,
            Radius::default(),
            ContentFit::Contain,
            FilterMethod::default(),
            Rotation::default(),
            1.0,
            1.0,
        );
    }
}

#[cfg(test)]
mod tests {
    use photon_api::media::MovingFrame;

    use super::*;

    fn frames(times: &[u64]) -> Frames {
        Frames::new(&MovingPicture {
            width: 1,
            height: 1,
            frames: times
                .iter()
                .map(|ms| MovingFrame {
                    rgba: Arc::from([0_u8, 0, 0, 255]),
                    shown: Duration::from_millis(*ms),
                })
                .collect(),
        })
    }

    #[test]
    fn each_frame_shows_for_its_own_time_and_the_picture_starts_over() {
        let frames = frames(&[100, 50, 200]);
        let at = |ms| {
            let (index, left) = frames.at(Duration::from_millis(ms));
            (index, left.as_millis())
        };
        assert_eq!(at(0), (0, 100));
        assert_eq!(at(99), (0, 1));
        assert_eq!(at(100), (1, 50));
        assert_eq!(at(150), (2, 200));
        assert_eq!(at(350), (0, 100));
        assert_eq!(at(3 * 350 + 120), (1, 30));
    }

    #[test]
    fn all_that_move_are_drawn_at_the_same_ticks() {
        let ms = Duration::from_millis;
        for (since, left) in [(0, 1), (0, 100), (20, 10), (1234, 57), (1234, 0)] {
            let (since, left) = (ms(since), ms(left));
            let wait = until_tick(since, left);
            assert!(wait >= left && wait < left + TICK, "{since:?} {left:?} {wait:?}");
            assert_eq!((since + wait).as_nanos() % TICK.as_nanos(), 0);
        }
    }

    #[test]
    fn one_that_stands_still_plays_from_its_start_while_it_is_pointed_at() {
        let frames = frames(&[100, 50]);
        let start = Instant::now();
        let mut state = State::default();
        let show = |state: &mut State, ms| {
            let left = state.show(&frames, Clock::Still, true, start + Duration::from_millis(ms));
            (state.at, left.map(|left| left.as_millis()))
        };
        assert_eq!(show(&mut state, 0), (0, None));
        state.pointed = true;
        assert_eq!(show(&mut state, 70), (0, Some(100)));
        assert_eq!(show(&mut state, 180), (1, Some(40)));
        state.pointed = false;
        assert_eq!(show(&mut state, 190), (0, None));
        state.pointed = true;
        assert_eq!(show(&mut state, 500), (0, Some(100)));
    }

    #[test]
    fn frames_with_no_time_do_not_spin() {
        assert_eq!(frames(&[0, 0]).at(Duration::from_secs(1)).0, 0);
    }
}
