//! The picker's grid as rows, a header over each section. Pure layout, no Bevy.
//!
//! Each section (recently used, one of Unicode's categories, or a search's matches) starts on a
//! fresh row, and the card shows only the rows that fit from [`super::EmojiPicker::top_row`]
//! down.

pub use photon_api::emoji::EmojiSection as Section;

/// Emoji on one row of the grid.
pub const COLUMNS: usize = 10;
/// A row of emoji, gap included, in the card's pixels.
pub const CELL_ROW_HEIGHT: f32 = 86.0;
/// A section's header row, gap included, in the card's pixels.
pub const HEADER_HEIGHT: f32 = 44.0;
/// The grid's window on the card: six rows of emoji.
pub const VIEW_HEIGHT: f32 = 6.0 * CELL_ROW_HEIGHT;
/// The most rows the window can show at once, the last cut off: every one a header.
pub const MAX_VISIBLE_ROWS: usize = 13;

/// A run of results that make up one section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub section: Section,
    /// Its first result.
    pub start: usize,
    pub len: usize,
}

/// One row of the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// The header of the span at this index of [`Grid::spans`].
    Header(usize),
    /// Results `start..start + len`, left to right.
    Cells { start: usize, len: usize },
}

impl Row {
    /// Its height, gap included, in the card's pixels.
    #[must_use]
    pub const fn height(self) -> f32 {
        match self {
            Self::Header(_) => HEADER_HEIGHT,
            Self::Cells { .. } => CELL_ROW_HEIGHT,
        }
    }
}

/// The results laid out in rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grid {
    pub spans: Vec<Span>,
    pub rows: Vec<Row>,
}

impl Grid {
    /// Lays out `spans`, which cover the results in order. Empty spans are left out.
    #[must_use]
    pub fn new(spans: impl IntoIterator<Item = Span>) -> Self {
        let mut grid = Self::default();
        for span in spans.into_iter().filter(|span| span.len > 0) {
            if span.section.has_header() {
                grid.rows.push(Row::Header(grid.spans.len()));
            }
            let end = span.start.saturating_add(span.len);
            let mut start = span.start;
            while start < end {
                let len = COLUMNS.min(end.saturating_sub(start));
                grid.rows.push(Row::Cells { start, len });
                start = start.saturating_add(len);
            }
            grid.spans.push(span);
        }
        grid
    }

    /// The row that holds result `index`, with its column.
    #[must_use]
    pub fn locate(&self, index: usize) -> Option<(usize, usize)> {
        self.rows
            .iter()
            .enumerate()
            .find_map(|(row, cells)| match *cells {
                Row::Cells { start, len }
                    if (start..start.saturating_add(len)).contains(&index) =>
                {
                    Some((row, index.saturating_sub(start)))
                }
                _ => None,
            })
    }

