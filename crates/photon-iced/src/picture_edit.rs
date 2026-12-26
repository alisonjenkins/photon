//! The card that changes an attached picture before it is sent: draw on it, black out a part,
//! crop it, turn it.
//!
//! The core makes the picture from the file and the list of edits, off the window's thread.
//! Until it answers, the newest edits are drawn over the picture on show, so a line stays where
//! it was drawn.

use std::iter;
use std::sync::Arc;

use iced::Color;
use iced::Element;
use iced::Fill;
use iced::Point;
use iced::Size;
use iced::Theme;
use iced::Widget as _;
use iced::mouse;
use iced::widget::Stack;
use iced::widget::column;
use iced::widget::container;
use iced::widget::image;
use iced::widget::mouse_area;
use iced::widget::pin;
use iced::widget::responsive;
use iced::widget::row;
use iced::widget::text;
use photon_api::DraftId;
use photon_api::drafts::DraftAttachment;
use photon_api::media::Picture;
use photon_api::picture_edit::Ink;
use photon_api::picture_edit::NotEditable;
use photon_api::picture_edit::Part;
use photon_api::picture_edit::PictureEdit;
use photon_api::picture_edit::Spot;
use photon_api::picture_edit::line_reach;
use photon_text::tr;

use crate::composer::ComposerMsg;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::handle_of;
use crate::shell::Message;

/// The button on an attached picture that opens the card.
pub const EDIT: &str = "Edit";
/// The tool that draws lines.
pub const DRAW: &str = "Draw";
/// The tool that paints a part black.
pub const BLACK_OUT: &str = "Black out";
/// The tool that keeps a part.
pub const CROP: &str = "Crop";
/// The button that turns the picture.
pub const TURN: &str = "Turn";
/// The button that takes the last edit back.
pub const UNDO: &str = "Undo";
/// The button that puts the edited picture on the message.
pub const DONE: &str = "Done";
/// The button that leaves the picture as it was.
pub const CANCEL: &str = "Cancel";

/// Something about editing the attached picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PictureEditMsg {
    /// Leave the picture as it was.
    Cancel,
    /// Put the edited picture on the message.
    Done,
    /// The core made the picture that `made` asked for.
    Drawn {
        made: Made,
        result: Result<Picture, NotEditable>,
    },
    /// Draw in this colour.
    Ink(Ink),
    /// The edited picture is a file, or could not be made one.
    Kept(Result<DraftAttachment, NotEditable>),
    /// The pointer is at this place of the picture.
    Move(Spot),
    /// Edit the picture attached to the message.
    Open,
    Press,
    Release,
    /// Use this tool.
    Tool(Tool),
    /// Turn the picture clockwise.
    Turn,
    /// Take the last edit back.
    Undo,
}

const fn send(message: PictureEditMsg) -> Message {
    Message::Composer(ComposerMsg::EditPicture(message))
}

/// What a drag over the picture does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Draw,
    Cover,
    Crop,
}

/// Which picture the core was asked for: an answer for an older one is not the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Made {
    /// Counts up with each change to the list of edits, and with each card opened.
    change: u64,
    /// How many edits are in it.
    edits: usize,
}

/// What to ask the core for.
#[derive(Debug, PartialEq, Eq)]
pub struct Ask {
    pub made: Made,
    pub file: Arc<[u8]>,
    pub edits: Vec<PictureEdit>,
}

/// The card's state.
#[derive(Debug, Default)]
pub struct PictureEditArea {
    open: Option<Open>,
    /// The last change made on any card.
    change: u64,
}

#[derive(Debug)]
struct Open {
    /// The change it opened with: an answer to an older one is for a card closed since.
    since: u64,
    draft: DraftId,
    filename: Arc<str>,
    file: Arc<[u8]>,
    edits: Vec<PictureEdit>,
    shown: Option<Shown>,
    failed: Option<NotEditable>,
    /// The core is making a picture.
    asked: bool,
    /// Done was pressed.
    ending: bool,
    tool: Tool,
    ink: Ink,
    pointer: Option<Spot>,
    /// Where the drag under way went.
    drag: Vec<Spot>,
}

/// The picture on show.
#[derive(Debug)]
struct Shown {
    picture: Picture,
    handle: image::Handle,
    made: Made,
}

