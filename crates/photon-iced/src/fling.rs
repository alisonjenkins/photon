//! A list that follows the finger wherever it lands, a button included, and glides on when the
//! finger lets go of it while moving.

use std::collections::VecDeque;

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::shell::Bus;
use iced::advanced::widget::operation::{Operation, Scrollable};
use iced::advanced::widget::{Id, Meta, Tree, tree};
use iced::advanced::{Shell, Widget, overlay};
use iced::mouse::{self, Cursor, ScrollDelta};
use iced::time::{Duration, Instant};
use iced::touch::{self, Finger};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, window};

use crate::long_press::STRAY;

/// The finger's speed is that of its last movements, as far back as this.
const RECENT: Duration = Duration::from_millis(100);

/// A finger that rested this long before it let go leaves the list where it is.
pub const PAUSE: Duration = Duration::from_millis(50);

/// The shortest time a speed is taken over. Movements that arrive at once would seem endlessly
/// fast.
const SHORTEST: Duration = Duration::from_millis(16);

/// How much of its speed a glide loses each second, as a power of e.
const FRICTION: f32 = 2.5;

/// The fastest a glide starts, in pixels a second, as on phones.
const FASTEST: f32 = 8000.0;

/// A glide slower than this, in pixels a second, has ended.
const SLOWEST: f32 = 30.0;

/// How much further sideways than up or down a finger moves that does not mean the list.
const SIDEWAYS: f32 = 1.5;

/// How wide the scroll bar is, at the right edge.
const BAR: f32 = 10.0;

/// `list`, a column that scrolls up and down, which a finger moves and lets glide.
#[must_use]
pub fn fling<'a, Message: 'a>(list: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Fling {
        content: list.into(),
    }
    ._boxed()
}

struct Fling<'a, Message> {
    content: Element<'a, Message>,
}

impl<Message> Fling<'_, Message> {
    /// How far the list has been scrolled.
    fn offset(
        &mut self,
        inner: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> Option<Shown> {
        let mut offset = Offset::default();
        self.content
            .operate(inner, layout, viewport, renderer, &mut offset);
        offset.0
    }
}

/// What the finger on the list is doing.
#[derive(Debug, Default)]
enum Gesture {
    /// There is none, or it does something other than scrolling.
    #[default]
    None,
    /// It is down, and has not moved far enough to tell what it is for.
    Down(Drag),
    /// It moves the list.
    Dragging(Drag),
    /// It is gone, and the list goes on.
    Gliding(Glide),
}

#[derive(Debug)]
struct Drag {
    finger: Finger,
    /// Where the finger went down.
    from: Point,
    /// Where the list has been moved to.
    last: f32,
    recent: VecDeque<(Instant, f32)>,
}

#[derive(Debug, Clone, Copy)]
struct Glide {
    /// Where the finger went down, which is on the list for sure.
    at: Point,
    /// In pixels a second.
    speed: f32,
    /// How far the glide has been drawn.
    drawn: Instant,
    /// What the list is to show next, unless something other than the glide moves it.
    next: Option<Shown>,
}

/// The part of a list that is shown, as of the last frame.
#[derive(Debug, Clone, Copy)]
struct Shown {
    from: f32,
    /// How long the whole list is.
    length: f32,
}

impl Drag {
    fn new(finger: Finger, at: Point, now: Instant) -> Self {
        Self {
            finger,
            from: at,
            last: at.y,
            recent: VecDeque::from([(now, at.y)]),
        }
    }

    fn moved(&mut self, y: f32, now: Instant) {
        self.recent.push_back((now, y));
        while self
            .recent
            .front()
            .is_some_and(|(then, _)| now.saturating_duration_since(*then) > RECENT)
        {
            self.recent.pop_front();
        }
    }

    /// How far to move the list for the finger to be at `y`.
    const fn step(&mut self, y: f32) -> f32 {
        let by = y - self.last;
        self.last = y;
        by
    }

