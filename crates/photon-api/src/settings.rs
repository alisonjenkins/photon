//! Settings pages and rows (spec 016, step 4).
//!
//! A page is data: a list of [`Row`]s the GUI draws and the [`Edit`] it sends back. No GUI
//! toolkit appears here, so every GUI shows the same pages the core publishes.

use std::ops::RangeInclusive;

/// A page's place in the screen's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageInfo {
    /// Names the page in the edit message and the publish call. Unique and never shown.
    pub id: &'static str,
    /// The page's name in the list.
    pub title: &'static str,
    /// Lower comes first; pages with the same order are sorted by id.
    pub order: u16,
}

/// One line of a page: a label, an optional hint under it, a control on the right and any
/// buttons after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Names the row in the edit message. Unique on its page.
    pub id: &'static str,
    pub label: String,
    /// A quieter line under the label: what the choice does, or why it cannot be made.
    pub hint: Option<String>,
    pub control: Control,
    /// Buttons after the control, in order.
    pub actions: Vec<RowAction>,
}

/// A button on a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowAction {
    /// Sent back as [`Edit::Action`].
    pub id: &'static str,
    pub label: String,
}

/// What a row lets the user change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// Nothing: a line of text, or a row that only has buttons.
    None,
    /// An on/off switch.
    Toggle(bool),
    /// One of a few options, side by side.
    Choice {
        options: Vec<String>,
        selected: usize,
    },
    /// A whole number the user types, kept inside `min..=max`.
    Number { value: i64, min: i64, max: i64 },
    /// Text shown and not edited, such as an address.
    Value(String),
}

impl Control {
    /// Whether the control itself takes the keyboard. Its row's buttons always do.
    #[must_use]
    pub const fn is_interactive(&self) -> bool {
        matches!(
            self,
            Self::Toggle(_) | Self::Choice { .. } | Self::Number { .. }
        )
    }
}

impl Row {
    fn new(id: &'static str, label: impl Into<String>, control: Control) -> Self {
        Self {
            id,
            label: label.into(),
            hint: None,
            control,
            actions: Vec::new(),
        }
    }

    /// A row with an on/off switch.
    #[must_use]
    pub fn toggle(id: &'static str, label: impl Into<String>, on: bool) -> Self {
        Self::new(id, label, Control::Toggle(on))
    }

    /// A row with a choice of `options`, `selected` lit. An index past the end lights none.
    #[must_use]
    pub fn choice<S: Into<String>>(
        id: &'static str,
        label: impl Into<String>,
        options: impl IntoIterator<Item = S>,
        selected: usize,
    ) -> Self {
        Self::new(
            id,
            label,
            Control::Choice {
                options: options.into_iter().map(Into::into).collect(),
                selected,
            },
        )
    }

    /// A row with a number the user types, inside `range`.
    #[must_use]
    pub fn number(
        id: &'static str,
        label: impl Into<String>,
        value: i64,
        range: RangeInclusive<i64>,
    ) -> Self {
        Self::new(
            id,
            label,
            Control::Number {
                value,
                min: *range.start(),
                max: *range.end(),
            },
        )
    }

    /// A row showing `value`, not editable.
    #[must_use]
    pub fn value(id: &'static str, label: impl Into<String>, value: impl Into<String>) -> Self {
        Self::new(id, label, Control::Value(value.into()))
    }

    /// A row of text alone, or of buttons added with [`Row::action`].
    #[must_use]
    pub fn note(id: &'static str, label: impl Into<String>) -> Self {
        Self::new(id, label, Control::None)
    }

    /// The row with a quieter line under its label.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The row with a button after its control.
    #[must_use]
    pub fn action(mut self, id: &'static str, label: impl Into<String>) -> Self {
        self.actions.push(RowAction {
            id,
            label: label.into(),
        });
        self
    }
}

/// A page and its rows as last published.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub info: PageInfo,
    pub rows: Vec<Row>,
}

/// What the user did to a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// Turned a switch on (`true`) or off.
    Toggle(bool),
    /// Picked the option at this index.
    Choose(usize),
    /// Entered this number, already inside the row's range.
    Number(i64),
    /// Pressed the button with this id.
    Action(&'static str),
}

/// What the core offers for this area. Methods arrive with the lane that moves the area.
pub trait SettingsApi {}

/// Placeholder view-model; its fields arrive with the lane that moves this area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsVm;
