//! A button Tab can reach.
//!
//! iced buttons (0.14, and master at 1778a675) never tell iced's focus operations they exist,
//! so Tab skips them and Enter and Space cannot press them (spec 016, research R19).
//! [`focusable_button`] wraps one, makes it a Tab stop, presses it on Enter or Space while
//! focused, and rings it while it holds focus that the keyboard gave it.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::operation::{Focusable, Operation};
use iced::advanced::widget::{Id, Meta, Tree, tree};
use iced::advanced::{Shell, Widget, overlay};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::widget::{Button, button};
use photon_platform::screen_reader::Role;
use iced::{
    Background, Border, Color, Element, Event, Length, Padding, Rectangle, Renderer, Size, Theme,
    Vector, mouse, touch,
};

use crate::look;
use crate::spoken::Mark;

/// The width of the ring drawn round the button that holds focus.
const RING_WIDTH: f32 = 2.0;

/// A button showing `content` that sends `message` when pressed, with the mouse, a touch, or
/// Enter or Space while it holds keyboard focus.
pub fn focusable_button<'a, Message: Clone + 'a>(
    content: impl Widget<Message, Theme, Renderer> + 'a,
    message: Message,
) -> FocusableButton<'a, Message> {
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place a raw iced button is built, inside its focus wrapper"
    )]
    // Quiet glass by default: iced's own default is a solid primary slab. A button that
    // should draw the eye asks for `look::primary` itself.
    let button = button(content._boxed())
        .on_press(message.clone())
        .style(crate::look::secondary);
    Ring {
        content: button,
        message,
        id: None,
        menu: None,
        role: Role::Button,
        name: None,
    }
}

/// The button [`focusable_button`] returns: a widget, with the builder methods below.
pub type FocusableButton<'a, Message> = Ring<Button<'a, Message>, Message>;

impl<'a, Message> FocusableButton<'a, Message> {
    #[must_use]
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.content = self.content.width(width);
        self
    }

    /// Leave `padding` between the button's edge and its content.
    #[must_use]
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.content = self.content.padding(padding);
        self
    }

    /// Let [`focus`](iced::widget::operation::focus) move the keyboard to the button by `id`.
    #[must_use]
    pub fn id(mut self, id: impl Into<Id>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Send `message` on the Menu key or Shift+F10 while the button holds focus: what a right
    /// click does with the pointer.
    #[must_use]
    pub fn on_menu(mut self, message: Message) -> Self {
        self.menu = Some(message);
        self
    }

    /// Calls the button `name` for a screen reader. One that shows words is called by them, so
    /// this is for a button that shows only an icon.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Draw the button with `style`, one of iced's button styles such as `button::primary`.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme, button::Status) -> button::Style + 'a) -> Self {
        self.content = self.content.style(style);
        self
    }
}

/// Makes `content` a Tab stop that sends `message` on Enter or Space while it holds focus,
/// ringed while it does; a screen reader is told that it is a `role`, called `name`. The
/// focusable controls in [`crate::focusable_controls`] share it.
pub(crate) fn ring<'a, Message: Clone + 'a>(
    content: impl Widget<Message, Theme, Renderer> + 'a,
    message: Message,
    role: Role,
    name: String,
) -> Element<'a, Message> {
    Ring {
        content,
        message,
        id: None,
        menu: None,
        role,
        name: Some(name),
    }
    ._boxed()
}

/// Whether the button holds keyboard focus.
#[derive(Debug, Default)]
struct FocusState {
    focused: bool,
    /// The keyboard brought or used the focus, so the ring shows where it is. After a press of
    /// the mouse the person knows.
    ringed: bool,
    /// A screen reader pressed the button, which sends its message with the next event.
    pressed: bool,
}

impl Focusable for FocusState {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
        self.ringed = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
    }
}

/// A focus wrapper: the inner control, which keeps the mouse and touch, plus focus.
pub struct Ring<W, Message> {
    content: W,
    message: Message,
    /// The name an operation focuses the control by.
    id: Option<Id>,
    /// Sent on the Menu key or Shift+F10 while the control holds focus.
    menu: Option<Message>,
    /// What a screen reader is told that it is.
    role: Role,
    /// What a screen reader is told that it is called, when that is not the words on it.
    name: Option<String>,
}

/// Whether `key` is one that opens the menu of what holds the focus.
pub(crate) fn opens_menu(key: &Key, modifiers: Modifiers) -> bool {
    match key {
        Key::Named(Named::ContextMenu) => true,
        Key::Named(Named::F10) => modifiers.shift(),
        _ => false,
    }
}

impl<W, Message> Meta for Ring<W, Message> {}

impl<W, Message> Widget<Message, Theme, Renderer> for Ring<W, Message>
where
    W: Widget<Message, Theme, Renderer>,
    Message: Clone,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<FocusState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(FocusState::default())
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
        let state = tree.state.downcast_mut::<FocusState>();
        let mut mark = Mark {
            name: self.name.clone(),
            ..Mark::new(self.role)
        };
        operation.custom(None, layout.bounds(), &mut mark);
        state.pressed |= mark.pressed;
        operation.focusable(self.id.as_ref(), layout.bounds(), state);
        if let Some(inner) = tree.children.first_mut() {
            operation.traverse(&mut |operation| {
                self.content
                    .operate(inner, layout, viewport, renderer, operation);
            });
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // The button gets the event first, so a mouse or touch press still sends its message.
        if let Some(inner) = tree.children.first_mut() {
            self.content
                .update(inner, event, layout, cursor, renderer, shell, viewport);
        }
        let bounds = layout.bounds();
        if std::mem::take(&mut tree.state.downcast_mut::<FocusState>().pressed) {
            shell.publish(self.message.clone());
        }
        let state = tree.state.downcast_mut::<FocusState>();
        let FocusState { focused, ringed, .. } = state;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                *focused = cursor.is_over(bounds);
                *ringed = false;
            }
            Event::Touch(touch::Event::FingerPressed { position, .. }) => {
                *focused = bounds.contains(*position);
                *ringed = false;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Enter | Named::Space),
                ..
            }) if *focused && !shell.is_event_captured() => {
                *ringed = true;
                shell.publish(self.message.clone());
                shell.capture_event();
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                if *focused && !shell.is_event_captured() && opens_menu(key, *modifiers) =>
            {
                if let Some(menu) = &self.menu {
                    shell.publish(menu.clone());
                    shell.capture_event();
                }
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
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        if let Some(inner) = tree.children.first() {
            self.content
                .draw(inner, renderer, theme, style, layout, cursor, viewport);
        }
        let state = tree.state.downcast_ref::<FocusState>();
        if state.focused && state.ringed {
            renderer.fill_quad(
                Quad {
                    bounds: layout.bounds(),
                    border: Border {
                        color: theme.seed().primary,
                        width: RING_WIDTH,
                        radius: look::radius::ROW.into(),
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
        layout: Layout,
        cursor: mouse::Cursor,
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
        let Some(inner) = tree.children.first_mut() else {
            return Vec::new();
        };
        self.content
            .overlay(inner, layout, renderer, viewport, translation, window)
    }
}
