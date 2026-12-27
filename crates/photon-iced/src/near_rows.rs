//! A column that holds widgets only for the rows near the part in view.
//!
//! iced builds and lays out every child of a column each time the window is drawn, so a long
//! timeline or room list costs its whole length on every message, hover and video picture.
//! [`NearRows`] is told what its rows are ([`Row`]) and how to build one. It builds each row
//! once to learn its height, remembers the height until the row or the width changes, and
//! after that builds only the rows in view and [`AHEAD`] of it. Every height is measured, never
//! guessed, so the scrollbar and the place of each row are the same as a column's.
//!
//! A row that holds the keyboard focus or selected text stays built wherever it scrolls to.
//! Tab reaches every row: [`focus_next`] and [`focus_previous`] build them all first.

use std::cell::Cell;
use std::collections::HashMap;
use std::collections::HashSet;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::ops::Range;

use iced::advanced::Renderer as _;
use iced::advanced::Shell;
use iced::advanced::Widget;
use iced::advanced::layout::Layout;
use iced::advanced::layout::Limits;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::Id;
use iced::advanced::widget::Meta;
use iced::advanced::widget::Operation;
use iced::advanced::widget::Tree;
use iced::advanced::widget::operation::Focusable;
use iced::advanced::widget::operation::Outcome;
use iced::advanced::widget::operation::Text;
use iced::advanced::widget::operation::focusable;
use iced::advanced::widget::tree;
use iced::window;
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse};

use crate::arrival::Arrival;
use crate::arrival::Drawn;
use crate::look;
use crate::passing_day;
use crate::passing_day::Days;
use crate::passing_day::Passing;

/// How far past the part in view rows are built, in logical pixels.
const AHEAD: f32 = 200.0;

/// One row of the list, before it is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// Names the row for as long as it is in the list, wherever it moves ([`key`]).
    pub key: u64,
    /// Changes whenever the row may have a new height ([`Versions`], [`Row::with`]).
    pub version: u64,
    /// The space above the row, in pixels; none is left above the first.
    pub gap: u16,
}

impl Row {
    /// The row while it also depends on `more`, such as an open action bar.
    #[must_use]
    pub fn with(self, more: impl Hash) -> Self {
        Self {
            version: key((self.version, more)),
            ..self
        }
    }
}

/// A row's key, from what names it.
#[must_use]
pub fn key(name: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    hasher.finish()
}

/// Gives each row of a list a version that changes only when the row does.
#[derive(Debug, Default)]
pub struct Versions {
    of: HashMap<u64, u64>,
    last: u64,
}

impl Versions {
    /// The versions of `now`, the list that takes the place of `before`, by each row's key.
    /// A row that `same` finds unchanged keeps its version.
    pub fn update<T>(
        &mut self,
        before: &[T],
        now: &[T],
        name: impl Fn(&T) -> u64,
        same: impl Fn(&T, &T) -> bool,
    ) -> Vec<u64> {
        let before: HashMap<u64, &T> = before.iter().map(|row| (name(row), row)).collect();
        let mut of = HashMap::with_capacity(now.len());
        let versions = now
            .iter()
            .map(|row| {
                let key = name(row);
                let kept = before
                    .get(&key)
                    .filter(|old| same(old, row))
                    .and_then(|_| self.of.get(&key));
                let version = kept.copied().unwrap_or_else(|| {
                    self.last = self.last.wrapping_add(1);
                    self.last
                });
                of.insert(key, version);
                version
            })
            .collect();
        self.of = of;
        versions
    }
}

/// What a list tells an [`Operation`] about itself, through [`Operation::custom`], before the
/// operation meets its rows.
#[derive(Debug, Default)]
pub struct Rows {
    /// Set by an operation that must meet every row, not only the built ones.
    pub all: bool,
    /// Where the marked row is ([`NearRows::mark`]), built or not.
    pub marked: Option<Rectangle>,
}

/// Moves the keyboard focus to the next control, in any row of any list.
#[must_use]
pub fn focus_next() -> impl Operation {
    BuildAll(focusable::focus_next)
}

