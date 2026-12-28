//! Settings pages and rows (spec 016, step 4).
//!
//! A page is data: a list of [`Row`]s the GUI draws and the [`Edit`] it sends back. No GUI
//! toolkit appears here, so every GUI shows the same pages the core publishes.

use std::fmt;
use std::ops::RangeInclusive;
use std::sync::Arc;

use crate::Observable;

/// The headings of the list of pages, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PageGroup {
    /// The account and what others see of it.
    Account,
    /// How the app looks, writes and tells about messages.
    App,
    /// What others hear and see.
    Calls,
    /// What Photon does on this computer.
    Computer,
}

impl PageGroup {
    pub const ALL: [Self; 4] = [Self::Account, Self::App, Self::Calls, Self::Computer];

    /// The heading's words.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Account => "Account and privacy",
            Self::App => "App",
            Self::Calls => "Calls",
            Self::Computer => "This computer",
        }
    }
}

/// A page's place in the screen's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageInfo {
    /// Names the page in the edit message and the publish call. Unique and never shown.
    pub id: &'static str,
    /// The page's name in the list.
    pub title: &'static str,
    /// The heading it is listed under, for a GUI that has headings.
    pub group: PageGroup,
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
    /// A line of text the user types; `placeholder` shows while it is empty.
    Text { value: String, placeholder: String },
    /// Text shown and not edited, such as an address.
    Value(String),
}

