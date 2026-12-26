//! Telling a screen reader what Photon's windows show, and hearing what it asks for.
//!
//! A person who does not see the window hears it through a screen reader, such as Orca. It
//! reads a [`Screen`]: the words, buttons and fields on show, in reading order. It can also
//! move the keyboard focus and press a button. Nothing is read from the windows while no
//! screen reader runs: [`Asked::Started`] says when to begin. Each window is a [`Screen`].

use std::sync::Arc;

/// Names one of Photon's windows, for as long as it is open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct WindowId(pub u64);

impl WindowId {
    /// The main window, which can be closed and come back.
    pub const MAIN: Self = Self(0);
}

/// Names one part of a [`Screen`], and no other part in any window. It stays the same for as long as the part is on show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PartId(pub u64);

/// What a part of the screen is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// Words to read.
    Words,
    /// Something to press.
    Button,
    /// A box to tick, which is ticked or not.
    Tick(bool),
    /// A switch, which is on or not.
    Switch(bool),
    /// One of several choices, which is the chosen one or not.
    Choice(bool),
    /// A field to write in.
    Field,
    /// A field to write a password in. What is typed is never told.
    Password,
}

/// Where a part is in its window, in pixels from the window's top left corner.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

/// One part of what the windows show.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub id: PartId,
    pub role: Role,
    /// The words themselves, or what a button or a field is called.
    pub name: String,
    /// What is typed in a field.
    pub typed: Option<String>,
    /// Where it is. A screen reader moves the focus only to what has a place.
    pub place: Place,
}

/// What one window shows, in reading order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Screen {
    pub window: WindowId,
    /// What the window is called.
    pub title: String,
    pub parts: Vec<Part>,
    /// The part that holds the keyboard focus while the window has it.
    pub focus: Option<PartId>,
}

/// What comes from the screen reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// A screen reader listens now, or to one more window: show it all the windows, and every
    /// change of them.
    Started,
    /// No screen reader listens any more.
    Stopped,
    /// Move the keyboard focus to this part.
    Focus(PartId),
    /// Press this part.
    Press(PartId),
}

/// Called with what the screen reader asks. May run on any thread, so it must only hand it on.
pub type HearReader = Arc<dyn Fn(Asked) + Send + Sync>;

/// The way to the desktop's screen reader.
pub trait ScreenReader: Send + Sync {
    /// Show it these windows, in place of what it had. It works out what changed.
    fn show(&self, screens: &[Screen]);

    /// Have it say `words` in `window` when it has said what it is at. They are not on the
    /// screen.
    fn say(&self, window: WindowId, words: &str);

    /// Whether `window` has the keyboard. Only then is its focus read out.
    fn window_focused(&self, window: WindowId, focused: bool);
}
