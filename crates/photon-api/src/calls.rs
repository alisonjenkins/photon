//! Calls (step 11).

/// What the core offers for this area. Methods arrive with the lane that moves the area.
pub trait CallApi {}

/// Placeholder view-model; its fields arrive with the lane that moves this area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallVm;

/// Placeholder view-model; its fields arrive with the lane that moves this area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MuteVm;
