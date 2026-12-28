//! The fonts the browser build brings along, as a page cannot use the ones installed.
//!
//! Inter (`photon_iced::fonts`) is inside the module and draws Latin, Greek and Cyrillic from the first frame. The
//! files here lie beside the page (`just web-build-iced`) and are read one after another once it
//! is up, small ones first, so the page never waits for them. A character no font has yet shows
//! as a box until its file arrives. The browser keeps the files for the next visit.

use iced::Task;

/// The files under `assets/fonts/`, in the order they are read. An earlier one wins for a
/// character that several have.
const SHIPPED: [&str; 9] = [
    "NotoSansHebrew-Regular.ttf",
    "NotoSansThai-Regular.ttf",
    "NotoSansArabic-Regular.ttf",
    "NotoSansDevanagari-Regular.ttf",
    "NotoSansMath-Regular.subset.otf",
    "NotoSansSymbols2-Regular.otf",
    "NotoSansCJKkr-Regular.subset.otf",
    "NotoColorEmoji.ttf",
    "NotoSansCJKjp-Regular.subset.otf",
];

/// Reads each font and hands it to iced.
pub fn load() -> Task<()> {
    SHIPPED
        .into_iter()
        .map(load_one)
        .fold(Task::none(), Task::chain)
}

/// A font that does not arrive leaves its characters as boxes; the rest are still read.
fn load_one(file: &'static str) -> Task<()> {
    let read = async move { photon_browser::page_file::read(&format!("assets/fonts/{file}")).await };
    Task::future(read).then(move |read| match read {
        Ok(bytes) => iced::font::load(bytes).map(move |loaded| match loaded {
            Ok(()) => tracing::info!(file, "font loaded"),
            Err(error) => tracing::warn!(file, ?error, "not a font"),
        }),
        Err(error) => {
            tracing::warn!(file, %error, "no font");
            Task::none()
        }
    })
}
