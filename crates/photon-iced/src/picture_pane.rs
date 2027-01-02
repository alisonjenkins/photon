//! The viewer's picture, in a pane that scrolls once the picture is larger than it.
//!
//! The wheel moves the picture up and down and Shift+wheel sideways. Ctrl+wheel zooms, and what
//! is under the pointer stays under it. Any other zoom keeps what is in the middle of the pane.
//!
//! A finger drags the picture. Two fingers zoom it as they part and carry what is between them,
//! and two quick taps zoom in to where they land, or back out.

use iced::Widget as _;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, Scrollable};
use iced::advanced::widget::operation::{Animation, Operation};
use iced::advanced::widget::{Id, Meta, Tree, tree};
use iced::advanced::{Shell, Widget, overlay};
use iced::keyboard::Modifiers;
use iced::mouse::ScrollDelta;
use iced::time::{Duration, Instant};
use iced::touch::{self, Finger};
use iced::widget::{container, responsive, scrollable};
use iced::{
    Element, Event, Fill, Length, Point, Rectangle, Renderer, Size, Theme, Vector, keyboard, mouse,
    window,
};

use crate::image_viewer::{ZOOM_STEP, zoomed_size};
use crate::long_press::{HOLD, STRAY};

/// Pixels of a smooth-scrolling wheel that count as one notch.
const PIXELS_PER_NOTCH: f32 = 40.0;

/// How far in two quick taps zoom a fitted picture.
const TAPPED_SCALE: f32 = 2.5;

/// A scale this close to the fitted one counts as fitted, as zooming back may not land on it.
const NEARLY_FITTED: f32 = 1.01;

/// Two taps are one gesture when the second lands this soon after the first, as on phones.
const BETWEEN_TAPS: Duration = Duration::from_millis(300);

/// Two taps are one gesture when they land this close together, in pixels.
const TAPS_APART: f32 = 40.0;

/// Fingers closer together than this, in pixels, zoom nothing: every tremble would be a leap.
const CLOSEST: f32 = 10.0;

/// How a picture is zoomed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    /// How many times its fitted size the picture is drawn at.
    pub scale: f32,
    /// The point of the pane that keeps what it shows, from its top left corner. The middle
    /// when `None`.
    pub about: Option<Point>,
}

/// The picture `draw` makes, `natural` pixels large, zoomed by `zoom` over the size it fits the
/// pane at.
///
/// `wheel` is sent for Ctrl+wheel, with the notches turned and the pointer in the pane,
/// and for fingers that zoom, with the notches that are worth as much.
pub fn picture_pane<'a, Message: 'a>(
    natural: (u32, u32),
    zoom: Zoom,
    draw: impl Fn(Size) -> Element<'a, Message> + 'a,
    wheel: impl Fn(f32, Point) -> Message + Copy + 'a,
) -> Element<'a, Message> {
    responsive(move |pane| {
        let picture = zoomed_size(natural, pane, zoom.scale);
        let content = scrollable(container(draw(picture)).center_x(Fill))
            .direction(scrollable::Direction::Both {
                vertical: scrollable::Scrollbar::default(),
                horizontal: scrollable::Scrollbar::default(),
            })
            .width(Fill)
            .height(Fill)
            .boxed();
        PicturePane {
            content,
            placed: Placed { picture, pane },
            zoom,
            wheel: Box::new(wheel),
        }
        ._boxed()
    })
    .boxed()
}

/// How large the picture is drawn, and the pane it is in.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Placed {
    picture: Size,
    pane: Size,
}

impl Placed {
    /// The empty space left of the picture: it is centred while narrower than the pane.
    fn left(self) -> f32 {
        ((self.pane.width - self.picture.width) / 2.0).max(0.0)
    }

    /// How far to scroll once the picture is placed as `after`, so that what is at `about` now,
    /// scrolled by `scrolled`, is at `to`.
    fn scroll_after(
        self,
        after: Self,
        scrolled: Vector,
        about: Point,
        to: Point,
    ) -> AbsoluteOffset {
        let kept = |at: f32, before: f32, after: f32| {
            if before <= 0.0 {
                return 0.0;
            }
            (at / before).clamp(0.0, 1.0) * after
        };
        let x = kept(
            scrolled.x + about.x - self.left(),
            self.picture.width,
            after.picture.width,
        );
        let y = kept(
            scrolled.y + about.y,
            self.picture.height,
            after.picture.height,
        );
        let most = |picture: f32, pane: f32| (picture - pane).max(0.0);
        AbsoluteOffset {
            x: (x + after.left() - to.x).clamp(0.0, most(after.picture.width, after.pane.width)),
            y: (y - to.y).clamp(0.0, most(after.picture.height, after.pane.height)),
        }
    }
}

