//! The list of people in a call that the desktop shows over other windows, drawn with iced's
//! own widgets and fonts but without a window or the graphics card (B15).

use iced::advanced::Layout;
use iced::advanced::layout::Limits;
use iced::advanced::mouse;
use iced::advanced::renderer::{Headless, Settings, Style};
use iced::advanced::Widget as _;
use iced::advanced::widget::Tree;
use iced::futures;
use iced::widget::{Column, container, row, text};
use iced::Widget as _;
use iced::{Center, Color, Element, Fit, Rectangle, Renderer, Size, Theme};
use photon_native::overlay::{Painted, Painter, Scale};
use photon_platform::overlay::{OverlayPerson, OverlayView, Quiet};
use photon_text::tr;

use crate::icons::{self, Icon};

// These do not follow the theme: the list lies over a game, not over Photon.
const BACK: Color = Color::from_rgba(0.04, 0.05, 0.09, 0.82);
const NAME: Color = Color::from_rgb(0.80, 0.83, 0.90);
const NAME_TALKING: Color = Color::WHITE;
const RING: Color = Color::from_rgb(0.25, 0.85, 0.50);
const DISC: Color = Color::from_rgb(0.27, 0.30, 0.42);
const OFF: Color = Color::from_rgb(0.95, 0.50, 0.50);

const DISC_SIZE: f32 = 24.0;
const NAME_SIZE: f32 = 14.0;
/// A longer name is cut short.
const NAME_WIDTH: f32 = 160.0;

/// Draws the list on the processor.
struct Software(Renderer);

/// What paints the list, or `None` when iced was built without its software renderer.
#[must_use]
pub fn painter() -> Option<Box<dyn Painter>> {
    // The software renderer is made without waiting for anything.
    let made = <Renderer as Headless>::new(Settings::default(), Some("software"));
    Some(Box::new(Software(futures::FutureExt::now_or_never(made)??)))
}

impl Painter for Software {
    fn paint(&mut self, view: &OverlayView, scale: Scale) -> Painted {
        let renderer = &mut self.0;
        let mut list = list(view);
        let mut tree = Tree::empty();
        tree.diff(&mut list);
        list.layout(&mut tree, renderer, &Limits::new(Size::ZERO, Size::INFINITE));
        let size = (whole(tree.size.width), whole(tree.size.height));
        let area = Rectangle::with_size(tree.size);
        iced::advanced::Renderer::reset(renderer, area);
        list.draw(
            &tree,
            renderer,
            &Theme::Dark,
            &Style { text_color: NAME },
            Layout::new(tree.size),
            mouse::Cursor::Unavailable,
            &area,
        );
        let shown = Size::new(scale.pixels(size.0), scale.pixels(size.1));
        let mut pixels = renderer.screenshot(shown, scale.factor(), Color::TRANSPARENT);
        for pixel in pixels.as_chunks_mut::<4>().0 {
            // Wayland has blue first.
            pixel.swap(0, 2);
        }
        Painted { size, pixels }
    }
}

/// `length` rounded up to a whole pixel.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a float converts to the nearest value a u32 has"
)]
const fn whole(length: f32) -> u32 {
    length.ceil() as u32
}

fn list<'a>(view: &OverlayView) -> Element<'a, ()> {
    let people = view.people.iter().map(person);
    let mut list = Column::with_children(people).spacing(6);
    if view.more > 0 {
        let more = tr!("and {count} more", count = view.more);
        list = list.push(text(more).size(12).color(NAME).boxed());
    }
    container(list)
        .padding([8, 10])
        .style(|_| container::Style {
            background: Some(BACK.into()),
            border: iced::border::rounded(12),
            ..container::Style::default()
        })
        .boxed()
}

fn person<'a>(person: &OverlayPerson) -> Element<'a, ()> {
    let speaking = person.speaking;
    let initial: String = person
        .name
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    let disc = container(text(initial).size(12).color(NAME_TALKING))
        .center(DISC_SIZE)
        .style(move |_| container::Style {
            background: Some(DISC.into()),
            border: iced::border::rounded(DISC_SIZE / 2.0)
                .width(if speaking { 2.0 } else { 0.0 })
                .color(RING),
            ..container::Style::default()
        });
    let name = text(person.name.clone())
        .size(NAME_SIZE)
        .wrapping(text::Wrapping::None)
        .ellipsis(text::Ellipsis::End)
        .color(if speaking { NAME_TALKING } else { NAME });
    let quiet = person.quiet.map(|quiet| {
        let icon = match quiet {
            Quiet::Muted => Icon::MicOff,
            Quiet::Deafened => Icon::HeadphonesOff,
        };
        icons::icon(icon, NAME_SIZE, OFF)
    });
    row![disc, container(name).width(Fit.max(NAME_WIDTH)), quiet]
        .spacing(8)
        .align_y(Center)
        .boxed()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn view(names: &[(&str, bool)]) -> OverlayView {
        let people = names.iter().map(|(name, speaking)| OverlayPerson {
            name: (*name).to_owned(),
            speaking: *speaking,
            quiet: None,
        });
        OverlayView {
            people: people.collect(),
            ..OverlayView::default()
        }
    }

    #[test]
    fn the_picture_is_as_large_as_it_says_and_see_through_at_its_corner() {
        let mut software = painter().expect("the software renderer");
        let painted = software.paint(&view(&[("ana", false)]), Scale::ONE);
        let (width, height) = painted.size;
        assert_eq!(u32::try_from(painted.pixels.len()), Ok(width * height * 4));
        assert_eq!(
            painted.pixels.first_chunk(),
            Some(&[0; 4]),
            "the corner is round"
        );
        let middle = usize::try_from(height / 2 * width * 4 + 8).expect("it fits");
        let back = painted.pixels.get(middle + 3).copied().unwrap_or_default();
        assert!(
            (150..250).contains(&back),
            "the game shines through: {back}"
        );
    }

    #[test]
    fn talking_does_not_move_the_list() {
        let mut software = painter().expect("the software renderer");
        let quiet = software.paint(&view(&[("ana", false), ("bo", false)]), Scale::ONE);
        let talking = software.paint(&view(&[("ana", true), ("bo", false)]), Scale::ONE);
        assert_eq!(quiet.size, talking.size);
        assert_ne!(quiet.pixels, talking.pixels);
    }

    #[test]
    fn a_long_name_is_cut_short() {
        let mut software = painter().expect("the software renderer");
        let long = "a".repeat(200);
        let painted = software.paint(&view(&[(&long, false)]), Scale::ONE);
        assert!(painted.size.0 < 240, "{}", painted.size.0);
    }
}
