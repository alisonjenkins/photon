//! A formatted message as widgets: its paragraphs, headings, lists, quotes, tables and code.
//!
//! The core has already turned the sender's HTML into [`FormattedBody`], which only holds what
//! is safe to draw. Text stays selectable, as in a plain message.

use std::sync::Arc;

use iced::Element;
use iced::Font;
use iced::Length;
use iced::Widget as _;
use iced::font;
use iced::widget::Column;
use iced::widget::container;
use iced::widget::rich_text;
use iced::widget::row;
use iced::widget::rule;
use iced::widget::scrollable;
use iced::widget::span;
use iced::widget::table;
use iced::widget::text;
use photon_api::formatted::Block;
use photon_api::formatted::CodeBlock;
use photon_api::formatted::FormattedBody;
use photon_api::formatted::RunLink;
use photon_api::formatted::Spoiler;
use photon_api::formatted::Table;
use photon_api::formatted::TextRun;
use photon_text::tr;

use crate::finger_tap::finger_tap;
use crate::focusable_button::focusable_button;
use crate::emoticon;
use crate::link_warning::LinkWarningMsg;
use crate::look;
use crate::shell::Message;
use crate::timeline::TimelineMsg;

/// The label of the button that copies a block of code.
pub const COPY_CODE: &str = "Copy";
/// What stands in for a spoiler until it is pressed, before its reason if it has one.
pub const SPOILER: &str = "Spoiler";
/// The gap between two blocks.
const GAP: f32 = 6.0;
/// The widest a table's column is; longer text wraps in it.
const WIDEST_COLUMN: f32 = 280.0;

/// Which row a message is, which of its spoilers the person has opened, and how large it is.
#[derive(Clone, Copy)]
pub struct Drawn<'a> {
    pub row: &'a Arc<str>,
    /// 1.0 for the usual size.
    pub scale: f32,
    pub open: &'a dyn Fn(u32) -> bool,
    /// The custom emoji. `None` where only their names show.
    pub emoji: Option<emoticon::Source<'a>>,
}

/// What a press on a piece of text does.
#[derive(Debug, Clone)]
enum Press {
    /// Open this address, once the user knows it is not on the site its words name.
    Ask(Arc<str>, Arc<str>),
    Open(Arc<str>),
    Reveal(u32),
}

/// Draw `body`.
#[must_use]
pub fn view<'a>(body: &FormattedBody, drawn: Drawn<'_>) -> Element<'a, Message> {
    blocks(&body.blocks, drawn)
}

/// The words a closed spoiler shows.
#[must_use]
pub fn spoiler_label(spoiler: &Spoiler) -> String {
    spoiler
        .reason
        .as_ref()
        .map_or_else(|| tr(SPOILER).to_owned(), |why| format!("{}: {why}", tr(SPOILER)))
}

/// The first spoiler of `body` still closed.
#[must_use]
pub fn next_closed(body: &FormattedBody, open: impl Fn(u32) -> bool) -> Option<u32> {
    let mut closed = None;
    body.for_each_run(&mut |run| {
        if let Some(spoiler) = &run.spoiler
            && closed.is_none()
            && !open(spoiler.index)
        {
            closed = Some(spoiler.index);
        }
    });
    closed
}

/// The addresses `body` links, once each, leaving out those in a closed spoiler.
#[must_use]
pub fn addresses(body: &FormattedBody, open: impl Fn(u32) -> bool) -> Vec<Arc<str>> {
    let mut found: Vec<Arc<str>> = Vec::new();
    body.for_each_run(&mut |run| {
        let shown = run.spoiler.as_ref().is_none_or(|spoiler| open(spoiler.index));
        if let Some(RunLink::Address(href) | RunLink::Disguised { href, .. }) = &run.link
            && shown
            && !found.contains(href)
        {
            found.push(Arc::clone(href));
        }
    });
    found
}