    /// The glide that follows when the finger lets go at the time `now`.
    fn let_go(&self, now: Instant) -> Option<Glide> {
        let (first, from) = self.recent.front()?;
        let (last, to) = self.recent.back()?;
        if now.saturating_duration_since(*last) > PAUSE {
            return None;
        }
        let took = now.saturating_duration_since(*first).max(SHORTEST);
        let speed = ((to - from) / took.as_secs_f32()).clamp(-FASTEST, FASTEST);
        (speed.abs() > SLOWEST).then_some(Glide {
            at: self.from,
            speed,
            drawn: now,
            next: None,
        })
    }
}

impl Glide {
    /// Whether the list is somewhere else than the glide has moved it to: it has reached its
    /// end, or has been sent to another place.
    fn is_over(&self, shown: Shown) -> bool {
        // A list that has grown meanwhile may show its rows elsewhere.
        self.next.is_some_and(|next| {
            (next.length - shown.length).abs() < 1.0 && (next.from - shown.from).abs() > 1.0
        })
    }

    /// How far the list moves until the time `now`, and the glide that is left then.
    fn step(self, now: Instant) -> (f32, Option<Self>) {
        let passed = now.saturating_duration_since(self.drawn).as_secs_f32();
        let speed = self.speed * (-FRICTION * passed).exp();
        let left = Self {
            speed,
            drawn: now.max(self.drawn),
            ..self
        };
        (
            (self.speed - speed) / FRICTION,
            (speed.abs() > SLOWEST).then_some(left),
        )
    }
}

/// What the list is told of an event.
enum Tell {
    /// The event itself.
    Event,
    /// Nothing.
    Nothing,
    /// That the finger is gone from it, as it now moves the list.
    Lost(Finger, Point),
}

impl Gesture {
    /// Takes in `event` at the time `now`. Gives what the list is told of it, and how far to
    /// move it, as seen from which place.
    #[expect(clippy::arithmetic_side_effects, reason = "floats do not overflow")]
    fn take(&mut self, event: &Event, over: bool, now: Instant) -> (Tell, Option<(Point, f32)>) {
        match event {
            Event::Touch(touch::Event::FingerPressed { id, position }) if over => {
                let drag = Drag::new(*id, *position, now);
                match self {
                    Self::None => {
                        *self = Self::Down(drag);
                        (Tell::Event, None)
                    }
                    // It catches the list, and presses nothing.
                    Self::Gliding(_) => {
                        *self = Self::Dragging(drag);
                        (Tell::Nothing, None)
                    }
                    // Two fingers do something else.
                    Self::Down(_) | Self::Dragging(_) => {
                        *self = Self::None;
                        (Tell::Event, None)
                    }
                }
            }
            // What it lands on may put another list in this one's place.
            Event::Touch(touch::Event::FingerPressed { .. })
                if matches!(self, Self::Gliding(_)) =>
            {
                *self = Self::None;
                (Tell::Event, None)
            }
            Event::Touch(touch::Event::FingerMoved { id, position }) => match self {
                Self::Down(drag) if drag.finger == *id => {
                    drag.moved(position.y, now);
                    let way = *position - drag.from;
                    if way.x.abs() > STRAY && way.x.abs() > SIDEWAYS * way.y.abs() {
                        *self = Self::None;
                        return (Tell::Event, None);
                    }
                    if way.y.abs() <= STRAY {
                        return (Tell::Nothing, None);
                    }
                    // The list starts from rest, not with a jump to the finger.
                    drag.last += STRAY.copysign(way.y);
                    let (from, by) = (drag.from, drag.step(position.y));
                    let drag = std::mem::take(self).into_drag();
                    *self = drag.map_or(Self::None, Self::Dragging);
                    (Tell::Lost(*id, *position), Some((from, by)))
                }
                Self::Dragging(drag) if drag.finger == *id => {
                    drag.moved(position.y, now);
                    (Tell::Nothing, Some((drag.from, drag.step(position.y))))
                }
                _ => (Tell::Event, None),
            },
            Event::Touch(touch::Event::FingerLifted { id, .. }) => match self {
                Self::Dragging(drag) if drag.finger == *id => {
                    *self = drag.let_go(now).map_or(Self::None, Self::Gliding);
                    (Tell::Nothing, None)
                }
                Self::Down(drag) if drag.finger == *id => {
                    *self = Self::None;
                    (Tell::Event, None)
                }
                _ => (Tell::Event, None),
            },
            Event::Touch(touch::Event::FingerLost { id, .. }) => {
                if matches!(self, Self::Down(drag) | Self::Dragging(drag) if drag.finger == *id) {
                    *self = Self::None;
                }
                (Tell::Event, None)
            }
            Event::Mouse(mouse::Event::WheelScrolled { .. }) => {
                *self = Self::None;
                (Tell::Event, None)
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                let Self::Gliding(glide) = self else {
                    return (Tell::Event, None);
                };
                let at = glide.at;
                let (by, left) = glide.step(*now);
                *self = left.map_or(Self::None, Self::Gliding);
                (Tell::Event, Some((at, by)))
            }
            _ => (Tell::Event, None),
        }
    }

