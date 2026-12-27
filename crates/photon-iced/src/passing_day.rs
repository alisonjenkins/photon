//! The day of the messages in view, shown over their top while they are scrolled.
//!
//! A long day has its date far above the view, so what is read there would have no date. The
//! list draws it by itself while it moves and a moment after, then asks for no more frames.

use std::sync::Arc;

use iced::Font;
use iced::Rectangle;
use iced::Renderer;
use iced::Size;
use iced::Theme;
use iced::advanced::Renderer as _;
use iced::advanced::renderer::Quad;
use iced::advanced::text;
use iced::advanced::text::Paragraph as _;
use iced::advanced::text::Renderer as _;
use iced::alignment::Vertical;
use iced::time::Duration;
use iced::time::Instant;

use crate::look;

/// How long the day stays once the list stands still.
const STAYS: Duration = Duration::from_millis(1200);
/// The room around its words.
const PADDING: Size = Size::new(10.0, 4.0);
/// The room between it and the top of the view.
const ABOVE: f32 = 6.0;
/// A day's own line this near the top of the view says it already, or would lie under the words.
const NEAR: std::ops::Range<f32> = -20.0..48.0;

/// The days of a list: the row each starts at, in order, and what it is called.
pub type Days = Vec<(usize, Arc<str>)>;

/// Whether a list is being scrolled.
#[derive(Debug, Clone, Copy, Default)]
pub struct Passing {
    /// How far the view was from the top of the list, and how tall the list was.
    last: Option<(f32, f32)>,
    until: Option<Instant>,
}

impl Passing {
    /// Take where the view is at `now`: `down` from the top of a list `height` tall. Returns
    /// when to draw the list again to take the day away.
    ///
    /// A list that also changed its height was not scrolled: messages came or went.
    #[allow(
        clippy::float_cmp,
        reason = "the same numbers come back while nothing moves"
    )]
    pub fn seen(&mut self, down: f32, height: f32, now: Instant) -> Option<Instant> {
        let moved = self
            .last
            .replace((down, height))
            .is_some_and(|(before, tall)| tall == height && before != down);
        if moved {
            self.until = now.checked_add(STAYS);
        }
        self.until = self.until.filter(|until| *until > now);
        self.until
    }

    /// The day shows now.
    #[must_use]
    pub const fn shows(&self) -> bool {
        self.until.is_some()
    }
}

/// The day among `days` of the first row in view, `first`, unless its own line is in view near
/// the top. `top_of` gives how far below the top of the view a row starts.
pub fn day_of(days: &Days, first: usize, top_of: impl Fn(usize) -> f32) -> Option<&str> {
    let after = days.partition_point(|(row, _)| *row <= first);
    let crowded = |at: &(usize, Arc<str>)| NEAR.contains(&top_of(at.0));
    if days.get(after).is_some_and(crowded) {
        return None;
    }
    let day = days.get(after.checked_sub(1)?)?;
    (!crowded(day)).then_some(&*day.1)
}

/// Draw `day` over the top of `view`, `below` further down than usual.
pub fn draw(day: &str, below: f32, view: Rectangle, renderer: &mut Renderer, theme: &Theme) {
    let words = text::Text {
        content: day,
        bounds: view.size(),
        size: look::size::SMALL.into(),
        line_height: text::LineHeight::default(),
        font: Font::DEFAULT,
        align_x: text::Alignment::Center,
        align_y: Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
        ellipsis: text::Ellipsis::default(),
        hint_factor: None,
    };
    let size = <Renderer as text::Renderer>::Paragraph::with_text(words).min_bounds();
    let pill = Rectangle {
        x: PADDING
            .width
            .mul_add(-1.0, size.width.mul_add(-0.5, view.center_x())),
        y: view.y + ABOVE + below,
        width: PADDING.width.mul_add(2.0, size.width),
        height: PADDING.height.mul_add(2.0, size.height),
    };
    let raised = look::raised(theme);
    // Over the words, which are drawn above everything else of their layer.
    renderer.with_layer(view, |renderer| {
        if let Some(background) = raised.background {
            let quad = Quad {
                bounds: pill,
                border: raised.border.rounded(pill.height / 2.0),
                ..Quad::default()
            };
            renderer.fill_quad(quad, background);
        }
        let at = iced::Point::new(view.center_x(), pill.y + PADDING.height);
        renderer.fill_text(
            words.with_content(day.to_owned()),
            at,
            look::quiet(theme),
            view,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_that_is_scrolled_shows_its_day_until_it_has_stood_still() {
        let start = Instant::now();
        let mut list = Passing::default();
        assert_eq!(list.seen(900.0, 1000.0, start), None, "it has only opened");
        assert_eq!(list.seen(900.0, 1000.0, start), None);

        let until = list.seen(800.0, 1000.0, start);
        assert_eq!(until, start.checked_add(STAYS));
        assert_eq!(list.seen(800.0, 1000.0, start), until);
        assert!(list.shows());

        assert_eq!(list.seen(800.0, 1000.0, start + STAYS), None);
        assert!(!list.shows());
    }

    #[test]
    fn a_message_that_comes_does_not_count_as_scrolling() {
        let start = Instant::now();
        let mut list = Passing::default();
        list.seen(900.0, 1000.0, start);
        assert_eq!(list.seen(940.0, 1040.0, start), None);
    }

    #[test]
    fn the_day_is_that_of_the_first_row_in_view() {
        let days: Days = vec![(0, "Monday".into()), (10, "Tuesday".into())];
        // Each row is 50 tall, and the view starts at the first row.
        let day = |first: u8| {
            day_of(&days, first.into(), |row| {
                f32::from(u8::try_from(row).unwrap_or(u8::MAX))
                    .mul_add(50.0, -50.0 * f32::from(first))
            })
        };
        assert_eq!(day(0), None, "its own line is in view");
        assert_eq!(day(5), Some("Monday"));
        assert_eq!(day(10), None);
        assert_eq!(day(12), Some("Tuesday"));
        assert_eq!(day_of(&Days::new(), 3, |_| 0.0), None);
    }
}