/// Moves the keyboard focus to the previous control, in any row of any list.
#[must_use]
pub fn focus_previous() -> impl Operation {
    BuildAll(focusable::focus_previous)
}

/// Moves the keyboard focus to the control `id`, in any row of any list.
#[must_use]
pub fn focus_on(id: Id) -> impl Operation {
    BuildAll(move || focusable::focus(id.clone()))
}

/// Builds every row of every list, then runs the operation it holds.
struct BuildAll<F>(F);

impl<O: Operation + 'static, F: Fn() -> O + Send> Operation for BuildAll<F> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn std::any::Any) {
        if let Some(rows) = state.downcast_mut::<Rows>() {
            rows.all = true;
        }
    }

    fn finish(&self) -> Outcome<()> {
        Outcome::Chain(Box::new((self.0)()))
    }
}

/// Finds out whether a row holds something that would be lost with its widgets: the keyboard
/// focus, or selected text.
#[derive(Default)]
struct InUse(bool);

impl Operation for InUse {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        self.0 |= state.is_focused();
    }

    fn text(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Text) {
        self.0 |= state.copy().is_some_and(|words| !words.is_empty());
    }
}

/// A column of `rows`, each built by `build` from its index when it is needed.
pub struct NearRows<'a, Message> {
    rows: Vec<Row>,
    build: Box<dyn Fn(usize) -> Element<'a, Message> + 'a>,
    /// Told the key of the first row that is whole in view.
    first: Option<&'a Cell<Option<u64>>>,
    mark: Option<usize>,
    arrival: Arrival,
    days: Days,
    /// How far below the top of the view the passing day stands, under what lies there.
    day_below: f32,
    /// The indices of the built rows, in order.
    at: Vec<usize>,
    /// The widget of each row in `at`.
    built: Vec<Element<'a, Message>>,
}

impl<'a, Message> NearRows<'a, Message> {
    /// Keep the key of the first row that is whole in view in `first`, whenever the list is
    /// drawn.
    #[must_use]
    pub const fn first_in(mut self, first: Option<&'a Cell<Option<u64>>>) -> Self {
        self.first = first;
        self
    }

    #[must_use]
    pub fn new(rows: Vec<Row>, build: impl Fn(usize) -> Element<'a, Message> + 'a) -> Self {
        Self {
            rows,
            build: Box::new(build),
            first: None,
            mark: None,
            arrival: Arrival::None,
            days: Days::new(),
            day_below: 0.0,
            at: Vec::new(),
            built: Vec::new(),
        }
    }

    /// Tell operations where the row at `index` is ([`Rows::marked`]).
    #[must_use]
    pub const fn mark(mut self, index: Option<usize>) -> Self {
        self.mark = index;
        self
    }

    /// Show what came into the list last on its way to its place.
    #[must_use]
    pub const fn arriving(mut self, arrival: Arrival) -> Self {
        self.arrival = arrival;
        self
    }

    /// Say which of `days` the rows in view are of while the list is scrolled, `below` further
    /// down than usual.
    #[must_use]
    pub fn passing(mut self, days: Days, below: f32) -> Self {
        self.days = days;
        self.day_below = below;
        self
    }

    /// Hold widgets for exactly the rows `wanted`, in order. A row built already keeps its
    /// widget, and one whose state is in `tree` keeps that. New rows are laid out when the
    /// list has been.
    fn hold(&mut self, tree: &mut Tree, wanted: Vec<usize>, renderer: Option<&Renderer>) {
        let state = tree.state.downcast_mut::<State>();
        let mut widgets: HashMap<usize, Element<'a, Message>> =
            self.at.drain(..).zip(self.built.drain(..)).collect();
        let mut trees: HashMap<u64, Tree> =
            state.keys.drain(..).zip(tree.children.drain(..)).collect();
        for index in wanted {
            let Some(row) = self.rows.get(index) else {
                continue;
            };
            let (widget, child) = (widgets.remove(&index), trees.remove(&row.key));
            let ready = widget.is_some() && child.is_some();
            let mut widget = widget.unwrap_or_else(|| (self.build)(index));
            let mut child = child.unwrap_or_else(Tree::empty);
            if !ready {
                child.diff(&mut widget);
                if let Some((renderer, limits)) = renderer.zip(state.limits.as_ref()) {
                    widget.layout(&mut child, renderer, limits);
                }
            }
            let top = state.places.get(index).map_or(0.0, |place| place.top);
            child.translation = Vector::new(0.0, top);
            state.keys.push(row.key);
            tree.children.push(child);
            self.at.push(index);
            self.built.push(widget);
        }
    }

