//! The HTML of a message typed as Markdown.
//!
//! The plain body stays as typed, Markdown and all, as Element does: it is what an edit starts
//! from. The HTML goes beside it only when the Markdown says something: a message of plain
//! words is sent as plain text.

use pulldown_cmark::CodeBlockKind;
use pulldown_cmark::CowStr;
use pulldown_cmark::Event;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::Tag;
use pulldown_cmark::TagEnd;

/// A piece of the body that is not Markdown, such as a mention: the bytes `start..end`, and
/// the HTML it becomes, or `None` for its own text.
#[derive(Debug)]
pub struct Verbatim {
    pub start: usize,
    pub end: usize,
    pub html: Option<String>,
}

/// HTML tags that Markdown has no sign for and that may be typed, as in Element. Any other tag
/// is sent as the words typed.
const TYPED_TAGS: [&str; 6] = ["<u>", "</u>", "<sub>", "</sub>", "<sup>", "</sup>"];

/// The HTML of `body`, or `None` when it has no Markdown in it. `mentions` are in body order
/// and apart.
#[must_use]
pub fn html(body: &str, mentions: Vec<Verbatim>) -> Option<String> {
    let kept = with_addresses(body, mentions);
    let marked = Marked::new(body, kept)?;
    let mut writer = Writer::new(&marked);
    let parser = Parser::new_ext(
        &marked.source,
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES,
    );
    for event in parser {
        writer.take(event);
    }
    let Writer {
        events,
        formatted,
        has_text,
        blocks,
        other_blocks,
        backslashes,
        ..
    } = writer;
    // `\*` typed to mean a star: the plain body still has the backslash, the HTML does not.
    let escaped = backslashes < body.matches('\\').count();
    if !has_text || !(formatted || escaped) {
        return None;
    }
    let mut html = String::with_capacity(body.len().saturating_mul(2));
    pulldown_cmark::html::push_html(&mut html, events.into_iter());
    let html = html.trim_end();
    // One paragraph needs no tag of its own, and clients draw it tighter without.
    let bare = (blocks == 1 && other_blocks == 0)
        .then(|| html.strip_prefix("<p>")?.strip_suffix("</p>"))
        .flatten();
    Some(bare.unwrap_or(html).to_owned())
}

/// `mentions` and the web addresses in `body` between them: `_` in an address is no emphasis.
fn with_addresses(body: &str, mentions: Vec<Verbatim>) -> Vec<Verbatim> {
    let mut kept = mentions;
    for (middle, _) in body.match_indices("://") {
        let before = body.get(..middle).unwrap_or_default();
        let Some(scheme) = ["https", "http"]
            .into_iter()
            .find(|scheme| before.ends_with(scheme))
        else {
            continue;
        };
        let start = middle.saturating_sub(scheme.len());
        // Markdown's own `<https://…>` needs no help.
        if before.get(..start).is_some_and(|text| text.ends_with('<')) {
            continue;
        }
        let rest = body.get(start..).unwrap_or_default();
        let length = rest
            .find(|c: char| c.is_whitespace() || "<>\"`()[]*~|\\".contains(c))
            .unwrap_or(rest.len());
        let address = rest.get(..length).unwrap_or_default().trim_end_matches('_');
        let end = start.saturating_add(address.len());
        if kept.iter().all(|k| end <= k.start || start >= k.end) {
            kept.push(Verbatim {
                start,
                end,
                html: None,
            });
        }
    }
    kept.sort_by_key(|k| k.start);
    kept
}

/// The body with each verbatim piece swapped for a mark no Markdown rule reads: its number
/// between two of a character the body does not have.
struct Marked<'a> {
    source: String,
    mark: char,
    /// Each piece's text and its HTML.
    pieces: Vec<(&'a str, Option<String>)>,
}

impl<'a> Marked<'a> {
    /// `None` when the body uses every character set aside for private use.
    fn new(body: &'a str, kept: Vec<Verbatim>) -> Option<Self> {
        let mark = ('\u{E000}'..='\u{F8FF}').find(|c| !body.contains(*c))?;
        let mut source = String::with_capacity(body.len());
        let mut pieces = Vec::with_capacity(kept.len());
        let mut at = 0;
        for Verbatim { start, end, html } in kept {
            source.push_str(body.get(at..start).unwrap_or_default());
            source.push(mark);
            source.push_str(&pieces.len().to_string());
            source.push(mark);
            pieces.push((body.get(start..end).unwrap_or_default(), html));
            at = end;
        }
        source.push_str(body.get(at..).unwrap_or_default());
        Some(Self {
            source,
            mark,
            pieces,
        })
    }

