//! Sign-in and session (spec 016 step 5).

/// What the core offers for this area. Methods arrive with the lane that moves the area.
pub trait SessionApi {}

/// Placeholder view-model; its fields arrive with the lane that moves this area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionVm;
