//! Sharing only a part of a screen or window: the menu beside the share button, and the card on
//! which the part is drawn over this user's own view of what they picked.
//!
//! What goes out is the core's to say ([`ShareCut`]); the card is open while that says a part
//! is being marked. It keeps only what was drawn and not yet sent.

use std::sync::Arc;

use iced::Element;
use iced::Event;
use iced::Fill;
use iced::Length;
use iced::Point;
use iced::Rectangle;
use iced::Renderer;
use iced::Size;
use iced::Theme;
use iced::Widget as _;
use iced::advanced::Layout;
use iced::advanced::Renderer as _;
use iced::advanced::Shell;
use iced::advanced::layout::Limits;
use iced::advanced::renderer::Quad;
use iced::advanced::renderer::Style;
use iced::advanced::widget::Tree;
use iced::advanced::widget::Widget;
use iced::advanced::widget::tree;
use iced::mouse;
use iced::touch;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::shader;
use iced::widget::stack;
use iced::widget::text;
use photon_api::calls::CallVm;
use photon_api::device_check::preview;
use photon_api::frames::FrameTarget;
use photon_api::frames::VideoTrack;
use photon_api::share::SharedVideo;
use photon_api::share_cut::ShareCut;
use photon_api::share_cut::SharePart;
use photon_api::share_cut::ShareSends;
use photon_api::share_zoom::Point as At;
use photon_text::tr;

use crate::call_bar::CallBarMsg;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::tile::VideoTile;
use crate::video::Picture;
use crate::video::VideoFrames;

/// The most room the picture takes on the card.
const PICTURE: Size = Size::new(640.0, 400.0);
/// Over what stays private.
const SHADE: iced::Color = iced::Color {
    a: 0.6,
    ..iced::Color::BLACK
};
const EDGE: f32 = 2.0;

/// What the user did on the card, or in the menu that opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharePartMsg {
    /// Mark a part: of the live share, or of one to start.
    Open,
    /// This part was drawn or picked; nothing changes for the others yet.
    Mark(SharePart),
    /// Send this part, or all of it.
    Send(Option<SharePart>),
    /// Leave what goes out as it is, or stop a share that has sent nothing yet.
    Cancel,
}

const fn send(message: SharePartMsg) -> Message {
    Message::SharePart(message)
}

/// How much of `call`'s share goes out; `None` with no share, or one that cannot be cut: a
/// stream another app sends goes out as it comes, and a sound has no picture.
fn cut_of(call: &CallVm) -> Option<ShareCut> {
    let share = call.local_share.as_ref()?;
    match share.video {
        SharedVideo::Monitor { .. } | SharedVideo::Window { .. } => Some(share.cut),
        SharedVideo::Camera { .. } | SharedVideo::SoundOnly | SharedVideo::Stream { .. } => None,
    }
}

/// Whether a part of `call`'s share is being marked, so the card is open.
#[must_use]
pub fn is_open(call: &CallVm) -> bool {
    cut_of(call).is_some_and(|cut| cut.choosing)
}

/// Whether a part can be shared at all. A browser sends the screen or window itself, which
/// nothing here can cut.
pub(crate) const POSSIBLE: bool = !cfg!(target_arch = "wasm32");

/// The share menu's rows: what each says, what it does, and whether it is so now.
pub(crate) fn menu(call: &CallVm) -> Vec<(String, CallBarMsg, bool)> {
    let mut rows = every_row(call);
    rows.retain(|(_, message, _)| POSSIBLE || !matches!(message, CallBarMsg::SharePart));
    rows
}

fn every_row(call: &CallVm) -> Vec<(String, CallBarMsg, bool)> {
    let row = |words: &str, message, chosen| (words.to_owned(), message, chosen);
    let Some(cut) = cut_of(call) else {
        return vec![
            row(tr!("A screen or window"), CallBarMsg::ToggleShare, false),
            row(tr!("Only a part of one…"), CallBarMsg::SharePart, false),
        ];
    };
    match cut.sends {
        ShareSends::Whole | ShareSends::Nothing => vec![
            row(tr!("\u{2713} All of it"), CallBarMsg::ShareAll, true),
            row(tr!("Only a part of it…"), CallBarMsg::SharePart, false),
        ],
        ShareSends::Part(_) => vec![
            row(tr!("All of it"), CallBarMsg::ShareAll, false),
            row(tr!("\u{2713} Only a part of it…"), CallBarMsg::SharePart, true),
        ],
    }
}

