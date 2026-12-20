//! Zooming in on a watched share: the wheel and keys, and the zoom bar over the stage.
//!
//! Over the watched screen, Ctrl+wheel zooms about the pointer. While zoomed, the wheel pans
//! up and down and Shift+wheel pans sideways. Ctrl+= and Ctrl+− zoom about the middle, and
//! Ctrl+0 fits the picture again. The bar at the top of the stage shows the zoom, with −, +
//! and Fit; it shows only while a share is watched, and steps aside with the other controls
//! while the mouse rests.

use bevy::input::mouse::MouseScrollUnit;
use bevy::picking::events::{PointerClick, PointerScroll};
use bevy::prelude::*;

use crate::call::zoom::{ShareZoomRes, ZoomedShare, point_of};
use crate::ui::style::{LINE_2, TEXT, TEXT_2, text_font};
use crate::ui::watch_idle::WatchCalm;
use photon_api::share_zoom::ShareZoom;

/// Pixels of a smooth-scrolling wheel that count as one notch.
const PIXELS_PER_NOTCH: f32 = 40.0;
const BAR_HEIGHT: f32 = 30.0;
const TRACK_WIDTH: f32 = 110.0;
const TRACK_HEIGHT: f32 = 4.0;
const BAR_TOP: f32 = 14.0;

/// Notches in a wheel move, whichever unit it came in.
pub(crate) fn notches(unit: MouseScrollUnit, y: f32) -> f32 {
    match unit {
        MouseScrollUnit::Line => y,
        MouseScrollUnit::Pixel => y / PIXELS_PER_NOTCH,
    }
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "f32 geometry has no overflow to guard"
)]
/// Observer for the watched screen's tile, which is `rect` on the stage's image: the wheel
/// over it zooms or pans the share.
pub fn zoom_on_wheel(
    rect: Rect,
) -> impl FnMut(On<PointerScroll>, Res<ButtonInput<KeyCode>>, ResMut<ShareZoomRes>) {
    move |scroll, keys, mut zoom| {
        let at = (scroll.pointer.position - rect.min) / rect.size().max(Vec2::ONE);
        let held = (
            keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]),
            keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]),
        );
        let wanted = zoom.wheel(notches(scroll.unit, scroll.y), point_of(at), held);
        if zoom.0 != wanted {
            tracing::debug!(scale = wanted.scale, "share zoom");
            zoom.0 = wanted;
        }
    }
}

/// Ctrl+=, Ctrl+− and Ctrl+0 while a share is watched.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn zoom_keys(
    keys: Res<ButtonInput<KeyCode>>,
    share: Res<ZoomedShare>,
    mut zoom: ResMut<ShareZoomRes>,
) {
    if share.0.is_none() || !keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) {
        return;
    }
    let wanted = if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::Numpad0) {
        ShareZoom::FIT
    } else if keys.any_just_pressed([KeyCode::Equal, KeyCode::NumpadAdd]) {
        zoom.zoomed_in()
    } else if keys.any_just_pressed([KeyCode::Minus, KeyCode::NumpadSubtract]) {
        zoom.zoomed_out()
    } else {
        return;
    };
    if zoom.0 != wanted {
        zoom.0 = wanted;
    }
}

/// The zoom bar's row across the top of the stage.
#[derive(Component)]
struct ZoomBar;

/// The filled part of the bar's track.
#[derive(Component)]
struct ZoomFill;

/// The bar's percentage.
#[derive(Component)]
struct ZoomLabel;

/// What a press on one of the bar's buttons does.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum ZoomButton {
    Out,
    In,
    Fit,
}

fn press(button: ZoomButton) -> impl FnMut(On<PointerClick>, ResMut<ShareZoomRes>) {
    move |mut click, mut zoom| {
        click.propagate(false);
        let wanted = match button {
            ZoomButton::Out => zoom.zoomed_out(),
            ZoomButton::In => zoom.zoomed_in(),
            ZoomButton::Fit => ShareZoom::FIT,
        };
        if zoom.0 != wanted {
            zoom.0 = wanted;
        }
    }
}

