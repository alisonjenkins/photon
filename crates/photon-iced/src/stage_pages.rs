//! The pages of a stage with more tiles than fit on it, and the line under it that turns them.
//!
//! A camera on another page is not drawn, so it is not received either
//! ([`crate::visibility`]): what a call costs here goes by the page and not by the people.

use std::ops::Range;

use iced::widget::row;
use iced::widget::text;
use iced::{Element, Size, Widget as _};
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::stage::StageMsg;
use crate::tile_chrome::EDGE;
use crate::tile_chrome::TILE_HEIGHT;

/// The most tiles in one grid, as in the largest gallery of other call apps.
pub const PAGE: usize = 49;
/// The most of them side by side, and one above the other.
const ACROSS: u8 = 7;
/// The smallest a tile gets before the rest go on another page: about the smallest size a camera
/// is sent in, on a screen with two pixels to a point.
const LEAST: Size = Size::new(160.0, 90.0);
/// The edge around a tile's picture, both sides together.
const FRAME: Size = Size::new(EDGE * 2.0, EDGE * 2.0);
/// Between two tiles.
pub const GAP: f32 = 8.0;
/// Room for the buttons with a shared screen, and the gaps around them.
const SCREEN_EXTRAS: f32 = 48.0;
/// The part of the stage's width or height that the tiles shown large get beside or above a strip.
const LARGE_SHARE: f32 = 0.75;
/// The line that turns the pages, and the gap above it.
pub const BAR: f32 = 40.0;

/// Goes to the page before this one.
pub const PREVIOUS: &str = "Previous page";
/// Goes to the page after this one.
pub const NEXT: &str = "Next page";
/// Shows everybody in a grid.
pub const SHOW_GRID: &str = "Show everybody";
/// Shows whoever speaks large again.
pub const SHOW_SPEAKER: &str = "Follow the speaker";

/// Which of a number of tiles are on show, and how many of them side by side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// Which page this is, from 0.
    pub number: usize,
    pub of: usize,
    /// The tiles on it.
    pub tiles: Range<usize>,
    pub across: usize,
    /// How many rows a full page has.
    pub rows: usize,
}

impl Page {
    /// Page `wanted` of `count` tiles, or the last one, on a stage with `room`. The tiles go
    /// beside and above each other in whichever way makes them largest.
    #[must_use]
    pub fn fit(room: Size, count: usize, wanted: usize) -> Self {
        let most_across = most(room.width, LEAST.width);
        let most_rows = most(room.height, LEAST.height);
        let holds = most_across.saturating_mul(most_rows);
        let of = count.div_ceil(holds).max(1);
        let number = wanted.min(of.saturating_sub(1));
        let start = number.saturating_mul(holds);
        let tiles = start..start.saturating_add(holds).min(count);
        // The last page has tiles as large as the others.
        let full = count.min(holds);
        let fits = |across: &usize| full.div_ceil(*across) <= most_rows;
        let across = largest(room, full, (1..=most_across.min(full)).filter(fits));
        Self {
            number,
            of,
            tiles,
            across,
            rows: full.div_ceil(across).max(1),
        }
    }
}

/// The stage shared by the tiles shown large and the strip with the others.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Split {
    /// Whether the strip is below the large tiles, and not beside them.
    pub below: bool,
    pub large: Size,
    pub strip: Size,
    /// How many of the large tiles are side by side, and how many rows of them there are.
    pub across: usize,
    pub rows: usize,
}

impl Split {
    /// Shares `room` between `count` large tiles, `screens` of them shared screens, and the
    /// strip. The strip goes where it leaves the large ones largest.
    #[must_use]
    pub fn of(room: Size, count: usize, screens: usize) -> Self {
        let beside = Size::new(room.width * LARGE_SHARE, room.height);
        let above = Size::new(room.width, room.height * LARGE_SHARE);
        let [(aside, aside_width), (over, over_width)] = [beside, above].map(|large| {
            let across = largest(large, count, 1..=count);
            (across, picture_width(large, across, count.div_ceil(across)))
        });
        if over_width <= aside_width {
            return Self {
                below: false,
                large: beside,
                strip: Size::new(room.width - beside.width, room.height),
                across: aside,
                rows: count.div_ceil(aside),
            };
        }
        // In a narrow window the large tiles are not as high as their share, so the strip gets
        // what they leave, up to half of the stage: what is large stays the largest.
        let rows = count.div_ceil(over);
        let each = tile_height(above, over, rows, screens) + FRAME.height;
        let extras = number(screens.min(rows)) * SCREEN_EXTRAS;
        let used = number(rows).mul_add(each + GAP, extras);
        let strip = (room.height - used).min(room.height / 2.0);
        Self {
            below: true,
            large: above,
            strip: Size::new(room.width, strip),
            across: over,
            rows,
        }
    }
}

