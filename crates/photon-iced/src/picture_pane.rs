//! The viewer's picture, in a pane that scrolls once the picture is larger than it.
//!
//! The wheel moves the picture up and down and Shift+wheel sideways. Ctrl+wheel zooms, and what
//! is under the pointer stays under it. Any other zoom keeps what is in the middle of the pane.

use iced::Widget as _;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, Scrollable};
use iced::advanced::widget::operation::{Animation, Operation};
use iced::advanced::widget::{Id, Meta, Tree, tree};
use iced::advanced::{Shell, Widget, overlay};
use iced::keyboard::Modifiers;
use iced::mouse::ScrollDelta;
use iced::widget::{container, responsive, scrollable};
use iced::{
    Element, Event, Fill, Length, Point, Rectangle, Renderer, Size, Theme, Vector, keyboard, mouse,
    window,
};

use crate::image_viewer::zoomed_size;

/// Pixels of a smooth-scrolling wheel that count as one notch.
const PIXELS_PER_NOTCH: f32 = 40.0;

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
/// pane at. `wheel` is sent for Ctrl+wheel, with the notches turned and the pointer in the pane.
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
            about: zoom.about,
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
    /// scrolled by `scrolled`, is there again.
    fn scroll_after(self, after: Self, scrolled: Vector, about: Point) -> AbsoluteOffset {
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
            x: (x + after.left() - about.x)
                .clamp(0.0, most(after.picture.width, after.pane.width)),
            y: (y - about.y).clamp(0.0, most(after.picture.height, after.pane.height)),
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

/// Moves the pane's scrollable from where `before` had it to where `after` wants it.
struct Keep {
    before: Placed,
    after: Placed,
    about: Point,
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
        let offset = self.before.scroll_after(self.after, translation, self.about);
        state.scroll_to(offset.into(), Animation::Instant, bounds, content);
    }
}

struct PicturePane<'a, Message> {
    content: Element<'a, Message>,
    placed: Placed,
    about: Option<Point>,
    wheel: Box<dyn Fn(f32, Point) -> Message + 'a>,
}

/// What the pane keeps from one event to the next.
struct State {
    /// The modifier keys held: a wheel event does not carry them.
    keys: Modifiers,
    /// How the picture was placed in the last frame.
    placed: Placed,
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
            Event::Window(window::Event::RedrawRequested(_)) if state.placed != self.placed => {
                let pane = self.placed.pane;
                let middle = Point::new(pane.width / 2.0, pane.height / 2.0);
                let mut keep = Keep {
                    before: std::mem::replace(&mut state.placed, self.placed),
                    after: self.placed,
                    about: self.about.unwrap_or(middle),
                };
                self.content
                    .operate(child, layout, viewport, renderer, &mut keep);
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
}
