//! The card under a message that shows what its link leads to.

use std::sync::Arc;

use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::container;
use iced::widget::image;
use iced::widget::row;
use iced::widget::text;
use photon_api::link_previews::LinkPreview;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::media::Shown;
use crate::media::Wanted;
use crate::shell::Message;
use crate::timeline::TimelineMsg;

/// How wide a card grows.
const WIDTH: f32 = 420.0;

/// The page's picture, a square this wide.
const PICTURE: f32 = 64.0;

/// The picture `preview` needs.
#[must_use]
pub fn wanted(preview: &LinkPreview) -> Option<Wanted> {
    let key = preview.picture.as_ref()?;
    Some((MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
}

/// The card of the page at `href`; a press opens it.
///
/// Its last line is the site that opens, whatever the page calls itself. Its height does not
/// change as the picture loads. Without `pictures` it leaves the picture out.
#[must_use]
pub fn card<'a>(
    href: &Arc<str>,
    preview: &LinkPreview,
    pictures: Option<&Pictures>,
) -> Element<'a, Message> {
    let small = |words: &Arc<str>| {
        text(words.to_string())
            .size(look::size::SMALL)
            .style(look::quiet_text)
            .wrapping(text::Wrapping::WordOrGlyph)
            .boxed()
    };
    let words = Column::<Element<'_, Message>>::new()
        .extend(preview.site.as_ref().map(small))
        .push(
            text(preview.title.to_string())
                .size(look::size::BODY)
                .style(look::accent_text)
                .wrapping(text::Wrapping::WordOrGlyph)
                .boxed(),
        )
        .extend(preview.description.as_ref().map(small))
        .push(small(&preview.opens))
        .spacing(2)
        .width(Fill);
    let mut card = row![words].spacing(10);
    if let Some((pictures, (key, size))) = pictures.zip(wanted(preview)) {
        let picture = match pictures.get(&key, size) {
            Some(Shown::Ready { handle, .. }) => image(handle.clone())
                .width(PICTURE)
                .height(PICTURE)
                .content_fit(iced::ContentFit::Cover)
                .border_radius(6)
                .boxed(),
            _ => container(text("")).center(PICTURE).boxed(),
        };
        card = card.push(picture);
    }
    let open = Message::Timeline(TimelineMsg::OpenLink(Arc::clone(href)));
    container(
        focusable_button(card, open)
            .padding([6, 10])
            .style(look::secondary),
    )
    .width(Fit.max(WIDTH))
    .boxed()
}
