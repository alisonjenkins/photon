//! Looking at a message's picture larger, on a card over the window.
//!
//! A press on a picture in the timeline opens the viewer on it. It shows the timeline's
//! thumbnail until the full-size picture is decoded, then that. `+`, `−` and `0` zoom, as do
//! the bar's buttons and Ctrl+wheel, which zooms about the pointer. The wheel moves a zoomed
//! picture up and down and Shift+wheel sideways. Left and Right step through the timeline's
//! pictures, or through those of the room's files page when it was opened there, Ctrl+S saves
//! the file, and Escape or a click outside closes it. Moving to another room, or the picture
//! leaving the timeline, closes it too. Ctrl+C copies the picture shown.

use iced::Widget as _;
use std::sync::Arc;

use iced::widget::{column, container, image, row, text};
use iced::{Element, Fill, Point, Size};
use photon_api::media::{MediaKey, PictureSize};
use photon_api::strings::MessageId;
use photon_api::room_files::RoomFile;
use photon_api::room_files::RoomFilesVm;
use photon_api::timeline::{Attachment, TimelineRow, TimelineVm};
use photon_api::RoomId;
use photon_text::tr;

use crate::encryption::Words;
use crate::focusable_button::focusable_button;
use crate::media::{Pictures, Shown, Wanted};
use crate::picture_pane::{Zoom, picture_pane};
use crate::playing::playing;
use crate::shell::Message;

/// How far in the viewer zooms, as a multiple of the picture fitted to the card.
pub const MAX_ZOOM: f32 = 16.0;
/// How much one press of `+` or `−`, or one notch of the wheel, zooms.
pub const ZOOM_STEP: f32 = 1.25;

/// The whole picture, fitted to the card.
const FITTED: Zoom = Zoom {
    scale: 1.0,
    about: None,
};

/// The bar's buttons.
pub const ZOOM_IN: &str = "+";
pub const ZOOM_OUT: &str = "\u{2212}";
pub const FIT: &str = "Fit";
pub const COPY: &str = "Copy";
pub const CLOSE: &str = "\u{2715}";
pub const PREVIOUS: &str = "\u{2039}";
pub const NEXT: &str = "\u{203a}";
/// What the viewer says while neither size of the picture is ready.
pub const LOADING: &str = "Loading the picture…";

/// Which way to step through the timeline's pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The picture sent before this one.
    Previous,
    /// The picture sent after this one.
    Next,
}

/// What the viewer reacts to.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewerMsg {
    /// Look at the timeline's picture `key`, called `name`.
    Open { key: Arc<str>, name: Arc<str> },
    /// Look at the picture `key`, called `name`, of the room's files page.
    OpenFile { key: Arc<str>, name: Arc<str> },
    Close,
    ZoomIn,
    ZoomOut,
    /// Put the picture shown on the clipboard.
    Copy,
    /// Back to the whole picture fitted to the card.
    Fit,
    Step(Step),
    /// Save the picture shown to the Downloads folder.
    Save,
    /// Ctrl and the wheel turned `notches`, the pointer `at` a point of the picture's pane.
    Wheel { notches: f32, at: Point },
}

/// What the viewer asks of the rest of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewerRequest {
    /// Copy the picture `key`, called `name`.
    Copy { key: MediaKey, name: Arc<str> },
    /// Save the file `key` as `name`.
    Save { key: MediaKey, name: Arc<str> },
}

/// One picture of the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Picture {
    key: MediaKey,
    name: Arc<str>,
    moves: bool,
}

impl Picture {
    /// What the viewer shows of it: every frame when it moves.
    const fn size(&self) -> PictureSize {
        if self.moves {
            PictureSize::Moving
        } else {
            PictureSize::Full
        }
    }
}

/// Which pictures the viewer steps through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Among {
    Timeline,
    Files,
}

/// The viewer: open on one picture, or closed.
#[derive(Debug)]
pub struct ViewerArea {
    say: Words,
    /// The picture shown, while open.
    viewed: Option<Picture>,
    /// How far in, from 1 (fitted) to [`MAX_ZOOM`], and the point the last zoom was about.
    zoom: Zoom,
    /// The room the timeline shows, and its pictures, oldest first.
    room: Option<RoomId>,
    pictures: Vec<Picture>,
    /// The pictures of the room's files page, oldest first.
    files: Vec<Picture>,
    among: Among,
}