/// Notches in a wheel move, whichever unit it came in.
fn notches(delta: ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines { y, .. } => y,
        ScrollDelta::Pixels { y, .. } => y / PIXELS_PER_NOTCH,
    }
}

/// `event`, turned sideways if it scrolls by pixels up or down with Shift held. The scrollable
/// does so itself only for a wheel that counts lines.
fn sideways(event: &Event, keys: Modifiers) -> Option<Event> {
    match event {
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: ScrollDelta::Pixels { x, y },
        }) if keys.shift() && y.abs() > x.abs() => {
            let delta = ScrollDelta::Pixels { x: *y, y: 0.0 };
            Some(Event::Mouse(mouse::Event::WheelScrolled { delta }))
        }
        _ => None,
    }
}

/// The notches of a wheel that zoom `times` as far in.
fn notches_for(times: f32) -> f32 {
    times.log(ZOOM_STEP)
}

/// Two fingers on the picture.
#[derive(Debug, Clone, Copy)]
struct Pinch {
    /// How far apart they are.
    apart: f32,
    /// What was between them in the last frame, in the pane.
    shown: Point,
    /// What is between them now, in the pane.
    middle: Point,
}

impl Pinch {
    fn of(one: Point, other: Point) -> Self {
        let middle = Point::new(f32::midpoint(one.x, other.x), f32::midpoint(one.y, other.y));
        Self {
            apart: one.distance(other),
            shown: middle,
            middle,
        }
    }

    /// The fingers moved to `one` and `other`. The notches that zooms by.
    fn moved(&mut self, one: Point, other: Point) -> Option<f32> {
        let now = Self::of(one, other);
        let before = std::mem::replace(&mut self.apart, now.apart);
        self.middle = now.middle;
        (before >= CLOSEST && now.apart >= CLOSEST)
            .then(|| notches_for(now.apart / before))
            .filter(|notches| *notches != 0.0)
    }
}

/// The fingers on the picture, by where they are in the pane.
#[derive(Debug, Default)]
struct Fingers {
    down: Vec<(Finger, Point)>,
    /// What the first two do, while there are two.
    pinch: Option<Pinch>,
    /// Where two fingers that are gone took the picture from and to, until a frame shows it.
    left: Option<(Point, Point)>,
    /// Where and when a finger came down that may yet be a tap.
    tap: Option<(Point, Instant)>,
    /// The last tap.
    tapped: Option<(Point, Instant)>,
}

/// What fingers ask for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Asks {
    /// What the scrollable makes of it.
    Scroll,
    /// To leave the scrollable out of it.
    Nothing,
    /// To stop the drag of this finger, as another one joined it.
    StopDrag(Finger, Point),
    /// To go on with one finger at this point of the pane, as the other one left.
    Drag(Finger, Point),
    /// To zoom by these notches about this point of the pane.
    Zoom(f32, Point),
    /// To zoom in to this point of the pane, or back out.
    Toggle(Point),
}

impl Fingers {
    /// Where two fingers took the picture from and to since the last frame.
    fn carried(&mut self) -> Option<(Point, Point)> {
        let now = self.pinch.as_mut().map(|pinch| {
            (
                std::mem::replace(&mut pinch.shown, pinch.middle),
                pinch.middle,
            )
        });
        match (self.left.take(), now) {
            (Some((from, to)), Some((next, end))) => Some((
                from,
                Point::new(to.x + end.x - next.x, to.y + end.y - next.y),
            )),
            (left, now) => left.or(now),
        }
    }

    fn pinch_anew(&mut self) {
        self.left = self.carried();
        self.pinch = match self.down.as_slice() {
            [(_, one), (_, other), ..] => Some(Pinch::of(*one, *other)),
            _ => None,
        };
    }

