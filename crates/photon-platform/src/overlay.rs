//! A small list of the people in a call, over every other window, a full-screen game included.

/// Shows the list on the desktop.
pub trait Overlay: Send + Sync {
    /// Show `view` from now on, or with `None` let go of all the overlay holds, as no call is
    /// up. Returns at once; what goes wrong is logged by the implementation.
    fn show(&self, view: Option<OverlayView>);
}

/// What the overlay shows. With nobody in it, nothing is on screen.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OverlayView {
    pub corner: Corner,
    pub people: Vec<OverlayPerson>,
    /// How many more are in the call than there is room for.
    pub more: usize,
}

/// One person in the overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayPerson {
    pub name: String,
    pub speaking: bool,
    /// Why nobody hears them, if so.
    pub quiet: Option<Quiet>,
}

/// Why a person is not heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quiet {
    Muted,
    /// They hear nobody either.
    Deafened,
}

/// The corner of the screen the overlay sits in.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}
