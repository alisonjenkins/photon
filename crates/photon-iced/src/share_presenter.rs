//! Who shares a screen, over the corner of that screen where it fills a window (spec 021 B42).
//!
//! A shared screen that fills a window hides everyone. This keeps the camera of the person
//! presenting in sight, for whoever wants that, whatever client they share from.

use iced::widget::{Space, container, responsive, shader};
use iced::{Element, Fill, Size, Widget as _, alignment};
use photon_api::frames::{FrameTarget, VideoTrack};
use photon_text::tr;

use crate::stage::StageMsg;
use crate::tile::VideoTile;
use crate::video::VideoFrames;

/// The part of the window's width the camera takes, and how narrow and wide it gets.
const SHARE_OF_WIDTH: f32 = 0.2;
const NARROWEST: f32 = 140.0;
const WIDEST: f32 = 400.0;

/// How far the camera stays from the window's edges.
const MARGIN: f32 = 12.0;

/// The words on the button: what a press does.
#[must_use]
pub const fn label(shown: bool) -> &'static str {
    if shown {
        tr!("Hide their camera")
    } else {
        tr!("Show their camera")
    }
}

/// The camera of the person sharing `screen`, if a picture of it comes. One on the device that
/// shares goes before their others.
#[must_use]
pub fn camera_of<'a>(screen: &FrameTarget, frames: &'a VideoFrames) -> Option<&'a FrameTarget> {
    let theirs = || {
        let targets = frames.pictures().map(|(target, _)| target);
        targets.filter(|target| target.track == VideoTrack::Camera && target.user == screen.user)
    };
    theirs()
        .find(|camera| camera.device == screen.device)
        .or_else(|| theirs().next())
}

/// How large a camera of `picture` pixels is drawn in a window of `window`.
fn drawn(picture: (u32, u32), window: Size) -> Size {
    #[expect(
        clippy::cast_precision_loss,
        clippy::as_conversions,
        reason = "a picture's sides are far below f32's exact range"
    )]
    let tall = picture.1 as f32 / picture.0.max(1) as f32;
    let width = (window.width * SHARE_OF_WIDTH).clamp(NARROWEST, WIDEST);
    // A camera held upright is no higher than half the window.
    let height = (width * tall).min(window.height / 2.0);
    Size::new(if tall > 0.0 { height / tall } else { 0.0 }, height)
}

/// `camera` over the top right corner of what it is stacked on.
#[must_use]
pub fn corner<'a>(camera: &FrameTarget, mirrored: bool, frames: &'a VideoFrames) -> Element<'a, StageMsg> {
    let Some(picture) = frames.picture(camera).cloned() else {
        return Space::new().boxed();
    };
    let camera = camera.clone();
    responsive(move |window| {
        let size = drawn((picture.width, picture.height), window);
        let tile = VideoTile::new(camera.clone(), picture.clone(), frames.gpu().clone())
            .mirrored(mirrored)
            .seen_by(frames.sights())
            .aside();
        container(shader(tile).width(size.width).height(size.height))
            .padding(MARGIN)
            .width(Fill)
            .align_x(alignment::Horizontal::Right)
            .boxed()
    })
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_keeps_its_shape_and_leaves_most_of_the_screen() {
        let wide = drawn((1280, 720), Size::new(1920.0, 1080.0));
        assert!((wide.width - 384.0).abs() < 0.1 && (wide.height - 216.0).abs() < 0.1, "{wide:?}");
        let small = drawn((1280, 720), Size::new(300.0, 200.0));
        assert!((small.width - NARROWEST).abs() < 0.1, "{small:?}");
        let upright = drawn((720, 1280), Size::new(1920.0, 600.0));
        assert!((upright.height - 300.0).abs() < 0.1 && upright.width < 170.0, "{upright:?}");
        let nothing = drawn((0, 0), Size::new(1920.0, 1080.0));
        assert!(nothing.height.abs() < f32::EPSILON, "{nothing:?}");
    }
}