    /// Takes `event`, whose positions are in the pane, which is `pane` large.
    fn take(&mut self, event: touch::Event, pane: Size, now: Instant) -> Asks {
        match event {
            touch::Event::FingerPressed { id, position } => {
                if !Rectangle::with_size(pane).contains(position) {
                    return Asks::Scroll;
                }
                self.down.retain(|(finger, _)| *finger != id);
                let first = self.down.first().copied();
                self.down.push((id, position));
                let pinched = self.pinch.is_some();
                self.pinch_anew();
                let Some((finger, at)) = first else {
                    self.tap = Some((position, now));
                    return Asks::Scroll;
                };
                self.tap = None;
                self.tapped = None;
                if pinched {
                    Asks::Nothing
                } else {
                    Asks::StopDrag(finger, at)
                }
            }
            touch::Event::FingerMoved { id, position } => {
                if let Some((_, at)) = self.down.iter_mut().find(|(finger, _)| *finger == id) {
                    *at = position;
                }
                if self
                    .tap
                    .is_some_and(|(at, _)| at.distance(position) > STRAY)
                {
                    self.tap = None;
                }
                let (Some(pinch), [(_, one), (_, other), ..]) =
                    (&mut self.pinch, self.down.as_slice())
                else {
                    return Asks::Scroll;
                };
                pinch
                    .moved(*one, *other)
                    .map_or(Asks::Nothing, |notches| Asks::Zoom(notches, pinch.middle))
            }
            touch::Event::FingerLifted { id, .. } => {
                let asks = self.gone(id);
                let Some((at, since)) = self.tap.take() else {
                    return asks;
                };
                if now.saturating_duration_since(since) >= HOLD {
                    return asks;
                }
                match self.tapped.replace((at, now)) {
                    Some((before, then))
                        if since.saturating_duration_since(then) <= BETWEEN_TAPS
                            && before.distance(at) <= TAPS_APART =>
                    {
                        self.tapped = None;
                        Asks::Toggle(at)
                    }
                    _ => asks,
                }
            }
            touch::Event::FingerLost { id, .. } => {
                self.tap = None;
                self.gone(id)
            }
        }
    }

    fn gone(&mut self, id: Finger) -> Asks {
        let pinched = self.pinch.is_some();
        self.down.retain(|(finger, _)| *finger != id);
        self.pinch_anew();
        match self.down.first() {
            _ if !pinched => Asks::Scroll,
            Some((finger, at)) if self.pinch.is_none() => Asks::Drag(*finger, *at),
            _ => Asks::Nothing,
        }
    }
}

/// `event` with its position counted from `corner`.
fn within(event: touch::Event, corner: Point) -> touch::Event {
    let inside = |at: Point| Point::new(at.x - corner.x, at.y - corner.y);
    match event {
        touch::Event::FingerPressed { id, position } => touch::Event::FingerPressed {
            id,
            position: inside(position),
        },
        touch::Event::FingerMoved { id, position } => touch::Event::FingerMoved {
            id,
            position: inside(position),
        },
        touch::Event::FingerLifted { id, position } => touch::Event::FingerLifted {
            id,
            position: inside(position),
        },
        touch::Event::FingerLost { id, position } => touch::Event::FingerLost {
            id,
            position: inside(position),
        },
    }
}

/// Moves the pane's scrollable from where `before` had it to where `after` wants it: what was at
/// `about` goes to `to`.
struct Keep {
    before: Placed,
    after: Placed,
    about: Point,
    to: Point,
}

impl Operation for Keep {
    // The scrollable is the first thing found, and nothing in it is looked at.
    fn traverse(&mut self, _operate: &mut dyn FnMut(&mut dyn Operation)) {}

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content: Size,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        let offset = self
            .before
            .scroll_after(self.after, translation, self.about, self.to);
        state.scroll_to(offset.into(), Animation::Instant, bounds, content);
    }
}

struct PicturePane<'a, Message> {
    content: Element<'a, Message>,
    placed: Placed,
    zoom: Zoom,
    wheel: Box<dyn Fn(f32, Point) -> Message + 'a>,
}

/// What the pane keeps from one event to the next.
struct State {
    /// The modifier keys held: a wheel event does not carry them.
    keys: Modifiers,
    /// How the picture was placed in the last frame.
    placed: Placed,
    fingers: Fingers,
}

