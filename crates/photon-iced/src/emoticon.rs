//! Custom emoji within a line of text.
//!
//! iced's rich text holds words alone. So the words of an emoji stay in the text, unseen and too
//! small to take room, followed by spaces that keep a place in the line, and [`Pictured`] puts
//! the picture there. What is copied, picked or read aloud is the emoji's words, as with any
//! other text.

use std::collections::HashSet;
use std::collections::VecDeque;
use std::sync::Arc;

use iced::Color;
use iced::Element;
use iced::Event;
use iced::Length;
use iced::Rectangle;
use iced::Renderer;
use iced::Size;
use iced::Theme;
use iced::Vector;
use iced::Widget as _;
use iced::advanced::Renderer as _;
use iced::advanced::Shell;
use iced::advanced::Text;
use iced::advanced::Widget;
use iced::advanced::layout;
use iced::advanced::layout::Layout;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::text;
use iced::advanced::text::Paragraph as _;
use iced::advanced::text::Renderer as _;
use iced::advanced::text::Span;
use iced::advanced::widget::Meta;
use iced::advanced::widget::Operation;
use iced::advanced::widget::Tree;
use iced::advanced::widget::operation;
use iced::mouse;
use iced::widget::image;
use iced::widget::sensor;
use photon_api::formatted::Emoticon;
use photon_api::formatted::FormattedBody;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;

use crate::call_bar::tip;
use crate::media::Pictures;
use crate::media::Shown;
use crate::media::Wanted;
use crate::playing::Clock;
use crate::playing::playing;
use crate::shell::Message;
use crate::timeline::TimelineMsg;

/// How high a picture is, in the size of the text around it: it fits the line as it is.
pub const HEIGHT: f32 = 1.25;
/// The widest one, in its height. A wider one is drawn lower.
const WIDEST: f32 = 3.0;
/// The size of an emoji's words under its picture.
const UNSEEN: f32 = 0.5;
/// How wide a space is, in the size of the text.
const SPACE: f32 = 0.25;
/// The spaces that keep the place of the widest picture.
const MOST_SPACES: u8 = 15;
/// What keeps a picture's place: spaces that stay together.
const PLACE: char = '\u{a0}';
/// What ends its place: the line may go on below after it.
const END: char = '\u{200b}';

/// The memory the emoji and stickers may take together.
const MOST_BYTES: usize = 24 * 1024 * 1024;
/// How many pictures are kept, whatever they take.
const KEPT: usize = 1536;
/// How far past the part in view pictures are asked for, in logical pixels.
const AHEAD: f32 = 200.0;

/// The pictures of the messages that came into view, the last seen at the end.
#[derive(Debug, Default)]
pub struct Near(VecDeque<Wanted>);

impl Near {
    /// A message with these came near the view.
    pub fn came(&mut self, pictures: &[Wanted]) {
        self.0.retain(|kept| !pictures.contains(kept));
        self.0.extend(pictures.iter().cloned());
        let over = self.0.len().saturating_sub(KEPT);
        self.0.drain(..over);
    }

    /// Let go of those not seen for longest, until the rest fit the share of memory of emoji
    /// and stickers as they are in `pictures`.
    pub fn fit(&mut self, pictures: &Pictures) {
        self.fit_in(MOST_BYTES, pictures);
    }

    /// As [`Self::fit`], in `most` bytes.
    pub fn fit_in(&mut self, most: usize, pictures: &Pictures) {
        let bytes = self.0.iter().map(|wanted| pictures.bytes(wanted));
        let over = past_room(bytes.rev(), most);
        let over = over.map_or(0, |kept| self.0.len().saturating_sub(kept));
        self.0.drain(..over);
    }

    /// What to want of them.
    pub fn wanted(&self) -> impl Iterator<Item = Wanted> + '_ {
        self.0.iter().cloned()
    }

    /// Them all, to look many up.
    #[must_use]
    pub fn all(&self) -> HashSet<&Wanted> {
        self.0.iter().collect()
    }

    /// Let go of them all.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// How many of `sizes`, from the first, fit in `room`. `None` when all do.
fn past_room(sizes: impl Iterator<Item = usize>, room: usize) -> Option<usize> {
    let mut taken = 0_usize;
    sizes.enumerate().find_map(|(index, size)| {
        taken = taken.saturating_add(size);
        (taken > room).then_some(index)
    })
}

