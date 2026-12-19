//! A button Tab can reach.
//!
//! iced 0.14 buttons never tell iced's focus operations they exist, so Tab skips them and Enter
//! and Space cannot press them (spec 016, research R19). [`focusable_button`] wraps one, makes
//! it a Tab stop, presses it on Enter or Space while focused, and rings it while it holds focus.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::operation::{Focusable, Operation};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, overlay};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{Button, button};
use iced::{
    Background, Border, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector,
    mouse, touch,
};

/// The width of the ring drawn round the button that holds focus.
const RING_WIDTH: f32 = 2.0;

/// A button showing `content` that sends `message` when pressed, with the mouse, a touch, or
/// Enter or Space while it holds keyboard focus.
pub fn focusable_button<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    message: Message,
) -> FocusableButton<'a, Message> {
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place a raw iced button is built, inside its focus wrapper"
    )]
    let button = button(content).on_press(message.clone());
    FocusableButton { button, message }
}

/// The builder [`focusable_button`] returns; it becomes an [`Element`] where it is used.
pub struct FocusableButton<'a, Message> {
    button: Button<'a, Message>,
    message: Message,
}

impl<'a, Message> FocusableButton<'a, Message> {
    #[must_use]
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.button = self.button.width(width);
        self
    }

    /// Draw the button with `style`, one of iced's button styles such as `button::primary`.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme, button::Status) -> button::Style + 'a) -> Self {
        self.button = self.button.style(style);
        self
    }
}

impl<'a, Message: Clone + 'a> From<FocusableButton<'a, Message>> for Element<'a, Message> {
    fn from(value: FocusableButton<'a, Message>) -> Self {
        ring(value.button, value.message)
    }
}

/// Makes `content` a Tab stop that sends `message` on Enter or Space while it holds focus,
/// ringed while it does. The focusable controls in [`crate::focusable_controls`] share it.
pub(crate) fn ring<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    message: Message,
) -> Element<'a, Message> {
    Element::new(Ring {
        content: content.into(),
        message,
    })
}

/// Whether the button holds keyboard focus.
#[derive(Debug, Default)]
struct FocusState {
    focused: bool,
}

impl Focusable for FocusState {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
    }
}

/// The widget: the inner button, which keeps the mouse and touch, plus focus.
struct Ring<'a, Message> {
    content: Element<'a, Message>,
    message: Message,
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for Ring<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<FocusState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(FocusState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        match tree.children.first_mut() {
            Some(inner) => self.content.as_widget_mut().layout(inner, renderer, limits),
            None => layout::Node::default(),
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<FocusState>();
        operation.focusable(None, layout.bounds(), state);
        if let Some(inner) = tree.children.first_mut() {
            operation.traverse(&mut |operation| {
                self.content
                    .as_widget_mut()
                    .operate(inner, layout, renderer, operation);
            });
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // The button gets the event first, so a mouse or touch press still sends its message.
        if let Some(inner) = tree.children.first_mut() {
            self.content.as_widget_mut().update(
                inner, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
        let bounds = layout.bounds();
        let focused = &mut tree.state.downcast_mut::<FocusState>().focused;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                *focused = cursor.is_over(bounds);
            }
            Event::Touch(touch::Event::FingerPressed { position, .. }) => {
                *focused = bounds.contains(*position);
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Enter | Named::Space),
                ..
            }) if *focused && !shell.is_event_captured() => {
                shell.publish(self.message.clone());
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        if let Some(inner) = tree.children.first() {
            self.content
                .as_widget()
                .draw(inner, renderer, theme, style, layout, cursor, viewport);
        }
        if tree.state.downcast_ref::<FocusState>().focused {
            renderer.fill_quad(
                Quad {
                    bounds: layout.bounds(),
                    border: Border {
                        color: theme.palette().primary,
                        width: RING_WIDTH,
                        radius: 2.0.into(),
                    },
                    ..Quad::default()
                },
                Background::Color(Color::TRANSPARENT),
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        tree.children
            .first()
            .map_or_else(mouse::Interaction::default, |inner| {
                self.content
                    .as_widget()
                    .mouse_interaction(inner, layout, cursor, viewport, renderer)
            })
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let inner = tree.children.first_mut()?;
        self.content
            .as_widget_mut()
            .overlay(inner, layout, renderer, viewport, translation)
    }
}
