//! The menu a held finger opens in a field: cut, copy, paste and select all.
//!
//! A phone has no Ctrl key and no right mouse button, and iced's fields know no other way.
//! [`long_press`](crate::long_press) turns a hold into a right click. This opens the menu for
//! one that a finger made, and leaves the mouse's own right click as it was.

use iced::Widget as _;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::shell::Bus;
use iced::advanced::widget::operation::Operation;
use iced::advanced::widget::{Meta, Tree, tree};
use iced::advanced::{Renderer as _, Shell, Widget, overlay};
use iced::keyboard::{self, Modifiers, key};
use iced::widget::{container, row, text};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse, touch};
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;

/// Between the field and its menu, and between the menu and the edge of the window.
const GAP: f32 = 4.0;

/// Around a choice's text: enough for a finger, and narrow enough for four in a row.
const CHOICE_PADDING: [f32; 2] = [12.0, 12.0];

/// What a field can do for a held finger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offers {
    /// Nothing is typed, so there is only something to put in.
    Paste,
    /// Everything.
    All,
}

impl Offers {
    /// What a field with `typed` in it offers.
    #[must_use]
    pub const fn with(typed: &str) -> Self {
        if typed.is_empty() {
            Self::Paste
        } else {
            Self::All
        }
    }

    const fn choices(self) -> &'static [Choice] {
        match self {
            Self::Paste => &[Choice::Paste],
            Self::All => &[Choice::Cut, Choice::Copy, Choice::Paste, Choice::SelectAll],
        }
    }
}

/// `content`, a field that offers `offers` to a held finger.
pub const fn edit_menu<W>(content: W, offers: Offers) -> EditMenu<W> {
    EditMenu {
        content,
        offers,
        popup: None,
    }
}

/// The wrapper [`edit_menu`] returns.
pub struct EditMenu<W> {
    content: W,
    offers: Offers,
    /// Built only while it is open.
    popup: Option<Element<'static, Choice>>,
}

impl<W> EditMenu<W> {
    /// The same menu over the field `with` makes of this one.
    #[must_use]
    pub fn map<V>(self, with: impl FnOnce(W) -> V) -> EditMenu<V> {
        edit_menu(with(self.content), self.offers)
    }

    /// Offers `offers` instead.
    #[must_use]
    pub fn offering(self, offers: Offers) -> Self {
        Self { offers, ..self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl Choice {
    fn label(self) -> &'static str {
        match self {
            Self::Cut => tr("Cut"),
            Self::Copy => tr("Copy"),
            Self::Paste => tr("Paste"),
            Self::SelectAll => tr("Select all"),
        }
    }

    /// The keys that do this in every iced field.
    fn keys(self) -> Event {
        let (letter, code) = match self {
            Self::Cut => ("x", key::Code::KeyX),
            Self::Copy => ("c", key::Code::KeyC),
            Self::Paste => ("v", key::Code::KeyV),
            Self::SelectAll => ("a", key::Code::KeyA),
        };
        let key = keyboard::Key::Character(letter.into());
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: key::Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::COMMAND,
            text: None,
            repeat: false,
        })
    }
}

fn popup(offers: Offers) -> Element<'static, Choice> {
    let choices = offers.choices().iter().map(|choice| {
        focusable_button(text(choice.label()).size(look::size::SMALL), *choice)
            .padding(CHOICE_PADDING)
            .style(look::ghost)
            .boxed()
    });
    container(row(choices).wrap())
        .padding(GAP)
        .style(look::raised)
        .boxed()
}

#[derive(Debug, Default)]
struct State {
    /// Where in the field a finger went down, until it is lifted.
    touched: Option<Vector>,
    open: bool,
}

impl State {
    #[expect(clippy::arithmetic_side_effects, reason = "floats, within a window's size")]
    fn follow(&mut self, event: &Event, bounds: Rectangle) {
        match event {
            Event::Touch(touch::Event::FingerPressed { position, .. }) => {
                self.touched = bounds
                    .contains(*position)
                    .then(|| *position - bounds.position());
            }
            Event::Touch(touch::Event::FingerLifted { .. })
            | Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                self.touched = None;
            }
            _ => {}
        }
    }
}