/// The emoji of `body`, each once, leaving out those in a spoiler that is not `open`.
#[must_use]
pub fn keys(body: &FormattedBody, open: impl Fn(u32) -> bool) -> Vec<Wanted> {
    let named = named(body, open).into_iter();
    named.map(|(key, _)| (key, PictureSize::Emoticon)).collect()
}

/// As [`keys`], each with the words it is read as.
#[must_use]
pub fn named(body: &FormattedBody, open: impl Fn(u32) -> bool) -> Vec<(MediaKey, Arc<str>)> {
    let mut found: Vec<(MediaKey, Arc<str>)> = Vec::new();
    body.for_each_run(&mut |run| {
        let shown = run
            .spoiler
            .as_ref()
            .is_none_or(|spoiler| open(spoiler.index));
        if let Some(emoji) = run.emoticon.as_ref().filter(|_| shown)
            && !found.iter().any(|(key, _)| *key == emoji.picture)
        {
            found.push((emoji.picture.clone(), Arc::clone(&emoji.name)));
        }
    });
    found
}

/// Whether `body` has any custom emoji.
#[must_use]
pub fn has_any(body: &FormattedBody) -> bool {
    let mut any = false;
    body.for_each_run(&mut |run| any |= run.emoticon.is_some());
    any
}

/// How many of `wanted` have come: what the height of their message hangs on.
#[must_use]
pub fn come(wanted: &[Wanted], pictures: &Pictures) -> usize {
    let is_there = |(key, size): &&Wanted| {
        let shown = pictures.get(key, *size);
        matches!(shown, Some(Shown::Ready { .. } | Shown::Moving { .. }))
    };
    wanted.iter().filter(is_there).count()
}

/// `message`, which asks for the pictures `wanted` once it comes near the view.
#[must_use]
pub fn asking(message: Element<'_, Message>, wanted: Arc<[Wanted]>) -> Element<'_, Message> {
    asking_in(message, wanted, 0)
}

/// As [`asking`], and again when `opened`, which counts the rooms shown in its place, has
/// changed.
#[must_use]
pub fn asking_in(
    message: Element<'_, Message>,
    wanted: Arc<[Wanted]>,
    opened: u64,
) -> Element<'_, Message> {
    if wanted.is_empty() {
        return message;
    }
    let asked = Arc::clone(&wanted);
    sensor(message)
        .key((wanted, opened))
        .on_show(move |_| Message::Timeline(TimelineMsg::PicturesNear(Arc::clone(&asked))))
        .anticipate(AHEAD)
        .boxed()
}

/// Where custom emoji are drawn from.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub pictures: &'a Pictures,
    /// What those that move go by.
    pub clock: Clock,
}

/// A paragraph with pictures in it, while it is put together.
#[derive(Default)]
pub struct Line<'a> {
    /// Each picture, its size, and the span that keeps its place.
    pictures: Vec<(Element<'a, Message>, Size, usize)>,
}

