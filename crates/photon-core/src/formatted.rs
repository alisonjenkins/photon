//! Reads the HTML of a formatted message into the tree a GUI draws
//! ([`photon_api::formatted`]).
//!
//! The HTML comes from anyone who can write in a room. So it is only cut into tags and text
//! (html5ever's tokenizer), never built into a document: one pass, no recursion, and memory in
//! step with its size, however it is nested or broken. What the tree has no word for keeps its
//! text and loses its tag; scripts, styles and the quote that old clients put in front of a
//! reply go, text and all.

use std::cell::RefCell;
use std::sync::Arc;

use html5ever::Attribute;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::BufferQueue;
use html5ever::tokenizer::Tag;
use html5ever::tokenizer::TagKind;
use html5ever::tokenizer::Token;
use html5ever::tokenizer::TokenSink;
use html5ever::tokenizer::TokenSinkResult;
use html5ever::tokenizer::Tokenizer;
use html5ever::tokenizer::TokenizerOpts;
use photon_api::UserId;
use photon_api::drafts::MentionTarget;
use photon_api::formatted::Block;
use photon_api::formatted::CodeBlock;
use photon_api::formatted::Emoticon;
use photon_api::formatted::FormattedBody;
use photon_api::formatted::RunLink;
use photon_api::formatted::Spoiler;
use photon_api::formatted::Table;
use photon_api::formatted::TextRun;
use photon_api::formatted::TextStyle;

use crate::emoticon;
use crate::link_disguise;
use crate::links;

/// What `@room` reads as in a message.
const ROOM: &str = "@room";

/// The tree of a message whose HTML is `html`, or `None` when it says nothing its plain body
/// does not.
///
/// `notifies_room` is whether the message mentions everyone, which marks its `@room`.
/// `prefix`, such as the sender's name in front of an emote, goes before the first words.
#[must_use]
pub fn parse(html: &str, notifies_room: bool, prefix: &str) -> Option<FormattedBody> {
    let reader = Tokenizer::new(Reader::default(), TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(html));
    // The sink never asks for a script to run, so one feed reads it all.
    let _ = reader.feed(&input);
    reader.end();
    let mut blocks = reader.sink.0.into_inner().finish();
    if blocks.iter().all(is_plain) {
        return None;
    }
    if !prefix.is_empty() {
        put_first(&mut blocks, prefix);
    }
    let mut room = notifies_room;
    let blocks = finish_blocks(blocks, &mut room);
    Some(FormattedBody { blocks })
}

/// A block while it is read: [`Block`] before its text is shared.
#[derive(Debug)]
enum Draft {
    Paragraph(Vec<DraftRun>),
    Heading(u8, Vec<DraftRun>),
    Code(CodeBlock),
    Quote(Vec<Self>),
    List(Option<u32>, Vec<Vec<Self>>),
    Rule,
    Table(Vec<DraftRow>),
}

/// The cells of a table's row, each a line of text.
type DraftRow = Vec<Vec<DraftRun>>;

#[derive(Debug, Clone)]
struct DraftRun {
    text: String,
    look: Look,
    /// The custom emoji the text stands for.
    emoticon: Option<Emoticon>,
}

/// Everything about a run but its text: two pieces of text with the same look are one run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Look {
    style: TextStyle,
    link: Option<RunLink>,
    spoiler: Option<Spoiler>,
}

/// An open tag, and what its end puts back.
#[derive(Debug)]
struct Open {
    name: String,
    effect: Effect,
}

#[derive(Debug)]
enum Effect {
    /// A tag with no meaning here.
    Nothing,
    /// `p`, `div` and the like: a new line before and after.
    Line,
    Heading,
    /// The look before the tag.
    Inline(Look),
    /// The blocks before the quote.
    Quote(Vec<Draft>),
    /// The list's first number and items so far, and the blocks before it.
    List(Option<u32>, Vec<Vec<Draft>>, Vec<Draft>),
    /// The list's blocks outside its items: always empty in good HTML.
    Item(Vec<Draft>),
    Code(CodeText),
    /// The table's rows so far, and the blocks before it. What is written between its cells goes
    /// in front of it, as in a browser.
    Table(Vec<DraftRow>, Vec<Draft>),
    /// The look before the cell. It holds a line of text: what would start a block in it starts
    /// a new line.
    Cell(Look),
}

/// The code read so far in a `pre`.
#[derive(Debug, Default)]
struct CodeText {
    language: Option<Arc<str>>,
    code: String,
}

impl Effect {
    /// A tag that holds blocks of its own: an end tag inside it cannot close one outside it.
    const fn is_container(&self) -> bool {
        matches!(
            self,
            Self::Quote(_)
                | Self::List(..)
                | Self::Item(_)
                | Self::Code(_)
                | Self::Table(..)
                | Self::Cell(_)
        )
    }
}

/// Takes the tokens and keeps the tree so far.
#[derive(Debug, Default)]
struct Reader(RefCell<State>);