    /// The rows within [`AHEAD`] of `viewport`, for a list drawn at `layout`.
    fn near(state: &State, layout: Layout, viewport: &Rectangle) -> Range<usize> {
        let view = viewport.y - layout.position().y;
        let (top, bottom) = (view - AHEAD, view + viewport.height + AHEAD);
        let start = state
            .places
            .partition_point(|place| place.top + place.height < top);
        let end = state.places.partition_point(|place| place.top <= bottom);
        start..end.max(start)
    }

    /// Build the rows of `needed` that are not built, and drop none.
    fn reach(&mut self, tree: &mut Tree, needed: Range<usize>, renderer: &Renderer) {
        // `at` is in order.
        if needed
            .clone()
            .all(|index| self.at.binary_search(&index).is_ok())
        {
            return;
        }
        let mut wanted: Vec<usize> = self.at.iter().copied().chain(needed).collect();
        wanted.sort_unstable();
        wanted.dedup();
        self.hold(tree, wanted, Some(renderer));
    }

    /// Drop the built rows outside `needed` that hold neither the focus nor selected text.
    fn shed(
        &mut self,
        tree: &mut Tree,
        needed: &Range<usize>,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) {
        if self.at.iter().all(|index| needed.contains(index)) {
            return;
        }
        let mut wanted = Vec::with_capacity(self.at.len());
        for ((&index, widget), (layout, child)) in self
            .at
            .iter()
            .zip(&mut self.built)
            .zip(layout.iter_mut(&mut tree.children))
        {
            let keep = needed.contains(&index) || {
                let mut in_use = InUse::default();
                widget.operate(child, layout, viewport, renderer, &mut in_use);
                in_use.0
            };
            if keep {
                wanted.push(index);
            }
        }
        if wanted.len() < self.at.len() {
            self.hold(tree, wanted, Some(renderer));
        }
    }
}

/// Where a row is in the list, and the row it was measured for.
#[derive(Debug, Clone, Copy)]
struct Place {
    key: u64,
    version: u64,
    top: f32,
    height: f32,
}

impl Place {
    const fn is_of(&self, row: Row) -> bool {
        self.key == row.key && self.version == row.version
    }
}

#[derive(Default)]
struct State {
    /// Every row's place, as last laid out at `limits`.
    places: Vec<Place>,
    /// What each row was laid out within.
    limits: Option<Limits>,
    /// The key of each child of the tree.
    keys: Vec<u64>,
    /// How the coming frame shows what arrives.
    drawn: Drawn,
    passing: Passing,
}

impl<Message> Meta for NearRows<'_, Message> {}