impl Control {
    /// Whether the control itself takes the keyboard. Its row's buttons always do.
    #[must_use]
    pub const fn is_interactive(&self) -> bool {
        matches!(
            self,
            Self::Toggle(_) | Self::Choice { .. } | Self::Number { .. } | Self::Text { .. }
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

    /// A row with a line of text the user types.
    #[must_use]
    pub fn text(
        id: &'static str,
        label: impl Into<String>,
        value: impl Into<String>,
        placeholder: impl Into<String>,
    ) -> Self {
        Self::new(
            id,
            label,
            Control::Text {
                value: value.into(),
                placeholder: placeholder.into(),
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
    /// Entered this line of text.
    Text(String),
    /// Pressed the button with this id.
    Action(&'static str),
}

/// The environment variable that names where telemetry goes this run. The GUI reads it where
/// logging starts and tells the core with [`SettingsApi::show_telemetry`].
pub const TELEMETRY_ENDPOINT_VARIABLE: &str = "OTEL_EXPORTER_OTLP_ENDPOINT";

/// What the core offers for settings.
pub trait SettingsApi: Sized {
    /// Every page and its rows, as last published.
    fn settings(&self) -> &Observable<SettingsVm>;

    /// Applies what the user did to row `row` of page `page`, keeps the result between
    /// launches and republishes the pages.
    ///
    /// # Errors
    /// [`SettingsEditError`] when the page or row is unknown, or when the new value could not
    /// be kept; in that last case it still shows until the next start.
    fn edit_setting(&self, page: &str, row: &str, edit: Edit) -> Result<(), SettingsEditError>;

    /// The settings are about to be on screen: look up again what changes outside Photon, such
    /// as the speakers plugged in. The pages are republished once that is known.
    fn settings_opened(&self);

    /// The calls page's choices a GUI applies itself: the speaking look its tiles draw and
    /// whether it decodes camera video on the GPU.
    fn call_prefs(&self) -> &Observable<crate::calls::CallPrefs>;

    /// How the window looks, as chosen on the appearance page, for a GUI to apply itself.
    fn appearance(&self) -> &Observable<Appearance>;

    /// The picture to draw behind everything, covering the window; `None` for the GUI's own.
    fn background(&self) -> &Observable<Option<Arc<Background>>>;

    /// Whether the app goes on when its window closes, because the user can bring it back from
    /// the tray ([`Event::ShowWindow`](crate::events::Event::ShowWindow)). Ask as it closes.
    fn stays_when_closed(&self) -> bool;

    /// Show on the telemetry page that this run sends telemetry to `endpoint`, or, for
    /// `None`, how to turn sending on (with [`TELEMETRY_ENDPOINT_VARIABLE`]).
    fn show_telemetry(&self, endpoint: Option<&str>);
}

/// A picture of the user's own behind the panels, already dark enough to read text on.
#[derive(Clone, PartialEq, Eq)]
pub struct Background {
    pub width: u32,
    pub height: u32,
    /// Its pixels, row by row from the top: red, green, blue and an alpha of 255.
    pub rgba: Arc<[u8]>,
}

impl std::fmt::Debug for Background {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Background")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// How the window looks, and what its Enter key does.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, each with its own row on the page"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Appearance {
    /// The colours of the window.
    pub look: crate::looks::LookChoice,
    /// The colour of buttons, selections and highlights.
    pub accent: crate::accent::Accent,
    /// The size of text, and of everything laid out around it, in percent of the usual.
    pub text_size: u16,
    /// The size of the words of messages, in percent of what [`Self::text_size`] makes them.
    pub message_size: u16,
    /// Messages take as little room as they can: no pictures of people, and the name on the
    /// message's own line.
    pub compact: bool,
    /// Each person's name over a message has their own colour, not the colour of the words.
    pub name_colours: bool,
    /// The account's own messages have a tint behind them, so they stand out from the others.
    pub own_messages: bool,
    /// Enter sends the message being written. Otherwise it adds a line, and Ctrl+Enter sends.
    pub enter_sends: bool,
    /// Custom emoji and stickers that move do so, in the window that has the focus. Otherwise
    /// their first frame shows.
    pub moving_emoji: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            look: crate::looks::LookChoice::default(),
            accent: crate::accent::Accent::default(),
            text_size: 100,
            message_size: 100,
            compact: false,
            name_colours: true,
            own_messages: false,
            enter_sends: true,
            moving_emoji: true,
        }
    }
}

impl Appearance {
    /// The text size as a factor, 1.0 for the usual.
    #[must_use]
    pub fn scale(self) -> f32 {
        f32::from(self.text_size) / 100.0
    }
}

/// Every settings page, in the order the screen lists them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsVm {
    pub pages: Arc<[Page]>,
}

/// Why an edit was not applied or not kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsEditError {
    /// No page has this id.
    UnknownPage { page: String },
    /// The page has no row with this id, or the row does not take this kind of edit.
    UnknownRow { page: String, row: String },
    /// The row took the edit but its value was refused; `reason` says why, for the user.
    Refused { page: String, reason: String },
    /// The edit applied but its file could not be written.
    Save { page: String, reason: String },
}

impl fmt::Display for SettingsEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPage { page } => write!(f, "no settings page `{page}`"),
            Self::UnknownRow { page, row } => {
                write!(f, "settings page `{page}` has no row `{row}` for this edit")
            }
            Self::Refused { page, reason } => {
                write!(f, "the `{page}` settings refused that value: {reason}")
            }
            Self::Save { page, reason } => {
                write!(f, "could not save the `{page}` settings: {reason}")
            }
        }
    }
}

impl std::error::Error for SettingsEditError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_choices_and_numbers_take_the_keyboard_and_text_does_not() {
        let choice = Control::Choice {
            options: vec!["a".to_owned()],
            selected: 0,
        };
        let number = Control::Number {
            value: 1,
            min: 0,
            max: 2,
        };
        assert!(Control::Toggle(false).is_interactive());
        assert!(choice.is_interactive());
        assert!(number.is_interactive());
        assert!(Row::text("zone", "Zone", "", "UTC").control.is_interactive());
        assert!(!Control::None.is_interactive());
        assert!(!Control::Value("x".to_owned()).is_interactive());
    }

    #[test]
    fn a_settings_edit_error_names_the_page_row_and_reason() {
        let shown = [
            (
                SettingsEditError::UnknownPage {
                    page: "audio".to_owned(),
                },
                "`audio`",
            ),
            (
                SettingsEditError::UnknownRow {
                    page: "audio".to_owned(),
                    row: "gain".to_owned(),
                },
                "`gain`",
            ),
            (
                SettingsEditError::Save {
                    page: "audio".to_owned(),
                    reason: "disk full".to_owned(),
                },
                "disk full",
            ),
        ];
        for (error, cause) in shown {
            let text = error.to_string();
            assert!(text.contains(cause), "{error:?}: {text}");
        }
    }
}
