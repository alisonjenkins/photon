//! Drawing and pointing on a shared screen: what everybody drew, over the share's picture, and
//! the pointer that draws while the user has that switched on (spec 021 B38).
//!
//! A press and a drag make a line; a click points at a place. The core sends it once the button
//! is let go, and says which marks show ([`photon_api::calls::CallVm::share_marks`]).

use std::sync::Arc;

use iced::Color;
use iced::Element;
use iced::Event;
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
use iced::advanced::text::Renderer as _;
use iced::advanced::widget::Tree;
use iced::advanced::widget::Widget;
use iced::advanced::widget::tree;
use iced::mouse;
use iced::touch;
use iced::widget::text;
use photon_api::frames::FrameTarget;
use photon_api::share::ShareMarkVm;
use photon_api::share_zoom::Point as At;
use photon_api::share_zoom::ShareZoom;
use photon_api::style::avatar_color;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::stage::StageMsg;
use crate::tile::fit;
use crate::tile_chrome::fallback_name;

/// The words on a share's button that switches drawing on.
pub const DRAW: &str = "Draw";
/// The words on it while drawing is on.
pub const STOP_DRAWING: &str = "Stop drawing";

/// How thick a line is.
const THICK: f32 = 5.0;
/// How far apart the dots that make up a line are, at the least.
const APART: f32 = 2.0;
/// The most dots of one line, so that nobody's scribble is slow to draw.
const MOST_DOTS: f32 = 1_000.0;
/// How wide the ring around a place pointed at is.
const RING: f32 = 30.0;
/// Around every line, so that it shows on a picture of its own colour.
const EDGE: Color = Color {
    a: 0.6,
    ..Color::BLACK
};

/// The button that switches drawing on `target` on or off.
#[must_use]
pub fn button<'a>(target: &FrameTarget, drawing: bool) -> Element<'a, StageMsg> {
    focusable_button(
        text(tr(if drawing { tr(STOP_DRAWING) } else { tr(DRAW) })),
        StageMsg::Draw(target.clone()),
    )
    .boxed()
}

/// Lies over the picture of the share at `target`.
pub(crate) struct MarkLayer {
    target: FrameTarget,
    /// The picture's size in pixels.
    picture: (u32, u32),
    zoom: ShareZoom,
    marks: Vec<Mark>,
    drawing: bool,
}

/// One mark, as it is drawn.
struct Mark {
    by: String,
    colour: Color,
    line: Arc<[At]>,
}

/// The line under way, on the picture.
#[derive(Debug, Default)]
struct Stroke(Vec<At>);

impl MarkLayer {
    /// The layer for the share at `target`, or `None` when it has nothing to do.
    pub(crate) fn new(
        target: &FrameTarget,
        picture: (u32, u32),
        zoom: ShareZoom,
        marks: &[ShareMarkVm],
        drawing: bool,
    ) -> Option<Self> {
        let marks: Vec<Mark> = marks
            .iter()
            .filter(|mark| &mark.on == target)
            .map(|mark| Mark {
                by: fallback_name(&mark.by),
                // Lifted towards white, as a sender's name is.
                colour: look::color(avatar_color(mark.by.as_str())).mix(look::TEXT, 0.35),
                line: Arc::clone(&mark.line),
            })
            .collect();
        (drawing || !marks.is_empty()).then(|| Self {
            target: target.clone(),
            picture,
            zoom,
            marks,
            drawing,
        })
    }

    /// Where the picture is drawn in a tile of `bounds`.
    fn shown_in(&self, bounds: Rectangle) -> Rectangle {
        let [across, down] = fit(self.picture.0, self.picture.1, bounds.size());
        let size = Size::new(bounds.width * across, bounds.height * down);
        Rectangle::new(
            Point::new(
                bounds.x + (bounds.width - size.width) / 2.0,
                bounds.y + (bounds.height - size.height) / 2.0,
            ),
            size,
        )
    }

    /// The place on the whole picture under `pointer`, at its edge when the pointer left it.
    fn on_picture(&self, pointer: Point, shown: Rectangle) -> At {
        let view = self.zoom.view();
        let across = |at: f32, from: f32, side: f32, start: f32, seen: f32| {
            let share = ((at - from) / side.max(1.0)).clamp(0.0, 1.0);
            share.mul_add(seen, start)
        };
        let seen = view.size();
        At::new(
            across(pointer.x, shown.x, shown.width, view.min.x, seen.x),
            across(pointer.y, shown.y, shown.height, view.min.y, seen.y),
        )
    }

    /// Where `at` on the picture is drawn; outside `shown` when it is zoomed out of view.
    fn on_screen(&self, at: At, shown: Rectangle) -> Point {
        let view = self.zoom.view();
        let seen = view.size();
        Point::new(
            shown.width.mul_add((at.x - view.min.x) / seen.x, shown.x),
            shown.height.mul_add((at.y - view.min.y) / seen.y, shown.y),
        )
    }

    fn draw_line(&self, renderer: &mut Renderer, line: &[At], colour: Color, shown: Rectangle) {
        let places: Vec<Point> = line.iter().map(|at| self.on_screen(*at, shown)).collect();
        if let [place] = places.as_slice() {
            if shown.contains(*place) {
                ring(renderer, *place, colour);
                dot(renderer, *place, THICK + 3.0, colour);
            }
            return;
        }
        // The dark edge goes under the whole line, or each dot would cut into the one before.
        for (thick, colour) in [(THICK + 2.0, EDGE), (THICK, colour)] {
            for place in dots(&places) {
                if shown.contains(place) {
                    dot(renderer, place, thick, colour);
                }
            }
        }
    }
}