    /// The result `by` rows of emoji above (negative) or below `index`, in the same column or
    /// the last one of a shorter row. Past the first or last row it is the first or last emoji.
    #[must_use]
    pub fn vertical(&self, index: usize, by: isize) -> usize {
        let Some((row, column)) = self.locate(index) else {
            return index;
        };
        let cells: Vec<(usize, usize, usize)> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(at, row)| match *row {
                Row::Cells { start, len } => Some((at, start, len)),
                Row::Header(_) => None,
            })
            .collect();
        let Some(here) = cells.iter().position(|&(at, _, _)| at == row) else {
            return index;
        };
        let last = cells.len().saturating_sub(1);
        let there = here.saturating_add_signed(by).min(last);
        // Already on the first or last row: go to its first or last emoji.
        let column = match (there == here, by.signum()) {
            (true, -1) => 0,
            (true, 1) => usize::MAX,
            _ => column,
        };
        cells.get(there).map_or(index, |&(_, start, len)| {
            start.saturating_add(column.min(len.saturating_sub(1)))
        })
    }

    /// The header row of span `span`, or its first row when it has none.
    #[must_use]
    pub fn first_row_of(&self, span: usize) -> Option<usize> {
        let start = self.spans.get(span)?.start;
        self.rows.iter().position(|row| match *row {
            Row::Header(at) => at == span,
            Row::Cells { start: first, .. } => first == start,
        })
    }

    /// The span row `row` belongs to.
    #[must_use]
    pub fn span_at(&self, row: usize) -> Option<usize> {
        match *self.rows.get(row)? {
            Row::Header(span) => Some(span),
            Row::Cells { start, .. } => self.spans.iter().position(|span| {
                (span.start..span.start.saturating_add(span.len)).contains(&start)
            }),
        }
    }

    /// How many rows from `top` fit wholly in the window.
    #[must_use]
    pub fn fitting(&self, top: usize) -> usize {
        let mut used = 0.0;
        self.rows
            .iter()
            .skip(top)
            .take_while(|row| {
                used += row.height();
                used <= VIEW_HEIGHT + 0.5
            })
            .count()
    }

    /// The lowest first row: from it the last row just fits.
    #[must_use]
    pub fn max_top(&self) -> usize {
        let mut used = 0.0;
        let fit = self
            .rows
            .iter()
            .rev()
            .take_while(|row| {
                used += row.height();
                used <= VIEW_HEIGHT + 0.5
            })
            .count();
        self.rows.len().saturating_sub(fit)
    }

    /// The first row of a window that shows `row` (and the header right above it, when moving
    /// up onto a section's first row), moving `top` as little as it can.
    #[must_use]
    pub fn keep_in_view(&self, top: usize, row: usize) -> usize {
        if row < top {
            let header_above = row
                .checked_sub(1)
                .filter(|&above| matches!(self.rows.get(above), Some(Row::Header(_))));
            return header_above.unwrap_or(row);
        }
        let mut top = top;
        while top < row && row >= top.saturating_add(self.fitting(top)) {
            top = top.saturating_add(1);
        }
        top
    }

    /// `top` moved by `by` rows, kept between the first row and [`Self::max_top`].
    #[must_use]
    pub fn scrolled(&self, top: usize, by: isize) -> usize {
        top.saturating_add_signed(by).min(self.max_top())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing)]

    use super::*;

    fn span(section: Section, start: usize, len: usize) -> Span {
        Span {
            section,
            start,
            len,
        }
    }

    /// Recent 3, smileys 25, people 4.
    fn small() -> Grid {
        Grid::new([
            span(Section::Recent, 0, 3),
            span(Section::Smileys, 3, 25),
            span(Section::People, 28, 4),
        ])
    }

    #[test]
    fn each_section_starts_a_row_under_its_header() {
        assert_eq!(
            small().rows,
            [
                Row::Header(0),
                Row::Cells { start: 0, len: 3 },
                Row::Header(1),
                Row::Cells { start: 3, len: 10 },
                Row::Cells { start: 13, len: 10 },
                Row::Cells { start: 23, len: 5 },
                Row::Header(2),
                Row::Cells { start: 28, len: 4 },
            ]
        );
    }

    #[test]
    fn empty_sections_and_search_matches_have_no_header() {
        let grid = Grid::new([span(Section::Recent, 0, 0), span(Section::Matches, 0, 12)]);
        assert_eq!(
            grid.rows,
            [
                Row::Cells { start: 0, len: 10 },
                Row::Cells { start: 10, len: 2 }
            ]
        );
        assert_eq!(grid.spans.len(), 1);
    }

    #[test]
    fn up_and_down_keep_the_column_or_take_a_shorter_rows_last() {
        let grid = small();
        assert_eq!(grid.locate(15), Some((4, 2)));
        assert_eq!(grid.vertical(15, 1), 25);
        assert_eq!(grid.vertical(15, -1), 5);
        assert_eq!(grid.vertical(5, -1), 2, "onto the shorter recent row");
        assert_eq!(grid.vertical(27, 1), 31, "past the header, last of four");
        assert_eq!(grid.vertical(31, 1), 31, "stops at the end");
        assert_eq!(grid.vertical(1, -5), 0, "the first emoji at the start");
        assert_eq!(grid.vertical(29, 1), 31, "the last emoji at the end");
        assert_eq!(grid.vertical(0, 100), 28);
    }

    #[test]
    fn a_section_starts_at_its_header() {
        let grid = small();
        assert_eq!(grid.first_row_of(1), Some(2));
        assert_eq!(grid.first_row_of(2), Some(6));
        assert_eq!(grid.span_at(4), Some(1));
        assert_eq!(grid.span_at(6), Some(2));
        assert_eq!(grid.first_row_of(9), None);
    }

    #[test]
    fn the_window_fits_six_emoji_rows_and_more_with_headers() {
        let grid = small();
        // H C H C C C H = 476 fits; the next row of emoji (562) does not.
        assert_eq!(grid.fitting(0), 7);
        assert_eq!(grid.fitting(1), 6);
        assert_eq!(grid.max_top(), 2);
        assert_eq!(grid.scrolled(0, 5), 2);
        assert_eq!(grid.scrolled(2, -3), 0);
    }

    #[test]
    fn the_window_moves_only_to_keep_a_row_in_view() {
        let grid = small();
        assert_eq!(grid.keep_in_view(0, 3), 0);
        assert_eq!(grid.keep_in_view(0, 7), 2);
        assert_eq!(grid.keep_in_view(4, 3), 2, "brings the header above along");
        assert_eq!(grid.keep_in_view(5, 4), 4);
    }

    #[test]
    fn the_row_entities_cover_a_window_of_headers() {
        let headers = Grid::new((0..20).map(|n| span(Section::Recent, n, 0)));
        assert!(headers.rows.is_empty());
        let rows: Vec<Row> = (0..MAX_VISIBLE_ROWS).map(Row::Header).collect();
        let shown: f32 = rows.iter().map(|row| row.height()).sum();
        let one_fewer = shown - HEADER_HEIGHT;
        assert!(one_fewer >= VIEW_HEIGHT, "{one_fewer} < {VIEW_HEIGHT}");
    }
}
