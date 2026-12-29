//! A card that opens beside the pointer: next to the button that was just pressed, wherever in
//! the window that is. Opened from the keyboard, with no pointer, it is in the middle.

use iced::Element;
use iced::Event;
use iced::Length;
use iced::Point;
use iced::Rectangle;
use iced::Renderer;
use iced::Size;
use iced::Theme;
use iced::Vector;
use iced::advanced::Shell;
use iced::advanced::Widget;
use iced::advanced::layout::Layout;
use iced::advanced::layout::Limits;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::Meta;
use iced::advanced::widget::Operation;
use iced::advanced::widget::Tree;
use iced::advanced::widget::tree;
use iced::mouse;
use iced::window;

/// Between the pointer and the card, so that the button stays in sight.
const AWAY: f32 = 28.0;
/// The least room between the card and the window's edge.
const EDGE: f32 = 8.0;
/// Both edges of the window together.
const EDGES: f32 = 2.0 * EDGE;

/// `card`, placed over the whole window beside the pointer.
pub fn near_pointer<'a, Message: 'a>(card: Element<'a, Message>) -> Element<'a, Message> {
    NearPointer { card }._boxed()
}

/// Where a card of this `size` goes in a `window`, opened by a press at `pointer`: over it, or
/// under it where there is no room above.
fn place(size: Size, window: Size, pointer: Option<Point>) -> Point {
    let within = |at: f32, length: f32, room: f32| at.min(room - length - EDGE).max(EDGE);
    let Some(pointer) = pointer else {
        return Point::new((window.width - size.width) / 2.0, (window.height - size.height) / 2.0);
    };
    let over = pointer.y - AWAY - size.height;
    let y = if over >= EDGE { over } else { pointer.y + AWAY };
    Point::new(
        within(size.width.mul_add(-0.5, pointer.x), size.width, window.width),
        within(y, size.height, window.height),
    )
}

struct NearPointer<'a, Message> {
    card: Element<'a, Message>,
}

/// Where the pointer was when the card opened, once it was drawn.
#[derive(Debug, Default)]
struct Opened {
    told: bool,
    at: Option<Point>,
}

impl<Message> Meta for NearPointer<'_, Message> {}

impl<Message> Widget<Message, Theme, Renderer> for NearPointer<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Opened>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Opened::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut [&mut self.card]);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        let window = limits.bounds();
        let pointer = tree.state.downcast_ref::<Opened>().at;
        if let Some(child) = tree.children.first_mut() {
            let most = Size::new(window.width - EDGES, window.height - EDGES);
            self.card.layout(child, renderer, &Limits::new(Size::ZERO, most));
            let at = place(child.size, window, pointer);
            child.translation = Vector::new(at.x, at.y);
        }
        tree.size = window;
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some((layout, child)) = layout.iter_mut(&mut tree.children).next() {
            self.card.operate(child, layout, viewport, renderer, operation);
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
        let opened = tree.state.downcast_mut::<Opened>();
        // Every opening draws the window, so this is the first moment after it.
        let drawn = matches!(event, Event::Window(window::Event::RedrawRequested(_)));
        if drawn && !opened.told {
            opened.told = true;
            opened.at = cursor.position();
            if opened.at.is_some() {
                shell.invalidate_layout();
                shell.request_redraw();
            }
        }
        if let Some((layout, child)) = layout.iter_mut(&mut tree.children).next() {
            self.card.update(child, event, layout, cursor, renderer, shell, viewport);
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
        layout.iter(&tree.children).next().map_or_else(mouse::Interaction::default, |(layout, child)| {
            self.card.mouse_interaction(child, layout, cursor, viewport, renderer)
        })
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
        if let Some((layout, child)) = layout.iter(&tree.children).next() {
            self.card.draw(child, renderer, theme, style, layout, cursor, viewport);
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
        let Some((layout, child)) = layout.iter_mut(&mut tree.children).next() else {
            return Vec::new();
        };
        self.card.overlay(child, layout, renderer, viewport, translation, window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Size = Size::new(1000.0, 800.0);
    const CARD: Size = Size::new(360.0, 400.0);

    #[test]
    fn it_opens_over_the_pointer_or_under_it_and_stays_in_the_window() {
        let at = |x, y| place(CARD, WINDOW, Some(Point::new(x, y)));
        assert_eq!(at(500.0, 760.0), Point::new(320.0, 332.0), "over the message field's button");
        assert_eq!(at(500.0, 100.0), Point::new(320.0, 128.0), "no room above");
        assert_eq!(at(990.0, 760.0), Point::new(632.0, 332.0), "at the right edge");
        assert_eq!(at(5.0, 410.0), Point::new(8.0, 392.0), "at the left edge, and up from the foot");
        assert_eq!(place(CARD, WINDOW, None), Point::new(320.0, 200.0));
    }
}
