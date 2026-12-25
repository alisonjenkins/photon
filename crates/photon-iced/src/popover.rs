//! A card that hangs under the control that opened it, over everything else in the window.
//!
//! A card drawn as a layer of a small cell is cut off at the cell's edge. This one is an
//! overlay: it opens under its control, lined up with the control's right edge, and moves only
//! as far as it must to stay inside the window.

use iced::advanced::layout::{Layout, Limits};
use iced::advanced::overlay::{self, Overlay};
use iced::advanced::renderer;
use iced::advanced::widget::operation::Operation;
use iced::advanced::widget::{Meta, Tree};
use iced::advanced::{Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};

/// The space between the control and its card, and between the card and the window's edge.
const GAP: f32 = 4.0;

/// `control`, with `card` hanging under it while there is one.
pub fn popover<'a, Message: 'a>(
    control: impl iced::Widget<Message> + 'a,
    card: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    Popover {
        parts: std::iter::once(control.boxed()).chain(card).collect(),
    }
    ._boxed()
}

/// Where a card of `size` goes for a control at `control`, in a window of `window`.
fn place(control: Rectangle, size: Size, window: Size) -> Point {
    let inside = |at: f32, length: f32, space: f32| at.min(space - length - GAP).max(GAP);
    Point::new(
        inside(
            control.x + control.width - size.width,
            size.width,
            window.width,
        ),
        inside(control.y + control.height + GAP, size.height, window.height),
    )
}

/// `area`, moved `by` as much.
fn moved(area: Rectangle, by: Vector) -> Rectangle {
    Rectangle::new(Point::new(area.x + by.x, area.y + by.y), area.size())
}

struct Popover<'a, Message> {
    /// The control, then its card while it is open.
    parts: Vec<Element<'a, Message>>,
}

impl<Message> Meta for Popover<'_, Message> {}

impl<Message> Widget<Message, Theme, Renderer> for Popover<'_, Message> {
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.parts);
    }

    fn size(&self) -> Size<Length> {
        self.parts
            .first()
            .map_or(Size::new(Length::Shrink, Length::Shrink), Widget::size)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        if let (Some(control), Some(state)) = (self.parts.first_mut(), tree.children.first_mut()) {
            control.layout(state, renderer, limits);
            tree.size = state.size;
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
        if let (Some(control), Some(state)) = (self.parts.first_mut(), tree.children.first_mut()) {
            control.operate(state, layout, viewport, renderer, operation);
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
        if let (Some(control), Some(state)) = (self.parts.first_mut(), tree.children.first_mut()) {
            control.update(state, event, layout, cursor, renderer, shell, viewport);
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
        if let (Some(control), Some(state)) = (self.parts.first(), tree.children.first()) {
            control.draw(state, renderer, theme, style, layout, cursor, viewport);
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
        match (self.parts.first(), tree.children.first()) {
            (Some(control), Some(state)) => {
                control.mouse_interaction(state, layout, cursor, viewport, renderer)
            }
            _ => mouse::Interaction::None,
        }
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
        let mut parts = self.parts.iter_mut().zip(tree.children.iter_mut());
        let mut shown = parts.next().map_or_else(Vec::new, |(control, state)| {
            control.overlay(state, layout, renderer, viewport, translation, window)
        });
        let control = moved(layout.bounds(), translation);
        // A control that is scrolled out of sight takes its card with it.
        let seen = moved(*viewport, translation).intersects(&control);
        if let Some((card, tree)) = parts.next().filter(|_| seen) {
            let room = Size::new(window.width - GAP - GAP, window.height - GAP - GAP);
            card.layout(tree, renderer, &Limits::new(Size::ZERO, room));
            let layout = Layout::new(tree.size).move_to(place(control, tree.size, window));
            shown.push(overlay::Element::new(Box::new(Hanging {
                card,
                tree,
                layout,
                window: Rectangle::with_size(window),
            })));
        }
        shown
    }
}

/// The open card, laid out in the window.
struct Hanging<'a, 'b, Message> {
    card: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    layout: Layout,
    window: Rectangle,
}

impl<Message> Overlay<Message, Theme, Renderer> for Hanging<'_, '_, Message> {
    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        cursor: mouse::Cursor,
    ) {
        use iced::advanced::Renderer as _;
        renderer.with_layer(self.window, |renderer| {
            self.card.draw(
                self.tree,
                renderer,
                theme,
                style,
                self.layout,
                cursor,
                &self.window,
            );
        });
    }

    fn operate(&mut self, renderer: &Renderer, operation: &mut dyn Operation) {
        self.card
            .operate(self.tree, self.layout, &self.window, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
    ) {
        self.card.update(
            self.tree,
            event,
            self.layout,
            cursor,
            renderer,
            shell,
            &self.window,
        );
    }

    fn mouse_interaction(&self, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        self.card
            .mouse_interaction(self.tree, self.layout, cursor, &self.window, renderer)
    }

    fn overlay<'c>(
        &'c mut self,
        renderer: &Renderer,
    ) -> Vec<overlay::Element<'c, Message, Theme, Renderer>> {
        self.card.overlay(
            self.tree,
            self.layout,
            renderer,
            &self.window,
            Vector::ZERO,
            self.window.size(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Size = Size::new(800.0, 600.0);
    const CARD: Size = Size::new(200.0, 150.0);

    fn control(x: f32, y: f32) -> Rectangle {
        Rectangle::new(Point::new(x, y), Size::new(28.0, 28.0))
    }

    #[test]
    fn a_card_hangs_under_its_control_lined_up_with_its_right_edge() {
        assert_eq!(
            place(control(400.0, 100.0), CARD, WINDOW),
            Point::new(228.0, 132.0)
        );
    }

    #[test]
    fn a_card_near_an_edge_moves_just_inside_the_window() {
        assert_eq!(
            place(control(10.0, 560.0), CARD, WINDOW),
            Point::new(4.0, 446.0)
        );
    }

    #[test]
    fn a_card_larger_than_the_window_starts_at_its_corner() {
        assert_eq!(
            place(control(10.0, 10.0), Size::new(900.0, 700.0), WINDOW),
            Point::new(4.0, 4.0)
        );
    }
}