impl TokenSink for Reader {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut state = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(text) => state.text(&text),
            Token::TagToken(tag) if tag.kind == TagKind::StartTag => state.start(&tag),
            Token::TagToken(tag) => state.end(&tag.name),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

#[derive(Debug, Default)]
struct State {
    /// The finished blocks of the innermost quote or list item, or of the message.
    blocks: Vec<Draft>,
    /// The line being read.
    runs: Vec<DraftRun>,
    look: Look,
    heading: Option<u8>,
    open: Vec<Open>,
    /// Open tags left off `open` because it was full; their ends are skipped too.
    too_deep: usize,
    /// The tag whose text is dropped, and how many of it are open.
    dropping: Option<(String, usize)>,
    spoilers: u32,
    emoticons: emoticon::Counted,
}

impl State {
    fn start(&mut self, tag: &Tag) {
        let name = &*tag.name;
        if let Some((dropped, open)) = &mut self.dropping {
            if name == dropped {
                *open = open.saturating_add(1);
            }
            return;
        }
        match name {
            "br" => return self.break_line(),
            "hr" if self.in_cell() => return self.break_line(),
            "hr" => {
                self.close_paragraph();
                self.flush();
                self.blocks.push(Draft::Rule);
                return;
            }
            "img" => {
                self.picture(tag);
                return;
            }
            "input" | "wbr" | "col" | "link" | "meta" | "base" | "area" | "embed" | "source"
            | "track" => return,
            "mx-reply" | "script" | "style" | "template" | "title" | "textarea" | "select"
            | "iframe" | "object" | "noscript" | "svg" | "math" => {
                if !tag.self_closing {
                    self.dropping = Some((name.to_owned(), 1));
                }
                return;
            }
            _ => {}
        }
        if self.open.len() >= FormattedBody::MAX_DEPTH {
            self.too_deep = self.too_deep.saturating_add(1);
            return;
        }
        let effect = self.effect_of(name, tag);
        self.open.push(Open {
            name: name.to_owned(),
            effect,
        });
    }

    /// Start what the tag `name` stands for.
    fn effect_of(&mut self, name: &str, tag: &Tag) -> Effect {
        // A block of code holds text alone; `<pre><code class="language-rust">` names what it is
        // written in.
        if let Some(code) = self.code() {
            if name == "code" && code.language.is_none() {
                code.language = language(tag);
            }
            return Effect::Nothing;
        }
        if matches!(name, "tr" | "td" | "th") && self.table().is_some() {
            return self.table_part(name);
        }
        if self.in_cell() && is_block(name) {
            if !self.runs.is_empty() {
                self.break_line();
            }
            return Effect::Nothing;
        }
        match name {
            "table" => {
                self.close_paragraph();
                self.flush();
                Effect::Table(Vec::new(), std::mem::take(&mut self.blocks))
            }
            "b" | "strong" => self.inline(|look| look.style.bold = true),
            "i" | "em" => self.inline(|look| look.style.italic = true),
            "u" | "ins" => self.inline(|look| look.style.underline = true),
            "s" | "del" | "strike" => self.inline(|look| look.style.strikethrough = true),
            "code" | "tt" | "kbd" | "samp" => self.inline(|look| look.style.code = true),
            "a" => {
                let link = attribute(tag, "href").and_then(|href| run_link(&href));
                self.inline(|look| look.link = link)
            }
            "span" => self.span(tag),
            "sup" => {
                // Without it, "2<sup>10</sup>" would read as another number.
                self.text("^");
                Effect::Nothing
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.close_paragraph();
                self.flush();
                self.heading = name.bytes().last().map(|digit| digit.saturating_sub(b'0'));
                Effect::Heading
            }
            // Code in a spoiler stays in the line, where it can be hidden.
            "pre" if self.look.spoiler.is_none() => {
                self.close_paragraph();
                self.flush();
                Effect::Code(CodeText {
                    language: language(tag),
                    code: String::new(),
                })
            }
            "blockquote" => {
                self.close_paragraph();
                self.flush();
                Effect::Quote(std::mem::take(&mut self.blocks))
            }
            "ul" | "ol" => {
                self.close_paragraph();
                self.flush();
                let start = (name == "ol").then(|| {
                    attribute(tag, "start")
                        .and_then(|start| start.trim().parse().ok())
                        .unwrap_or(1)
                });
                Effect::List(start, Vec::new(), std::mem::take(&mut self.blocks))
            }
            "li" => self.item(),
            _ if is_block(name) => {
                self.close_paragraph();
                self.flush();
                Effect::Line
            }
            _ => Effect::Nothing,
        }
    }

    /// The rows of the table being read, when the innermost block is one, or a cell of one.
    fn table(&mut self) -> Option<&mut Vec<DraftRow>> {
        self.open
            .iter_mut()
            .rev()
            .filter(|open| open.effect.is_container())
            .find(|open| !matches!(open.effect, Effect::Cell(_)))
            .and_then(|open| match &mut open.effect {
                Effect::Table(rows, _) => Some(rows),
                _ => None,
            })
    }

    /// The text being read is a table cell's.
    fn in_cell(&self) -> bool {
        self.open
            .iter()
            .rfind(|open| open.effect.is_container())
            .is_some_and(|open| matches!(open.effect, Effect::Cell(_)))
    }