const fn is_right_press(event: &Event) -> bool {
    matches!(
        event,
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
    )
}

/// A finger tapping twice at `at`, which selects the word there.
fn double_tap(at: Point) -> [Event; 3] {
    let id = touch::Finger(0);
    let pressed = Event::Touch(touch::Event::FingerPressed { id, position: at });
    [
        pressed.clone(),
        pressed,
        Event::Touch(touch::Event::FingerLifted { id, position: at }),
    ]
}

impl<W> Meta for EditMenu<W> {}

impl<Message, W> Widget<Message, Theme, Renderer> for EditMenu<W>
where
    W: Widget<Message, Theme, Renderer>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        let open = tree.state.downcast_ref::<State>().open;
        if tree.children.is_empty() {
            tree.children.push(Tree::new(&self.content));
        }
        if let Some(content) = tree.children.first_mut() {
            content.diff(&mut self.content);
        }
        if open {
            let mut popup = popup(self.offers);
            if tree.children.len() < 2 {
                tree.children.push(Tree::new(&popup));
            }
            if let Some(shown) = tree.children.last_mut() {
                shown.diff(&mut popup);
            }
            self.popup = Some(popup);
        } else {
            tree.children.truncate(1);
            self.popup = None;
        }
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        if let Some(content) = tree.children.first_mut() {
            self.content.layout(content, renderer, limits);
            tree.size = content.size;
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
        if let Some(content) = tree.children.first_mut() {
            self.content
                .operate(content, layout, viewport, renderer, operation);
        }
    }

    #[expect(clippy::arithmetic_side_effects, reason = "floats, within a window's size")]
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
        let bounds = layout.bounds();
        let Some(content) = tree.children.first_mut() else {
            return;
        };
        let state = tree.state.downcast_mut::<State>();
        state.follow(event, bounds);
        // Counted from the field, which the keyboard may have moved since the finger went down.
        let held = (is_right_press(event) && !shell.is_event_captured())
            .then(|| state.touched.take())
            .flatten()
            .map(|inside| bounds.position() + inside);
        let cursor = held.map_or(cursor, mouse::Cursor::Available);
        self.content.update(
            content,
            event,
            layout,
            cursor,
            renderer,
            shell,
            viewport,
        );
        let Some(at) = held else {
            return;
        };

        let mut bus = Bus::new();
        for tap in double_tap(at) {
            let mut inner = shell.local(&mut bus);
            self.content.update(
                content,
                &tap,
                layout,
                cursor,
                renderer,
                &mut inner,
                viewport,
            );
            shell.merge(inner, |message| message);
        }
        let mut popup = popup(self.offers);
        let mut shown = Tree::new(&popup);
        shown.diff(&mut popup);
        tree.children.truncate(1);
        tree.children.push(shown);
        self.popup = Some(popup);
        state.open = true;
        shell.capture_event();
        shell.request_redraw();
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
        if let Some(content) = tree.children.first() {
            self.content
                .draw(content, renderer, theme, style, layout, cursor, viewport);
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
            .map_or_else(mouse::Interaction::default, |content| {
                self.content
                    .mouse_interaction(content, layout, cursor, viewport, renderer)
            })
    }

    #[expect(clippy::arithmetic_side_effects, reason = "floats, within a window's size")]
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        let state = tree.state.downcast_mut::<State>();
        let mut children = tree.children.iter_mut();
        let Some(content_tree) = children.next() else {
            return Vec::new();
        };
        let (true, Some(popup), Some(popup_tree)) =
            (state.open, self.popup.as_mut(), children.next())
        else {
            return self.content.overlay(
                content_tree,
                layout,
                renderer,
                viewport,
                translation,
                window,
            );
        };

        popup.layout(
            popup_tree,
            renderer,
            &layout::Limits::new(Size::ZERO, window),
        );
        let place = beside(layout.bounds() + translation, popup_tree.size, window);
        vec![overlay::Element::new(Box::new(Open {
            content: &mut self.content,
            content_tree,
            field: layout,
            viewport: *viewport,
            layout: Layout::new(popup_tree.size).move_to(place),
            popup,
            popup_tree,
            state,
            window: Rectangle::with_size(window),
        }))]
    }
}