impl ViewerArea {
    #[must_use]
    pub const fn new(say: Words) -> Self {
        Self {
            say,
            viewed: None,
            zoom: FITTED,
            room: None,
            pictures: Vec::new(),
            files: Vec::new(),
            among: Among::Timeline,
        }
    }

    /// Whether the viewer is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.viewed.is_some()
    }

    /// Take the timeline shown. Another room, or the shown picture leaving it, closes the
    /// viewer. A picture that `covered` says is covered is left out, as it is not to be fetched.
    pub fn show_timeline(
        &mut self,
        timeline: &TimelineVm,
        covered: impl Fn(&TimelineRow) -> bool,
    ) {
        let moved = self.room != timeline.room;
        self.room.clone_from(&timeline.room);
        self.pictures = timeline
            .rows
            .iter()
            .filter(|row| !covered(row))
            .filter_map(|row| picture_in(row.attachment.as_ref()?))
            .collect();
        if moved {
            self.viewed = None;
        }
        self.close_if_gone();
    }

    /// Take the room's files page. The shown picture leaving it, as when the page closes,
    /// closes a viewer opened there. A picture that `covered` says is covered is left out.
    pub fn show_files(
        &mut self,
        page: Option<&RoomFilesVm>,
        covered: impl Fn(&RoomFile) -> bool,
    ) {
        let files = page.iter().flat_map(|page| page.files.iter().rev());
        self.files = files
            .filter(|file| !covered(file))
            .filter_map(|file| picture_in(&file.attachment))
            .collect();
        self.close_if_gone();
    }

    fn close_if_gone(&mut self) {
        let viewed = self.viewed.as_ref();
        if viewed.is_some_and(|viewed| !self.steps().contains(viewed)) {
            self.viewed = None;
        }
    }

    /// The pictures the viewer steps through, oldest first.
    fn steps(&self) -> &[Picture] {
        match self.among {
            Among::Timeline => &self.pictures,
            Among::Files => &self.files,
        }
    }

    fn open(&mut self, key: Arc<str>, name: Arc<str>, among: Among) {
        self.among = among;
        let key = MediaKey::new(key);
        let mut steps = self.steps().iter();
        let moves = steps.any(|picture| picture.key == key && picture.moves);
        self.viewed = Some(Picture { key, name, moves });
        self.zoom = FITTED;
    }

    /// The full-size picture the viewer wants, while open.
    #[must_use]
    pub fn wanted(&self) -> Option<Wanted> {
        self.viewed
            .as_ref()
            .map(|viewed| (viewed.key.clone(), viewed.size()))
    }

    /// The small picture of the message shown, for until the full-size one has come. Its message
    /// may be far from the view, so the timeline does not want it.
    #[must_use]
    pub fn wanted_still(&self) -> Option<Wanted> {
        let viewed = self.viewed.as_ref()?;
        (self.among == Among::Timeline).then(|| (viewed.key.clone(), PictureSize::Thumbnail))
    }

    /// Zoom `steps` in, or out when negative, about the point `about` of the pane.
    fn zoom_by(&mut self, steps: f32, about: Option<Point>) {
        let scale = self.zoom.scale * ZOOM_STEP.powf(steps);
        self.zoom = Zoom {
            scale: scale.clamp(1.0, MAX_ZOOM),
            about,
        };
    }

    pub fn update(&mut self, message: ViewerMsg) -> Option<ViewerRequest> {
        match message {
            ViewerMsg::Open { key, name } => self.open(key, name, Among::Timeline),
            ViewerMsg::OpenFile { key, name } => self.open(key, name, Among::Files),
            ViewerMsg::Close => self.viewed = None,
            ViewerMsg::ZoomIn => self.zoom_by(1.0, None),
            ViewerMsg::ZoomOut => self.zoom_by(-1.0, None),
            ViewerMsg::Wheel { notches, at } => self.zoom_by(notches, Some(at)),
            ViewerMsg::Fit => self.zoom = FITTED,
            ViewerMsg::Step(step) => {
                if let Some(next) = self.neighbour(step).cloned() {
                    self.viewed = Some(next);
                    self.zoom = FITTED;
                }
            }
            ViewerMsg::Copy => {
                let viewed = self.viewed.as_ref()?;
                return Some(ViewerRequest::Copy {
                    key: viewed.key.clone(),
                    name: Arc::clone(&viewed.name),
                });
            }
            ViewerMsg::Save => {
                let viewed = self.viewed.as_ref()?;
                return Some(ViewerRequest::Save {
                    key: viewed.key.clone(),
                    name: Arc::clone(&viewed.name),
                });
            }
        }
        None
    }

    /// Where the shown picture is among those stepped through: its index, counting from 0.
    fn index(&self) -> Option<usize> {
        let viewed = self.viewed.as_ref()?;
        self.steps().iter().position(|picture| picture == viewed)
    }

    /// The picture one `step` from the shown one, or `None` at either end.
    fn neighbour(&self, step: Step) -> Option<&Picture> {
        let index = self.index()?;
        let wanted = match step {
            Step::Previous => index.checked_sub(1)?,
            Step::Next => index.checked_add(1)?,
        };
        self.steps().get(wanted)
    }

    /// The viewer's card: its bar, then the picture. Nothing while closed.
    #[must_use]
    pub fn card<'a>(&'a self, pictures: &'a Pictures) -> Option<Element<'a, Message>> {
        let viewed = self.viewed.as_ref()?;
        let say = |message: ViewerMsg| Message::Viewer(message);
        let place = self.index().map_or_else(String::new, |index| {
            tr!(
                "{place} of {all}",
                place = index.saturating_add(1),
                all = self.steps().len()
            )
        });
        let mut bar = row![text(viewed.name.to_string()).size(14), text(place).size(12)]
            .spacing(12)
            .align_y(iced::Center);
        for (label, step) in [(PREVIOUS, Step::Previous), (NEXT, Step::Next)] {
            if self.neighbour(step).is_some() {
                bar = bar.push(
                    focusable_button(text(label), say(ViewerMsg::Step(step)))
                        .style(crate::look::secondary)
                        .boxed(),
                );
            }
        }
        let control = |label: &str, message: ViewerMsg| {
            focusable_button(text(label.to_owned()), say(message))
                .style(crate::look::secondary)
                .boxed()
        };
        let zoom = |sign: &'static str, name: &'static str, message: ViewerMsg| {
            focusable_button(text(sign), say(message))
                .named(name)
                .style(crate::look::secondary)
                .boxed()
        };
        bar = bar
            .push(zoom(ZOOM_OUT, tr!("Zoom out"), ViewerMsg::ZoomOut))
            .push(text(percent_label(self.zoom.scale)).size(12).boxed())
            .push(zoom(ZOOM_IN, tr!("Zoom in"), ViewerMsg::ZoomIn))
            .push(control(tr(FIT), ViewerMsg::Fit))
            .push(control(tr(COPY), ViewerMsg::Copy))
            .push(control((self.say)(MessageId::SaveFile), ViewerMsg::Save))
            .push(control(tr(CLOSE), ViewerMsg::Close));
        let full = pictures.get(&viewed.key, viewed.size());
        let thumbnail = pictures.get(&viewed.key, PictureSize::Thumbnail);
        let body = match (full, thumbnail) {
            (
                Some(Shown::Moving {
                    frames,
                    width,
                    height,
                }),
                still,
            ) => {
                // The frames are kept small: the still picture says how large it is.
                let natural = match still {
                    Some(Shown::Ready { width, height, .. }) => (*width, *height),
                    _ => (*width, *height),
                };
                let frames = frames.clone();
                zoomed(natural, self.zoom, move |size| {
                    playing(frames.clone(), size).boxed()
                })
            }
            (Some(Shown::Ready { handle, width, height }), _)
            | (_, Some(Shown::Ready { handle, width, height })) => {
                let handle = handle.clone();
                zoomed((*width, *height), self.zoom, move |size| {
                    image(handle.clone())
                        .width(size.width)
                        .height(size.height)
                        .boxed()
                })
            }
            (Some(Shown::Failed(_)), _) => text((self.say)(MessageId::ImageUnavailable)).boxed(),
            _ => text(tr(LOADING)).boxed(),
        };
        Some(
            container(column![bar.wrap(), body].spacing(12))
                .padding(16)
                .width(Fill)
                .height(Fill)
                .style(container::rounded_box)
                .boxed(),
        )
    }
}

