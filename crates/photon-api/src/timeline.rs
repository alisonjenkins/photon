//! Timeline, receipts, typing, unread and notifications (steps 7 and 8).

/// What the core offers for this area. Methods arrive with the lane that moves the area.
pub trait TimelineApi {}

/// Placeholder view-model; its fields arrive with the lane that moves this area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimelineVm;

/// Placeholder view-model; its fields arrive with the lane that moves this area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotificationVm;
