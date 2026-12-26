//! A finger held still for a moment is a right click, so what a right click opens is there for
//! those with no mouse.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::operation::Operation;
use iced::advanced::widget::{Meta, Tree, tree};
use iced::advanced::{Shell, Widget, overlay};
use iced::mouse::{self, Button, Cursor};
use iced::time::{Duration, Instant};
use iced::touch::{self, Finger};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, window};

/// How long the finger rests before it counts, as on phones.
pub const HOLD: Duration = Duration::from_millis(500);

/// How far it may stray meanwhile. Further is a scroll.
pub const STRAY: f32 = 10.0;

/// `content`, in which a finger held still clicks as the right mouse button does.
#[must_use]
pub fn long_press<'a, Message: 'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    LongPress { content }._boxed()
}

struct LongPress<'a, Message> {
    content: Element<'a, Message>,
}

/// What the finger in the window is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Hold {
    /// There is none, or it only scrolls or taps.
    #[default]
    None,
    /// It rests here, and will have done so long enough at this time.
    Resting(Finger, Point, Instant),
    /// It has clicked, and does nothing more until it is lifted.
    Clicked(Finger),
}

impl Hold {
    /// What the finger does after `event`, at the time `now`.
    fn after(self, event: &Event, now: Instant) -> Self {
        match (self, event) {
            (Self::None, Event::Touch(touch::Event::FingerPressed { id, position })) => {
                // No clock is so far on that this is `None`.
                now.checked_add(HOLD)
                    .map_or(Self::None, |until| Self::Resting(*id, *position, until))
            }
            // Two fingers do something else.
            (_, Event::Touch(touch::Event::FingerPressed { .. })) => Self::None,
            (
                Self::Resting(finger, at, _),
                Event::Touch(touch::Event::FingerMoved { id, position }),
            ) if finger == *id && at.distance(*position) > STRAY => Self::None,
            (
                Self::Resting(finger, ..) | Self::Clicked(finger),
                Event::Touch(
                    touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
                ),
            ) if finger == *id => Self::None,
            (hold, _) => hold,
        }
    }
}

impl<Message> Meta for LongPress<'_, Message> {}

impl<Message> Widget<Message, Theme, Renderer> for LongPress<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Hold>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Hold::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        if let Some(inner) = tree.children.first_mut() {
            self.content.layout(inner, renderer, limits);
            tree.size = inner.size;
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(inner) = tree.children.first_mut() {
            self.content
                .operate(inner, layout, viewport, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let hold = tree.state.downcast_mut::<Hold>();
        let before = *hold;
        *hold = before.after(event, Instant::now());
        let mut click = None;
        if let Hold::Resting(finger, at, until) = *hold {
            if matches!(event, Event::Window(window::Event::RedrawRequested(now)) if *now >= until)
            {
                *hold = Hold::Clicked(finger);
                click = Some((finger, at));
            } else {
                // Each redraw forgets the one asked for before.
                shell.request_redraw_at(until);
            }
        }
        let Some(inner) = tree.children.first_mut() else {
            return;
        };
        if matches!((before, event), (Hold::Clicked(_), Event::Touch(_))) {
            // What is under the finger was told that it is gone.
            return;
        }
        self.content
            .update(inner, event, layout, cursor, renderer, shell, viewport);
        let Some((finger, at)) = click else { return };
        let lost = touch::Event::FingerLost {
            id: finger,
            position: at,
        };
        for event in [
            Event::Touch(lost),
            Event::Mouse(mouse::Event::ButtonPressed(Button::Right)),
            Event::Mouse(mouse::Event::ButtonReleased(Button::Right)),
        ] {
            let at = Cursor::Available(at);
            self.content
                .update(inner, &event, layout, at, renderer, shell, viewport);
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        if let Some(inner) = tree.children.first() {
            self.content
                .draw(inner, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        tree.children
            .first()
            .map_or_else(mouse::Interaction::default, |inner| {
                self.content
                    .mouse_interaction(inner, layout, cursor, viewport, renderer)
            })
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        tree.children.first_mut().map_or_else(Vec::new, |inner| {
            self.content
                .overlay(inner, layout, renderer, viewport, translation, window)
        })
    }
}
