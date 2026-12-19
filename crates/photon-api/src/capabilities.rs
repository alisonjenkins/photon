//! Capability tokens: zero-sized proof that the signed-in user holds a power. Only the core
//! builds them, so an action that takes one cannot be asked for without the power.

/// The user may moderate the room: the power to kick and to ban. Carried by a room row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanModerate(());

impl CanModerate {
    #[cfg(any(test, feature = "implementor"))]
    #[must_use]
    pub const fn granted() -> Self {
        Self(())
    }
}

/// The user may change the room's name and topic. Carried by a room row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanEditRoom(());

impl CanEditRoom {
    #[cfg(any(test, feature = "implementor"))]
    #[must_use]
    pub const fn granted() -> Self {
        Self(())
    }
}

/// The user may delete a message. Carried by a timeline row that can be deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanRedact(());

impl CanRedact {
    #[cfg(any(test, feature = "implementor"))]
    #[must_use]
    pub const fn granted() -> Self {
        Self(())
    }
}

/// The user may change a message's text. Carried by a timeline row the user sent as text and
/// the server has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanEdit(());

impl CanEdit {
    #[cfg(any(test, feature = "implementor"))]
    #[must_use]
    pub const fn granted() -> Self {
        Self(())
    }
}