impl PictureEditArea {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Open the card for `attachment`, which waits on `draft`.
    pub fn open(&mut self, draft: DraftId, attachment: &DraftAttachment) -> Option<Ask> {
        self.open = Some(Open {
            since: self.change.wrapping_add(1),
            draft,
            filename: Arc::clone(&attachment.filename),
            file: Arc::clone(&attachment.bytes),
            edits: Vec::new(),
            shown: None,
            failed: None,
            asked: false,
            ending: false,
            tool: Tool::default(),
            ink: Ink::default(),
            pointer: None,
            drag: Vec::new(),
        });
        self.changed()
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    /// The draft whose picture is edited, and the file it was.
    #[must_use]
    pub fn editing(&self) -> Option<(&DraftId, &Arc<[u8]>)> {
        self.open.as_ref().map(|open| (&open.draft, &open.file))
    }

    pub const fn use_tool(&mut self, tool: Tool) {
        if let Some(open) = &mut self.open {
            open.tool = tool;
        }
    }

    pub const fn use_ink(&mut self, ink: Ink) {
        if let Some(open) = &mut self.open {
            open.ink = ink;
            open.tool = Tool::Draw;
        }
    }

    pub fn point_at(&mut self, spot: Spot) {
        if let Some(open) = &mut self.open {
            open.pointer = Some(spot);
            if !open.drag.is_empty() && open.drag.last() != Some(&spot) {
                open.drag.push(spot);
            }
        }
    }

    /// Start a drag. One over a picture about to change shape would land elsewhere, so it waits.
    pub fn press(&mut self) {
        if let Some(open) = &mut self.open
            && !open.ending
            && !open.coming().iter().any(changes_shape)
        {
            open.drag = open.pointer.into_iter().collect();
        }
    }

    /// The drag ended, which may make an edit.
    pub fn release(&mut self) -> Option<Ask> {
        let open = self.open.as_mut()?;
        let through = std::mem::take(&mut open.drag);
        let edit = open.edit_of(through)?;
        self.add(edit)
    }

    pub fn add(&mut self, edit: PictureEdit) -> Option<Ask> {
        let open = self.open.as_mut().filter(|open| !open.ending)?;
        open.edits.push(edit);
        self.changed()
    }

    pub fn undo(&mut self) -> Option<Ask> {
        let open = self.open.as_mut().filter(|open| !open.ending)?;
        open.edits.pop()?;
        self.changed()
    }

    fn changed(&mut self) -> Option<Ask> {
        self.change = self.change.wrapping_add(1);
        self.ask()
    }

    /// Ask for the picture as it is now, unless one is being made: the next follows it.
    fn ask(&mut self) -> Option<Ask> {
        let open = self.open.as_mut().filter(|open| !open.asked)?;
        open.asked = true;
        Some(Ask {
            made: Made {
                change: self.change,
                edits: open.edits.len(),
            },
            file: Arc::clone(&open.file),
            edits: open.edits.clone(),
        })
    }

    /// The core answered. Returns what to ask next, when there were edits since.
    pub fn drawn(&mut self, made: Made, result: Result<Picture, NotEditable>) -> Option<Ask> {
        let change = self.change;
        let open = self.open.as_mut().filter(|open| made.change >= open.since)?;
        open.asked = false;
        match result {
            Ok(picture) => {
                open.shown = Some(Shown {
                    handle: handle_of(&picture),
                    picture,
                    made,
                });
            }
            Err(error) => {
                open.failed = Some(error);
                return None;
            }
        }
        if made.change == change { None } else { self.ask() }
    }

    pub const fn end(&mut self) {
        if let Some(open) = &mut self.open {
            open.ending = true;
        }
    }

    /// The name and the picture to keep, once Done was pressed and every edit is in it.
    pub fn ended(&mut self) -> Option<(Arc<str>, Picture)> {
        let change = self.change;
        let open = self.open.as_ref().filter(|open| open.ending)?;
        let shown = open.shown.as_ref().filter(|shown| shown.made.change == change)?;
        Some((Arc::clone(&open.filename), shown.picture.clone()))
    }

    pub const fn fail(&mut self, error: NotEditable) {
        if let Some(open) = &mut self.open {
            open.failed = Some(error);
        }
    }

    /// Whether anything was changed.
    #[must_use]
    pub fn is_changed(&self) -> bool {
        self.open.as_ref().is_some_and(|open| !open.edits.is_empty())
    }

    /// The card; `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let open = self.open.as_ref()?;
        let small = |label: &'static str| text(label).size(look::size::SMALL);
        let cancel = focusable_button(small(tr(CANCEL)), send(PictureEditMsg::Cancel))
            .style(look::secondary);
        if let Some(why) = open.failed {
            let lines = column![text(why.to_string()).size(look::size::BODY), cancel].spacing(12);
            return Some(container(lines).padding(16).width(420).boxed());
        }
        let tool = |label: &'static str, tool: Tool| {
            focusable_button(small(label), send(PictureEditMsg::Tool(tool)))
                .style(look::row(open.tool == tool))
        };
        let inks = Ink::ALL.map(|ink| ink_button(ink, open.tool == Tool::Draw && open.ink == ink));
        let tools = row![
            tool(tr(DRAW), Tool::Draw),
            iced::widget::Row::with_children(inks).spacing(4),
            tool(tr(BLACK_OUT), Tool::Cover),
            tool(tr(CROP), Tool::Crop),
            focusable_button(small(tr(TURN)), send(PictureEditMsg::Turn)).style(look::row(false)),
        ]
        .spacing(8)
        .align_y(iced::Center);
        let foot = row![
            focusable_button(small(tr(DONE)), send(PictureEditMsg::Done)).style(look::primary),
            cancel,
        ]
        .spacing(8);
        let foot = if open.edits.is_empty() {
            foot
        } else {
            foot.push(
                focusable_button(small(tr(UNDO)), send(PictureEditMsg::Undo))
                    .style(look::ghost)
                    .boxed(),
            )
        };
        let picture = responsive(move |room| {
            open.shown.as_ref().map_or_else(
                || container(text(tr!("Opening the picture…"))).center(Fill).boxed(),
                |shown| container(open.pad(shown, room)).center(Fill).boxed(),
            )
        });
        Some(
            container(column![tools, picture, foot].spacing(12))
                .padding(16)
                .width(Fill.max(1100))
                .height(Fill.max(800))
                .boxed(),
        )
    }
}