impl<'a> Line<'a> {
    /// Add `emoticon` to `spans`, whose words are `size` large. Its words are those of `words`.
    /// Hands `words` back when its picture is not there to show.
    pub fn push<Link: Clone>(
        &mut self,
        spans: &mut Vec<Span<'a, Link>>,
        words: Span<'a, Link>,
        emoticon: &Emoticon,
        source: Source<'_>,
        size: f32,
    ) -> Option<Span<'a, Link>> {
        let Some((picture, room)) = drawn(emoticon, source, size) else {
            return Some(words);
        };
        let link = words.link.clone();
        spans.push(words.size(UNSEEN).color(Color::TRANSPARENT));
        let mut place: String = (0..MOST_SPACES)
            .take_while(|at| f32::from(*at) * size * SPACE < room.width)
            .map(|_| PLACE)
            .collect();
        place.push(END);
        self.pictures.push((picture, room, spans.len()));
        spans.push(Span::new(place).link_maybe(link));
        None
    }

    /// The pictures and their places in a rich text of `spans`, whose words are `size` large.
    /// `None` when there are none.
    pub fn places<Link>(self, spans: &[Span<'a, Link>], size: f32) -> Option<Places<'a>> {
        if self.pictures.is_empty() {
            return None;
        }
        let words = spans
            .iter()
            .map(|span| Span {
                text: span.text.to_string().into(),
                size: span.size,
                font: span.font,
                ..Span::default()
            })
            .collect();
        Some(Places {
            pictures: self.pictures,
            words,
            size,
        })
    }
}

/// The pictures of a rich text and where they go in it.
pub struct Places<'a> {
    pictures: Vec<(Element<'a, Message>, Size, usize)>,
    words: Vec<Span<'static>>,
    size: f32,
}

impl<'a> Places<'a> {
    /// `rich`, the rich text, with the pictures in it.
    #[must_use]
    pub fn over(self, rich: Element<'a, Message>) -> Element<'a, Message> {
        let mut children = vec![rich];
        let mut places = Vec::with_capacity(self.pictures.len());
        for (picture, room, span) in self.pictures {
            children.push(picture);
            places.push((room, span));
        }
        Pictured {
            children,
            places,
            words: self.words,
            size: self.size,
        }
        .boxed()
    }
}

/// The picture of `emoticon` once it has come, with its name on hover, and how large it is in
/// words of `size`.
fn drawn<'a>(
    emoticon: &Emoticon,
    source: Source<'_>,
    size: f32,
) -> Option<(Element<'a, Message>, Size)> {
    let (picture, room) = picture(&(emoticon.picture.clone(), PictureSize::Emoticon), source, size, WIDEST)?;
    Some((tip(picture, emoticon.name.to_string()), room))
}

/// The picture `wanted` as large as in words of `size`, at most `widest` times as wide as high, and
/// the room it takes. `None` while it is not there.
#[must_use]
pub fn picture<'a, Message: 'a>(
    (key, kept): &Wanted,
    source: Source<'_>,
    size: f32,
    widest: f32,
) -> Option<(Element<'a, Message>, Size)> {
    let (picture, room): (Element<'a, Message>, _) =
        match source.pictures.get(key, *kept)? {
            Shown::Ready {
                handle,
                width,
                height,
            } => {
                let room = fitted(*width, *height, size, widest)?;
                let picture = image(handle.clone()).width(room.width).height(room.height);
                (picture.boxed(), room)
            }
            Shown::Moving {
                frames,
                width,
                height,
            } => {
                let room = fitted(*width, *height, size, widest)?;
                (playing(frames.clone(), room).by(source.clock).boxed(), room)
            }
            Shown::Loading | Shown::Failed(_) => return None,
        };
    Some((picture, room))
}

/// A picture of `width` by `height` in words of `size`, in its own shape.
fn fitted(width: u32, height: u32, size: f32, widest: f32) -> Option<Size> {
    let width = f32::from(u16::try_from(width).ok().filter(|width| *width > 0)?);
    let height = f32::from(u16::try_from(height).ok().filter(|height| *height > 0)?);
    let highest = size * HEIGHT;
    let scale = (highest / height).min(highest * widest / width);
    Some(Size::new(width * scale, height * scale))
}

/// `text` as it reads without the places kept for pictures.
fn without_places(text: &str) -> String {
    let mut parts = text.split(END).peekable();
    let mut read = String::with_capacity(text.len());
    while let Some(part) = parts.next() {
        read.push_str(if parts.peek().is_some() {
            part.trim_end_matches(PLACE)
        } else {
            part
        });
    }
    read
}

/// A rich text, the first of `children`, and the pictures in it.
struct Pictured<'a> {
    children: Vec<Element<'a, Message>>,
    /// How large each picture is, and the span that keeps its place.
    places: Vec<(Size, usize)>,
    /// The words of the rich text, laid out once more here: it does not tell where its spans
    /// are.
    words: Vec<Span<'static>>,
    size: f32,
}

impl Pictured<'_> {
    /// Where each picture goes in the text, which is `bounds` large.
    fn spots(&self, renderer: &Renderer, bounds: Size) -> Vec<Vector> {
        let words = <Renderer as text::Renderer>::Paragraph::with_spans(Text {
            content: self.words.as_slice(),
            bounds,
            size: self.size.into(),
            line_height: renderer.line_height(),
            font: renderer.font(),
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::default(),
            ellipsis: text::Ellipsis::default(),
            hint_factor: renderer.hint_factor(),
        });
        let spot = |(room, span): &(Size, usize)| {
            let place = words.span_bounds(*span).first().copied();
            let place = place.unwrap_or_default();
            Vector::new(
                place.x + (place.width - room.width) / 2.0,
                place.y + (place.height - room.height) / 2.0,
            )
        };
        self.places.iter().map(spot).collect()
    }
}

impl Meta for Pictured<'_> {}

