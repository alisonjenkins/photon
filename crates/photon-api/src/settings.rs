//! Settings pages and rows (step 4).

/// What the core offers for this area. Methods arrive with the lane that moves the area.
pub trait SettingsApi {}

/// Placeholder view-model; its fields arrive with the lane that moves this area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsVm;