    /// `text` cut at its marks: words as they are, and the pieces the marks stand for.
    fn split<'t>(&self, text: &'t str) -> Vec<Part<'t, '_>> {
        text.split(self.mark)
            .enumerate()
            .filter_map(|(at, part)| {
                if at.is_multiple_of(2) {
                    return (!part.is_empty()).then_some(Part::Words(part));
                }
                let (text, html) = self.pieces.get(part.parse::<usize>().ok()?)?;
                Some(Part::Piece(text, html.as_deref()))
            })
            .collect()
    }

    /// `text` as it was typed.
    fn typed(&self, text: &str) -> CowStr<'static> {
        self.split(text)
            .into_iter()
            .map(|part| match part {
                Part::Words(text) | Part::Piece(text, _) => text,
            })
            .collect::<String>()
            .into()
    }
}

enum Part<'t, 'm> {
    Words(&'t str),
    Piece(&'m str, Option<&'m str>),
}

/// Turns the parser's events into the ones to write as HTML.
struct Writer<'m> {
    marked: &'m Marked<'m>,
    events: Vec<Event<'static>>,
    /// Something in the message is more than plain words.
    formatted: bool,
    has_text: bool,
    /// Blocks at the top, and how many of them are not paragraphs.
    blocks: usize,
    other_blocks: usize,
    /// Backslashes left in the text.
    backslashes: usize,
    depth: usize,
    in_code: bool,
}

impl<'m> Writer<'m> {
    const fn new(marked: &'m Marked<'m>) -> Self {
        Self {
            marked,
            events: Vec::new(),
            formatted: false,
            has_text: false,
            blocks: 0,
            other_blocks: 0,
            backslashes: 0,
            depth: 0,
            in_code: false,
        }
    }

