//! The menu of a picture in a message: copy it, save it, or open it in another app (backlog
//! row B77).
//!
//! A right click on the picture opens it, and so does the Menu key or Shift+F10 while the
//! picture holds the keyboard focus. Copying puts the whole picture on the system clipboard,
//! not the shrunk one the timeline draws, so it is fetched first when the window lacks it.

use std::fmt;
use std::sync::Arc;

use iced::Element;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::container;
use iced::widget::mouse_area;
use iced::widget::popover;
use iced::widget::popover::Position;
use iced::widget::text;
use photon_api::Observable;
use photon_api::media::MediaKey;
use photon_api::media::Picture;
use photon_api::media::PictureState;
use photon_api::session::BoxFuture;
use photon_text::tr;

use crate::focusable_button::FocusableButton;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::FilesMsg;
use crate::shell::Message;

/// What the picture menu reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PictureMenuMsg {
    /// Close the menu.
    Close,
    /// Put the picture `key`, called `name`, on the system clipboard.
    Copy { key: MediaKey, name: Arc<str> },
    /// The copy ended, or why it failed.
    Copied(Result<(), String>),
    /// The picture to copy was fetched, or could not be.
    Fetched,
    /// Open the menu of the picture in the row with this id, with the pointer.
    Open(Arc<str>),
    /// Open it with the keyboard, which moves into it.
    OpenByKey(Arc<str>),
}

/// The menu's first line, which takes the focus when a key opens the menu.
pub const FIRST_LINE: &str = "picture-menu-first";

pub const COPY: &str = "Copy picture";
pub const SAVE: &str = "Save to Downloads";
pub const OPEN: &str = "Open in another app";

/// Why a picture that cannot be fetched is not copied.
pub const NOT_THERE: &str = "the picture isn't available.";

/// "Copied cat.png."
#[must_use]
pub fn copied_line(name: &str) -> String {
    tr!("Copied {name}.", name = name)
}

/// "Copying cat.png…"
#[must_use]
pub fn copying_line(name: &str) -> String {
    tr!("Copying {name}…", name = name)
}

/// "Couldn't copy cat.png: the reason".
#[must_use]
pub fn failed_line(name: &str, why: &str) -> String {
    tr!("Couldn't copy {name}: {why}", name = name, why = why)
}

type WritePicture = dyn Fn(Picture) -> BoxFuture<Result<(), String>> + Send + Sync;

/// A picture on its way to the clipboard.
#[derive(Debug)]
struct Copying {
    name: Arc<str>,
    /// Held while the picture loads, or the core would forget it. `None` once it is with the
    /// clipboard.
    state: Option<Arc<Observable<PictureState>>>,
}

/// Puts pictures on the clipboard, one at a time.
pub struct PictureCopies {
    write: Arc<WritePicture>,
    copying: Option<Copying>,
}

impl fmt::Debug for PictureCopies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PictureCopies")
            .field("copying", &self.copying.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for PictureCopies {
    /// The system clipboard.
    fn default() -> Self {
        Self::new(|picture| {
            Box::pin(async move {
                photon_native::clipboard::write_picture(&picture)
                    .await
                    .map_err(|error| error.to_string())
            })
        })
    }
}

/// What a fetch for the clipboard came to.
pub(crate) enum Step {
    /// Nothing to do yet.
    Wait,
    /// Run this to write the picture.
    Write(BoxFuture<Result<(), String>>),
    /// It could not be fetched: the line that says so.
    Failed(String),
}

impl PictureCopies {
    /// Hand pictures to `write` in place of the system clipboard.
    pub fn new(
        write: impl Fn(Picture) -> BoxFuture<Result<(), String>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            write: Arc::new(write),
            copying: None,
        }
    }

    /// Copy the picture in `state`, called `name`, once it is there. It takes the place of one
    /// still being fetched.
    pub(crate) fn start(&mut self, name: Arc<str>, state: Arc<Observable<PictureState>>) {
        self.copying = Some(Copying {
            name,
            state: Some(state),
        });
    }

    /// Look at how the fetch stands, and go on when it is done.
    pub(crate) fn step(&mut self) -> Step {
        let Some(copying) = &mut self.copying else {
            return Step::Wait;
        };
        let Some(state) = &copying.state else {
            return Step::Wait;
        };
        match state.snapshot().as_ref() {
            PictureState::Loading => Step::Wait,
            PictureState::Ready(picture) => {
                let picture = picture.clone();
                copying.state = None;
                Step::Write((self.write)(picture))
            }
            PictureState::Moving(moving) => {
                let still = moving.frames.first().map(|frame| Picture {
                    width: moving.width,
                    height: moving.height,
                    rgba: Arc::clone(&frame.rgba),
                });
                copying.state = None;
                still.map_or(Step::Wait, |still| Step::Write((self.write)(still)))
            }
            // The core has logged why.
            PictureState::Failed(_) => {
                let line = failed_line(&copying.name, tr(NOT_THERE));
                self.copying = None;
                Step::Failed(line)
            }
        }
    }

    /// The clipboard answered: the line that says how it went, unless another picture is being
    /// fetched by now.
    pub(crate) fn ended(&mut self, result: Result<(), String>) -> Option<String> {
        let copying = self.copying.take_if(|copying| copying.state.is_none())?;
        Some(match result {
            Ok(()) => copied_line(&copying.name),
            Err(why) => failed_line(&copying.name, &why),
        })
    }
}

/// `picture`, the picture of the row `row`, opening its menu with a right click, and with the
/// menu by it while `open`. It keeps its place in the widget tree either way, and with it its
/// focus.
pub(crate) fn under<'a>(
    picture: Element<'a, Message>,
    row: &Arc<str>,
    (key, name): (&MediaKey, &Arc<str>),
    open: bool,
) -> Element<'a, Message> {
    let picture = mouse_area(picture)
        .on_right_press(Message::PictureMenu(PictureMenuMsg::Open(Arc::clone(row))))
        .boxed();
    popover(picture, open.then(|| card(key, name)))
        .position(Position::Bottom)
        .gap(2)
        .on_close(Message::PictureMenu(PictureMenuMsg::Close))
        .boxed()
}

fn card<'a>(key: &MediaKey, name: &Arc<str>) -> Element<'a, Message> {
    let save = |open| {
        Message::Files(FilesMsg::Save {
            key: key.clone(),
            name: Arc::clone(name),
            open,
        })
    };
    let lines = Column::new()
        .spacing(2)
        .push(line(tr(COPY), copy(key, name)).id(FIRST_LINE).boxed())
        .push(line(tr(SAVE), save(false)).boxed())
        .push(line(tr(OPEN), save(true)).boxed());
    container(lines)
        .width(WIDTH)
        .padding(4)
        .style(look::raised)
        .boxed()
}

/// Copy the picture `key`, called `name`.
pub(crate) fn copy(key: &MediaKey, name: &Arc<str>) -> Message {
    Message::PictureMenu(PictureMenuMsg::Copy {
        key: key.clone(),
        name: Arc::clone(name),
    })
}

/// How wide the menu is: its longest line, on one line.
const WIDTH: f32 = 190.0;

fn line<'a>(label: &'static str, press: Message) -> FocusableButton<'a, Message> {
    focusable_button(text(label).size(look::size::SMALL), press)
        .width(iced::Fill)
        .padding([5, 10])
        .style(look::plain_row)
}