impl Open {
    /// The edits that are not in the picture on show yet.
    fn coming(&self) -> &[PictureEdit] {
        let shown = self.shown.as_ref().map_or(0, |shown| shown.made.edits);
        self.edits.get(shown..).unwrap_or_default()
    }

    /// What a drag through these places does.
    fn edit_of(&self, through: Vec<Spot>) -> Option<PictureEdit> {
        let part = Part::between(*through.first()?, *through.last()?);
        match self.tool {
            Tool::Draw => Some(PictureEdit::Draw {
                through,
                ink: self.ink,
            }),
            Tool::Cover => part.is_meant().then_some(PictureEdit::Cover(part)),
            Tool::Crop => part.is_meant().then_some(PictureEdit::Crop(part)),
        }
    }

    /// The picture as large as it fits in `room`, with what is drawn on it now.
    fn pad(&self, shown: &Shown, room: Size) -> Element<'_, Message> {
        let view = View::fitting(&shown.picture, room);
        let mut layers = Stack::<Element<'_, Message>>::new()
            .push(
                image(shown.handle.clone())
                    .width(view.size.width)
                    .height(view.size.height)
                    .boxed(),
            )
            .width(view.size.width)
            .height(view.size.height)
            .clip(true);
        for edit in self.coming() {
            layers = layers.extend(view.over(edit));
        }
        if let Some(edit) = self.edit_of(self.drag.clone()) {
            layers = layers.extend(view.over(&edit));
        }
        mouse_area(layers)
            .on_move(move |at| send(PictureEditMsg::Move(view.spot(at))))
            .on_press(send(PictureEditMsg::Press))
            .on_release(send(PictureEditMsg::Release))
            .on_exit(send(PictureEditMsg::Release))
            .interaction(mouse::Interaction::Crosshair)
            .boxed()
    }
}

const fn changes_shape(edit: &PictureEdit) -> bool {
    matches!(edit, PictureEdit::Crop(_) | PictureEdit::Turn)
}

/// How the picture stands on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    size: Size,
    /// Screen pixels to one of the picture's.
    scale: f32,
    /// The picture's last column and row.
    last: Spot,
    reach: f32,
}

