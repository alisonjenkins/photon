//! Photon's prism and name, over the sign-in and passphrase cards.
//!
//! The artwork is cut out of its backdrop, so it lies on the sky or a picture of the user's, in
//! every look. The name is text for the same reason: the artwork's white letters are lost in the
//! light look.

use std::sync::LazyLock;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::image;
use iced::widget::text;

use crate::look;
use crate::shell::Message;

/// Twice as wide as it is drawn, for screens with small pixels.
const PRISM: &[u8] = include_bytes!("../assets/prism.png");
const WIDTH: u16 = 320;
const HEIGHT: u16 = 126;
/// More than the picture's longer side, so it is never made smaller.
const MAX_SIDE: u32 = 1024;

/// Decoded the first time it is drawn, which for most starts is never.
static DECODED: LazyLock<Option<image::Handle>> = LazyLock::new(|| {
    let pixels = photon_core::picture::decode_within(PRISM, MAX_SIDE)
        .inspect_err(|error| tracing::warn!(%error, "the logo does not decode"))
        .ok()?
        .into_rgba8();
    let (width, height) = pixels.dimensions();
    Some(image::Handle::from_rgba(width, height, pixels.into_raw()))
});

/// The prism with the name under it, or the name alone where the window is `low`.
pub fn view<'a>(low: bool) -> Element<'a, Message> {
    let prism = DECODED
        .as_ref()
        .filter(|_| !low)
        .map(|prism| image(prism.clone()).width(WIDTH).height(HEIGHT).boxed());
    let name = text("Photon")
        .size(look::size::DISPLAY)
        .style(look::main_text);
    Column::with_children(prism)
        .push(name.boxed())
        .spacing(4)
        .width(Fill)
        .align_x(Center)
        .boxed()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_prism_decodes_at_twice_its_drawn_size() {
        let prism = DECODED.as_ref().expect("a picture");
        let image::Handle::Rgba { width, height, .. } = prism else {
            unreachable!("decoded pixels");
        };
        assert_eq!(
            (*width, *height),
            (u32::from(WIDTH) * 2, u32::from(HEIGHT) * 2)
        );
    }
}