impl<Message> PicturePane<'_, Message> {
    /// Passes `event` on to the scrollable, with the finger at `at`.
    #[allow(clippy::too_many_arguments)]
    fn tell(
        &mut self,
        child: &mut Tree,
        event: touch::Event,
        at: Point,
        layout: Layout,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.update(
            child,
            &Event::Touch(event),
            layout,
            mouse::Cursor::Available(at),
            renderer,
            shell,
            viewport,
        );
    }

    /// Scrolls so that the picture, if it is drawn larger or two fingers carry it, keeps its
    /// place under them.
    fn keep(
        &mut self,
        state: &mut State,
        child: &mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
    ) {
        let pane = self.placed.pane;
        let middle = Point::new(pane.width / 2.0, pane.height / 2.0);
        let still = self.zoom.about.unwrap_or(middle);
        let (about, to) = state.fingers.carried().unwrap_or((still, still));
        if state.placed == self.placed && about == to {
            return;
        }
        let mut keep = Keep {
            before: std::mem::replace(&mut state.placed, self.placed),
            after: self.placed,
            about,
            to,
        };
        self.content
            .operate(child, layout, viewport, renderer, &mut keep);
    }

    /// The notches that zoom in, or all the way back out.
    fn toggled(&self) -> f32 {
        let scale = if self.zoom.scale > NEARLY_FITTED {
            1.0
        } else {
            TAPPED_SCALE
        };
        notches_for(scale / self.zoom.scale)
    }
}

impl<Message> Meta for PicturePane<'_, Message> {}