    /// A row or a cell of the table being read. One still open ends where the next starts.
    fn table_part(&mut self, name: &str) -> Effect {
        let table = self
            .open
            .iter()
            .rposition(|open| matches!(open.effect, Effect::Table(..)));
        let cell = self
            .open
            .iter()
            .rposition(|open| matches!(open.effect, Effect::Cell(_)));
        if let Some(cell) = cell.filter(|cell| table.is_some_and(|table| *cell > table)) {
            self.close_to(cell);
        }
        self.flush();
        if name == "tr" {
            if let Some(rows) = self.table() {
                rows.push(Vec::new());
            }
            return Effect::Nothing;
        }
        let before = self.look.clone();
        self.look.style.bold |= name == "th";
        Effect::Cell(before)
    }

    /// The block of code being read, if any.
    fn code(&mut self) -> Option<&mut CodeText> {
        self.open
            .iter_mut()
            .rev()
            .find_map(|open| match &mut open.effect {
                Effect::Code(code) => Some(code),
                _ => None,
            })
    }

    fn inline(&mut self, change: impl FnOnce(&mut Look)) -> Effect {
        let before = self.look.clone();
        change(&mut self.look);
        Effect::Inline(before)
    }

    fn span(&mut self, tag: &Tag) -> Effect {
        // A spoiler in a spoiler opens with the outer one.
        let Some(reason) = attribute(tag, "data-mx-spoiler").filter(|_| self.look.spoiler.is_none())
        else {
            return Effect::Nothing;
        };
        let index = self.spoilers;
        self.spoilers = self.spoilers.saturating_add(1);
        let reason = reason.trim();
        let reason = (!reason.is_empty()).then(|| reason.into());
        self.inline(|look| look.spoiler = Some(Spoiler { index, reason }))
    }

    /// A list item. One with no list around it is only a line.
    fn item(&mut self) -> Effect {
        // `<li>one<li>two`: the second closes the first.
        let innermost = self
            .open
            .iter()
            .rposition(|open| open.effect.is_container());
        if let Some(at) = innermost
            && matches!(self.open.get(at), Some(Open { effect: Effect::Item(_), .. }))
        {
            self.close_to(at);
        } else {
            self.close_paragraph();
        }
        self.flush();
        let in_list = self
            .open
            .iter()
            .rfind(|open| open.effect.is_container())
            .is_some_and(|open| matches!(open.effect, Effect::List(..)));
        if in_list {
            Effect::Item(std::mem::take(&mut self.blocks))
        } else {
            Effect::Line
        }
    }

    fn end(&mut self, name: &str) {
        if let Some((dropped, open)) = &mut self.dropping {
            if name == dropped {
                *open = open.saturating_sub(1);
                if *open == 0 {
                    self.dropping = None;
                }
            }
            return;
        }
        if self.too_deep > 0 {
            self.too_deep = self.too_deep.saturating_sub(1);
            return;
        }
        let mut found = None;
        for (at, open) in self.open.iter().enumerate().rev() {
            if open.name == name {
                found = Some(at);
                break;
            }
            // Only the end of a container reaches out of another one.
            let closes_containers = matches!(
                name,
                "blockquote" | "ul" | "ol" | "li" | "pre" | "table" | "tr" | "td" | "th"
            );
            if open.effect.is_container() && !closes_containers {
                break;
            }
        }
        if let Some(at) = found
            && !self.end_mark_across_lines(at)
        {
            self.close_to(at);
        }
    }

    /// `<b>one<p>two</b>three`: the mark at `at` ends, and the paragraph opened in it goes on.
    /// `false` when that is not the case.
    fn end_mark_across_lines(&mut self, at: usize) -> bool {
        let mut inside = self.open.iter().skip(at.saturating_add(1)).peekable();
        if inside.peek().is_none() || !inside.all(|open| matches!(open.effect, Effect::Line)) {
            return false;
        }
        let Some(open) = self.open.get_mut(at) else {
            return false;
        };
        match std::mem::replace(&mut open.effect, Effect::Nothing) {
            Effect::Inline(before) => {
                self.look = before;
                true
            }
            other => {
                open.effect = other;
                false
            }
        }
    }

    /// Close every open tag from the innermost out to the one at `at`.
    fn close_to(&mut self, at: usize) {
        while self.open.len() > at {
            let Some(open) = self.open.pop() else { return };
            self.close(open.effect);
        }
    }

    fn close(&mut self, effect: Effect) {
        match effect {
            Effect::Nothing => {}
            Effect::Line => self.flush(),
            Effect::Heading => {
                self.flush();
                self.heading = None;
            }
            Effect::Inline(before) => self.look = before,
            Effect::Quote(outer) => {
                self.flush();
                let quoted = std::mem::replace(&mut self.blocks, outer);
                if !quoted.is_empty() {
                    self.blocks.push(Draft::Quote(quoted));
                }
            }
            Effect::Item(outer) => {
                self.flush();
                let item = std::mem::replace(&mut self.blocks, outer);
                let list = self.open.iter_mut().rev().find_map(|open| {
                    match &mut open.effect {
                        Effect::List(_, items, _) => Some(items),
                        _ => None,
                    }
                });
                if let Some(items) = list {
                    items.push(item);
                }
            }
            Effect::List(start, mut items, outer) => {
                self.flush();
                let stray = std::mem::replace(&mut self.blocks, outer);
                if !stray.is_empty() {
                    items.push(stray);
                }
                if !items.is_empty() {
                    self.blocks.push(Draft::List(start, items));
                }
            }
            Effect::Cell(before) => {
                self.look = before;
                let mut cell = std::mem::take(&mut self.runs);
                trim_end(&mut cell);
                if let Some(rows) = self.table() {
                    match rows.last_mut() {
                        Some(row) => row.push(cell),
                        None => rows.push(vec![cell]),
                    }
                }
            }
            Effect::Table(rows, outer) => {
                self.flush();
                let stray = std::mem::replace(&mut self.blocks, outer);
                self.blocks.extend(stray);
                self.blocks.extend(table_blocks(rows));
            }
            Effect::Code(CodeText { language, code }) => {
                let code = code.strip_prefix('\n').unwrap_or(&code);
                let code = code.strip_suffix('\n').unwrap_or(code);
                if !code.trim().is_empty() {
                    self.blocks.push(Draft::Code(CodeBlock {
                        language,
                        code: code.into(),
                    }));
                }
            }
        }
    }

