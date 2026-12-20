//! Zooming in on a watched screen share, to read small text on it.
//!
//! The geometry is `photon_api::share_zoom`, shared by every GUI; this is its Bevy side: the
//! resources that hold the zoom and the share it belongs to.

use bevy::prelude::*;
use elementium_platform::call_media::TrackId;
use photon_api::share_zoom::{Point, ShareZoom, View};

pub use photon_api::share_zoom::{PAN_STEP, ZOOM_STEP};

/// The part of the watched share shown.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Deref, DerefMut)]
pub struct ShareZoomRes(pub ShareZoom);

/// The share the zoom belongs to: a new share, or none, starts again at [`ShareZoom::FIT`].
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq)]
pub struct ZoomedShare(pub Option<TrackId>);

/// A point in a tile as the shared geometry takes it.
#[must_use]
pub const fn point_of(v: Vec2) -> Point {
    Point::new(v.x, v.y)
}

/// A part of the picture as a Bevy rectangle.
#[must_use]
pub const fn rect_of(view: View) -> Rect {
    Rect::new(view.min.x, view.min.y, view.max.x, view.max.y)
}
