//! Dragging rooms and spaces into place with the mouse.
//!
//! [`draggable`] wraps what is dragged and what takes it. It draws a line where the thing would
//! go, over its content, so nothing moves until the drop. The shell keeps what is dragged, as
//! the row that began it may be gone from the list by then. The keyboard has buttons for the
//! same: up and down in the room's menu, and on the card that arranges spaces.

use iced::Background;
use iced::Border;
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
use iced::advanced::layout;
use iced::advanced::layout::Layout;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::renderer::Quad;
use iced::advanced::widget::Meta;
use iced::advanced::widget::Tree;
use iced::advanced::widget::operation::Operation;
use iced::advanced::widget::tree;
use iced::keyboard;
use iced::mouse;
use photon_api::RoomId;
use photon_api::room_menu::DropAt;
use photon_api::rooms::RoomsFailure;
use photon_api::space_folders::RailPart;

use crate::shell::Message;

/// How far the pointer goes with the button down before a press is a drag.
const SLOP: f32 = 6.0;

/// How thick the line is that says where a drop goes.
const LINE: f32 = 2.0;

/// What is dragged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dragged {
    /// A room among those of its heading.
    Room(RoomId),
    /// A space or a folder on the rail.
    Rail(RailPart),
}

/// What dragging tells the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DragMsg {
    Begin(Dragged),
    /// It was dropped on `onto`.
    Drop {
        what: Dragged,
        onto: Dragged,
        at: DropAt,
    },
    /// It was let go, wherever that was, or Escape called it off.
    End,
    /// The homeserver answered the move.
    Moved(Result<(), RoomsFailure>),
}

/// While something is dragged: the button going up, or Escape.
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "iced hands the event by value"
)]
pub fn ended(event: Event, _: iced::event::Status, _: iced::window::Id) -> Option<Message> {
    let ends = matches!(
        event,
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            })
    );
    ends.then_some(Message::Drag(DragMsg::End))
}

/// `content`, which the mouse drags as `what`. While `held` is dragged and may be dropped here,
/// `content` takes it; `holds` when it also takes it in.
pub fn draggable<'a>(
    content: impl Widget<Message, Theme, Renderer> + 'a,
    what: Option<Dragged>,
    held: Option<Dragged>,
    holds: bool,
) -> Element<'a, Message> {
    Draggable {
        content: content._boxed(),
        what,
        held,
        holds,
    }
    ._boxed()
}

struct Draggable<'a> {
    content: Element<'a, Message>,
    what: Option<Dragged>,
    held: Option<Dragged>,
    holds: bool,
}

/// What the mouse does to one of them.
#[derive(Debug, Default)]
struct Mouse {
    /// Where the button went down on it.
    pressed: Option<Point>,
    /// It went far enough since to drag it.
    dragging: bool,
    /// Where what is dragged over it would go.
    over: Option<DropAt>,
}

/// Where a drop with the pointer at `at` goes, in something `height` tall.
fn spot(at: f32, height: f32, holds: bool) -> DropAt {
    // One that takes things in leaves a quarter at each end for going beside it.
    let edge = if holds { height / 4.0 } else { height / 2.0 };
    if at < edge {
        DropAt::Above
    } else if at >= height - edge {
        DropAt::Below
    } else {
        DropAt::Into
    }
}

impl Meta for Draggable<'_> {}

impl Widget<Message, Theme, Renderer> for Draggable<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Mouse>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Mouse::default())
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
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let mouse = tree.state.downcast_mut::<Mouse>();
        let released = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        );
        // Letting go of what was dragged is not a press of it.
        let seen = if released && mouse.dragging {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        if let Some(inner) = tree.children.first_mut() {
            self.content
                .update(inner, event, layout, seen, renderer, shell, viewport);
        }
        let bounds = layout.bounds();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                mouse.pressed = cursor.position().filter(|at| bounds.contains(*at));
                mouse.dragging = false;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let (Some(from), Some(at), Some(what)) =
                    (mouse.pressed, cursor.position(), &self.what)
                    && !mouse.dragging
                    && from.distance(at) > SLOP
                {
                    mouse.dragging = true;
                    shell.publish(Message::Drag(DragMsg::Begin(what.clone())));
                }
            }
            _ => {}
        }
        let over = self
            .held
            .as_ref()
            .and_then(|_| cursor.position_in(bounds))
            .map(|at| spot(at.y, bounds.height, self.holds));
        if released {
            *mouse = Mouse::default();
            if let (Some(what), Some(onto), Some(at)) = (&self.held, &self.what, over) {
                shell.publish(Message::Drag(DragMsg::Drop {
                    what: what.clone(),
                    onto: onto.clone(),
                    at,
                }));
            }
            shell.request_redraw();
        } else if mouse.over != over {
            mouse.over = over;
            shell.request_redraw();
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
        let over = tree.state.downcast_ref::<Mouse>().over;
        let Some(at) = over.filter(|_| self.held.is_some()) else {
            return;
        };
        let bounds = layout.bounds();
        let color = theme.seed().primary;
        let line = |y| Quad {
            bounds: Rectangle {
                y,
                height: LINE,
                ..bounds
            },
            ..Quad::default()
        };
        // On top of the content, whose own layer may be drawn after a plain quad.
        renderer.with_layer(*viewport, |renderer| match at {
            DropAt::Above => renderer.fill_quad(line(bounds.y), Background::Color(color)),
            DropAt::Below => {
                renderer.fill_quad(
                    line(bounds.y + bounds.height - LINE),
                    Background::Color(color),
                );
            }
            DropAt::Into => renderer.fill_quad(
                Quad {
                    bounds,
                    border: Border {
                        color,
                        width: LINE,
                        radius: 8.0.into(),
                    },
                    ..Quad::default()
                },
                Background::Color(iced::Color::TRANSPARENT),
            ),
        });
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.held.is_some() && cursor.is_over(layout.bounds()) {
            return mouse::Interaction::Grabbing;
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_goes_to_the_nearer_side_and_into_the_middle_of_a_folder() {
        for (at, beside, folder) in [
            (0.0, DropAt::Above, DropAt::Above),
            (15.0, DropAt::Above, DropAt::Into),
            (25.0, DropAt::Below, DropAt::Into),
            (39.0, DropAt::Below, DropAt::Below),
        ] {
            assert_eq!(spot(at, 40.0, false), beside, "{at}");
            assert_eq!(spot(at, 40.0, true), folder, "{at}");
        }
    }
}