    /// A paragraph ends where the next block starts, with its end tag or without.
    fn close_paragraph(&mut self) {
        let paragraph = self
            .open
            .iter()
            .enumerate()
            .rev()
            .take_while(|(_, open)| !open.effect.is_container())
            .find(|(_, open)| open.name == "p")
            .map(|(at, _)| at);
        if let Some(at) = paragraph {
            self.close_to(at);
        }
    }

    fn break_line(&mut self) {
        if self.dropping.is_some() {
            return;
        }
        if let Some(code) = self.code() {
            code.code.push('\n');
            return;
        }
        trim_end(&mut self.runs);
        self.push("\n");
    }

    fn text(&mut self, text: &str) {
        if self.dropping.is_some() {
            return;
        }
        if let Some(code) = self.code() {
            code.code.push_str(text);
            return;
        }
        // As in a browser, white space of any length is one space, and none at all where a
        // line starts.
        let mut after_space = self
            .runs
            .last()
            .is_none_or(|run| run.text.ends_with([' ', '\n']));
        let mut piece = String::with_capacity(text.len());
        for c in text.chars() {
            if c.is_ascii_whitespace() {
                if !after_space {
                    piece.push(' ');
                }
                after_space = true;
            } else if !c.is_control() {
                piece.push(c);
                after_space = false;
            }
        }
        self.push(&piece);
    }

    /// A custom emoji, or a picture Photon does not fetch: what it stands for.
    fn picture(&mut self, tag: &Tag) {
        if self.code().is_some() {
            // Code is text alone.
            if let Some(alt) = attribute(tag, "alt").or_else(|| attribute(tag, "title")) {
                self.text(&alt);
            }
            return;
        }
        match emoticon::read(tag, &mut self.emoticons) {
            Some(emoticon::Found {
                says,
                picture: Some(emoticon),
            }) => self.runs.push(DraftRun {
                text: says,
                look: self.look.clone(),
                emoticon: Some(emoticon),
            }),
            Some(found) => self.text(&found.says),
            None => {}
        }
    }

    /// Add `text` to the line as it is.
    fn push(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        match self.runs.last_mut() {
            Some(last) if last.look == self.look && last.emoticon.is_none() => last.text.push_str(text),
            _ => self.runs.push(DraftRun {
                text: text.to_owned(),
                look: self.look.clone(),
                emoticon: None,
            }),
        }
    }

    /// End the line being read: a paragraph, or the heading's text.
    fn flush(&mut self) {
        let mut runs = std::mem::take(&mut self.runs);
        trim_end(&mut runs);
        if runs.iter().all(|run| run.text.trim().is_empty()) {
            return;
        }
        self.blocks.push(match self.heading {
            Some(level) => Draft::Heading(level.clamp(1, 6), runs),
            None => Draft::Paragraph(runs),
        });
    }

    fn finish(mut self) -> Vec<Draft> {
        self.close_to(0);
        self.flush();
        self.blocks
    }
}

/// Whether the tag `name` starts a block of its own, that is no part of a table.
fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div" | "pre" | "details" | "summary" | "table" | "caption" | "tr" | "dl" | "dt"
            | "dd" | "section" | "article" | "header" | "footer" | "figure" | "figcaption"
            | "address" | "center" | "blockquote" | "ul" | "ol" | "li" | "h1" | "h2" | "h3"
            | "h4" | "h5" | "h6"
    )
}

/// The table whose rows are `rows`, each made as long as the longest. A table too large to draw
/// is a paragraph for each row, with bars between its cells; one with no words is nothing.
fn table_blocks(mut rows: Vec<DraftRow>) -> Vec<Draft> {
    rows.retain(|row| row.iter().any(|cell| !cell.is_empty()));
    let columns = rows.iter().map(Vec::len).max().unwrap_or_default();
    if columns == 0 {
        return Vec::new();
    }
    if columns > Table::MAX_COLUMNS || rows.len().saturating_mul(columns) > Table::MAX_CELLS {
        return rows.into_iter().map(barred).collect();
    }
    for row in &mut rows {
        row.resize_with(columns, Vec::new);
    }
    vec![Draft::Table(rows)]
}

/// A table's row as one line, so that its columns do not run together.
fn barred(row: DraftRow) -> Draft {
    let mut line: Vec<DraftRun> = Vec::new();
    for cell in row {
        if !line.is_empty() {
            line.push(DraftRun {
                text: " | ".to_owned(),
                look: Look::default(),
                emoticon: None,
            });
        }
        line.extend(cell);
    }
    Draft::Paragraph(line)
}

