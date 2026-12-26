//! A message's formatting (bold, code blocks, quotes, lists...), as a small tree a GUI draws.
//!
//! The core reads it from the sender's HTML. Only what these types can say gets through:
//! anything else in the HTML is plain text by the time it is here, and every link is one
//! Photon opens. No GUI ever sees HTML.

use std::fmt;
use std::sync::Arc;

use crate::drafts::MentionTarget;
use crate::media::MediaKey;

/// A formatted message, top to bottom. Never empty.
#[derive(Clone, PartialEq, Eq)]
pub struct FormattedBody {
    pub blocks: Arc<[Block]>,
}

/// One block of a formatted message. Blocks nest at most
/// [`FormattedBody::MAX_DEPTH`] deep, so a GUI may draw them recursively.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(Arc<[TextRun]>),
    Heading {
        /// 1, the largest, to 6.
        level: u8,
        text: Arc<[TextRun]>,
    },
    Code(CodeBlock),
    Quote(Arc<[Self]>),
    List {
        /// The first item's number; `None` for bullets.
        start: Option<u32>,
        items: Arc<[Arc<[Self]>]>,
    },
    /// A line across the message.
    Rule,
    Table(Table),
}

/// Text in rows and columns. Never empty.
#[derive(Clone, PartialEq, Eq)]
pub struct Table {
    /// Every row has as many cells as the first. A heading's cells are bold.
    pub rows: Arc<[Arc<[TableCell]>]>,
}

/// The text of one place in a [`Table`], which may be none.
pub type TableCell = Arc<[TextRun]>;

impl Table {
    /// The most columns a table has.
    pub const MAX_COLUMNS: usize = 30;
    /// The most cells a table has, so that a short message cannot ask a GUI for very many. A
    /// larger table is one paragraph for each row.
    pub const MAX_CELLS: usize = 1_000;
}

/// A block of code, to draw in a fixed-width font as it was written.
#[derive(Clone, PartialEq, Eq)]
pub struct CodeBlock {
    /// What the sender said it is written in, such as "rust".
    pub language: Option<Arc<str>>,
    pub code: Arc<str>,
}

/// A piece of text that looks one way. Line breaks in it are `\n`.
#[derive(Clone, PartialEq, Eq)]
pub struct TextRun {
    pub text: Arc<str>,
    pub style: TextStyle,
    pub link: Option<RunLink>,
    /// The spoiler this run is part of, hidden until the user asks for it.
    pub spoiler: Option<Spoiler>,
    /// The custom emoji to draw in place of `text`, which is what it reads as.
    pub emoticon: Option<Emoticon>,
}

/// A custom emoji: a picture as high as its line of text. Until it has come, or when it is
/// refused, the run's text shows.
#[derive(Clone, PartialEq, Eq)]
pub struct Emoticon {
    /// The picture to ask for, at [`PictureSize::Emoticon`](crate::media::PictureSize::Emoticon).
    pub picture: MediaKey,
    /// Its name, to show while it is pointed at.
    pub name: Arc<str>,
}

/// How a run is drawn.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent marks on one piece of text, any of which can be combined"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub underline: bool,
    /// Code within a sentence, in a fixed-width font.
    pub code: bool,
}

/// What pressing a run opens, or whom it means.
#[derive(Clone, PartialEq, Eq)]
pub enum RunLink {
    /// An address [`crate::links::LinksApi`] opens.
    Address(Arc<str>),
    /// An address on another site than the one its words name, `says`: ask before opening it.
    Disguised { href: Arc<str>, says: Arc<str> },
    Mention(MentionTarget),
}

/// Which of the message's spoilers a run is in. Runs with the same `index` show together.
#[derive(Clone, PartialEq, Eq)]
pub struct Spoiler {
    pub index: u32,
    /// What the sender says it hides, which is shown before it is opened.
    pub reason: Option<Arc<str>>,
}

impl FormattedBody {
    /// The most blocks a block can be inside, as the Matrix specification suggests.
    pub const MAX_DEPTH: usize = 100;

    /// Call `each` for every run of text, top to bottom. Code blocks have none.
    pub fn for_each_run<'a>(&'a self, each: &mut impl FnMut(&'a TextRun)) {
        fn walk<'a>(blocks: &'a [Block], each: &mut impl FnMut(&'a TextRun)) {
            for block in blocks {
                match block {
                    Block::Paragraph(text) | Block::Heading { text, .. } => {
                        text.iter().for_each(&mut *each);
                    }
                    Block::Quote(blocks) => walk(blocks, each),
                    Block::List { items, .. } => {
                        for item in items.iter() {
                            walk(item, each);
                        }
                    }
                    Block::Table(table) => {
                        for cell in table.rows.iter().flat_map(|row| row.iter()) {
                            cell.iter().for_each(&mut *each);
                        }
                    }
                    Block::Code(_) | Block::Rule => {}
                }
            }
        }
        walk(&self.blocks, each);
    }
}

// Message text, addresses and spoiler reasons stay out of logs.
impl fmt::Debug for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Table")
            .field("rows", &self.rows.len())
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for FormattedBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FormattedBody")
            .field("blocks", &self.blocks.len())
            .finish()
    }
}

impl fmt::Debug for CodeBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodeBlock")
            .field("bytes", &self.code.len())
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for TextRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextRun")
            .field("bytes", &self.text.len())
            .field("style", &self.style)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Emoticon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Emoticon").finish_non_exhaustive()
    }
}

impl fmt::Debug for RunLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Address(_) => "Address(..)",
            Self::Disguised { .. } => "Disguised(..)",
            Self::Mention(_) => "Mention(..)",
        })
    }
}

impl fmt::Debug for Spoiler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Spoiler")
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> TextRun {
        TextRun {
            text: text.into(),
            style: TextStyle::default(),
            link: None,
            spoiler: None,
            emoticon: None,
        }
    }

    #[test]
    fn every_run_is_visited_in_order_and_none_shows_in_a_log() {
        let body = FormattedBody {
            blocks: Arc::from([
                Block::Heading {
                    level: 1,
                    text: Arc::from([run("alpha")]),
                },
                Block::Quote(Arc::from([Block::List {
                    start: None,
                    items: Arc::from([
                        Arc::from([Block::Paragraph(Arc::from([run("beta")]))]),
                        Arc::from([Block::Paragraph(Arc::from([run("gamma")]))]),
                    ]),
                }])),
                Block::Code(CodeBlock {
                    language: None,
                    code: Arc::from("delta"),
                }),
            ]),
        };
        let mut seen = Vec::new();
        body.for_each_run(&mut |run| seen.push(&*run.text));
        assert_eq!(seen, ["alpha", "beta", "gamma"]);
        let logged = format!("{body:?} {:?}", body.blocks);
        for text in ["alpha", "beta", "gamma", "delta"] {
            assert!(!logged.contains(text), "{logged}");
        }
    }
}