    fn into_drag(self) -> Option<Drag> {
        match self {
            Self::Down(drag) | Self::Dragging(drag) => Some(drag),
            Self::None | Self::Gliding(_) => None,
        }
    }
}

impl<Message> Meta for Fling<'_, Message> {}

impl<Message> Widget<Message, Theme, Renderer> for Fling<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Gesture>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Gesture::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        if let Some(inner) = tree.children.first_mut() {
            self.content.layout(inner, renderer, limits);
            tree.size = inner.size;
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
        if let Some(inner) = tree.children.first_mut() {
            self.content
                .operate(inner, layout, viewport, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let gesture = tree.state.downcast_mut::<Gesture>();
        let bounds = layout.bounds();
        // The bar has its own way to be dragged.
        let beside_bar = Rectangle {
            width: bounds.width - BAR,
            ..bounds
        };
        let over = cursor.is_over(beside_bar) && !shell.is_event_captured();
        // The last step ends the glide, and must look where the list is as well.
        let gliding = if let Gesture::Gliding(glide) = gesture {
            Some(*glide)
        } else {
            None
        };
        let (tell, scroll) = gesture.take(event, over, Instant::now());
        let Some(inner) = tree.children.first_mut() else {
            return;
        };
        match tell {
            Tell::Event => {
                self.content
                    .update(inner, event, layout, cursor, renderer, shell, viewport);
            }
            Tell::Nothing => shell.capture_event(),
            Tell::Lost(id, position) => {
                let lost = Event::Touch(touch::Event::FingerLost { id, position });
                self.content
                    .update(inner, &lost, layout, cursor, renderer, shell, viewport);
                shell.capture_event();
            }
        }
        let shown = self.offset(inner, layout, viewport, renderer);
        if scroll.is_some()
            && let Some(glide) = gliding
            && shown.is_some_and(|shown| glide.is_over(shown))
        {
            *gesture = Gesture::None;
            return;
        }
        if let Some((at, by)) = scroll {
            let wheel = Event::Mouse(mouse::Event::WheelScrolled {
                delta: ScrollDelta::Pixels { x: 0.0, y: by },
            });
            let at = Cursor::Available(at);
            // The list would ignore the wheel in an event that is captured already.
            let mut bus = Bus::new();
            let mut own = shell.local(&mut bus);
            self.content
                .update(inner, &wheel, layout, at, renderer, &mut own, viewport);
            shell.merge(own, |message| message);
            if let Gesture::Gliding(glide) = gesture {
                glide.next = shown.map(|shown| Shown {
                    from: shown.from - by,
                    ..shown
                });
            }
            shell.request_redraw();
        }
        if matches!(gesture, Gesture::Gliding(_)) {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        if let Some(inner) = tree.children.first() {
            self.content
                .draw(inner, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        tree.children
            .first()
            .map_or_else(mouse::Interaction::default, |inner| {
                self.content
                    .mouse_interaction(inner, layout, cursor, viewport, renderer)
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
        tree.children.first_mut().map_or_else(Vec::new, |inner| {
            self.content
                .overlay(inner, layout, renderer, viewport, translation, window)
        })
    }
}

/// Reads how far a list has been scrolled, and asks nothing else.
#[derive(Default)]
struct Offset(Option<Shown>);

impl Operation for Offset {
    fn traverse(&mut self, _operate: &mut dyn FnMut(&mut dyn Operation)) {}

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        content: Size,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.0 = Some(Shown {
            from: translation.y,
            length: content.height,
        });
    }
}
