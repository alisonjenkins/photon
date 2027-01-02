//! Fields to write in that a screen reader can tell from each other.
//!
//! iced's own field gives an operation either its hint or what is typed, without saying which,
//! and does not say that it holds a password. [`text_input`] is that field, which says both.

use std::any::Any;

use iced::Length;
use iced::Padding;
use iced::Pixels;
use iced::Theme;
use iced::advanced::text::Alignment;
use iced::advanced::text::Fragment;
use iced::advanced::text::IntoFragment;
use iced::advanced::widget::Id;
use iced::widget::TextInput;
use iced::widget::text_input::Status;
use iced::widget::text_input::Style;
use photon_platform::screen_reader::Role;

use crate::edit_menu::EditMenu;
use crate::edit_menu::Offers;
use crate::edit_menu::edit_menu;
use crate::marked::Marked;
use crate::marked::Says;
use crate::spoken::Mark;

/// A field with `value` typed in it, called by its `hint`, which shows while it is empty.
pub fn text_input<'a, Message: Clone>(
    hint: impl IntoFragment<'a>,
    value: impl IntoFragment<'a>,
) -> Field<'a, Message> {
    let (hint, typed) = (hint.into_fragment(), value.into_fragment());
    Marked {
        content: edit_menu(
            iced::widget::text_input(hint.clone(), typed.clone()),
            Offers::with(&typed),
        ),
        says: Called {
            role: Role::Field,
            name: hint,
            typed,
        },
    }
}

/// `content`, a field of another kind called `name`, with `typed` in it.
pub fn marked<'a, W>(
    content: W,
    name: impl IntoFragment<'a>,
    typed: impl IntoFragment<'a>,
) -> Marked<Called<'a>, W> {
    Marked {
        content,
        says: Called {
            role: Role::Field,
            name: name.into_fragment(),
            typed: typed.into_fragment(),
        },
    }
}

/// The field [`text_input`] returns: a widget, with the builder methods below.
pub type Field<'a, Message> = Marked<Called<'a>, EditMenu<TextInput<'a, Message>>>;

/// What a field is called and what is typed in it.
pub struct Called<'a> {
    role: Role,
    name: Fragment<'a>,
    /// Borrowed where it can be, so that a password is not copied.
    typed: Fragment<'a>,
}

impl Says for Called<'_> {
    fn say(&self, tell: &mut dyn FnMut(&mut dyn Any)) {
        tell(&mut Mark {
            name: Some(self.name.to_string()),
            typed: (self.role != Role::Password).then(|| self.typed.to_string()),
            ..Mark::new(self.role)
        });
    }
}

impl<'a, Message: Clone> Field<'a, Message> {
    /// Calls the field `name`, where its hint is only an example of what to write.
    #[must_use]
    pub fn named(mut self, name: impl IntoFragment<'a>) -> Self {
        self.says.name = name.into_fragment();
        self
    }

    /// Whether the field holds a password: it is not shown, and never told.
    #[must_use]
    pub fn secure(mut self, secure: bool) -> Self {
        self.says.role = if secure { Role::Password } else { Role::Field };
        // What is hidden is not to be copied either.
        let offers = if secure {
            Offers::Paste
        } else {
            Offers::with(&self.says.typed)
        };
        self.content = self.content.offering(offers);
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
            content: self.content.map(with),
            ..self
        }
    }
}