impl View {
    fn fitting(picture: &Picture, room: Size) -> Self {
        // The core makes none larger.
        let side = |side: u32| u16::try_from(side).unwrap_or(u16::MAX).max(1);
        let (width, height) = (side(picture.width), side(picture.height));
        let (wide, high) = (f32::from(width), f32::from(height));
        let scale = (room.width / wide).min(room.height / high).clamp(0.001, 1.0);
        Self {
            size: Size::new(wide * scale, high * scale),
            scale,
            last: Spot {
                x: width.saturating_sub(1),
                y: height.saturating_sub(1),
            },
            reach: f32::from(line_reach(picture.width, picture.height)),
        }
    }

    /// The pixel of the picture under `at`.
    #[allow(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is kept within the picture, whose sides are u16"
    )]
    fn spot(self, at: Point) -> Spot {
        let pixel = |at: f32, last: u16| (at / self.scale).clamp(0.0, f32::from(last)) as u16;
        Spot {
            x: pixel(at.x, self.last.x),
            y: pixel(at.y, self.last.y),
        }
    }

    fn at(self, spot: Spot) -> Point {
        Point::new(
            f32::from(spot.x) * self.scale,
            f32::from(spot.y) * self.scale,
        )
    }

    /// `edit`, drawn over a picture it is not in yet.
    fn over<'a>(self, edit: &PictureEdit) -> Vec<Element<'a, Message>> {
        match edit {
            PictureEdit::Draw { through, ink } => self.line(through, *ink),
            PictureEdit::Cover(part) => vec![self.block(*part, Color::BLACK, |_| Color::BLACK)],
            PictureEdit::Crop(part) => {
                vec![self.block(*part, Color::TRANSPARENT, look::accent)]
            }
            PictureEdit::Turn => Vec::new(),
        }
    }

    fn block<'a>(self, part: Part, fill: Color, edge: fn(&Theme) -> Color) -> Element<'a, Message> {
        let from = self.at(Spot {
            x: part.left,
            y: part.top,
        });
        let to = self.at(Spot {
            x: part.right,
            y: part.bottom,
        });
        let block = container(text(""))
            .width((to.x - from.x).max(1.0))
            .height((to.y - from.y).max(1.0))
            .style(move |theme| container::Style {
                background: Some(fill.into()),
                border: iced::border::width(2).color(edge(theme)),
                ..container::Style::default()
            });
        pin(block).position(from).boxed()
    }

    /// The line as dots, close enough to touch.
    fn line<'a>(self, through: &[Spot], ink: Ink) -> Vec<Element<'a, Message>> {
        let reach = (self.reach * self.scale).max(1.0);
        let [red, green, blue] = ink.rgb();
        let colour = Color::from_rgb8(red, green, blue);
        let dot = |at: Point| {
            let dot = container(text(""))
                .width(reach * 2.0)
                .height(reach * 2.0)
                .style(move |_| container::Style {
                    background: Some(colour.into()),
                    border: iced::border::rounded(reach),
                    ..container::Style::default()
                });
            pin(dot)
                .position(Point::new(at.x - reach, at.y - reach))
                .boxed()
        };
        let mut dots: Vec<_> = through.first().map(|only| dot(self.at(*only))).into_iter().collect();
        for ends in through.windows(2) {
            let [from, to] = ends else { continue };
            let (from, to) = (self.at(*from), self.at(*to));
            let long = from.distance(to);
            let shares = iter::successors(Some(reach), |gone| Some(gone + reach))
                .take_while(|gone| *gone < long)
                .map(|gone| gone / long);
            dots.extend(shares.map(|share| {
                dot(Point::new(
                    (to.x - from.x).mul_add(share, from.x),
                    (to.y - from.y).mul_add(share, from.y),
                ))
            }));
            dots.push(dot(to));
        }
        dots
    }
}

fn ink_button<'a>(ink: Ink, used: bool) -> Element<'a, Message> {
    let [red, green, blue] = ink.rgb();
    let colour = Color::from_rgb8(red, green, blue);
    let swatch = container(text("")).width(14).height(14).style(move |_| container::Style {
        background: Some(colour.into()),
        border: iced::border::rounded(7),
        ..container::Style::default()
    });
    let button = focusable_button(swatch, send(PictureEditMsg::Ink(ink)))
        .named(ink.name())
        .padding(6)
        .style(look::row(used));
    iced::widget::tooltip(
        button,
        container(text(ink.name()).size(look::size::SMALL))
            .padding([4, 8])
            .style(look::raised),
    )
    .position(iced::widget::tooltip::Position::Bottom)
    .boxed()
}