/// The dots that make up a line through `places`, close enough together to look like one.
fn dots(places: &[Point]) -> impl Iterator<Item = Point> {
    let legs = || places.iter().zip(places.iter().skip(1));
    let length: f32 = legs().map(|(from, to)| from.distance(*to)).sum();
    let apart = (length / MOST_DOTS).max(APART);
    legs()
        .flat_map(move |(from, to)| {
            let leg = from.distance(*to);
            let along = std::iter::successors(Some(0.0_f32), move |at| Some(at + apart));
            along
                .take_while(move |at| *at < leg)
                .map(move |at| {
                    let share = at / leg;
                    Point::new(
                        share.mul_add(to.x - from.x, from.x),
                        share.mul_add(to.y - from.y, from.y),
                    )
                })
        })
        .chain(places.last().copied())
}

fn round(middle: Point, across: f32) -> Quad {
    Quad {
        bounds: Rectangle::new(
            Point::new(middle.x - across / 2.0, middle.y - across / 2.0),
            Size::new(across, across),
        ),
        border: iced::border::rounded(across / 2.0),
        ..Quad::default()
    }
}

fn dot(renderer: &mut Renderer, middle: Point, across: f32, colour: Color) {
    renderer.fill_quad(round(middle, across), colour);
}

fn ring(renderer: &mut Renderer, middle: Point, colour: Color) {
    for (across, width, colour) in [(RING + 2.0, 5.0, EDGE), (RING, 3.0, colour)] {
        let mut quad = round(middle, across);
        quad.border.color = colour;
        quad.border.width = width;
        renderer.fill_quad(quad, Color::TRANSPARENT);
    }
}

/// `name` beside `at`, readable on any picture.
fn label(renderer: &mut Renderer, name: &str, at: Point, shown: Rectangle) {
    let words = |content: String| iced::advanced::Text {
        content,
        bounds: Size::new(shown.width, 24.0),
        size: look::size::SMALL.into(),
        line_height: iced::advanced::text::LineHeight::default(),
        font: iced::Font::DEFAULT,
        align_x: iced::advanced::text::Alignment::Left,
        align_y: iced::alignment::Vertical::Bottom,
        shaping: iced::advanced::text::Shaping::Advanced,
        wrapping: iced::advanced::text::Wrapping::None,
        ellipsis: iced::advanced::text::Ellipsis::None,
        hint_factor: None,
    };
    let at = Point::new(at.x + RING / 2.0, at.y - THICK);
    let under = Point::new(at.x + 1.0, at.y + 1.0);
    renderer.fill_text(words(name.to_owned()), under, Color::BLACK, shown);
    renderer.fill_text(words(name.to_owned()), at, look::TEXT, shown);
}

impl iced::advanced::widget::Meta for MarkLayer {}

impl Widget<StageMsg, Theme, Renderer> for MarkLayer {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Stroke>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Stroke::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, _: &Renderer, limits: &Limits) {
        tree.size = limits.resolve(Length::Fill, Length::Fill, Size::ZERO);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _: &Renderer,
        shell: &mut Shell<'_, StageMsg>,
        _: &Rectangle,
    ) {
        let Stroke(stroke) = tree.state.downcast_mut::<Stroke>();
        if !self.drawing {
            stroke.clear();
            return;
        }
        let shown = self.shown_in(layout.bounds());
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                if let Some(pointer) = cursor.position_over(shown) {
                    *stroke = vec![self.on_picture(pointer, shown)];
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. }) => {
                if let (Some(last), Some(pointer)) = (stroke.last(), cursor.position()) {
                    // A hand that shakes on a click still points.
                    if self.on_screen(*last, shown).distance(pointer) >= THICK {
                        let at = self.on_picture(pointer, shown);
                        if at != *last {
                            stroke.push(at);
                            shell.request_redraw();
                        }
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. })
                if !stroke.is_empty() =>
            {
                let line = std::mem::take(stroke);
                shell.publish(StageMsg::Mark(self.target.clone(), line));
                shell.capture_event();
                shell.request_redraw();
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &Style,
        layout: Layout,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let shown = self.shown_in(layout.bounds());
        for mark in &self.marks {
            self.draw_line(renderer, &mark.line, mark.colour, shown);
            if let Some(end) = mark.line.last() {
                let end = self.on_screen(*end, shown);
                if shown.contains(end) {
                    label(renderer, &mark.by, end, shown);
                }
            }
        }
        let Stroke(stroke) = tree.state.downcast_ref::<Stroke>();
        self.draw_line(renderer, stroke, look::TEXT, shown);
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if self.drawing && cursor.is_over(self.shown_in(layout.bounds())) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_dots_close_together_from_end_to_end() {
        let places = [Point::new(0.0, 0.0), Point::new(9.0, 0.0)];
        let dots: Vec<f32> = dots(&places).map(|dot| dot.x).collect();
        assert_eq!(dots.len(), 6, "{dots:?}");
        let gaps = dots.iter().zip(dots.iter().skip(1));
        assert!(gaps.into_iter().all(|(from, to)| to - from <= APART + 0.01));
        assert!(dots.last().is_some_and(|end| (end - 9.0).abs() < 0.01));
    }

    #[test]
    fn a_wild_scribble_is_still_only_so_many_dots() {
        let places: Vec<Point> = (0..128_u8)
            .map(|n| Point::new(if n % 2 == 0 { 0.0 } else { 4_000.0 }, 0.0))
            .collect();
        assert!(dots(&places).count() < 1_200);
    }
}