impl<Message> Widget<Message, Theme, Renderer> for NearRows<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        // The rows built last time are the ones in view until an event says otherwise.
        let keys: HashSet<u64> = tree
            .state
            .downcast_ref::<State>()
            .keys
            .iter()
            .copied()
            .collect();
        let wanted = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| keys.contains(&row.key))
            .map(|(index, _)| index)
            .collect();
        // A widget built already may have changed, so each is compared with its state again.
        for (widget, child) in self.built.iter_mut().zip(&mut tree.children) {
            child.diff(widget);
        }
        self.hold(tree, wanted, None);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        // What a column gives each child.
        let limits = Limits::with_flags(
            Size::ZERO,
            limits.max,
            Size::new(false, limits.compression.height),
            limits.infinite,
        );
        let state = tree.state.downcast_mut::<State>();
        let width = limits.max.width;
        // Exact on purpose: any other width may wrap a line elsewhere.
        #[allow(clippy::float_cmp)]
        let rewrapped = state.limits.is_none_or(|last| last.max.width != width);
        if rewrapped {
            state.places.clear();
        }
        state.limits = Some(limits);

        for (widget, child) in self.built.iter_mut().zip(&mut tree.children) {
            widget.layout(child, renderer, &limits);
        }
        let mut built = self.at.iter().zip(&mut tree.children).peekable();
        let before = std::mem::take(&mut state.places);
        // Filled when a row is not where it was, such as after older history loads above.
        let mut moved: Option<HashMap<(u64, u64), f32>> = None;
        let mut top = 0.0;
        for (index, &row) in self.rows.iter().enumerate() {
            if index > 0 {
                top += f32::from(row.gap);
            }
            let height = if let Some((_, child)) = built.next_if(|(at, _)| **at == index) {
                child.translation = Vector::new(0.0, top);
                child.size.height
            } else if let Some(place) = before.get(index).filter(|place| place.is_of(row)) {
                place.height
            } else {
                let moved = moved.get_or_insert_with(|| {
                    before
                        .iter()
                        .map(|place| ((place.key, place.version), place.height))
                        .collect()
                });
                moved
                    .get(&(row.key, row.version))
                    .copied()
                    .unwrap_or_else(|| {
                        let mut widget = (self.build)(index);
                        let mut child = Tree::empty();
                        child.diff(&mut widget);
                        widget.layout(&mut child, renderer, &limits);
                        child.size.height
                    })
            };
            state.places.push(Place {
                key: row.key,
                version: row.version,
                top,
                height,
            });
            top += height;
        }
        tree.size = Size::new(width, top);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let mut rows = Rows {
            all: false,
            marked: self
                .mark
                .and_then(|index| state.places.get(index))
                .map(|place| Rectangle {
                    y: layout.position().y + place.top,
                    height: place.height,
                    ..layout.bounds()
                }),
        };
        operation.custom(None, layout.bounds(), &mut rows);
        let needed = if rows.all {
            0..self.rows.len()
        } else {
            Self::near(state, layout, viewport)
        };
        self.reach(tree, needed, renderer);
        operation.container(None, layout.bounds(), viewport);
        operation.traverse(&mut |operation| {
            for (widget, (layout, child)) in self
                .built
                .iter_mut()
                .zip(layout.iter_mut(&mut tree.children))
            {
                widget.operate(child, layout, viewport, renderer, operation);
            }
        });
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
        let needed = Self::near(tree.state.downcast_ref::<State>(), layout, viewport);
        self.reach(tree, needed.clone(), renderer);
        for (widget, (layout, child)) in self
            .built
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
        {
            widget.update(child, event, layout, cursor, renderer, shell, viewport);
        }
        // Only once a frame, and after the rows saw the event: one that scrolled away from
        // under the pointer has said so.
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            self.shed(tree, &needed, layout, viewport, renderer);
            let height = tree.size.height;
            let state = tree.state.downcast_mut::<State>();
            if !self.days.is_empty()
                && let Some(until) =
                    state.passing.seen(viewport.y - layout.position().y, height, *now)
            {
                shell.request_redraw_at(until);
            }
            state.drawn = self.arrival.at(*now);
            if state.drawn != Drawn::Still {
                shell.request_redraw();
            }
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
        self.built
            .iter()
            .zip(layout.iter(&tree.children))
            .map(|(widget, (layout, child))| {
                widget.mouse_interaction(child, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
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
        let state = tree.state.downcast_ref::<State>();
        if let Some(first) = self.first {
            let down = viewport.y - layout.position().y;
            // A pixel is given away: an offset set to a row's top may be rounded past it.
            let at = state.places.partition_point(|place| place.top + 1.0 < down);
            first.set(self.rows.get(at).map(|row| row.key));
        }
        let rows = self.built.iter().zip(layout.iter(&tree.children));
        for ((widget, (layout, child)), key) in rows.zip(&state.keys) {
            if !layout.bounds().intersects(viewport) {
                continue;
            }
            match state.drawn {
                Drawn::Lowered(lowered, by) if lowered == *key => {
                    renderer.with_translation(Vector::new(0.0, by), |renderer| {
                        widget.draw(child, renderer, theme, style, layout, cursor, viewport);
                    });
                }
                _ => widget.draw(child, renderer, theme, style, layout, cursor, viewport),
            }
        }
        if state.passing.shows() {
            let down = viewport.y - layout.position().y;
            let first = state
                .places
                .partition_point(|place| place.top + place.height <= down);
            let top_of = |row: usize| state.places.get(row).map_or(0.0, |place| place.top) - down;
            if let Some(day) = passing_day::day_of(&self.days, first, top_of) {
                passing_day::draw(day, self.day_below, *viewport, renderer, theme);
            }
        }
        if let Drawn::Covered(much) = state.drawn {
            // Over the words, which are drawn above everything else of their layer.
            renderer.with_layer(*viewport, |renderer| {
                let cover = renderer::Quad {
                    bounds: *viewport,
                    ..renderer::Quad::default()
                };
                renderer.fill_quad(cover, look::island_fill(theme).scale_alpha(much));
            });
        }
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
        overlay::from_children(
            &mut self.built,
            tree,
            layout,
            renderer,
            viewport,
            translation,
            window,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Instant;

    use iced::Widget as _;
    use iced::advanced::widget::operation;
    use iced::keyboard::key::Named;
    use iced::widget::{column, container, scrollable, text};
    use iced_test::Simulator;

    use super::*;
    use crate::focusable_button::focusable_button;

    type Ui<'a> = Simulator<'a, usize>;

    const SIZE: Size = Size::new(300.0, 300.0);

    /// `count` rows, all at their first version.
    fn rows(count: usize) -> Vec<Row> {
        (0..count)
            .map(|at| Row {
                key: key(at),
                version: 0,
                gap: 4,
            })
            .collect()
    }

    /// Row `at`: a button of one to three lines that says its number.
    fn button<'a>(at: usize) -> Element<'a, usize> {
        let more = "\nmore".repeat(at % 3);
        focusable_button(text(format!("row {at}{more}")), at).boxed()
    }

    fn list<'a>(
        rows: Vec<Row>,
        build: impl Fn(usize) -> Element<'a, usize> + 'a,
    ) -> Element<'a, usize> {
        scrollable(NearRows::new(rows, build)).boxed()
    }

    fn opened(view: Element<'_, usize>) -> Ui<'_> {
        let mut ui = Simulator::with_size(iced::Settings::default(), SIZE, view);
        settle(&mut ui);
        ui
    }

    fn settle(ui: &mut Ui<'_>) {
        let _ = ui.simulate([Event::Window(
            window::Event::RedrawRequested(Instant::now()),
        )]);
    }

    fn wheel(ui: &mut Ui<'_>, down: f32) {
        ui.point_at(iced::Point::new(150.0, 150.0));
        ui.scroll(mouse::ScrollDelta::Pixels { x: 0.0, y: -down });
        settle(ui);
    }

    /// Where the row that says `words` is, in the list's own position.
    fn place(ui: &mut Ui<'_>, words: &str) -> Option<Rectangle> {
        ui.find(words).ok().map(|found| found.bounds())
    }

    #[test]
    fn a_frame_builds_only_the_rows_near_the_view() {
        let built = Cell::new(0_usize);
        let view = || {
            list(rows(2000), |at| {
                built.set(built.get().saturating_add(1));
                button(at)
            })
        };
        let ui = opened(view());
        assert!(built.get() >= 2000, "each row is measured once");
        built.set(0);
        let mut ui = ui.rebuild(view());
        settle(&mut ui);
        assert!(built.get() > 0, "nothing is built");
        assert!(built.get() < 40, "built {} of 2000 rows", built.get());
    }

    /// The top of each button built in `ui`, in the list's own position.
    fn tops(ui: &mut Ui<'_>) -> Vec<f32> {
        #[derive(Default)]
        struct Tops(Vec<f32>);
        impl Operation for Tops {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn focusable(&mut self, _: Option<&Id>, bounds: Rectangle, _: &mut dyn Focusable) {
                self.0.push(bounds.y);
            }
        }
        let mut tops = Tops::default();
        ui.operate(&mut tops);
        tops.0
    }

    #[test]
    fn the_built_rows_are_those_within_reach_of_the_view_and_no_others() {
        // Rows 30 tall and 4 apart, under a heading 100 tall.
        let row = |at: usize| {
            container(focusable_button(text(format!("row {at}")), at))
                .height(30)
                .boxed()
        };
        let mut ui = opened(
            scrollable(column![
                container(text("heading")).height(100).boxed(),
                NearRows::new(rows(1000), row).boxed(),
            ])
            .boxed(),
        );
        // Row 10 is at 440 to 470: its foot is just the reach above the view.
        wheel(&mut ui, 670.0);
        let built = tops(&mut ui);
        assert_eq!(built.first(), Some(&440.0));
        // The view ends at 970, and row 31 starts at 1154, the last within its reach of 1170.
        assert_eq!(built.last(), Some(&1154.0));
        assert_eq!(built.len(), 22, "rows scrolled away are still built");
        // A pixel on, row 10 is out of reach.
        wheel(&mut ui, 1.0);
        assert_eq!(tops(&mut ui).first(), Some(&474.0));
    }

    #[test]
    fn a_row_drawn_as_another_kind_of_widget_starts_afresh() {
        let mut ui = opened(list(rows(3), |at| text(format!("words {at}")).boxed()));
        assert!(place(&mut ui, "words 1").is_some());
        let mut ui = ui.rebuild(list(rows(3), button));
        settle(&mut ui);
        assert_eq!(tops(&mut ui).len(), 3);
        assert!(place(&mut ui, "words 1").is_none());
    }

    #[test]
    fn a_row_is_where_a_plain_column_puts_it() {
        let count = 60;
        let mut near = opened(list(rows(count), button));
        let mut plain = opened(scrollable(column((0..count).map(button)).spacing(4)).boxed());
        for at in [0, 3, 6] {
            let words = format!("row {at}");
            let near = place(&mut near, &words);
            assert!(near.is_some(), "{words} is not built");
            assert_eq!(near, place(&mut plain, &words));
        }
        for ui in [&mut near, &mut plain] {
            wheel(ui, 100_000.0);
        }
        // The last row that is one line tall.
        let near = place(&mut near, "row 57");
        assert!(near.is_some(), "the end of the list is not built");
        assert_eq!(near, place(&mut plain, "row 57"));
    }

    #[test]
    fn a_row_out_of_view_that_changes_moves_the_ones_below_it() {
        let view = |tall: bool| {
            let mut rows = rows(100);
            if let Some(first) = rows.first_mut().filter(|_| tall) {
                *first = first.with("tall");
            }
            list(rows, move |at| {
                let height = if tall && at == 0 { 90.0 } else { 30.0 };
                container(text(format!("row {at}"))).height(height).boxed()
            })
        };
        let mut ui = opened(view(false));
        wheel(&mut ui, 1500.0);
        let was = place(&mut ui, "row 50").map(|bounds| bounds.y);
        assert!(was.is_some(), "the row in view is not built");
        let mut ui = ui.rebuild(view(true));
        settle(&mut ui);
        assert_eq!(
            place(&mut ui, "row 50").map(|bounds| bounds.y),
            was.map(|y| y + 60.0)
        );
    }

    #[test]
    fn a_row_keeps_its_height_when_others_come_in_above_it() {
        let built = Cell::new(0_usize);
        let view = |from: usize| {
            let kept = rows(1000).split_off(from);
            let built = &built;
            list(kept, move |at| {
                built.set(built.get().saturating_add(1));
                button(from.saturating_add(at))
            })
        };
        let ui = opened(view(50));
        built.set(0);
        let mut ui = ui.rebuild(view(0));
        settle(&mut ui);
        assert!(
            built.get() < 150,
            "built {} rows for 50 new ones",
            built.get()
        );
        wheel(&mut ui, 100_000.0);
        let mut plain = opened(scrollable(column((0..1000).map(button)).spacing(4)).boxed());
        wheel(&mut plain, 100_000.0);
        assert!(place(&mut ui, "row 999").is_some());
        assert_eq!(place(&mut ui, "row 999"), place(&mut plain, "row 999"));
    }

    #[test]
    fn tab_reaches_a_row_out_of_view_which_then_answers_enter() {
        let mut ui = opened(list(rows(100), button));
        for _ in 0..=90 {
            let mut tab: Box<dyn Operation> = Box::new(focus_next());
            loop {
                ui.operate(tab.as_mut());
                match tab.finish() {
                    Outcome::Chain(next) => tab = next,
                    _ => break,
                }
            }
            settle(&mut ui);
        }
        let mut ui = ui.rebuild(list(rows(100), button));
        settle(&mut ui);
        let _ = ui.tap_key(Named::Enter);
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), [90]);
    }

    #[test]
    fn selected_text_is_still_copied_once_it_is_scrolled_away() {
        let words = |at| container(text(format!("row {at}")).selectable(true)).boxed();
        let mut ui = opened(list(rows(200), words));
        let mut select = operation::text::select(
            iced::Point::new(0.0, 2.0),
            iced::Point::new(299.0, 2.0),
            iced::advanced::text::Target::Character,
        );
        ui.operate(&mut select);
        wheel(&mut ui, 100_000.0);
        let mut ui = ui.rebuild(list(rows(200), words));
        settle(&mut ui);
        let mut copy = operation::text::copy();
        ui.operate(&mut operation::black_box(&mut copy));
        let copied = match copy.finish() {
            Outcome::Some(words) => words,
            _ => String::new(),
        };
        assert_eq!(copied, "row 0");
    }

    // expect: the folder and both pictures are made here by design.
    #[test]
    #[allow(clippy::expect_used)]
    fn the_rows_look_as_they_do_in_a_plain_column() {
        let folder = tempfile::tempdir().expect("a folder");
        let picture = folder.path().join("rows");
        for near in [false, true] {
            let view = if near {
                list(rows(30), button)
            } else {
                let rows = column((0..30).map(button));
                scrollable(rows.spacing(4).width(Length::Fill)).boxed()
            };
            // The first picture is kept, and the second compared with it.
            let same = opened(view)
                .snapshot(&Theme::Dark)
                .and_then(|drawn| drawn.matches_image(&picture))
                .expect("a picture of the rows");
            assert!(same, "the rows look different");
        }
    }

    // expect: a headless renderer starts wherever the other tests' does.
    #[test]
    #[allow(clippy::expect_used)]
    fn the_pointer_shows_that_a_row_can_be_pressed() {
        use iced::advanced::renderer::Headless as _;
        use iced_test::runtime::UserInterface;
        use iced_test::runtime::user_interface::{Cache, State};

        let mut renderer = iced_test::futures::futures::executor::block_on(Renderer::new(
            renderer::Settings::default(),
            None,
        ))
        .expect("a headless renderer");
        let mut ui = UserInterface::build(
            list(rows(30), button),
            SIZE,
            Cache::default(),
            &mut renderer,
        );
        let position = iced::Point::new(20.0, 10.0);
        let (state, _) = ui.update(
            &window::Headless,
            &iced::advanced::shell::Waker::noop(),
            &[Event::Mouse(mouse::Event::CursorMoved { position })],
            mouse::Cursor::Available(position),
            &mut renderer,
            &mut iced::advanced::shell::Bus::new(),
        );
        let shown = match state {
            State::Updated {
                mouse_interaction, ..
            } => Some(mouse_interaction),
            State::Outdated => None,
        };
        assert_eq!(shown, Some(mouse::Interaction::Pointer));
    }

    #[test]
    fn a_version_changes_only_with_its_row() {
        let mut versions = Versions::default();
        let mut show = |before: &[(u8, &str)], now: &[(u8, &str)]| {
            versions.update(before, now, |row| key(row.0), |old, new| old == new)
        };
        let first = [(1, "a"), (2, "b")];
        let second = [(3, "c"), (1, "a"), (2, "changed")];
        let was = show(&[], &first);
        let is = show(&first, &second);
        assert_eq!(is.get(1), was.first(), "an unchanged row has a new version");
        assert_ne!(is.get(2), was.get(1), "a changed row kept its version");
        assert!(
            !was.contains(is.first().unwrap_or(&0)),
            "a new row took one in use"
        );
    }
}