/// The button beside an attached picture.
#[must_use]
pub fn edit_button<'a>() -> Element<'a, Message> {
    focusable_button(text(tr(EDIT)).size(look::size::SMALL), send(PictureEditMsg::Open))
        .style(look::ghost)
        .boxed()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use photon_api::RoomId;

    use super::*;

    fn picture(width: u32, height: u32) -> Picture {
        Picture {
            width,
            height,
            rgba: Arc::from([]),
        }
    }

    fn opened() -> (PictureEditArea, Ask) {
        let mut area = PictureEditArea::default();
        let ask = open(&mut area);
        (area, ask)
    }

    fn open(area: &mut PictureEditArea) -> Ask {
        let attachment = DraftAttachment {
            filename: "image.png".into(),
            bytes: Arc::from([1, 2, 3]),
            preview: None,
        };
        let draft = DraftId::Composer(RoomId::new("!room:example.org"));
        area.open(draft, &attachment).expect("the picture is asked for")
    }

    fn drag(area: &mut PictureEditArea, from: (u16, u16), to: (u16, u16)) -> Option<Ask> {
        area.point_at(Spot { x: from.0, y: from.1 });
        area.press();
        area.point_at(Spot { x: to.0, y: to.1 });
        area.release()
    }

    #[test]
    fn edits_made_while_the_core_works_go_with_the_next_ask() {
        let (mut area, first) = opened();
        assert!(drag(&mut area, (1, 1), (9, 9)).is_none(), "asked while it works");
        area.use_tool(Tool::Cover);
        assert!(drag(&mut area, (1, 1), (9, 9)).is_none());
        let next = area.drawn(first.made, Ok(picture(20, 20))).expect("there were edits");
        assert_eq!(next.edits.len(), 2);
        assert!(area.drawn(next.made, Ok(picture(20, 20))).is_none());
    }

    #[test]
    fn done_waits_for_the_last_edit() {
        let (mut area, first) = opened();
        area.drawn(first.made, Ok(picture(20, 20)));
        let turned = area.add(PictureEdit::Turn).expect("asked");
        area.end();
        assert!(area.ended().is_none(), "the turn is not in it");
        assert!(area.add(PictureEdit::Turn).is_none(), "edited after Done");
        assert!(area.drawn(turned.made, Ok(picture(10, 20))).is_none());
        let (name, made) = area.ended().expect("it is made");
        assert_eq!((&*name, made.width), ("image.png", 10));
    }

    #[test]
    fn a_slip_crops_nothing_and_undo_takes_back_the_last() {
        let (mut area, first) = opened();
        area.drawn(first.made, Ok(picture(20, 20)));
        assert!(area.undo().is_none());
        area.use_tool(Tool::Crop);
        assert!(drag(&mut area, (5, 5), (6, 6)).is_none());
        assert!(!area.is_changed());
        let cropped = drag(&mut area, (5, 5), (15, 15)).expect("asked");
        assert_eq!(cropped.edits.len(), 1);
        assert!(drag(&mut area, (1, 1), (9, 9)).is_none(), "cropped the picture before");
        area.drawn(cropped.made, Ok(picture(11, 11)));
        assert_eq!(area.undo().map(|ask| ask.edits), Some(Vec::new()));
    }

    #[test]
    fn an_answer_for_a_card_closed_since_is_not_shown_on_the_next() {
        let (mut area, late) = opened();
        area.close();
        assert!(area.drawn(late.made, Ok(picture(20, 20))).is_none());
        let next = open(&mut area);
        assert!(area.drawn(late.made, Err(NotEditable)).is_none());
        area.end();
        assert!(area.ended().is_none(), "the picture before is kept");
        area.drawn(next.made, Ok(picture(30, 30)));
        assert_eq!(area.ended().map(|(_, made)| made.width), Some(30));
    }

    #[test]
    fn the_pointer_is_on_the_pixel_it_is_over() {
        let view = View::fitting(&picture(400, 200), Size::new(200.0, 200.0));
        assert_eq!(view.size, Size::new(200.0, 100.0));
        assert_eq!(view.spot(Point::new(100.0, 50.0)), Spot { x: 200, y: 100 });
        assert_eq!(view.spot(Point::new(900.0, -5.0)), Spot { x: 399, y: 0 });
        let small = View::fitting(&picture(40, 20), Size::new(200.0, 200.0));
        assert_eq!(small.size, Size::new(40.0, 20.0), "a small picture is not blown up");
    }
}
