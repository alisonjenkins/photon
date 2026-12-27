//! Zooming into a watched screen share (spec 017, row 77).
//!
//! The wheel over the tile, Ctrl+=, Ctrl+− and Ctrl+0, and the zoom bar: the same controls as
//! the Bevy GUI, over the same geometry ([`photon_api::share_zoom`]).
//!
//! Over a screen, Ctrl+wheel zooms about the pointer. While zoomed, the wheel pans up and
//! down and Shift+wheel pans sideways; while fitted, the wheel is left for whatever is under
//! it. The keys and the bar act on the watched screen: the focused one, or the only one.

use iced::advanced::widget::operation::{Focusable, Outcome, TextInput};
use iced::advanced::widget::{Id, Operation};
use iced::widget::shader::{self, Action};
use iced::widget::{progress_bar, row, text};
use iced::{Element, Event, Rectangle, Size, Widget as _, alignment, keyboard, mouse};
use photon_api::frames::FrameTarget;
use photon_api::share_zoom::{Point, ShareZoom};
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::shell::Message;
use crate::stage::StageMsg;
use crate::tile::{Drawn, TilePrimitive, VideoTile, fit};

/// Pixels of a smooth-scrolling wheel that count as one notch.
const PIXELS_PER_NOTCH: f32 = 40.0;
/// The zoom bar's track, as the Bevy bar draws it.
const TRACK_LENGTH: f32 = 110.0;
const TRACK_GIRTH: f32 = 4.0;

/// What the user did to a share's zoom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ZoomMsg {
    /// The wheel turned `notches` over the picture, `at` being the pointer in it.
    Wheel {
        notches: f32,
        at: Point,
        ctrl: bool,
        shift: bool,
    },
    /// One step in, about the middle.
    In,
    /// One step out, about the middle.
    Out,
    /// Back to the whole picture.
    Fit,
}

impl ZoomMsg {
    /// `zoom` after this.
    #[must_use]
    pub fn apply(self, zoom: &ShareZoom) -> ShareZoom {
        match self {
            Self::Wheel {
                notches,
                at,
                ctrl,
                shift,
            } => zoom.wheel(notches, at, (ctrl, shift)),
            Self::In => zoom.zoomed_in(),
            Self::Out => zoom.zoomed_out(),
            Self::Fit => ShareZoom::FIT,
        }
    }
}

/// The zoom a key press asks for: Ctrl+= or Ctrl++ zooms in, Ctrl+− out and Ctrl+0 fits. The
/// shell applies it only while no text field has focus (see [`typing_in_a_field`]).
#[must_use]
// Subscription::filter_map hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn zoom_key(event: keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if !modifiers.control() {
        return None;
    }
    let keyboard::Key::Character(character) = key else {
        return None;
    };
    let step = match character.as_str() {
        "=" | "+" => ZoomMsg::In,
        "-" | "\u{2212}" => ZoomMsg::Out,
        "0" => ZoomMsg::Fit,
        _ => return None,
    };
    Some(Message::ZoomKey(step))
}

/// Whether a text field has focus, so a zoom key is the field's to type rather than a zoom.
///
/// A focused field takes Ctrl+= as text on most layouts, but not every layout gives the key
/// text, and then the key would reach the shell; this asks the widgets instead. A field reports
/// itself both as focusable and as a text input, over the same bounds; a button only as
/// focusable, so a focused zoom-bar button leaves the keys to zoom.
#[must_use]
pub fn typing_in_a_field() -> impl Operation<bool> {
    TypingInAField::default()
}

#[derive(Default)]
struct TypingInAField {
    fields: Vec<Rectangle>,
    focused: Vec<Rectangle>,
}

impl Operation<bool> for TypingInAField {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<bool>)) {
        operate(self);
    }

    fn text_input(&mut self, _id: Option<&Id>, bounds: Rectangle, _state: &mut dyn TextInput) {
        self.fields.push(bounds);
    }

    fn focusable(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        if state.is_focused() {
            self.focused.push(bounds);
        }
    }

    fn finish(&self) -> Outcome<bool> {
        Outcome::Some(
            self.focused
                .iter()
                .any(|bounds| self.fields.contains(bounds)),
        )
    }
}

