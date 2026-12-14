//! Room list, invites, create room, DMs (step 6).

/// What the core offers for this area. Methods arrive with the lane that moves the area.
pub trait RoomsApi {}

/// Placeholder view-model; its fields arrive with the lane that moves this area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomRow;
