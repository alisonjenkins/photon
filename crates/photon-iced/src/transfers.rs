//! Files on their way: how far an upload has got, under its message, and the downloads under
//! way, at the top of the window.

use iced::Center;
use iced::Element;
use iced::widget::progress_bar;
use iced::widget::row;
use iced::widget::text;
use photon_api::media::Download;

use crate::look;

/// The bar's own size: as wide as a short message, as thin as a line.
const WIDE: u32 = 160;
const THICK: u32 = 4;

fn bar<'a, M: 'a>(percent: u8) -> Element<'a, M> {
    progress_bar(0.0..=100.0, f32::from(percent))
        .length(WIDE)
        .girth(THICK)
        .into()
}

/// "uploading 42%" and the bar for it.
pub fn upload<'a, M: 'a>(label: String, percent: u8) -> Element<'a, M> {
    row![
        text(label).size(look::size::SMALL).color(look::TEXT_3),
        bar(percent),
    ]
    .spacing(8)
    .align_y(Center)
    .into()
}

/// "Saving notes.pdf… 42% of 2.4 MB" and the bar for it, once the size is known.
pub fn download<'a, M: 'a>(file: &Download) -> Element<'a, M> {
    row![text(file.line())]
        .push(file.percent.map(bar))
        .spacing(8)
        .align_y(Center)
        .into()
}