/// The picture `attachment` is, if it is one to look at larger.
fn picture_in(attachment: &Attachment) -> Option<Picture> {
    match attachment {
        Attachment::Image {
            name, key, moves, ..
        } => Some(Picture {
            key: MediaKey::new(Arc::clone(key)),
            name: Arc::clone(name),
            moves: *moves,
        }),
        Attachment::File { .. }
        | Attachment::Sticker { .. }
        | Attachment::Audio { .. }
        | Attachment::Video { .. }
        | Attachment::Voice { .. } => None,
    }
}

/// The keys the open viewer takes: `+` and `=` zoom in, `−` and `-` out, `0` fits, Left and
/// Right step, Ctrl+C copies, Ctrl+S saves.
#[must_use]
// Subscription::filter_map hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn viewer_key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    let message = match key.as_ref() {
        Key::Named(Named::ArrowLeft) => ViewerMsg::Step(Step::Previous),
        Key::Named(Named::ArrowRight) => ViewerMsg::Step(Step::Next),
        Key::Character("c" | "C") if modifiers.command() => ViewerMsg::Copy,
        Key::Character("s" | "S") if modifiers.command() => ViewerMsg::Save,
        Key::Character("+" | "=") => ViewerMsg::ZoomIn,
        Key::Character("-" | "\u{2212}") => ViewerMsg::ZoomOut,
        Key::Character("0") => ViewerMsg::Fit,
        _ => return None,
    };
    Some(Message::Viewer(message))
}

