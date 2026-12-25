//! Files on their way: how far an upload has got, under its message, and the downloads under
//! way, at the top of the window.

use iced::Center;
use iced::Element;
use iced::Widget as _;
use iced::widget::progress_bar;
use iced::widget::row;
use iced::widget::text;
use photon_api::media::Download;

use crate::look;
use crate::shell::Message;

/// The bar's own size: as wide as a short message, as thin as a line.
const WIDE: u32 = 160;
const THICK: u32 = 4;

fn bar<'a>(percent: u8) -> Element<'a, Message> {
    progress_bar(0.0..=100.0, f32::from(percent))
        .length(WIDE)
        .girth(THICK)
        .boxed()
}

/// "uploading 42%" and the bar for it.
pub fn upload<'a>(label: String, percent: u8) -> Element<'a, Message> {
    row![
        text(label).size(look::size::SMALL).style(look::faint_text).boxed(),
        bar(percent),
    ]
    .spacing(8)
    .align_y(Center)
    .boxed()
}

/// "Saving notes.pdf… 42% of 2.4 MB" and the bar for it, once the size is known.
pub fn download<'a>(file: &Download) -> Element<'a, Message> {
    let mut line = row![text(file.line()).boxed()].spacing(8).align_y(Center);
    if let Some(percent) = file.percent {
        line = line.push(bar(percent));
    }
    line.boxed()
}