/// The core nests blocks at most [`FormattedBody::MAX_DEPTH`] deep, which bounds this.
fn blocks<'a>(blocks: &[Block], drawn: Drawn<'_>) -> Element<'a, Message> {
    let mut lines = Column::<Element<'a, Message>>::new().spacing(GAP);
    for block in blocks {
        lines = lines.push(draw(block, drawn));
    }
    lines.boxed()
}

fn draw<'a>(block: &Block, drawn: Drawn<'_>) -> Element<'a, Message> {
    match block {
        Block::Paragraph(runs) => words(runs, look::size::MESSAGE, false, drawn),
        Block::Heading { level, text } => words(text, heading_size(*level), true, drawn),
        Block::Code(code) => code_block(code, drawn.scale),
        // The accent's bar at its left, as a reply's quote has.
        Block::Quote(quoted) => row![
            rule::vertical(2).style(quote_bar),
            container(blocks(quoted, drawn)).width(Length::Fill),
        ]
        .spacing(8)
        .height(Length::Shrink)
        .boxed(),
        Block::List { start, items } => list(*start, items, drawn),
        Block::Rule => rule::horizontal(1).boxed(),
        Block::Table(shown) => table_block(shown, drawn),
    }
}

fn heading_size(level: u8) -> f32 {
    match level {
        1 => look::size::MESSAGE * 1.5,
        2 => look::size::MESSAGE * 1.3,
        3 => look::size::MESSAGE * 1.15,
        _ => look::size::MESSAGE,
    }
}

fn list<'a>(
    start: Option<u32>,
    items: &[Arc<[Block]>],
    drawn: Drawn<'_>,
) -> Element<'a, Message> {
    let mut lines = Column::<Element<'a, Message>>::new().spacing(2);
    for (at, item) in (0_u32..).zip(items) {
        let mark = start.map_or_else(
            || "•".to_owned(),
            |first| format!("{}.", first.saturating_add(at)),
        );
        lines = lines.push(
            row![
                text(mark)
                    .size(look::size::MESSAGE * drawn.scale)
                    .style(look::quiet_text),
                container(blocks(item, drawn)).width(Length::Fill),
            ]
            .spacing(8)
            .boxed(),
        );
    }
    container(lines)
        .padding(iced::Padding::ZERO.left(8))
        .boxed()
}

/// Each column as wide as its text needs, up to [`WIDEST_COLUMN`]. A table wider than the message
/// scrolls sideways.
fn table_block<'a>(shown: &Table, drawn: Drawn<'_>) -> Element<'a, Message> {
    let cell = |row: usize, column: usize| -> Element<'a, Message> {
        let runs = shown.rows.get(row).and_then(|row| row.get(column));
        container(words(
            runs.map_or(&[][..], |runs| runs),
            look::size::MESSAGE,
            false,
            drawn,
        ))
        .width(iced::Fit.max(WIDEST_COLUMN))
        .boxed()
    };
    let columns = shown.rows.first().map_or(0, |row| row.len());
    let columns = (0..columns).map(|column| table::column(cell(0, column), move |row| cell(row, column)));
    let drawn = table::table(columns, 1..shown.rows.len())
        .padding_x(8)
        .padding_y(4);
    scrollable(container(drawn).padding(iced::Padding::ZERO.bottom(8)))
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ))
        .boxed()
}

/// Code as it was written: long lines scroll sideways instead of wrapping.
fn code_block<'a>(block: &CodeBlock, scale: f32) -> Element<'a, Message> {
    let copy = Message::Timeline(TimelineMsg::CopyCode(Arc::clone(&block.code)));
    let language = block.language.as_deref().unwrap_or_default();
    let head = row![
        text(language.to_owned())
            .size(look::size::SMALL)
            .style(look::faint_text),
        iced::widget::Space::new().width(Length::Fill),
        focusable_button(text(tr(COPY_CODE)).size(look::size::SMALL), copy)
            .padding([2, 8])
            .style(look::ghost),
    ]
    .align_y(iced::Alignment::Center);
    let code = text(block.code.to_string())
        .size(look::size::BODY * scale)
        .font(Font::MONOSPACE)
        .wrapping(text::Wrapping::None)
        .selectable(true);
    let code = scrollable(container(code).padding(iced::Padding::ZERO.bottom(8)))
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ))
        .width(Length::Fill);
    container(iced::widget::column![head, code].spacing(2))
        .padding([4, 10])
        .width(Length::Fill)
        .style(code_style)
        .boxed()
}