/// Drop the white space a line ends with.
fn trim_end(runs: &mut Vec<DraftRun>) {
    while let Some(last) = runs.last_mut() {
        let kept = last.text.trim_end_matches([' ', '\n']).len();
        last.text.truncate(kept);
        if !last.text.is_empty() {
            return;
        }
        runs.pop();
    }
}

fn attribute(tag: &Tag, name: &str) -> Option<String> {
    tag.attrs
        .iter()
        .find(|Attribute { name: found, .. }| &*found.local == name)
        .map(|attribute| attribute.value.to_string())
}

/// What a `code` tag says it is written in, by its `language-` class.
fn language(tag: &Tag) -> Option<Arc<str>> {
    /// A name any longer is not one.
    const LONGEST: usize = 32;
    attribute(tag, "class")?
        .split_ascii_whitespace()
        .find_map(|class| class.strip_prefix("language-"))
        .filter(|name| !name.is_empty() && name.len() <= LONGEST)
        .map(Into::into)
}

/// What a link to `href` is: a person, an address Photon opens, or nothing.
fn run_link(href: &str) -> Option<RunLink> {
    let href = href.trim();
    if let Some(person) = links::person(href) {
        return Some(RunLink::Mention(MentionTarget::User(UserId::new(person))));
    }
    links::is_safe(href).then(|| RunLink::Address(href.into()))
}

/// Whether the message's plain body shows this block just as well: words with no marks, and
/// links that read as the address they open. Mentions count, as the plain body has them too.
fn is_plain(block: &Draft) -> bool {
    let Draft::Paragraph(runs) = block else {
        return false;
    };
    runs.iter().all(|run| {
        let Look {
            style,
            link,
            spoiler,
        } = &run.look;
        let link_shows = match link {
            Some(RunLink::Address(href)) => **href == *run.text,
            Some(RunLink::Disguised { .. }) => false,
            Some(RunLink::Mention(_)) | None => true,
        };
        run.emoticon.is_none()
            && *style == TextStyle::default()
            && spoiler.is_none()
            && link_shows
    })
}

/// Put `prefix` in front of the message's first words, on their line when they start one.
fn put_first(blocks: &mut Vec<Draft>, prefix: &str) {
    let run = DraftRun {
        text: prefix.to_owned(),
        look: Look::default(),
        emoticon: None,
    };
    match blocks.first_mut() {
        Some(Draft::Paragraph(runs)) => runs.insert(0, run),
        _ => blocks.insert(0, Draft::Paragraph(vec![run])),
    }
}

/// The blocks to draw. `room` is whether an `@room` is still to be marked.
///
/// Recursion is safe: [`State`] nests blocks no deeper than [`FormattedBody::MAX_DEPTH`].
fn finish_blocks(blocks: Vec<Draft>, room: &mut bool) -> Arc<[Block]> {
    blocks
        .into_iter()
        .map(|block| match block {
            Draft::Paragraph(runs) => Block::Paragraph(finish_runs(runs, room)),
            Draft::Heading(level, runs) => Block::Heading {
                level,
                text: finish_runs(runs, room),
            },
            Draft::Code(code) => Block::Code(code),
            Draft::Quote(blocks) => Block::Quote(finish_blocks(blocks, room)),
            Draft::List(start, items) => Block::List {
                start,
                items: items
                    .into_iter()
                    .map(|item| finish_blocks(item, room))
                    .collect(),
            },
            Draft::Rule => Block::Rule,
            Draft::Table(rows) => Block::Table(Table {
                rows: rows
                    .into_iter()
                    .map(|row| {
                        row.into_iter()
                            .map(|cell| finish_runs(cell, room))
                            .collect()
                    })
                    .collect(),
            }),
        })
        .collect()
}

/// The runs to draw, with addresses in plain text made links and `@room` marked.
fn finish_runs(runs: Vec<DraftRun>, room: &mut bool) -> Arc<[TextRun]> {
    let mut done = Vec::with_capacity(runs.len());
    for DraftRun {
        text,
        look,
        emoticon,
    } in runs
    {
        // The words of an emoji are its name, in which no address or `@room` counts.
        let whole = emoticon.is_some() || look.link.is_some() || look.style.code;
        let mut add = |piece: &str, link: Option<RunLink>| {
            if !piece.is_empty() {
                done.push(TextRun {
                    text: piece.into(),
                    style: look.style,
                    link,
                    spoiler: look.spoiler.clone(),
                    emoticon: emoticon.clone(),
                });
            }
        };
        if whole {
            add(&text, look.link.clone());
            continue;
        }
        let mut at = 0;
        for (start, end, link) in found_links(&text, room) {
            add(text.get(at..start).unwrap_or_default(), None);
            add(text.get(start..end).unwrap_or_default(), Some(link));
            at = end;
        }
        add(text.get(at..).unwrap_or_default(), None);
    }
    link_disguise::mark(&mut done);
    done.into()
}