impl Widget<Message, Theme, Renderer> for Pictured<'_> {
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.children);
    }

    fn size(&self) -> Size<Length> {
        self.children
            .first()
            .map_or(Size::new(Length::Shrink, Length::Shrink), Widget::size)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let mut layers = self.children.iter_mut().zip(&mut tree.children);
        let Some((rich, below)) = layers.next() else {
            return;
        };
        rich.layout(below, renderer, limits);
        tree.size = below.size;
        // Laid out in the room the rich text had, its lines break where the rich text's do.
        let spots = self.spots(renderer, limits.bounds());
        let pictures = self.children.iter_mut().zip(&mut tree.children).skip(1);
        for (((picture, tree), (room, _)), spot) in pictures.zip(&self.places).zip(spots) {
            picture.layout(tree, renderer, &layout::Limits::new(Size::ZERO, *room));
            tree.translation = spot;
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
        let rich = self.children.first_mut();
        let below = layout.iter_mut(&mut tree.children).next();
        if let Some((rich, (layout, tree))) = rich.zip(below) {
            let mut plain = Plain { operation };
            rich.operate(tree, layout, viewport, renderer, &mut plain);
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
        let layers = layout.iter_mut(&mut tree.children);
        for (child, (layout, tree)) in self.children.iter_mut().zip(layers) {
            child.update(tree, event, layout, cursor, renderer, shell, viewport);
        }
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
        for (child, (layout, tree)) in self.children.iter().zip(layout.iter(&tree.children)) {
            child.draw(tree, renderer, theme, style, layout, cursor, viewport);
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
        let below = layout.iter(&tree.children).next();
        self.children.first().zip(below).map_or_else(
            mouse::Interaction::default,
            |(rich, (layout, tree))| {
                rich.mouse_interaction(tree, layout, cursor, viewport, renderer)
            },
        )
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
            &mut self.children,
            tree,
            layout,
            renderer,
            viewport,
            translation,
            window,
        )
    }
}

/// `operation`, for which the places kept for pictures are not in the text.
struct Plain<'a> {
    operation: &'a mut dyn Operation,
}

impl Operation for Plain<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        self.operation
            .traverse(&mut |operation| operate(&mut Plain { operation }));
    }

    fn text(
        &mut self,
        id: Option<&iced::advanced::widget::Id>,
        bounds: Rectangle,
        text: &mut dyn operation::Text,
    ) {
        self.operation.text(id, bounds, &mut PlainText { text });
    }
}

struct PlainText<'a> {
    text: &'a mut dyn operation::Text,
}

impl operation::Text for PlainText<'_> {
    fn text(&self) -> text::Fragment<'_> {
        without_places(&self.text.text()).into()
    }

    fn select(&mut self, start: iced::Point, end: iced::Point, target: text::Target) {
        self.text.select(start, end, target);
    }

    fn select_all(&mut self) {
        self.text.select_all();
    }

    fn deselect(&mut self) {
        self.text.deselect();
    }

    fn copy(&mut self) -> Option<String> {
        self.text.copy().map(|text| without_places(&text))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_last_seen_are_kept_up_to_the_memory_they_share() {
        assert_eq!(past_room([4, 4, 2].into_iter(), 10), None);
        assert_eq!(past_room([4, 4, 3].into_iter(), 10), Some(2));
        assert_eq!(past_room([11, 1].into_iter(), 10), Some(0));
    }

    #[test]
    fn a_picture_fits_the_line_in_its_own_shape() {
        let square = fitted(64, 64, 16.0, WIDEST).expect("it has a size");
        assert_eq!(square, Size::new(20.0, 20.0));
        let tall = fitted(32, 64, 16.0, WIDEST).expect("it has a size");
        assert_eq!(tall, Size::new(10.0, 20.0));
        let banner = fitted(64, 8, 16.0, WIDEST).expect("it has a size");
        assert_eq!(banner, Size::new(60.0, 7.5));
        assert_eq!(fitted(0, 64, 16.0, WIDEST), None);
    }

    #[test]
    fn copied_text_has_the_words_without_the_places() {
        let place = "\u{a0}\u{a0}\u{a0}\u{200b}";
        let text = format!("so a cat{place} a cat{place}there");
        assert_eq!(without_places(&text), "so a cat a catthere");
        assert_eq!(without_places("5\u{a0}km"), "5\u{a0}km");
    }
}
