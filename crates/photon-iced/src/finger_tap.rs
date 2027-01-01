//! A finger that taps clicks as the left mouse button does, for widgets that only know the mouse.
//!
//! Links in text are such a widget.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::operation::Operation;
use iced::advanced::widget::{Meta, Tree, tree};
use iced::advanced::{Shell, Widget, overlay};
use iced::mouse::{self, Button, Cursor};
use iced::touch::{self, Finger};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use crate::long_press::STRAY;

/// `content`, in which a tap clicks as the left mouse button does.
///
/// Only for content that does nothing of its own with a finger, or it would be pressed twice.
#[must_use]
pub fn finger_tap<'a, Message: 'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    FingerTap { content }._boxed()
}

struct FingerTap<'a, Message> {
    content: Element<'a, Message>,
}

/// The finger that may be tapping, and where it came down.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Tap(Option<(Finger, Point)>);

impl Tap {
    /// Takes in what a finger does over the content or not, and tells whether that was a tap.
    fn ends_with(&mut self, event: &touch::Event, over: bool) -> bool {
        let down = self.0;
        match *event {
            touch::Event::FingerPressed { id, position } => {
                // Two fingers do something else.
                let alone = down.is_none_or(|(finger, _)| finger == id);
                self.0 = (alone && over).then_some((id, position));
                false
            }
            touch::Event::FingerMoved { id, position } => {
                // Further is a scroll.
                self.0 = down.filter(|(finger, at)| *finger != id || at.distance(position) <= STRAY);
                false
            }
            touch::Event::FingerLifted { id, position } => {
                self.0 = down.filter(|(finger, _)| *finger != id);
                over && down
                    .is_some_and(|(finger, at)| finger == id && at.distance(position) <= STRAY)
            }
            touch::Event::FingerLost { id, .. } => {
                self.0 = down.filter(|(finger, _)| *finger != id);
                false
            }
        }
    }
}

impl<Message> Meta for FingerTap<'_, Message> {}

impl<Message> Widget<Message, Theme, Renderer> for FingerTap<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Tap>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Tap::default())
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
        let Some(inner) = tree.children.first_mut() else {
            return;
        };
        self.content
            .update(inner, event, layout, cursor, renderer, shell, viewport);
        let Event::Touch(touched) = event else { return };
        // The cursor and not the event's place, which knows nothing of what has scrolled.
        let at = cursor.position_over(layout.bounds());
        let tap = tree.state.downcast_mut::<Tap>();
        if let (true, Some(position)) = (tap.ends_with(touched, at.is_some()), at) {
            for event in [
                mouse::Event::CursorMoved { position },
                mouse::Event::ButtonPressed(Button::Left),
                mouse::Event::ButtonReleased(Button::Left),
            ] {
                let event = Event::Mouse(event);
                self.content
                    .update(inner, &event, layout, cursor, renderer, shell, viewport);
            }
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