/// Which of `choices`, each a number of tiles side by side, shows `count` pictures largest in
/// `room`. The first of equals, and 1 when there are none.
fn largest(room: Size, count: usize, choices: impl Iterator<Item = usize>) -> usize {
    let width = |across: usize| picture_width(room, across, count.div_ceil(across));
    choices
        .reduce(|best, next| if width(next) > width(best) { next } else { best })
        .unwrap_or(1)
}

/// How wide a 16:9 picture is in each of `rows` of tiles, `across` side by side, in `room`.
fn picture_width(room: Size, across: usize, rows: usize) -> f32 {
    let each = |length: f32, count: usize, frame: f32| {
        let count = number(count);
        GAP.mul_add(-(count - 1.0), length) / count - frame
    };
    let height = each(room.height, rows, FRAME.height);
    each(room.width, across, FRAME.width).min(height * 16.0 / 9.0)
}

fn number(count: usize) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX))
}

/// How many tiles of `least` fit in `length`, at least one.
fn most(length: f32, least: f32) -> usize {
    (1..=ACROSS)
        .rev()
        .find(|count| {
            let count = f32::from(*count);
            count.mul_add(least, (count - 1.0) * GAP) <= length
        })
        .unwrap_or(1)
        .into()
}

/// The height of each picture when `rows` of tiles, `across` side by side, share `room`.
///
/// It is 16:9 where the width limits it, and no lower than [`TILE_HEIGHT`] where there is room
/// for that. `screens` of the tiles are shared screens.
#[must_use]
pub fn tile_height(room: Size, across: usize, rows: usize, screens: usize) -> f32 {
    let (across, rows_high) = (number(across.max(1)), number(rows.max(1)));
    let width = GAP.mul_add(-(across - 1.0), room.width) / across - FRAME.width;
    let extras = number(screens.min(rows)) * SCREEN_EXTRAS;
    let height = (GAP.mul_add(-(rows_high - 1.0), room.height) - extras) / rows_high - FRAME.height;
    (width * 9.0 / 16.0)
        .max(TILE_HEIGHT)
        .min(height)
        .max(LEAST.height - FRAME.height)
}