fn button(label: &str, kind: ZoomButton, width: f32) -> impl Bundle {
    (
        Node {
            width: px(width),
            height: px(BAR_HEIGHT - 8.0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border_radius: BorderRadius::all(px((BAR_HEIGHT - 8.0) / 2.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.06)),
        kind,
        children![(
            Text::new(label),
            text_font(13.0, FontWeight::MEDIUM),
            TextColor(TEXT),
            Pickable::IGNORE,
        )],
    )
}

/// Spawns the zoom bar on the stage chrome's image, hidden until a share is watched.
pub fn spawn_zoom_bar(commands: &mut Commands, ui_camera: Entity) {
    let pill = commands
        .spawn((
            Node {
                height: px(BAR_HEIGHT),
                padding: UiRect::horizontal(px(5)),
                column_gap: px(8),
                align_items: AlignItems::Center,
                border: px(1).all(),
                border_radius: BorderRadius::all(px(BAR_HEIGHT / 2.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.03, 0.04, 0.08, 0.72)),
            BorderColor::all(LINE_2),
        ))
        .id();
    let out = commands
        .spawn(button("\u{2212}", ZoomButton::Out, 24.0))
        .id();
    commands.entity(out).observe(press(ZoomButton::Out));
    let track = commands
        .spawn((
            Node {
                width: px(TRACK_WIDTH),
                height: px(TRACK_HEIGHT),
                border_radius: BorderRadius::all(px(TRACK_HEIGHT / 2.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.18)),
            children![(
                Node {
                    width: percent(0),
                    height: percent(100),
                    border_radius: BorderRadius::all(px(TRACK_HEIGHT / 2.0)),
                    ..default()
                },
                BackgroundColor(TEXT),
                ZoomFill,
            )],
        ))
        .id();
    let into = commands.spawn(button("+", ZoomButton::In, 24.0)).id();
    commands.entity(into).observe(press(ZoomButton::In));
    let label = commands
        .spawn((
            Text::new(ShareZoom::FIT.percent_label()),
            text_font(12.0, FontWeight::MEDIUM),
            TextColor(TEXT_2),
            Node {
                min_width: px(36),
                ..default()
            },
            ZoomLabel,
        ))
        .id();
    let fit = commands.spawn(button("Fit", ZoomButton::Fit, 34.0)).id();
    commands.entity(fit).observe(press(ZoomButton::Fit));
    commands
        .entity(pill)
        .add_children(&[out, track, into, label, fit]);
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: px(BAR_TOP),
                width: percent(100),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Pickable::IGNORE,
            Visibility::Hidden,
            ZoomBar,
            UiTargetCamera(ui_camera),
        ))
        .add_child(pill);
}

/// Shows the bar while a share is watched and the controls are out.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn show_zoom_bar(
    share: Res<ZoomedShare>,
    calm: Res<WatchCalm>,
    mut bars: Query<&mut Visibility, With<ZoomBar>>,
) {
    if !share.is_changed() && !calm.is_changed() {
        return;
    }
    let wanted = if share.0.is_some() && !calm.0 {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut bars {
        visibility.set_if_neq(wanted);
    }
}

/// Keeps the bar's track and percentage on the zoom.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn show_zoom(
    zoom: Res<ShareZoomRes>,
    mut fills: Query<&mut Node, With<ZoomFill>>,
    mut labels: Query<&mut Text, With<ZoomLabel>>,
) {
    if !zoom.is_changed() {
        return;
    }
    let width = percent(zoom.slider() * 100.0);
    for mut node in &mut fills {
        if node.width != width {
            node.width = width;
        }
    }
    let label = zoom.percent_label();
    for mut text in &mut labels {
        if text.0 != label {
            text.0.clone_from(&label);
        }
    }
}

/// The zoom's keys and bar. Needs the window, input and render plugins; the stage chrome
/// spawns the bar.
#[derive(Debug, Default, Clone, Copy)]
pub struct ShareZoomPlugin;

impl Plugin for ShareZoomPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ShareZoomRes>()
            .init_resource::<ZoomedShare>()
            .init_resource::<WatchCalm>()
            .add_systems(Update, (zoom_keys, show_zoom_bar, show_zoom));
    }
}
