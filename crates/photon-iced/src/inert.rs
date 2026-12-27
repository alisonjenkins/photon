//! A view that is drawn and nothing else: the window behind an open card, like HTML's `inert`.
//!
//! Tab and Shift+Tab run iced's focus operations over the whole tree, so without this a Tab
//! from the card's last control would walk on into the room list behind it, and a text field
//! focused there before the card opened would still take the keys typed into the card.
//! [`inert`] keeps every operation, event and overlay out of `content`, so focus and input
//! stay on the card.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::Meta;
use iced::advanced::widget::operation::Operation;
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Shell, Widget};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, mouse};

/// `content`, drawn as it is, that no operation, input event or overlay reaches: Tab never
/// lands in it and no click or key reaches it.
pub fn inert<'a, Message: 'a>(content: impl iced::Widget<Message> + 'a) -> Element<'a, Message> {
    Inert {
        content: content.boxed(),
    }
    ._boxed()
}

struct Inert<'a, Message> {
    content: Element<'a, Message>,
}

impl<Message> Meta for Inert<'_, Message> {}

impl<Message> Widget<Message, Theme, Renderer> for Inert<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.content.tag()
    }

    fn state(&self) -> tree::State {
        self.content.state()
    }

    fn diff(&mut self, tree: &mut Tree) {
        self.content.diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.content.layout(tree, renderer, limits);
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        _layout: Layout,
        _viewport: &Rectangle,
        _renderer: &Renderer,
        _operation: &mut dyn Operation,
    ) {
        // Nothing inside is focusable, scrollable or findable while a card is in front.
        // The mouse cursor and overlays keep the trait's defaults: neither reaches it.
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        _cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // Window events only (a redraw, a resize), so widgets keep the look they settle on
        // each frame, and the wake that has a video behind the card draw its new picture; no key,
        // click or touch, and the mouse counts as away.
        if matches!(event, Event::Window(_) | Event::Waken) {
            self.content.update(
                tree,
                event,
                layout,
                mouse::Cursor::Unavailable,
                renderer,
                shell,
                viewport,
            );
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        // Drawn as if the mouse were away, so nothing behind the card lights up under it.
        let away = mouse::Cursor::Unavailable;
        self.content
            .draw(tree, renderer, theme, style, layout, away, viewport);
    }
}