/// One paragraph or heading, `size` large before the person's own choice of it.
fn words<'a>(
    runs: &[TextRun],
    size: f32,
    heading: bool,
    drawn: Drawn<'_>,
) -> Element<'a, Message> {
    let size = size * drawn.scale;
    let mut spans: Vec<text::Span<'a, Press>> = Vec::with_capacity(runs.len());
    let mut line = emoticon::Line::default();
    // The closed spoiler the last run was in: its other runs add nothing to its label.
    let mut closed: Option<u32> = None;
    for run in runs {
        if let Some(spoiler) = &run.spoiler
            && !(drawn.open)(spoiler.index)
        {
            if closed.replace(spoiler.index) != Some(spoiler.index) {
                spans.push(
                    span(spoiler_label(spoiler))
                        .background(look::SHADE_STRONG)
                        .padding([0, 4])
                        .link(Press::Reveal(spoiler.index)),
                );
            }
            continue;
        }
        closed = None;
        let piece = piece(run, heading);
        let piece = match run.emoticon.as_ref().zip(drawn.emoji) {
            Some((emoji, source)) => line.push(&mut spans, piece, emoji, source, size),
            None => Some(piece),
        };
        spans.extend(piece);
    }
    let pictures = line.places(&spans, size);
    let row = Arc::clone(drawn.row);
    let rich = rich_text(spans)
        .size(size)
        .style(look::main_text)
        .selectable(true)
        .on_link_click(move |press| {
            Message::Timeline(match press {
                Press::Ask(href, says) => {
                    return Message::LinkWarning(LinkWarningMsg::Ask { href, says });
                }
                Press::Open(href) => TimelineMsg::OpenLink(href),
                Press::Reveal(index) => TimelineMsg::RevealSpoiler {
                    row: Arc::clone(&row),
                    index,
                },
            })
        })
        .boxed();
    let rich = finger_tap(rich);
    match pictures {
        Some(pictures) => pictures.over(rich),
        None => rich,
    }
}

/// One run that shows.
fn piece<'a>(run: &TextRun, heading: bool) -> text::Span<'a, Press> {
    let style = run.style;
    let mention = matches!(run.link, Some(RunLink::Mention(_)));
    let font = Font {
        weight: if style.bold || heading || mention {
            font::Weight::Bold
        } else {
            font::Weight::Normal
        },
        style: if style.italic {
            font::Style::Italic
        } else {
            font::Style::Normal
        },
        ..if style.code {
            Font::MONOSPACE
        } else {
            Font::DEFAULT
        }
    };
    let address = match &run.link {
        Some(RunLink::Address(href)) => Some(Press::Open(Arc::clone(href))),
        Some(RunLink::Disguised { href, says }) => {
            Some(Press::Ask(Arc::clone(href), Arc::clone(says)))
        }
        Some(RunLink::Mention(_)) | None => None,
    };
    let piece = span(run.text.to_string())
        .font(font)
        .underline(style.underline || address.is_some())
        .strikethrough(style.strikethrough)
        .link_maybe(address);
    if style.code {
        piece.background(look::SHADE)
    } else {
        piece
    }
}

fn quote_bar(theme: &iced::Theme) -> rule::Style {
    rule::Style {
        color: look::accent(theme),
        ..rule::default(theme)
    }
}

fn code_style(theme: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(look::field_fill(theme).into()),
        border: iced::Border {
            color: look::edge(theme),
            width: 1.0,
            radius: look::radius::ROW.into(),
        },
        ..container::Style::default()
    }
}