/// The card, as far as it is this GUI's own: the part drawn since it opened.
#[derive(Debug, Default)]
pub struct SharePartArea {
    marked: Option<SharePart>,
}

impl SharePartArea {
    pub(crate) const fn mark(&mut self, part: Option<SharePart>) {
        self.marked = part;
    }

    /// The card, while a part of `call`'s share is being marked.
    #[must_use]
    pub fn card<'a>(&self, call: &CallVm, frames: &VideoFrames) -> Option<Element<'a, Message>> {
        let cut = cut_of(call).filter(|cut| cut.choosing)?;
        let marked = self.marked.or(match cut.sends {
            ShareSends::Part(part) => Some(part),
            ShareSends::Nothing | ShareSends::Whole => None,
        });
        let line = if cut.sends == ShareSends::Nothing {
            tr!("Drag over the part to share. Nobody sees or hears any of it until you press Share \
             this part.")
        } else {
            tr!("Drag over the part to share. What the others see stays as it is until you press \
             Share this part.")
        };
        let small = |words: &'static str, message| {
            focusable_button(text(words).size(look::size::BODY), send(message))
        };
        let presets = row![
            small(tr!("Left half"), SharePartMsg::Mark(SharePart::LEFT_HALF)),
            small(tr!("Right half"), SharePartMsg::Mark(SharePart::RIGHT_HALF)),
        ]
        .spacing(8);
        let mut answers = row![].spacing(8);
        // Without a part there is nothing for the button to share.
        if let Some(part) = marked {
            answers = answers.push(
                small(tr!("Share this part"), SharePartMsg::Send(Some(part)))
                    .style(look::primary)
                    .boxed(),
            );
        }
        answers = answers
            .push(small(tr!("Share all of it"), SharePartMsg::Send(None)).boxed())
            .push(small(tr!("Cancel"), SharePartMsg::Cancel).boxed());
        let picture = call
            .own_screen
            .as_ref()
            .and_then(|target| frames.picture(target));
        Some(
            column![
                text(tr!("Share a part of your screen"))
                    .size(look::size::TITLE)
                    .style(look::main_text),
                text(line).size(look::size::BODY).style(look::quiet_text),
                picture.map_or_else(waiting, |picture| drawing(picture, frames, marked)),
                presets,
                answers,
            ]
            .spacing(12)
            .width(PICTURE.width)
            .boxed(),
        )
    }
}

fn waiting<'a>() -> Element<'a, Message> {
    container(
        text(tr!("Waiting for the first picture of it…"))
            .size(look::size::BODY)
            .style(look::quiet_text),
    )
    .center_x(Fill)
    .center_y(PICTURE.height)
    .style(look::island)
    .boxed()
}

/// The largest size within [`PICTURE`] with the aspect ratio of `picture`.
fn fitted(picture: &Picture) -> Size {
    let [across, down] = crate::tile::fit(picture.width, picture.height, PICTURE);
    Size::new(PICTURE.width * across, PICTURE.height * down)
}

/// The whole source, with what stays private in the shade.
fn drawing<'a>(
    picture: &Arc<Picture>,
    frames: &VideoFrames,
    marked: Option<SharePart>,
) -> Element<'a, Message> {
    let size = fitted(picture);
    // A tile of its own: the stage behind the card draws the same picture at another size.
    let tile = FrameTarget {
        track: VideoTrack::Screen,
        ..preview()
    };
    let video = VideoTile::new(tile, Arc::clone(picture), frames.gpu().clone());
    let video = shader(video).width(size.width).height(size.height);
    container(stack![video, PartPicker { marked, size }])
        .center_x(Fill)
        .boxed()
}

/// Lies over the picture, and marks the part a drag covers.
struct PartPicker {
    marked: Option<SharePart>,
    size: Size,
}

/// The corners of the drag under way.
#[derive(Debug, Default)]
struct Drag(Option<(At, At)>);

/// Where `pointer` is on a picture filling `bounds`, 0 to 1 across it, and beyond that when
/// the pointer has left it.
fn on_picture(pointer: Point, bounds: Rectangle) -> At {
    let across = |at: f32, from: f32, side: f32| (at - from) / side.max(1.0);
    At::new(
        across(pointer.x, bounds.x, bounds.width),
        across(pointer.y, bounds.y, bounds.height),
    )
}