    fn take(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.text(&text),
            Event::Code(code) => {
                self.formatted = true;
                self.has_text = true;
                let code = self.marked.typed(&code);
                self.count(&code);
                self.events.push(Event::Code(code));
            }
            // A line typed is a line sent.
            Event::SoftBreak | Event::HardBreak => {
                self.events.push(Event::InlineHtml("<br>".into()));
            }
            Event::Rule => {
                self.formatted = true;
                self.top_block(false);
                self.events.push(Event::Rule);
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                if TYPED_TAGS.contains(&&*html) {
                    self.formatted = true;
                    self.events.push(Event::InlineHtml(html.into_static()));
                } else {
                    self.text(&html);
                }
            }
            // Extensions that are not turned on.
            Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::FootnoteReference(_)
            | Event::TaskListMarker(_) => {}
        }
    }

    const fn top_block(&mut self, paragraph: bool) {
        if self.depth == 0 {
            self.blocks = self.blocks.saturating_add(1);
            if !paragraph {
                self.other_blocks = self.other_blocks.saturating_add(1);
            }
        }
    }

    fn count(&mut self, text: &str) {
        self.backslashes = self.backslashes.saturating_add(text.matches('\\').count());
    }

    fn start(&mut self, tag: Tag<'_>) {
        let marked = self.marked;
        let plain = matches!(tag, Tag::Paragraph | Tag::HtmlBlock);
        self.formatted |= !plain;
        self.top_block(plain);
        self.depth = self.depth.saturating_add(1);
        let tag = match tag {
            Tag::HtmlBlock => Tag::Paragraph,
            Tag::CodeBlock(kind) => {
                self.in_code = true;
                Tag::CodeBlock(match kind {
                    CodeBlockKind::Fenced(language) => {
                        CodeBlockKind::Fenced(marked.typed(&language))
                    }
                    CodeBlockKind::Indented => CodeBlockKind::Indented,
                })
            }
            // A picture by its address is a link: clients show no picture from the web.
            Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }
            | Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            } => Tag::Link {
                link_type,
                dest_url: marked.typed(&dest_url),
                title: marked.typed(&title),
                id: id.into_static(),
            },
            other => other.into_static(),
        };
        self.events.push(Event::Start(tag));
    }

    fn end(&mut self, tag: TagEnd) {
        self.depth = self.depth.saturating_sub(1);
        self.events.push(Event::End(match tag {
            TagEnd::HtmlBlock => TagEnd::Paragraph,
            TagEnd::Image => TagEnd::Link,
            TagEnd::CodeBlock => {
                self.in_code = false;
                TagEnd::CodeBlock
            }
            other => other,
        }));
    }

    fn text(&mut self, text: &str) {
        self.has_text |= !text.trim().is_empty();
        let in_code = self.in_code;
        for part in self.marked.split(text) {
            let event = match part {
                Part::Piece(_, Some(html)) if !in_code => {
                    Event::InlineHtml(html.to_owned().into())
                }
                Part::Words(text) | Part::Piece(text, _) => {
                    self.count(text);
                    Event::Text(text.to_owned().into())
                }
            };
            self.events.push(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(body: &str) -> String {
        html(body, Vec::new()).unwrap_or_else(|| "plain".to_owned())
    }

    #[test]
    fn marks_become_html() {
        assert_eq!(
            of("**a** *b* ~~c~~ `d` [e](https://f.org)"),
            "<strong>a</strong> <em>b</em> <del>c</del> <code>d</code> <a href=\"https://f.org\">e</a>"
        );
        assert_eq!(of("# a"), "<h1>a</h1>");
        assert_eq!(of("> a\n> b"), "<blockquote>\n<p>a<br>b</p>\n</blockquote>");
        assert_eq!(
            of("- a\n- b"),
            "<ul>\n<li>a</li>\n<li>b</li>\n</ul>"
        );
        assert_eq!(
            of("```rust\nlet a = 1 < 2;\n```"),
            "<pre><code class=\"language-rust\">let a = 1 &lt; 2;\n</code></pre>"
        );
    }

    #[test]
    fn a_table_becomes_html() {
        assert_eq!(
            of("| a | b |\n|---|---|\n| 1 | *2* |"),
            "<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody>\n<tr><td>1</td>\
             <td><em>2</em></td></tr>\n</tbody></table>"
        );
    }

    #[test]
    fn plain_words_stay_plain() {
        for body in [
            "yes | no",
            "a | b\nc | d",
            "hello",
            "hello\nthere\n\nand again",
            "5 * 3 * 2",
            "snake_case_name",
            "#channel and +1",
            "a < b & c",
            "https://a.org/_b_/c_d_e",
            "(https://a.org/_b_)",
            "<b>typed</b>",
            "-",
            "---",
            "#",
            "",
            "c:\\dir",
        ] {
            assert_eq!(of(body), "plain", "{body}");
        }
    }

    #[test]
    fn a_line_typed_is_a_line_sent() {
        assert_eq!(of("**a**\nb"), "<strong>a</strong><br>b");
        assert_eq!(of("**a**\n\nb"), "<p><strong>a</strong></p>\n<p>b</p>");
    }

    #[test]
    fn html_typed_is_text_but_for_the_tags_markdown_lacks() {
        assert_eq!(
            of("*a* <script>x</script> <u>b</u>"),
            "<em>a</em> &lt;script&gt;x&lt;/script&gt; <u>b</u>"
        );
        assert_eq!(
            of("<div onclick=x>\n\n*a*"),
            "<p>&lt;div onclick=x&gt;\n</p>\n<p><em>a</em></p>"
        );
    }

    #[test]
    fn an_escaped_mark_is_sent_without_its_backslash() {
        assert_eq!(of("\\*a\\*"), "*a*");
        assert_eq!(of("`\\d`"), "<code>\\d</code>");
    }

    #[test]
    fn an_address_keeps_its_underscores_wherever_it_stands() {
        assert_eq!(
            of("**see** https://a.org/_b_/c"),
            "<strong>see</strong> https://a.org/_b_/c"
        );
        assert_eq!(of("_https://a.org_"), "<em>https://a.org</em>");
        assert_eq!(
            of("[x](https://a.org/_b_) `https://a.org/_c_`"),
            "<a href=\"https://a.org/_b_\">x</a> <code>https://a.org/_c_</code>"
        );
        assert_eq!(
            of("<https://a.org/_b_>"),
            "<a href=\"https://a.org/_b_\">https://a.org/_b_</a>"
        );
        assert_eq!(
            of("![cat](https://a.org/c.png)"),
            "<a href=\"https://a.org/c.png\">cat</a>"
        );
    }

    #[test]
    fn a_mention_is_never_read_as_markdown() {
        let body = "**hi _al_** `_al_`";
        let at = |start: usize| Verbatim {
            start,
            end: start.saturating_add(4),
            html: Some("<a>_al_</a>".to_owned()),
        };
        assert_eq!(
            html(body, vec![at(5), at(13)]).as_deref(),
            Some("<strong>hi <a>_al_</a></strong> <code>_al_</code>")
        );
    }

    #[test]
    fn a_body_with_the_mark_s_own_character_is_kept() {
        assert_eq!(
            of("**a** \u{E000}0\u{E000} https://a.org"),
            "<strong>a</strong> \u{E000}0\u{E000} https://a.org"
        );
    }
}
