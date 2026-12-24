//! A picture that moves, playing for as long as it is on screen.
//!
//! The widget asks for the window to be drawn again only when the next frame is due, so
//! nothing runs once the picture is gone, and a window that is not drawn plays nothing.

use std::sync::Arc;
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

/// `frames` playing in a box of `size`.
#[must_use]
pub const fn playing(frames: Frames, size: Size) -> Playing {
    Playing { frames, size }
}

/// See [`playing`].
#[derive(Debug)]
pub struct Playing {
    frames: Frames,
    size: Size,
}

#[derive(Debug, Default)]
struct State {
    started: Option<Instant>,
    /// The frame on show.
    at: usize,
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
        _layout: Layout,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return;
        };
        let state = tree.state.downcast_mut::<State>();
        let started = *state.started.get_or_insert(*now);
        let (at, left) = self.frames.at(now.saturating_duration_since(started));
        state.at = at;
        if let Some(next) = now.checked_add(left) {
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
    fn frames_with_no_time_do_not_spin() {
        assert_eq!(frames(&[0, 0]).at(Duration::from_secs(1)).0, 0);
    }
}
