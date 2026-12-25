//! A very long message, folded: its first lines, and a button that shows the rest.
//!
//! Whether a message is long depends on the width it is drawn at, so [`long_message`] lays the
//! words out whole and folds them only when they come out taller than [`TALLEST`]. What a fold
//! hides is not drawn, and no click reaches it.

use iced::Element;
use iced::Event;
use iced::Length;
use iced::Rectangle;
use iced::Renderer;
use iced::Size;
use iced::Theme;
use iced::Vector;
use iced::Widget as _;
use iced::advanced::Shell;
use iced::advanced::Widget;
use iced::advanced::layout::Layout;
use iced::advanced::layout::Limits;
use iced::advanced::renderer;
use iced::advanced::widget::Meta;
use iced::advanced::widget::Tree;
use iced::advanced::widget::operation::Operation;
use iced::mouse;

use crate::look;

/// The button that shows the rest of a folded message.
pub const SHOW_ALL: &str = "Show all";
/// The button that folds the message again.
pub const SHOW_LESS: &str = "Show less";

/// The height of a line of a message of the usual size, which the heights below are for too.
const LINE: f32 = look::size::MESSAGE * 1.3;
/// The tallest message drawn whole.
pub const TALLEST: f32 = 26.0 * LINE;
/// What a folded message shows, whole lines of it.
pub const FOLDED: f32 = 16.0 * LINE;
/// The gap above the button.
const GAP: f32 = 4.0;

/// No message shorter than this, in characters, and with fewer than [`LINES`] lines, is long at
/// any width, so it needs no fold of its own.
const LENGTH: usize = 600;
/// See [`LENGTH`].
const LINES: usize = 12;

/// Whether `body` may be long enough to fold.
#[must_use]
pub fn may_be_long(body: &str) -> bool {
    body.len() >= LENGTH || body.lines().nth(LINES).is_some()
}

/// `words`, folded when they are long unless `open`, with `toggle`, the button that opens and
/// folds them, below. The words are drawn `scale` times as large as usual.
#[must_use]
pub fn long_message<'a, Message: 'a>(
    words: Element<'a, Message>,
    toggle: Element<'a, Message>,
    open: bool,
    scale: f32,
) -> Element<'a, Message> {
    LongMessage {
        parts: [words, toggle],
        open,
        scale,
    }
    .boxed()
}

struct LongMessage<'a, Message> {
    /// The words, then the button.
    parts: [Element<'a, Message>; 2],
    open: bool,
    scale: f32,
}

/// The height the words take, and whether the button shows.
fn fold(words: f32, open: bool, scale: f32) -> (f32, bool) {
    if words <= TALLEST * scale {
        (words, false)
    } else if open {
        (words, true)
    } else {
        (FOLDED * scale, true)
    }
}

/// The parts of the tree's `children` that show, by the height of its words.
fn shown(tree: &Tree, open: bool, scale: f32) -> (f32, bool) {
    let words = tree.children.first().map_or(0.0, |words| words.size.height);
    fold(words, open, scale)
}

/// The part of `layout` the words are drawn in.
fn words_in(layout: Layout, height: f32) -> Rectangle {
    Rectangle {
        height,
        ..layout.bounds()
    }
}

impl<Message> Meta for LongMessage<'_, Message> {}

impl<Message> Widget<Message, Theme, Renderer> for LongMessage<'_, Message> {
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.parts);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        // As a column gives its children: a scrolled list has no end, which the words must know
        // to come out whole.
        let loose = Limits::with_flags(
            Size::ZERO,
            limits.max,
            Size::new(false, limits.compression.height),
            limits.infinite,
        );
        for (part, child) in self.parts.iter_mut().zip(&mut tree.children) {
            part.layout(child, renderer, &loose);
        }
        let (words, more) = shown(tree, self.open, self.scale);
        let mut height = words;
        if more && let Some(toggle) = tree.children.get_mut(1) {
            toggle.translation = Vector::new(0.0, words + GAP);
            height += GAP + toggle.size.height;
        }
        tree.size = Size::new(limits.max.width, height);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        // The words keep their place in every operation, so a selection copies all of them. The
        // button is found only while it shows.
        let parts = if shown(tree, self.open, self.scale).1 { 2 } else { 1 };
        operation.traverse(&mut |operation| {
            for (part, (layout, child)) in self
                .parts
                .iter_mut()
                .zip(layout.iter_mut(&mut tree.children))
                .take(parts)
            {
                part.operate(child, layout, viewport, renderer, operation);
            }
        });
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
        let (height, more) = shown(tree, self.open, self.scale);
        let seen = words_in(layout, height);
        // A press or a turn of the wheel below the fold is for whatever is drawn there. A drag
        // that began in the words may go and end anywhere.
        let drags = matches!(
            event,
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::ButtonReleased(_))
        );
        let over_words = if !drags && !cursor.is_over(seen) {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        let parts = if more { 2 } else { 1 };
        for ((part, (layout, child)), cursor) in self
            .parts
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
            .zip([over_words, cursor])
            .take(parts)
        {
            part.update(child, event, layout, cursor, renderer, shell, viewport);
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
        let (height, more) = shown(tree, self.open, self.scale);
        let place = usize::from(!cursor.is_over(words_in(layout, height)));
        if place == 1 && !more {
            return mouse::Interaction::default();
        }
        self.parts
            .iter()
            .zip(layout.iter(&tree.children))
            .nth(place)
            .map_or_else(mouse::Interaction::default, |(part, (layout, child))| {
                part.mouse_interaction(child, layout, cursor, viewport, renderer)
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
        use iced::advanced::Renderer as _;

        let (height, more) = shown(tree, self.open, self.scale);
        let mut parts = self.parts.iter().zip(layout.iter(&tree.children));
        if let Some((words, (layout_of, child))) = parts.next()
            && let Some(seen) = words_in(layout, height).intersection(viewport)
        {
            if more && !self.open {
                renderer.with_layer(seen, |renderer| {
                    words.draw(child, renderer, theme, style, layout_of, cursor, &seen);
                });
            } else {
                words.draw(child, renderer, theme, style, layout_of, cursor, viewport);
            }
        }
        if more && let Some((toggle, (layout, child))) = parts.next() {
            toggle.draw(child, renderer, theme, style, layout, cursor, viewport);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_taller_than_the_tallest_fold() {
        assert_eq!(fold(TALLEST, false, 1.0), (TALLEST, false));
        assert_eq!(fold(TALLEST + 1.0, false, 1.0), (FOLDED, true));
        assert_eq!(fold(TALLEST + 1.0, true, 1.0), (TALLEST + 1.0, true));
        assert_eq!(fold(TALLEST + 1.0, false, 1.5), (TALLEST + 1.0, false));
    }

    #[test]
    fn a_short_message_is_never_asked_to_fold() {
        assert!(!may_be_long("hello"));
        assert!(!may_be_long(&"line\n".repeat(LINES)));
        assert!(may_be_long(&"line\n".repeat(LINES + 1)));
        assert!(may_be_long(&"a".repeat(LENGTH)));
    }
}