impl<Message> Widget<Message, Theme, Renderer> for PicturePane<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            keys: Modifiers::empty(),
            placed: self.placed,
            fingers: Fingers::default(),
        })
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        if let Some(child) = tree.children.first_mut() {
            self.content.layout(child, renderer, limits);
            tree.size = child.size;
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(child) = tree.children.first_mut() {
            self.content
                .operate(child, layout, viewport, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let Some(child) = tree.children.first_mut() else {
            return;
        };
        let state: &mut State = tree.state.downcast_mut();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(keys)) => state.keys = *keys,
            Event::Mouse(mouse::Event::WheelScrolled { delta })
                if state.keys.control() || state.keys.command() =>
            {
                if let Some(at) = cursor.position_in(layout.bounds()) {
                    shell.publish((self.wheel)(notches(*delta), at));
                    shell.capture_event();
                }
                return;
            }
            // Before the frame is drawn, so the picture never shows out of place.
            Event::Window(window::Event::RedrawRequested(_)) => {
                self.keep(state, child, layout, renderer, viewport);
            }
            Event::Touch(touched) => {
                let bounds = layout.bounds();
                let corner = bounds.position();
                let asks =
                    state
                        .fingers
                        .take(within(*touched, corner), bounds.size(), Instant::now());
                let on_window = |at: Point| Point::new(at.x + corner.x, at.y + corner.y);
                match asks {
                    Asks::Scroll => {}
                    Asks::Nothing => {
                        shell.request_redraw();
                        shell.capture_event();
                        return;
                    }
                    Asks::StopDrag(id, at) => {
                        let position = on_window(at);
                        let lost = touch::Event::FingerLost { id, position };
                        self.tell(child, lost, position, layout, renderer, shell, viewport);
                        shell.capture_event();
                        return;
                    }
                    Asks::Drag(id, at) => {
                        let position = on_window(at);
                        let pressed = touch::Event::FingerPressed { id, position };
                        self.tell(child, pressed, position, layout, renderer, shell, viewport);
                        shell.capture_event();
                        return;
                    }
                    Asks::Zoom(notches, at) => {
                        shell.publish((self.wheel)(notches, at));
                        shell.request_redraw();
                        shell.capture_event();
                        return;
                    }
                    // The scrollable hears of it too, as its drag is over.
                    Asks::Toggle(at) => shell.publish((self.wheel)(self.toggled(), at)),
                }
            }
            _ => {}
        }
        let turned = sideways(event, state.keys);
        self.content.update(
            child,
            turned.as_ref().unwrap_or(event),
            layout,
            cursor,
            renderer,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let Some(child) = tree.children.first() {
            self.content
                .draw(child, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        tree.children
            .first()
            .map_or(mouse::Interaction::None, |child| {
                self.content
                    .mouse_interaction(child, layout, cursor, viewport, renderer)
            })
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        tree.children.first_mut().map_or_else(Vec::new, |child| {
            self.content
                .overlay(child, layout, renderer, viewport, translation, window)
        })
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::space;
    use iced_test::Simulator;

    use super::*;

    /// The window, all of it the pane.
    const PANE: Size = Size::new(400.0, 300.0);
    /// Fits the pane exactly.
    const NATURAL: (u32, u32) = (800, 600);

    type Turned = (f32, Point);

    fn pane<'a>(natural: (u32, u32), scale: f32, about: Option<Point>) -> Element<'a, Turned> {
        let draw = |size: Size| space().width(size.width).height(size.height).boxed();
        picture_pane(natural, Zoom { scale, about }, draw, |notches, at| {
            (notches, at)
        })
    }

    fn window<'a>(natural: (u32, u32), scale: f32) -> Simulator<'a, Turned> {
        let view = pane(natural, scale, None);
        let mut ui = Simulator::with_size(iced::Settings::default(), PANE, view);
        ui.draw(&Theme::Dark);
        ui
    }

    fn zoomed(
        ui: Simulator<'_, Turned>,
        natural: (u32, u32),
        scale: f32,
        about: Option<Point>,
    ) -> Simulator<'_, Turned> {
        let mut ui = ui.rebuild(pane(natural, scale, about));
        ui.draw(&Theme::Dark);
        ui
    }

    /// How far the pane is scrolled.
    fn scrolled(ui: &mut Simulator<'_, Turned>) -> Vector {
        struct Look(Option<Vector>);
        impl Operation for Look {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn scrollable(
                &mut self,
                _id: Option<&Id>,
                _bounds: Rectangle,
                _content: Size,
                translation: Vector,
                _state: &mut dyn Scrollable,
            ) {
                self.0 = Some(translation);
            }
        }
        let mut look = Look(None);
        ui.draw(&Theme::Dark);
        ui.operate(&mut look);
        look.0.unwrap_or(Vector::new(f32::NAN, f32::NAN))
    }

    fn near(is: Vector, x: f32, y: f32) {
        assert!(
            (is.x - x).abs() < 0.5 && (is.y - y).abs() < 0.5,
            "scrolled by {is:?}, not by {x}, {y}"
        );
    }

    /// Turn the wheel over the pane at `at` with `keys` held, and let it come to rest.
    fn wheel(ui: &mut Simulator<'_, Turned>, keys: Modifiers, at: Point, delta: ScrollDelta) {
        ui.point_at(at);
        ui.simulate([
            Event::Keyboard(keyboard::Event::ModifiersChanged(keys)),
            Event::Mouse(mouse::Event::WheelScrolled { delta }),
        ]);
        let now = iced::time::Instant::now();
        let later = now
            .checked_add(std::time::Duration::from_secs(5))
            .unwrap_or(now);
        ui.simulate([Event::Window(window::Event::RedrawRequested(later))]);
    }

    const MIDDLE: Point = Point::new(200.0, 150.0);
    const DOWN: ScrollDelta = ScrollDelta::Lines { x: 0.0, y: -1.0 };
    const DOWN_BY_PIXELS: ScrollDelta = ScrollDelta::Pixels { x: 1.0, y: -80.0 };

    #[test]
    fn ctrl_and_the_wheel_tell_the_notches_and_the_pointer_and_scroll_nothing() {
        let mut ui = window(NATURAL, 2.0);
        let at = Point::new(100.0, 30.0);
        wheel(&mut ui, Modifiers::CTRL, at, DOWN);
        wheel(&mut ui, Modifiers::CTRL, at, DOWN_BY_PIXELS);
        near(scrolled(&mut ui), 0.0, 0.0);
        let turned: Vec<Turned> = ui.into_messages().collect();
        assert_eq!(turned, [(-1.0, at), (-2.0, at)]);
    }

    #[test]
    fn shift_and_the_wheel_scroll_sideways() {
        for delta in [DOWN, DOWN_BY_PIXELS] {
            let mut ui = window(NATURAL, 2.0);
            wheel(&mut ui, Modifiers::SHIFT, MIDDLE, delta);
            let is = scrolled(&mut ui);
            assert!(is.x > 10.0, "{delta:?} did not scroll sideways: {is:?}");
            assert!(is.y.abs() < 0.5, "{delta:?} scrolled down: {is:?}");
            assert_eq!(ui.into_messages().count(), 0);
        }
    }

    #[test]
    fn the_wheel_alone_scrolls_down() {
        for delta in [DOWN, ScrollDelta::Pixels { x: 0.0, y: -80.0 }] {
            let mut ui = window(NATURAL, 2.0);
            wheel(&mut ui, Modifiers::empty(), MIDDLE, delta);
            let is = scrolled(&mut ui);
            assert!(is.y > 10.0 && is.x.abs() < 0.5, "{delta:?}: {is:?}");
        }
    }

    #[test]
    fn a_zoom_keeps_what_is_under_the_pointer() {
        let ui = window(NATURAL, 1.0);
        let at = Point::new(300.0, 100.0);
        // The point 300, 100 of the fitted picture is at 600, 200 of one twice as large.
        let mut ui = zoomed(ui, NATURAL, 2.0, Some(at));
        near(scrolled(&mut ui), 300.0, 100.0);
        let mut ui = zoomed(ui, NATURAL, 4.0, Some(at));
        near(scrolled(&mut ui), 900.0, 300.0);
        let mut ui = zoomed(ui, NATURAL, 1.0, Some(at));
        near(scrolled(&mut ui), 0.0, 0.0);
    }

    #[test]
    fn any_other_zoom_keeps_the_middle() {
        let ui = window(NATURAL, 1.0);
        let mut ui = zoomed(ui, NATURAL, 2.0, None);
        near(scrolled(&mut ui), 200.0, 150.0);
        // Nothing moves while the zoom stays.
        let mut ui = zoomed(ui, NATURAL, 2.0, Some(Point::ORIGIN));
        near(scrolled(&mut ui), 200.0, 150.0);
    }

    #[test]
    fn a_narrow_picture_keeps_its_place_as_it_outgrows_the_pane() {
        // Fitted it is 100 wide, 150 from the left edge.
        let narrow = (200, 600);
        let ui = window(narrow, 1.0);
        let at = Point::new(175.0, 150.0);
        // A quarter across: 200 of 800.
        let mut ui = zoomed(ui, narrow, 8.0, Some(at));
        near(scrolled(&mut ui), 25.0, 1050.0);
    }

    const ONE: Finger = Finger(1);
    const TWO: Finger = Finger(2);

    fn down(ui: &mut Simulator<'_, Turned>, id: Finger, x: f32, y: f32) {
        let position = Point::new(x, y);
        ui.point_at(position);
        ui.simulate([Event::Touch(touch::Event::FingerPressed { id, position })]);
    }

    fn moved(ui: &mut Simulator<'_, Turned>, id: Finger, x: f32, y: f32) {
        let position = Point::new(x, y);
        ui.point_at(position);
        ui.simulate([Event::Touch(touch::Event::FingerMoved { id, position })]);
    }

    fn up(ui: &mut Simulator<'_, Turned>, id: Finger, x: f32, y: f32) {
        let position = Point::new(x, y);
        ui.point_at(position);
        ui.simulate([Event::Touch(touch::Event::FingerLifted { id, position })]);
    }

    fn tap(ui: &mut Simulator<'_, Turned>, x: f32, y: f32) {
        down(ui, ONE, x, y);
        up(ui, ONE, x, y);
    }

    /// How many times as far in the zooms asked for go, and the point the last one is about.
    fn asked(ui: Simulator<'_, Turned>) -> Option<(f32, Point)> {
        let turned: Vec<Turned> = ui.into_messages().collect();
        let notches: f32 = turned.iter().map(|(notches, _)| notches).sum();
        turned.last().map(|(_, at)| (ZOOM_STEP.powf(notches), *at))
    }

    #[test]
    fn a_finger_drags_the_picture_both_ways() {
        let mut ui = window(NATURAL, 2.0);
        down(&mut ui, ONE, 300.0, 200.0);
        moved(&mut ui, ONE, 220.0, 150.0);
        near(scrolled(&mut ui), 80.0, 50.0);
        assert_eq!(asked(ui), None);
    }

    #[test]
    fn fingers_that_part_zoom_about_what_is_between_them() {
        let mut ui = window(NATURAL, 1.0);
        down(&mut ui, ONE, 150.0, 100.0);
        down(&mut ui, TWO, 250.0, 100.0);
        moved(&mut ui, ONE, 100.0, 100.0);
        moved(&mut ui, TWO, 300.0, 100.0);
        let (times, at) = asked(ui).unwrap_or((0.0, Point::ORIGIN));
        assert!((times - 2.0).abs() < 0.01, "zoomed {times} times");
        assert_eq!(at, Point::new(200.0, 100.0));
    }

    #[test]
    fn two_fingers_carry_the_picture() {
        let ui = window(NATURAL, 1.0);
        let mut ui = zoomed(ui, NATURAL, 2.0, None);
        near(scrolled(&mut ui), 200.0, 150.0);
        down(&mut ui, ONE, 150.0, 100.0);
        down(&mut ui, TWO, 250.0, 100.0);
        moved(&mut ui, ONE, 180.0, 80.0);
        moved(&mut ui, TWO, 280.0, 80.0);
        near(scrolled(&mut ui), 170.0, 170.0);
        // A frame later it is still there.
        near(scrolled(&mut ui), 170.0, 170.0);
    }

    #[test]
    fn two_fingers_carry_the_picture_from_frame_to_frame() {
        let ui = window(NATURAL, 1.0);
        let mut ui = zoomed(ui, NATURAL, 2.0, None);
        down(&mut ui, ONE, 150.0, 100.0);
        down(&mut ui, TWO, 250.0, 100.0);
        for (step, left) in [(10.0, 190.0), (20.0, 180.0), (30.0, 170.0)] {
            moved(&mut ui, ONE, 150.0 + step, 100.0);
            moved(&mut ui, TWO, 250.0 + step, 100.0);
            near(scrolled(&mut ui), left, 150.0);
        }
    }

    #[test]
    fn what_two_fingers_did_since_the_last_frame_counts_as_they_lift() {
        let ui = window(NATURAL, 1.0);
        let mut ui = zoomed(ui, NATURAL, 2.0, None);
        down(&mut ui, ONE, 150.0, 100.0);
        down(&mut ui, TWO, 250.0, 100.0);
        moved(&mut ui, ONE, 180.0, 80.0);
        moved(&mut ui, TWO, 280.0, 80.0);
        up(&mut ui, ONE, 180.0, 80.0);
        up(&mut ui, TWO, 280.0, 80.0);
        near(scrolled(&mut ui), 170.0, 170.0);
        near(scrolled(&mut ui), 170.0, 170.0);
    }

    #[test]
    fn what_is_between_the_fingers_stays_there_as_they_part_and_move() {
        let mut ui = window(NATURAL, 1.0);
        down(&mut ui, ONE, 150.0, 100.0);
        down(&mut ui, TWO, 250.0, 100.0);
        // From 200, 100 to 220, 120, twice as far apart.
        moved(&mut ui, ONE, 120.0, 120.0);
        moved(&mut ui, TWO, 320.0, 120.0);
        let about = Some(Point::new(220.0, 120.0));
        let mut ui = zoomed(ui, NATURAL, 2.0, about);
        near(scrolled(&mut ui), 180.0, 80.0);
    }

    #[test]
    fn the_finger_that_stays_goes_on_dragging() {
        let ui = window(NATURAL, 1.0);
        let mut ui = zoomed(ui, NATURAL, 2.0, None);
        down(&mut ui, ONE, 150.0, 100.0);
        down(&mut ui, TWO, 250.0, 100.0);
        up(&mut ui, ONE, 150.0, 100.0);
        near(scrolled(&mut ui), 200.0, 150.0);
        moved(&mut ui, TWO, 240.0, 80.0);
        near(scrolled(&mut ui), 210.0, 170.0);
    }

    #[test]
    fn two_taps_zoom_in_and_two_more_zoom_out() {
        let mut ui = window(NATURAL, 1.0);
        tap(&mut ui, 300.0, 100.0);
        tap(&mut ui, 305.0, 100.0);
        let (times, at) = asked(ui).unwrap_or((0.0, Point::ORIGIN));
        assert!((times - TAPPED_SCALE).abs() < 0.01, "zoomed {times} times");
        assert_eq!(at, Point::new(305.0, 100.0));

        let mut ui = window(NATURAL, 4.0);
        tap(&mut ui, 300.0, 100.0);
        tap(&mut ui, 300.0, 100.0);
        let (times, _) = asked(ui).unwrap_or((0.0, Point::ORIGIN));
        assert!((times - 0.25).abs() < 0.01, "zoomed {times} times");
    }

    #[test]
    fn taps_apart_and_drags_zoom_nothing() {
        let mut ui = window(NATURAL, 1.0);
        tap(&mut ui, 300.0, 100.0);
        tap(&mut ui, 100.0, 100.0);
        down(&mut ui, ONE, 100.0, 100.0);
        moved(&mut ui, ONE, 100.0, 150.0);
        up(&mut ui, ONE, 100.0, 150.0);
        assert_eq!(asked(ui), None);
    }
}