/// The rectangle `part` covers of a picture filling `bounds`.
fn covered(part: SharePart, bounds: Rectangle) -> Rectangle {
    let (start, end) = (part.start(), part.end());
    Rectangle {
        x: bounds.width.mul_add(start.x, bounds.x),
        y: bounds.height.mul_add(start.y, bounds.y),
        width: bounds.width * (end.x - start.x),
        height: bounds.height * (end.y - start.y),
    }
}

/// The four rectangles of `bounds` around `part`.
fn around(part: Rectangle, bounds: Rectangle) -> [Rectangle; 4] {
    let (right, bottom) = (part.x + part.width, part.y + part.height);
    let piece = |x, y, to_x, to_y| Rectangle {
        x,
        y,
        width: to_x - x,
        height: to_y - y,
    };
    let (end_x, end_y) = (bounds.x + bounds.width, bounds.y + bounds.height);
    [
        piece(bounds.x, bounds.y, end_x, part.y),
        piece(bounds.x, bottom, end_x, end_y),
        piece(bounds.x, part.y, part.x, bottom),
        piece(right, part.y, end_x, bottom),
    ]
}

impl iced::advanced::widget::Meta for PartPicker {}

impl Widget<Message, Theme, Renderer> for PartPicker {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Drag>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Drag::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.size.width.into(), self.size.height.into())
    }

    fn layout(&mut self, tree: &mut Tree, _: &Renderer, limits: &Limits) {
        tree.size = limits.resolve(self.size.width, self.size.height, self.size);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _: &Renderer,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Drag(drag) = tree.state.downcast_mut::<Drag>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                if let Some(pointer) = cursor.position_over(bounds) {
                    let at = on_picture(pointer, bounds);
                    *drag = Some((at, at));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. }) => {
                // The drag goes on outside the picture, and ends at its edge.
                if let (Some((_, to)), Some(pointer)) = (drag.as_mut(), cursor.position()) {
                    *to = on_picture(pointer, bounds);
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. }) => {
                if let Some((from, to)) = drag.take() {
                    // A click, or a drag too small to be meant, leaves the last part marked.
                    if let Some(part) = SharePart::between(from, to) {
                        shell.publish(send(SharePartMsg::Mark(part)));
                    }
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &Style,
        layout: Layout,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let Drag(drag) = tree.state.downcast_ref::<Drag>();
        let part = drag
            .and_then(|(from, to)| SharePart::between(from, to))
            .or(self.marked);
        let Some(part) = part else {
            return;
        };
        let bounds = layout.bounds();
        let part = covered(part, bounds);
        for shade in around(part, bounds) {
            if shade.width > 0.0 && shade.height > 0.0 {
                renderer.fill_quad(
                    Quad {
                        bounds: shade,
                        ..Quad::default()
                    },
                    SHADE,
                );
            }
        }
        renderer.fill_quad(
            Quad {
                bounds: part,
                border: iced::Border {
                    color: look::accent(theme),
                    width: EDGE,
                    ..iced::Border::default()
                },
                ..Quad::default()
            },
            iced::Color::TRANSPARENT,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        let Drag(drag) = tree.state.downcast_ref::<Drag>();
        if drag.is_some() || cursor.is_over(layout.bounds()) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "halves and quarters are exact")]
mod tests {
    use super::*;

    const BOUNDS: Rectangle = Rectangle {
        x: 100.0,
        y: 50.0,
        width: 400.0,
        height: 200.0,
    };

    #[test]
    fn a_drag_past_the_pictures_edge_ends_there() {
        let from = on_picture(Point::new(300.0, 150.0), BOUNDS);
        let to = on_picture(Point::new(900.0, 900.0), BOUNDS);
        let part = SharePart::between(from, to).map(|part| covered(part, BOUNDS));
        let quarter = Rectangle {
            x: 300.0,
            y: 150.0,
            width: 200.0,
            height: 100.0,
        };
        assert_eq!(part, Some(quarter));
    }

    #[test]
    fn everything_but_the_part_is_in_the_shade() {
        let part = covered(SharePart::LEFT_HALF, BOUNDS);
        let shaded: f32 = around(part, BOUNDS)
            .iter()
            .map(|r| r.width * r.height)
            .sum();
        assert_eq!(shaded, 400.0 * 200.0 / 2.0);
    }
}
