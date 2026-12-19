//! A view that is drawn and nothing else: the window behind an open card, like HTML's `inert`.
//!
//! Tab and Shift+Tab run iced's focus operations over the whole tree, so without this a Tab
//! from the card's last control would walk on into the room list behind it, and a text field
//! focused there before the card opened would still take the keys typed into the card.
//! [`inert`] keeps every operation, event and overlay out of `content`, so focus and input
//! stay on the card.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::operation::Operation;
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, mouse};

/// `content`, drawn as it is, that no operation, input event or overlay reaches: Tab never
/// lands in it and no click or key reaches it.
pub fn inert<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Inert {
        content: content.into(),
    })
}

struct Inert<'a, Message> {
    content: Element<'a, Message>,
}

impl<Message> Widget<Message, Theme, Renderer> for Inert<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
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
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        _layout: Layout<'_>,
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
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // Window events only (a redraw, a resize), so widgets keep the look they settle on
        // each frame; no key, click or touch, and the mouse counts as away.
        if matches!(event, Event::Window(_)) {
            self.content.as_widget_mut().update(
                tree,
                event,
                layout,
                mouse::Cursor::Unavailable,
                renderer,
                clipboard,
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
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        // Drawn as if the mouse were away, so nothing behind the card lights up under it.
        let away = mouse::Cursor::Unavailable;
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, away, viewport);
    }
}
