//! Fields to write in that a screen reader can tell from each other.
//!
//! iced's own field gives an operation either its hint or what is typed, without saying which,
//! and does not say that it holds a password. [`text_input`] is that field, which says both.

use iced::Event;
use iced::Length;
use iced::Padding;
use iced::Pixels;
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
use iced::advanced::text::Alignment;
use iced::advanced::text::Fragment;
use iced::advanced::text::IntoFragment;
use iced::advanced::widget::Id;
use iced::advanced::widget::Meta;
use iced::advanced::widget::Operation;
use iced::advanced::widget::Tree;
use iced::advanced::widget::tree;
use iced::mouse;
use iced::widget::TextInput;
use iced::widget::text_input::Status;
use iced::widget::text_input::Style;
use photon_platform::screen_reader::Role;

use crate::spoken::Mark;

/// A field with `value` typed in it, called by its `hint`, which shows while it is empty.
pub fn text_input<'a, Message: Clone>(
    hint: impl IntoFragment<'a>,
    value: impl IntoFragment<'a>,
) -> Field<'a, Message> {
    let (hint, typed) = (hint.into_fragment(), value.into_fragment());
    Marked {
        content: iced::widget::text_input(hint.clone(), typed.clone()),
        role: Role::Field,
        name: hint,
        typed,
    }
}

/// `content`, a field of another kind called `name`, with `typed` in it.
pub fn marked<'a, W>(
    content: W,
    name: impl IntoFragment<'a>,
    typed: impl IntoFragment<'a>,
) -> Marked<'a, W> {
    Marked {
        content,
        role: Role::Field,
        name: name.into_fragment(),
        typed: typed.into_fragment(),
    }
}

/// The field [`text_input`] returns: a widget, with the builder methods below.
pub type Field<'a, Message> = Marked<'a, TextInput<'a, Message>>;

/// A field that says what it is called and what is typed in it.
pub struct Marked<'a, W> {
    content: W,
    role: Role,
    name: Fragment<'a>,
    /// Borrowed where it can be, so that a password is not copied.
    typed: Fragment<'a>,
}

impl<'a, Message: Clone> Field<'a, Message> {
    /// Calls the field `name`, where its hint is only an example of what to write.
    #[must_use]
    pub fn named(mut self, name: impl IntoFragment<'a>) -> Self {
        self.name = name.into_fragment();
        self
    }

    /// Whether the field holds a password: it is not shown, and never told.
    #[must_use]
    pub fn secure(mut self, secure: bool) -> Self {
        self.role = if secure { Role::Password } else { Role::Field };
        self.map(|field| field.secure(secure))
    }

    #[must_use]
    pub fn id(self, id: impl Into<Id>) -> Self {
        self.map(|field| field.id(id))
    }

    #[must_use]
    pub fn on_input(self, on_input: impl Fn(String) -> Message + 'a) -> Self {
        self.map(|field| field.on_input(on_input))
    }

    #[must_use]
    pub fn on_submit(self, message: Message) -> Self {
        self.map(|field| field.on_submit(message))
    }

    #[must_use]
    pub fn on_submit_maybe(self, message: Option<Message>) -> Self {
        self.map(|field| field.on_submit_maybe(message))
    }

    #[must_use]
    pub fn width(self, width: impl Into<Length>) -> Self {
        self.map(|field| field.width(width))
    }

    #[must_use]
    pub fn padding(self, padding: impl Into<Padding>) -> Self {
        self.map(|field| field.padding(padding))
    }

    #[must_use]
    pub fn size(self, size: impl Into<Pixels>) -> Self {
        self.map(|field| field.size(size))
    }

    #[must_use]
    pub fn align_x(self, alignment: impl Into<Alignment>) -> Self {
        self.map(|field| field.align_x(alignment))
    }

    #[must_use]
    pub fn style(self, style: impl Fn(&Theme, Status) -> Style + 'a) -> Self {
        self.map(|field| field.style(style))
    }

    fn map(self, with: impl FnOnce(TextInput<'a, Message>) -> TextInput<'a, Message>) -> Self {
        Self {
            content: with(self.content),
            ..self
        }
    }
}

impl<W> Meta for Marked<'_, W> {}

/// The field's own, but for what it tells an operation first.
impl<W, Message> Widget<Message, Theme, Renderer> for Marked<'_, W>
where
    W: Widget<Message, Theme, Renderer>,
{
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
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let mut mark = Mark {
            name: Some(self.name.to_string()),
            typed: (self.role != Role::Password).then(|| self.typed.to_string()),
            ..Mark::new(self.role)
        };
        operation.custom(None, layout.bounds(), &mut mark);
        self.content
            .operate(tree, layout, viewport, renderer, operation);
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
        self.content
            .update(tree, event, layout, cursor, renderer, shell, viewport);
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
        self.content
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        self.content
            .overlay(tree, layout, renderer, viewport, translation, window)
    }
}