/// Notches in a wheel move, whichever unit it came in.
fn notches(delta: mouse::ScrollDelta) -> f32 {
    match delta {
        mouse::ScrollDelta::Lines { y, .. } => y,
        mouse::ScrollDelta::Pixels { y, .. } => y / PIXELS_PER_NOTCH,
    }
}

/// Where `pointer`, a position inside a tile of `bounds`, falls on the picture drawn in it:
/// 0 to 1 across the picture, which the tile letterboxes to `fitted`.
#[must_use]
pub fn point_on_picture(pointer: iced::Point, bounds: Size, fitted: [f32; 2]) -> Point {
    let across = |at: f32, tile: f32, share: f32| {
        if tile <= 0.0 || share <= 0.0 {
            return 0.5;
        }
        (((at / tile) - (1.0 - share) / 2.0) / share).clamp(0.0, 1.0)
    };
    Point::new(
        across(pointer.x, bounds.width, fitted[0]),
        across(pointer.y, bounds.height, fitted[1]),
    )
}

/// A screen's tile: [`VideoTile`] drawing the part of the picture in view, and the wheel's
/// zoom over it.
#[derive(Debug)]
pub struct ZoomableTile {
    tile: VideoTile,
    target: FrameTarget,
    zoom: ShareZoom,
    /// The picture's size in pixels, for placing the pointer on it.
    picture: (u32, u32),
}

impl ZoomableTile {
    #[must_use]
    pub const fn new(
        tile: VideoTile,
        target: FrameTarget,
        zoom: ShareZoom,
        picture: (u32, u32),
    ) -> Self {
        Self {
            tile,
            target,
            zoom,
            picture,
        }
    }
}

/// What a [`ZoomableTile`] keeps from one event to the next.
#[derive(Debug, Default)]
pub struct Held {
    /// The modifier keys held: a wheel event does not carry them.
    keys: keyboard::Modifiers,
    drawn: Drawn,
}

impl shader::Program<StageMsg> for ZoomableTile {
    type State = Held;
    type Primitive = TilePrimitive;

    fn update(
        &self,
        state: &mut Held,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<StageMsg>> {
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.keys = *modifiers;
                None
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let pointer = cursor.position_in(bounds)?;
                let (ctrl, shift) = (state.keys.control(), state.keys.shift());
                // A fitted picture has nowhere to pan, so the wheel goes on to what is under it.
                if !ctrl && !self.zoom.is_zoomed() {
                    return None;
                }
                let fitted = fit(self.picture.0, self.picture.1, bounds.size());
                let zoom = ZoomMsg::Wheel {
                    notches: notches(*delta),
                    at: point_on_picture(pointer, bounds.size(), fitted),
                    ctrl,
                    shift,
                };
                Some(Action::publish(StageMsg::Zoom(self.target.clone(), zoom)).and_capture())
            }
            _ => self.tile.update(&mut state.drawn, event, bounds, cursor),
        }
    }

    fn draw(
        &self,
        state: &Held,
        cursor: mouse::Cursor,
        bounds: Rectangle,
    ) -> TilePrimitive {
        <VideoTile as shader::Program<StageMsg>>::draw(&self.tile, &state.drawn, cursor, bounds)
            .with_view(self.zoom.view())
    }
}

/// The zoom bar for `target`: −, the track, +, the percentage and Fit.
#[must_use]
pub fn bar<'a>(target: &FrameTarget, zoom: &ShareZoom) -> Element<'a, StageMsg> {
    let button = |label: &'static str, name: &'static str, step: ZoomMsg| {
        focusable_button(text(label), StageMsg::Zoom(target.clone(), step))
            .named(name)
            .boxed()
    };
    row![
        button("\u{2212}", tr!("Zoom out"), ZoomMsg::Out),
        progress_bar(0.0..=1.0, zoom.slider())
            .length(TRACK_LENGTH)
            .girth(TRACK_GIRTH)
            .boxed(),
        button("+", tr!("Zoom in"), ZoomMsg::In),
        text(zoom.percent_label()).boxed(),
        button(tr!("Fit"), tr!("Fit"), ZoomMsg::Fit),
    ]
    .spacing(8)
    .align_y(alignment::Vertical::Center)
    .boxed()
}