/// The line under the stage: the buttons that turn from `page` where there is another, and the
/// one between everybody and the speaker when `everybody` says which of them shows now.
#[must_use]
pub fn bar<'a>(page: &Page, everybody: Option<bool>) -> Element<'a, StageMsg> {
    let button = |label: &'static str, message: StageMsg| {
        focusable_button(text(label).size(look::size::SMALL), message)
            .padding([4, 10])
            .style(look::ghost)
            .boxed()
    };
    let before = page.number.checked_sub(1);
    let after = page.number.checked_add(1).filter(|next| *next < page.of);
    let count = (page.of > 1).then(|| {
        let (number, of) = (page.number.saturating_add(1), page.of);
        text(tr!("Page {number} of {of}", number = number, of = of))
            .size(look::size::SMALL)
            .style(look::quiet_text)
            .boxed()
    });
    let other = everybody.map(|on| {
        let label = if on { tr(SHOW_SPEAKER) } else { tr(SHOW_GRID) };
        button(label, StageMsg::ShowEverybody(!on))
    });
    row![]
        .extend(before.map(|to| button(tr(PREVIOUS), StageMsg::TurnTo(to))))
        .extend(count)
        .extend(after.map(|to| button(tr(NEXT), StageMsg::TurnTo(to))))
        .extend(other)
        .spacing(10)
        .align_y(iced::Center)
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: Size = Size::new(1600.0, 860.0);

    #[test]
    fn a_large_window_has_49_to_a_page_and_every_tile_is_on_one() {
        let pages: Vec<Page> = (0..5)
            .map(|wanted| Page::fit(DESKTOP, 200, wanted))
            .collect();
        assert!(pages.iter().all(|page| (page.of, page.across, page.rows) == (5, 7, 7)));
        let shown: Vec<usize> = pages.iter().flat_map(|page| page.tiles.clone()).collect();
        assert_eq!(shown, (0..200).collect::<Vec<_>>());
        assert_eq!(pages.first().map(|page| page.tiles.len()), Some(PAGE));
        assert_eq!(Page::fit(DESKTOP, 200, 9), Page::fit(DESKTOP, 200, 4));
    }

    #[test]
    fn a_few_tiles_are_one_page_with_the_largest_pictures() {
        for (count, across, rows) in [(0, 1, 1), (1, 1, 1), (3, 2, 2), (10, 4, 3), (49, 7, 7)] {
            let page = Page::fit(DESKTOP, count, 0);
            assert_eq!((page.of, page.across, page.rows), (1, across, rows), "{count}");
            assert_eq!(page.tiles, 0..count);
        }
    }

    #[test]
    fn what_does_not_fit_goes_on_another_page() {
        let phone = Size::new(340.0, 500.0);
        let page = Page::fit(phone, 11, 0);
        assert_eq!((page.across, page.rows, page.of), (2, 5, 2));
        let height = tile_height(phone, page.across, page.rows, 0);
        assert!((5.0f32).mul_add(height + FRAME.height, 4.0 * GAP) <= phone.height);

        let strip = Size::new(400.0, 860.0);
        assert_eq!(Page::fit(strip, 7, 0).across, 1);
        let two = Page::fit(strip, 8, 0);
        assert_eq!((two.across, two.rows, two.of), (2, 4, 1), "narrower tiles before a page");

        let tiny = Page::fit(Size::new(10.0, 10.0), 3, 2);
        assert_eq!((tiny.number, tiny.of, tiny.tiles), (2, 3, 2..3));
    }

    #[test]
    fn tiles_stack_in_a_narrow_stage_and_line_up_in_a_flat_one() {
        for (width, height, count, across) in [
            (400.0, 800.0, 2, 1),
            (400.0, 800.0, 3, 1),
            (600.0, 460.0, 2, 1),
            (600.0, 800.0, 4, 1),
            (600.0, 600.0, 4, 2),
            (1600.0, 860.0, 2, 2),
            (1600.0, 300.0, 3, 3),
            (1600.0, 300.0, 4, 4),
        ] {
            let page = Page::fit(Size::new(width, height), count, 0);
            assert_eq!((page.across, page.of), (across, 1), "{count} in {width}x{height}");
        }
    }

    #[test]
    fn the_strip_goes_below_in_a_narrow_stage_and_beside_in_a_wide_one() {
        let wide = Split::of(DESKTOP, 1, 0);
        assert!(!wide.below);
        assert_eq!((wide.large.width, wide.strip.width), (1200.0, 400.0));
        assert_eq!((wide.large.height, wide.strip.height), (860.0, 860.0));

        let room = Size::new(400.0, 800.0);
        let narrow = Split::of(room, 1, 0);
        assert!(narrow.below);
        assert_eq!((narrow.strip.width, narrow.strip.height), (400.0, 400.0));
        let two = Split::of(room, 2, 0);
        assert_eq!((two.across, two.rows), (1, 2), "large tiles stack too");

        // All of it fits, with the gap, with and without a shared screen.
        for (count, screens) in [(1, 0), (1, 1), (2, 0), (2, 1)] {
            for room in [room, Size::new(700.0, 900.0), Size::new(500.0, 700.0)] {
                let split = Split::of(room, count, screens);
                assert!(split.below, "{count} in {room:?}");
                let each = tile_height(split.large, split.across, split.rows, screens);
                let rows = number(split.rows);
                let buttons = number(screens) * SCREEN_EXTRAS;
                let large = rows.mul_add(each + FRAME.height + GAP, buttons - GAP);
                let all = large + GAP + split.strip.height;
                assert!(all <= room.height + 0.01, "{count} in {room:?}: {all}");
                assert!(split.strip.height > room.height / 5.0, "{split:?}");
            }
        }
    }

    #[test]
    fn tiles_grow_to_fill_the_stage() {
        let size = Size::new(1600.0, 900.0);
        let one = tile_height(size, 1, 1, 0);
        assert!(one > 700.0, "{one}");
        let four = tile_height(size, 2, 2, 0);
        assert!(four > 350.0 && four < one, "{four}");
        assert!(tile_height(size, 2, 2, 1) < four, "a share has buttons with it");
        // Too narrow for a high picture, and with room above and below.
        let narrow = tile_height(Size::new(340.0, 900.0), 2, 2, 0);
        assert!((narrow - TILE_HEIGHT).abs() < f32::EPSILON, "{narrow}");
    }
}