/// The addresses in `text`, and its first `@room` when `room`, by place.
fn found_links(text: &str, room: &mut bool) -> Vec<(usize, usize, RunLink)> {
    let mut found: Vec<_> = links::link_spans(text)
        .into_iter()
        .map(|link| (link.start, link.end, RunLink::Address(link.href)))
        .collect();
    if *room && let Some((start, end)) = room_mention(text) {
        let free = found.iter().all(|(from, to, _)| end <= *from || start >= *to);
        if free {
            *room = false;
            found.push((start, end, RunLink::Mention(MentionTarget::Room)));
            found.sort_by_key(|(start, ..)| *start);
        }
    }
    found
}

/// Where `@room` stands on its own in `text`.
fn room_mention(text: &str) -> Option<(usize, usize)> {
    text.match_indices(ROOM).find_map(|(start, word)| {
        let end = start.checked_add(word.len())?;
        let before = text.get(..start)?.chars().next_back();
        let after = text.get(end..)?.chars().next();
        let apart = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        (apart(before) && apart(after)).then_some((start, end))
    })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::literal_string_with_formatting_args,
        reason = "`{b:text}` is how these tests write a bold run"
    )]
    #![allow(clippy::arithmetic_side_effects, clippy::expect_used, clippy::indexing_slicing)]

    use super::*;

    /// The tree in short: `p(..)`, `h1(..)`, `quote[..]`, `ul[..]`, `ol3[..]` with items split
    /// by `;`, `code rust(..)`, `rule`, `table[a | b; c | d]`. A run with marks is `{marks:text}`.
    fn read(html: &str) -> String {
        parse(html, false, "").map_or_else(|| "plain".to_owned(), |body| short(&body.blocks))
    }

    fn short(blocks: &[Block]) -> String {
        let all: Vec<String> = blocks
            .iter()
            .map(|block| match block {
                Block::Paragraph(runs) => format!("p({})", line(runs)),
                Block::Heading { level, text } => format!("h{level}({})", line(text)),
                Block::Code(CodeBlock { language, code }) => {
                    format!("code {}({code})", language.as_deref().unwrap_or("-"))
                }
                Block::Quote(blocks) => format!("quote[{}]", short(blocks)),
                Block::List { start, items } => {
                    let items: Vec<String> = items.iter().map(|item| short(item)).collect();
                    let kind = start.map_or_else(|| "ul".to_owned(), |first| format!("ol{first}"));
                    format!("{kind}[{}]", items.join("; "))
                }
                Block::Rule => "rule".to_owned(),
                Block::Table(Table { rows }) => {
                    let rows: Vec<String> = rows
                        .iter()
                        .map(|row| {
                            let cells: Vec<String> = row.iter().map(|cell| line(cell)).collect();
                            cells.join(" | ")
                        })
                        .collect();
                    format!("table[{}]", rows.join("; "))
                }
            })
            .collect();
        all.join(" ")
    }

    fn line(runs: &[TextRun]) -> String {
        runs.iter()
            .map(|run| {
                let mut marks = String::new();
                let style = run.style;
                for (on, mark) in [
                    (style.bold, "b"),
                    (style.italic, "i"),
                    (style.strikethrough, "s"),
                    (style.underline, "u"),
                    (style.code, "c"),
                ] {
                    if on {
                        marks.push_str(mark);
                    }
                }
                match &run.link {
                    Some(RunLink::Address(href)) => marks.extend(["<", href, ">"]),
                    Some(RunLink::Disguised { href, says }) => {
                        marks.extend(["<", href, " not ", says, ">"]);
                    }
                    Some(RunLink::Mention(MentionTarget::User(user))) => {
                        marks.push_str(user.as_str());
                    }
                    Some(RunLink::Mention(MentionTarget::Room)) => marks.push_str("@room"),
                    Some(RunLink::Mention(MentionTarget::Group(_))) => marks.push_str("@group"),
                    Some(RunLink::Mention(MentionTarget::Emoji(_))) => marks.push_str(":emoji:"),
                    Some(RunLink::Mention(MentionTarget::OtherRoom(room))) => {
                        marks.push_str(room.as_str());
                    }
                    None => {}
                }
                if let Some(Spoiler { index, reason }) = &run.spoiler {
                    marks.extend(["?", &index.to_string(), reason.as_deref().unwrap_or("")]);
                }
                if marks.is_empty() {
                    run.text.to_string()
                } else {
                    format!("{{{marks}:{}}}", run.text)
                }
            })
            .collect()
    }

    #[test]
    fn marks_in_a_line_combine_and_end() {
        assert_eq!(
            read("a <strong>b <em>c</em></strong> <del>d</del> <u>e</u> <code>f</code>"),
            "p(a {b:b }{bi:c} {s:d} {u:e} {c:f})"
        );
    }

    #[test]
    fn what_the_plain_body_shows_as_well_has_no_tree() {
        assert_eq!(read("hello<br>there"), "plain");
        assert_eq!(read("<p>one</p>\n<p>two</p>"), "plain");
        assert_eq!(
            read("<a href=\"https://matrix.to/#/@bob:example.org\">Bob</a>: hi"),
            "plain"
        );
        assert_eq!(
            read("<a href=\"https://a.org\">https://a.org</a>"),
            "plain"
        );
        assert_eq!(read(""), "plain");
        assert_eq!(read("<script>x</script>"), "plain");
    }

    #[test]
    fn element_s_blocks_are_read() {
        assert_eq!(
            read("<h2>Plan</h2>\n<ol start=\"3\">\n<li>one</li>\n<li>two\n<ul>\n<li>deep</li>\n</ul>\n</li>\n</ol>\n<hr />\n<blockquote>\n<p>said <b>so</b></p>\n</blockquote>\n<p>end</p>"),
            "h2(Plan) ol3[p(one); p(two) ul[p(deep)]] rule quote[p(said {b:so})] p(end)"
        );
    }

    #[test]
    fn code_keeps_its_white_space_and_language() {
        assert_eq!(
            read("<pre><code class=\"language-rust\">fn a() {\n    &lt;b&gt;x&lt;/b&gt;\n}\n</code></pre>"),
            "code rust(fn a() {\n    <b>x</b>\n})"
        );
        assert_eq!(read("<pre>a<br>b <b>c</b></pre>"), "code -(a\nb c)");
    }

    #[test]
    fn white_space_is_a_browser_s() {
        assert_eq!(
            read("<p>\n  a\n  <b> b</b> <br/>\n c </p>\n\n"),
            "p(a {b:b}\nc)"
        );
        assert_eq!(read("<b>a&nbsp;b</b>"), "p({b:a\u{a0}b})");
    }

    #[test]
    fn a_link_opens_only_what_photon_opens() {
        assert_eq!(
            read("<a href=\"https://a.org\">here</a>"),
            "p({<https://a.org>:here})"
        );
        for href in [
            "javascript:alert(1)",
            " java\nscript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,x",
            "/relative",
            "",
        ] {
            assert_eq!(
                read(&format!("<b>x</b> <a href=\"{href}\">here</a>")),
                "p({b:x} here)",
                "{href}"
            );
        }
    }

    #[test]
    fn addresses_in_the_text_and_people_are_linked_but_not_in_code() {
        assert_eq!(
            read("<b>see</b> https://a.org, <code>https://b.org</code>"),
            "p({b:see} {<https://a.org>:https://a.org}, {c:https://b.org})"
        );
        assert_eq!(
            read("<b>x</b> <a href=\"https://matrix.to/#/%40bob%3Aexample.org?via=a.org\">Bob</a>"),
            "p({b:x} {@bob:example.org:Bob})"
        );
        assert_eq!(
            read("<b>x</b> <a href=\"matrix:u/bob:example.org\">Bob</a>"),
            "p({b:x} {@bob:example.org:Bob})"
        );
        // A link to a room is an address like any other.
        assert_eq!(
            read("<b>x</b> <a href=\"https://matrix.to/#/!r:example.org\">room</a>"),
            "p({b:x} {<https://matrix.to/#/!r:example.org>:room})"
        );
    }

    #[test]
    fn a_room_mention_is_marked_once_and_only_when_it_notifies() {
        let html = "<b>x@rooms</b> @room and @room";
        let marked = parse(html, true, "").expect("a tree");
        assert_eq!(
            short(&marked.blocks),
            "p({b:x@rooms} {@room:@room} and @room)"
        );
        assert_eq!(read(html), "p({b:x@rooms} @room and @room)");
    }

    #[test]
    fn a_spoiler_covers_all_it_holds() {
        assert_eq!(
            read("<span data-mx-spoiler=\"plot\">he <b>dies</b></span> <span data-mx-spoiler>x</span>"),
            "p({?0plot:he }{b?0plot:dies} {?1:x})"
        );
        // Code in one stays in it.
        assert_eq!(
            read("<span data-mx-spoiler><pre>secret</pre></span>"),
            "p({?0:secret})"
        );
    }

    #[test]
    fn what_the_tree_has_no_word_for_keeps_its_text() {
        assert_eq!(
            read("<marquee>a</marquee> <font color=\"red\">b</font> <img alt=\":cat:\" src=\"mxc://a/b\"> 2<sup>10</sup> <i>c</i>"),
            "p(a b :cat: 2^10 {i:c})"
        );
        assert_eq!(
            read("<mx-reply><blockquote>old</blockquote></mx-reply><style>p{}</style><b>new</b><!-- c -->"),
            "p({b:new})"
        );
    }

    #[test]
    fn a_table_keeps_its_rows_and_columns() {
        assert_eq!(
            read(
                "<table>\n<thead><tr><th>a</th><th>b</th></tr></thead>\n<tbody>\n<tr><td>1</td>\
                 <td><i>2</i></td></tr>\n<tr><td>3</td></tr></tbody></table>c"
            ),
            "table[{b:a} | {b:b}; 1 | {i:2}; 3 | ] p(c)"
        );
        // Without the end tags that HTML lets one leave out.
        assert_eq!(
            read("<table><tr><td>a<td><b>b<tr><td>c<td>d</table>e"),
            "table[a | {b:b}; c | d] p(e)"
        );
        // Cells with no row around them are a row, and an empty table is nothing.
        assert_eq!(read("<table><td>a</td><td>b</td></table>"), "table[a | b]");
        assert_eq!(read("<table><tr><td> </td></tr></table>x"), "plain");
        assert_eq!(read("<td>a</td><td>b</td> <b>c</b>"), "p(ab {b:c})");
    }

    #[test]
    fn a_cell_holds_text_alone_and_what_is_between_cells_goes_first() {
        assert_eq!(
            read("<table><caption>Sizes</caption><tr>oops<td><p>a</p><p>b</p></td></tr></table>"),
            "p(Sizes) p(oops) table[a\nb]"
        );
        assert_eq!(
            read("<table><tr><td><ul><li>a</li><li>b</li></ul></td><td>c</td></tr></table>"),
            "table[a\nb | c]"
        );
        assert_eq!(
            read("<blockquote><table><tr><td>a</blockquote>b"),
            "quote[table[a]] p(b)"
        );
    }

    #[test]
    fn a_table_too_large_to_draw_is_a_line_for_each_row() {
        let wide = format!("<table><tr>{}</tr></table>", "<td>x</td>".repeat(31));
        assert_eq!(read(&wide), "plain", "words and bars are the plain body's too");
        let long = format!(
            "<table>{}</table>",
            "<tr><td>a</td><td><b>b</b></td></tr>".repeat(501)
        );
        assert!(read(&long).starts_with("p(a | {b:b}) p(a | {b:b})"));
        let fits = format!("<table>{}</table>", "<tr><td>a<td>b</tr>".repeat(500));
        assert!(read(&fits).starts_with("table["));
    }

    #[test]
    fn broken_html_is_still_read() {
        assert_eq!(read("<b>a<p>b</b>c"), "p({b:a}) p({b:b}c)");
        assert_eq!(read("<ul><li>a<li>b</ul>c"), "ul[p(a); p(b)] p(c)");
        assert_eq!(read("<li>a</li><li>b</li><b>c"), "p(a) p(b) p({b:c})");
        assert_eq!(read("</b></p></blockquote><i>a"), "p({i:a})");
        assert_eq!(read("<blockquote>a</p></div>b"), "quote[p(ab)]");
        assert_eq!(read("<ul>stray</ul>"), "ul[p(stray)]");
        assert_eq!(read("<mx-reply>never closed <b>x</b>"), "plain");
    }

    #[test]
    fn an_emote_starts_with_its_sender() {
        let short = |html| short(&parse(html, false, "* Bob ").expect("a tree").blocks);
        assert_eq!(short("<b>waves</b>"), "p(* Bob {b:waves})");
        assert_eq!(short("<pre>x</pre>"), "p(* Bob ) code -(x)");
    }

    fn depth(blocks: &[Block]) -> usize {
        blocks
            .iter()
            .map(|block| match block {
                Block::Quote(blocks) => depth(blocks) + 1,
                Block::List { items, .. } => {
                    items.iter().map(|item| depth(item)).max().unwrap_or(0) + 1
                }
                _ => 1,
            })
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn nesting_without_end_stops_at_the_limit_and_keeps_the_text() {
        for tag in [
            "blockquote", "div", "b", "ul><li", "span data-mx-spoiler", "table><tr><td", "table",
        ] {
            let html = format!("{}deep <i>x</i>", format!("<{tag}>").repeat(20_000));
            let body = parse(&html, false, "");
            if let Some(body) = body {
                assert!(depth(&body.blocks) <= FormattedBody::MAX_DEPTH + 1, "{tag}");
                let mut text = String::new();
                body.for_each_run(&mut |run| text.push_str(&run.text));
                assert_eq!(text, "deep x", "{tag}");
            }
        }
    }

    /// Tags, text and rubbish in any order: reading it never panics, and whatever comes out
    /// keeps the promises the GUI relies on.
    #[test]
    fn random_html_always_gives_a_tree_that_is_safe_to_draw() {
        const PIECES: [&str; 52] = [
            "<b>", "</b>", "<i>", "</i>", "<p>", "</p>", "<div>", "</div>", "<ul>", "</ul>",
            "<ol start=\"-4\">", "<ol start=99999999999>", "</ol>", "<li>", "</li>",
            "<blockquote>", "</blockquote>", "<pre>", "</pre>", "<code class=\"language-\">",
            "<code>", "</code>", "<h1>", "<h6>", "</h1>", "</h6>", "<hr>", "<br>", "<table>",
            "<td>", "</td>", "</table>", "<tr>", "</tr>", "<th>", "<caption>", "<span data-mx-spoiler=x>", "</span>",
            "<a href=\"https://a.org/x\">", "<a href=\"javascript:x\">", "</a>", "<mx-reply>",
            "</mx-reply>", "<", ">", "&", "&#x202e;", "\0", " \n\t", "text @room www.b.org ",
            "é🎉", "\"'=/",
        ];
        // xorshift: the same run every time.
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed % u64::try_from(below).expect("small")).expect("small")
        };
        for _ in 0..20_000 {
            let html: String = (0..next(40)).map(|_| PIECES[next(PIECES.len())]).collect();
            let Some(body) = parse(&html, true, "") else {
                continue;
            };
            assert!(!body.blocks.is_empty(), "{html}");
            assert!(depth(&body.blocks) <= FormattedBody::MAX_DEPTH + 1, "{html}");
            body.for_each_run(&mut |run| {
                assert!(!run.text.is_empty(), "{html}");
                assert!(!run.text.contains('\0'), "{html}");
                if let Some(RunLink::Address(href)) = &run.link {
                    assert!(links::is_safe(href), "{html}");
                }
            });
        }
    }
}