/// "100%": how far in, as a share of the fitted picture.
#[must_use]
pub fn percent_label(scale: f32) -> String {
    format!("{:.0}%", (scale * 100.0).round())
}

/// The size a picture `natural` pixels large is drawn at inside `area`: its own shape, scaled
/// down to fit, never up, so a small picture stays sharp.
#[must_use]
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a picture's side in pixels fits f32"
)]
pub fn fit_within(natural: (u32, u32), area: Size) -> Size {
    let (width, height) = (f64::from(natural.0), f64::from(natural.1));
    if width <= 0.0 || height <= 0.0 {
        return Size::ZERO;
    }
    let scale = (f64::from(area.width) / width)
        .min(f64::from(area.height) / height)
        .clamp(0.0, 1.0);
    Size::new((width * scale).round() as f32, (height * scale).round() as f32)
}

/// The size a picture `natural` pixels large is drawn at inside `area`, `scale` times its
/// fitted size.
#[must_use]
pub fn zoomed_size(natural: (u32, u32), area: Size, scale: f32) -> Size {
    let fitted = fit_within(natural, area);
    Size::new(fitted.width * scale, fitted.height * scale)
}

/// The picture `draw` makes, zoomed by `zoom`, in the pane that scrolls it and takes the wheel.
fn zoomed<'a>(
    natural: (u32, u32),
    zoom: Zoom,
    draw: impl Fn(Size) -> Element<'a, Message> + 'a,
) -> Element<'a, Message> {
    picture_pane(natural, zoom, draw, |notches, at| {
        Message::Viewer(ViewerMsg::Wheel { notches, at })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_shrinks_to_fit_and_never_grows() {
        let area = Size::new(400.0, 300.0);
        assert_eq!(fit_within((800, 300), area), Size::new(400.0, 150.0));
        assert_eq!(fit_within((300, 600), area), Size::new(150.0, 300.0));
        assert_eq!(fit_within((100, 50), area), Size::new(100.0, 50.0));
        assert_eq!(fit_within((0, 50), area), Size::ZERO);
        assert_eq!(fit_within((50, 0), area), Size::ZERO);
    }

    #[test]
    fn zooming_scales_the_fitted_picture() {
        let area = Size::new(400.0, 300.0);
        assert_eq!(zoomed_size((800, 300), area, 1.0), Size::new(400.0, 150.0));
        assert_eq!(zoomed_size((800, 300), area, 2.5), Size::new(1000.0, 375.0));
    }

    #[test]
    fn the_zoom_label_is_a_whole_percent() {
        assert_eq!(percent_label(1.0), "100%");
        assert_eq!(percent_label(1.5625), "156%");
    }
}