/// Where a menu of `size` goes: above `field`, or below where there is no room, in `window`.
fn beside(field: Rectangle, size: Size, window: Size) -> Point {
    let above = field.y - GAP - size.height;
    let y = if above >= GAP {
        above
    } else {
        field.y + field.height + GAP
    };
    let inside = |at: f32, length: f32, room: f32| at.min(room - length - GAP).max(0.0);
    Point::new(
        inside(field.x, size.width, window.width),
        inside(y, size.height, window.height),
    )
}

/// The open menu, which hands what is chosen to the field it is for.
struct Open<'b, W> {
    content: &'b mut W,
    content_tree: &'b mut Tree,
    field: Layout,
    viewport: Rectangle,
    popup: &'b mut Element<'static, Choice>,
    popup_tree: &'b mut Tree,
    layout: Layout,
    state: &'b mut State,
    window: Rectangle,
}

impl<W> Open<'_, W> {
    fn close<Message>(&mut self, shell: &mut Shell<'_, Message>) {
        self.state.open = false;
        shell.request_redraw();
    }
}

impl<Message, W> overlay::Overlay<Message, Theme, Renderer> for Open<'_, W>
where
    W: Widget<Message, Theme, Renderer>,
{
    fn update(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
    ) {
        if !self.state.open {
            return;
        }
        let bounds = self.layout.bounds();
        let pressed = match event {
            Event::Touch(touch::Event::FingerPressed { position, .. }) => Some(Some(*position)),
            Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(cursor.position()),
            _ => None,
        };
        if let Some(at) = pressed {
            if !at.is_some_and(|at| bounds.contains(at)) {
                self.close(shell);
                return;
            }
            // The field lets go of the cursor at a press outside it, and this is one.
            shell.capture_event();
        }
        if let Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) = event {
            self.close(shell);
            if matches!(key, keyboard::Key::Named(key::Named::Escape)) {
                shell.capture_event();
            }
            return;
        }

        let mut choices = Bus::new();
        let mut inner = shell.local(&mut choices);
        self.popup.update(
            self.popup_tree,
            event,
            self.layout,
            cursor,
            renderer,
            &mut inner,
            &self.window,
        );
        shell.request_redraw_at(inner.redraw_request());
        if inner.is_event_captured() {
            shell.capture_event();
        }
        let Some((choice, _)) = choices.drain().last() else {
            return;
        };

        let mut bus = Bus::new();
        let mut inner = shell.local(&mut bus);
        self.content.update(
            self.content_tree,
            &choice.keys(),
            self.field,
            mouse::Cursor::Unavailable,
            renderer,
            &mut inner,
            &self.viewport,
        );
        shell.merge(inner, |message| message);
        shell.capture_event();
        // What is selected is there to be cut or copied next.
        if choice != Choice::SelectAll {
            self.close(shell);
        }
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        cursor: mouse::Cursor,
    ) {
        if !self.state.open {
            return;
        }
        renderer.with_layer(self.window, |renderer| {
            self.popup.draw(
                self.popup_tree,
                renderer,
                theme,
                style,
                self.layout,
                cursor,
                &self.window,
            );
        });
    }

    fn mouse_interaction(&self, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        if !cursor.is_over(self.layout.bounds()) {
            return mouse::Interaction::None;
        }
        self.popup
            .mouse_interaction(self.popup_tree, self.layout, cursor, &self.window, renderer)
    }

    fn operate(&mut self, renderer: &Renderer, operation: &mut dyn Operation) {
        self.popup.operate(
            self.popup_tree,
            self.layout,
            &self.window,
            renderer,
            operation,
        );
    }

    /// Above other overlays, as the field may be in one.
    fn index(&self) -> f32 {
        2.0
    }
}
