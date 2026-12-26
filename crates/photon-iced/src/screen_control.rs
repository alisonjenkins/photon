//! Control of a shared screen (spec 021 B41): the button that asks for it, the layer over the
//! picture that passes the mouse and keyboard on, and the card on the sharer's side.
//!
//! The first click on the picture takes the mouse and keyboard there, and a click anywhere
//! else, or leaving the window, gives them back. So no key is typed on somebody's computer
//! that was not meant for it, and there is always a way out.

use iced::Color;
use iced::Element;
use iced::Event;
use iced::Fit;
use iced::Length;
use iced::Point;
use iced::Rectangle;
use iced::Renderer;
use iced::Size;
use iced::Theme;
use iced::Widget as _;
use iced::advanced::Layout;
use iced::advanced::Renderer as _;
use iced::advanced::Shell;
use iced::advanced::layout::Limits;
use iced::advanced::renderer::Quad;
use iced::advanced::renderer::Style;
use iced::advanced::text::Renderer as _;
use iced::advanced::widget::Tree;
use iced::advanced::widget::Widget;
use iced::advanced::widget::tree;
use iced::keyboard;
use iced::keyboard::key::Code;
use iced::keyboard::key::Physical;
use iced::mouse;
use iced::widget::column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::row;
use iced::widget::text;
use iced::window;
use photon_api::UserId;
use photon_api::frames::FrameTarget;
use photon_api::screen_control::ControlOf;
use photon_api::screen_control::NOTCH;
use photon_api::screen_control::PointerButton;
use photon_api::screen_control::ScreenAct;
use photon_api::screen_control::ScreenControlVm;
use photon_api::share_zoom::ShareZoom;
use photon_text::tr;

use crate::call_bar::CallBarMsg;
use crate::call_bar::MENU_GAP;
use crate::focusable_button::FocusableButton;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::stage::StageMsg;
use crate::tile::fit;
use crate::tile_chrome::fallback_name;

/// The words on a screen's button that asks its sharer.
pub const ASK: &str = "Ask to control";
/// The words on it while they have not answered.
pub const TAKE_BACK: &str = "Asked. Never mind";
/// The words on it after they said no.
pub const REFUSED: &str = "Control was declined";
/// The words on it while this user controls it.
pub const STOP: &str = "Stop controlling";
/// What the picture says while it is not clicked yet.
pub const HINT: &str = "Click to take control. Click outside to stop.";

/// The button on the shared screen at `target`.
#[must_use]
pub fn button<'a>(target: &FrameTarget, of: &ControlOf) -> Element<'a, StageMsg> {
    let words = match of {
        ControlOf::Asked(on) if on == target => tr(TAKE_BACK),
        ControlOf::Refused(on) if on == target => tr(REFUSED),
        ControlOf::Theirs(on) if on == target => tr(STOP),
        _ => tr(ASK),
    };
    focusable_button(text(words), StageMsg::Control(target.clone())).boxed()
}

/// `share`, the control that shares a screen, under a card for who asks to control it and one
/// for who does.
pub fn over<'a>(share: Element<'a, Message>, control: &ScreenControlVm) -> Element<'a, Message> {
    let cards: Vec<_> = control
        .controlled_by
        .iter()
        .map(controlled)
        .chain(control.asking.first().map(asked))
        .collect();
    let card = (!cards.is_empty()).then(|| {
        container(column(cards).spacing(12))
            .padding(10)
            .width(Fit.max(360))
            .style(look::raised)
    });
    popover(share, card)
        .position(popover::Position::Top)
        .gap(MENU_GAP)
        .boxed()
}

fn press(label: &str, message: Message) -> FocusableButton<'_, Message> {
    focusable_button(text(label).size(look::size::SMALL), message).padding([4, 10])
}

/// Who `user` is beyond doubt: people of two homeservers can have the same name.
fn whole_id<'a>(user: &UserId) -> Element<'a, Message> {
    text(user.to_string())
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .boxed()
}

fn controlled<'a>(user: &UserId) -> Element<'a, Message> {
    let words = tr!("{name} uses your mouse and keyboard.", name = fallback_name(user));
    let stop =
        press(tr!("Stop them"), Message::CallBar(CallBarMsg::TakeBackControl)).style(look::primary);
    column![text(words).size(look::size::BODY), whole_id(user), stop]
        .spacing(8)
        .boxed()
}

fn asked<'a>(user: &UserId) -> Element<'a, Message> {
    let words = tr!("{name} asks to control your screen.", name = fallback_name(user));
    let what = tr!("They could do anything on this computer that you can, until you stop them.");
    let answer = |allow| Message::Stage(StageMsg::LetControl(user.clone(), allow));
    let buttons = row![
        press(tr!("Not now"), answer(false)).style(look::ghost),
        press("Allow", answer(true)).style(look::primary),
    ]
    .spacing(8);
    column![
        text(words).size(look::size::BODY),
        whole_id(user),
        text(what).size(look::size::SMALL).style(look::quiet_text),
        buttons,
    ]
    .spacing(8)
    .boxed()
}

/// Lies over the picture of the screen this user controls.
pub(crate) struct ControlLayer {
    /// The picture's size in pixels.
    picture: (u32, u32),
    zoom: ShareZoom,
}

/// Where the mouse and keyboard are.
#[derive(Debug, Default)]
struct Hands {
    /// The picture was clicked: what they do is done there.
    there: bool,
    /// How many mouse buttons went down there and are still.
    pressed: u8,
    /// Where the pointer went since the last frame.
    moved: Option<ScreenAct>,
}

impl ControlLayer {
    pub(crate) const fn new(picture: (u32, u32), zoom: ShareZoom) -> Self {
        Self { picture, zoom }
    }

    /// Where the picture is drawn in a tile of `bounds`.
    fn shown_in(&self, bounds: Rectangle) -> Rectangle {
        let [across, down] = fit(self.picture.0, self.picture.1, bounds.size());
        let size = Size::new(bounds.width * across, bounds.height * down);
        Rectangle::new(
            Point::new(
                bounds.x + (bounds.width - size.width) / 2.0,
                bounds.y + (bounds.height - size.height) / 2.0,
            ),
            size,
        )
    }

    /// The pointer on the whole picture, at its edge when it is dragged past that.
    fn act_at(&self, pointer: Point, shown: Rectangle) -> ScreenAct {
        let view = self.zoom.view();
        let seen = view.size();
        let along = |at: f32, from: f32, side: f32, start: f32, seen: f32| {
            let share = ((at - from) / side.max(1.0)).clamp(0.0, 1.0);
            share.mul_add(seen, start)
        };
        ScreenAct::move_to(
            along(pointer.x, shown.x, shown.width, view.min.x, seen.x),
            along(pointer.y, shown.y, shown.height, view.min.y, seen.y),
        )
    }

    /// What `event` does on the other computer. `None` leaves it to this one.
    fn passed_on(
        &self,
        hands: &mut Hands,
        event: &Event,
        cursor: mouse::Cursor,
        shown: Rectangle,
    ) -> Option<Vec<ScreenAct>> {
        let over = cursor.position_over(shown);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let at = self.act_at(over?, shown);
                hands.there = true;
                hands.moved = None;
                hands.pressed = hands.pressed.saturating_add(1);
                let pressed =
                    pointer_button(*button).map(|button| ScreenAct::Button { button, down: true });
                Some(std::iter::once(at).chain(pressed).collect())
            }
            _ if !hands.there => None,
            Event::Mouse(mouse::Event::ButtonReleased(button)) => {
                hands.pressed = hands.pressed.saturating_sub(1);
                let released = pointer_button(*button).map(|button| ScreenAct::Button {
                    button,
                    down: false,
                });
                Some(hands.moved.take().into_iter().chain(released).collect())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let dragged = || cursor.position().filter(|_| hands.pressed > 0);
                let pointer = over.or_else(dragged)?;
                hands.moved = Some(self.act_at(pointer, shown));
                Some(Vec::new())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                over?;
                let scroll = scrolled(*delta);
                Some(hands.moved.take().into_iter().chain([scroll]).collect())
            }
            Event::Keyboard(
                keyboard::Event::KeyPressed { physical_key, .. }
                | keyboard::Event::KeyReleased { physical_key, .. },
            ) => {
                let down = matches!(event, Event::Keyboard(keyboard::Event::KeyPressed { .. }));
                let Physical::Code(code) = physical_key else {
                    return Some(Vec::new());
                };
                let key = key_code(*code).map(|code| ScreenAct::Key { code, down });
                Some(hands.moved.take().into_iter().chain(key).collect())
            }
            Event::Window(window::Event::RedrawRequested(_)) => {
                hands.moved.take().map(|moved| vec![moved])
            }
            _ => None,
        }
    }
}

/// Whether `event` gives the mouse and keyboard back.
fn ends(event: &Event, cursor: mouse::Cursor, shown: Rectangle) -> bool {
    match event {
        Event::Mouse(mouse::Event::ButtonPressed(_)) => !cursor.is_over(shown),
        Event::Window(window::Event::Unfocused) => true,
        _ => false,
    }
}

impl iced::advanced::widget::Meta for ControlLayer {}

impl Widget<StageMsg, Theme, Renderer> for ControlLayer {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Hands>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Hands::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, _: &Renderer, limits: &Limits) {
        tree.size = limits.resolve(Length::Fill, Length::Fill, Size::ZERO);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _: &Renderer,
        shell: &mut Shell<'_, StageMsg>,
        _: &Rectangle,
    ) {
        let hands = tree.state.downcast_mut::<Hands>();
        let shown = self.shown_in(layout.bounds());
        if hands.there && ends(event, cursor, shown) {
            *hands = Hands::default();
            shell.publish(StageMsg::LetGo);
            shell.request_redraw();
            return;
        }
        let was_there = hands.there;
        let Some(acts) = self.passed_on(hands, event, cursor, shown) else {
            return;
        };
        if !acts.is_empty() {
            shell.publish(StageMsg::Act(acts));
        }
        // Moves wait for the next frame, so that a fast mouse is not a message each.
        if hands.moved.is_some() || !was_there {
            shell.request_redraw();
        }
        if !matches!(event, Event::Window(_)) {
            shell.capture_event();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &Style,
        layout: Layout,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let shown = self.shown_in(layout.bounds());
        if !tree.state.downcast_ref::<Hands>().there {
            hint(renderer, shown);
            return;
        }
        let mut edge = Quad {
            bounds: shown,
            ..Quad::default()
        };
        edge.border.color = look::accent(theme);
        edge.border.width = 3.0;
        renderer.fill_quad(edge, Color::TRANSPARENT);
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(self.shown_in(layout.bounds())) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }
}

/// [`HINT`] along the top of the picture, on a dark band so that it reads on any.
fn hint(renderer: &mut Renderer, shown: Rectangle) {
    let band = Rectangle {
        height: shown.height.min(28.0),
        ..shown
    };
    let under = Quad {
        bounds: band,
        ..Quad::default()
    };
    renderer.fill_quad(
        under,
        Color {
            a: 0.7,
            ..Color::BLACK
        },
    );
    let words = iced::advanced::Text {
        content: tr(HINT).to_owned(),
        bounds: band.size(),
        size: look::size::SMALL.into(),
        line_height: iced::advanced::text::LineHeight::default(),
        font: iced::Font::DEFAULT,
        align_x: iced::advanced::text::Alignment::Center,
        align_y: iced::alignment::Vertical::Center,
        shaping: iced::advanced::text::Shaping::Advanced,
        wrapping: iced::advanced::text::Wrapping::None,
        ellipsis: iced::advanced::text::Ellipsis::End,
        hint_factor: None,
    };
    // On its own dark band: light in every look.
    renderer.fill_text(words, band.center(), Color::WHITE, band);
}

const fn pointer_button(button: mouse::Button) -> Option<PointerButton> {
    Some(match button {
        mouse::Button::Left => PointerButton::Left,
        mouse::Button::Right => PointerButton::Right,
        mouse::Button::Middle => PointerButton::Middle,
        mouse::Button::Back => PointerButton::Back,
        mouse::Button::Forward => PointerButton::Forward,
        mouse::Button::Other(_) => return None,
    })
}

/// How many pixels a touchpad moves for what is a wheel's notch.
const PIXELS_PER_NOTCH: f32 = 50.0;

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a float to integer cast saturates"
)]
fn scrolled(delta: mouse::ScrollDelta) -> ScreenAct {
    let (x, y) = match delta {
        mouse::ScrollDelta::Lines { x, y } => (x, y),
        mouse::ScrollDelta::Pixels { x, y } => (x / PIXELS_PER_NOTCH, y / PIXELS_PER_NOTCH),
    };
    let steps = |notches: f32| (notches * f32::from(NOTCH)).round() as i16;
    // iced counts up and left as more, the other computer down and right.
    ScreenAct::Scroll(steps(-x), steps(-y))
}

/// The number Linux gives the key at `code`; `None` for keys no usual keyboard has.
#[allow(clippy::too_many_lines, reason = "one line for each key")]
const fn key_code(code: Code) -> Option<u16> {
    Some(match code {
        Code::Escape => 1,
        Code::Digit1 => 2,
        Code::Digit2 => 3,
        Code::Digit3 => 4,
        Code::Digit4 => 5,
        Code::Digit5 => 6,
        Code::Digit6 => 7,
        Code::Digit7 => 8,
        Code::Digit8 => 9,
        Code::Digit9 => 10,
        Code::Digit0 => 11,
        Code::Minus => 12,
        Code::Equal => 13,
        Code::Backspace => 14,
        Code::Tab => 15,
        Code::KeyQ => 16,
        Code::KeyW => 17,
        Code::KeyE => 18,
        Code::KeyR => 19,
        Code::KeyT => 20,
        Code::KeyY => 21,
        Code::KeyU => 22,
        Code::KeyI => 23,
        Code::KeyO => 24,
        Code::KeyP => 25,
        Code::BracketLeft => 26,
        Code::BracketRight => 27,
        Code::Enter => 28,
        Code::ControlLeft => 29,
        Code::KeyA => 30,
        Code::KeyS => 31,
        Code::KeyD => 32,
        Code::KeyF => 33,
        Code::KeyG => 34,
        Code::KeyH => 35,
        Code::KeyJ => 36,
        Code::KeyK => 37,
        Code::KeyL => 38,
        Code::Semicolon => 39,
        Code::Quote => 40,
        Code::Backquote => 41,
        Code::ShiftLeft => 42,
        Code::Backslash => 43,
        Code::KeyZ => 44,
        Code::KeyX => 45,
        Code::KeyC => 46,
        Code::KeyV => 47,
        Code::KeyB => 48,
        Code::KeyN => 49,
        Code::KeyM => 50,
        Code::Comma => 51,
        Code::Period => 52,
        Code::Slash => 53,
        Code::ShiftRight => 54,
        Code::NumpadMultiply => 55,
        Code::AltLeft => 56,
        Code::Space => 57,
        Code::CapsLock => 58,
        Code::F1 => 59,
        Code::F2 => 60,
        Code::F3 => 61,
        Code::F4 => 62,
        Code::F5 => 63,
        Code::F6 => 64,
        Code::F7 => 65,
        Code::F8 => 66,
        Code::F9 => 67,
        Code::F10 => 68,
        Code::NumLock => 69,
        Code::ScrollLock => 70,
        Code::Numpad7 => 71,
        Code::Numpad8 => 72,
        Code::Numpad9 => 73,
        Code::NumpadSubtract => 74,
        Code::Numpad4 => 75,
        Code::Numpad5 => 76,
        Code::Numpad6 => 77,
        Code::NumpadAdd => 78,
        Code::Numpad1 => 79,
        Code::Numpad2 => 80,
        Code::Numpad3 => 81,
        Code::Numpad0 => 82,
        Code::NumpadDecimal => 83,
        Code::IntlBackslash => 86,
        Code::F11 => 87,
        Code::F12 => 88,
        Code::IntlRo => 89,
        Code::NumpadEnter => 96,
        Code::ControlRight => 97,
        Code::NumpadDivide => 98,
        Code::PrintScreen => 99,
        Code::AltRight => 100,
        Code::Home => 102,
        Code::ArrowUp => 103,
        Code::PageUp => 104,
        Code::ArrowLeft => 105,
        Code::ArrowRight => 106,
        Code::End => 107,
        Code::ArrowDown => 108,
        Code::PageDown => 109,
        Code::Insert => 110,
        Code::Delete => 111,
        Code::Pause => 119,
        Code::IntlYen => 124,
        Code::SuperLeft => 125,
        Code::SuperRight => 126,
        Code::ContextMenu => 127,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_turns_the_way_it_does_here() {
        let up = mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 };
        assert_eq!(scrolled(up), ScreenAct::Scroll(0, -NOTCH));
        let down_and_right = mouse::ScrollDelta::Pixels {
            x: -25.0,
            y: -100.0,
        };
        assert_eq!(
            scrolled(down_and_right),
            ScreenAct::Scroll(NOTCH / 2, 2 * NOTCH)
        );
    }

    #[test]
    fn a_zoomed_picture_is_controlled_where_it_shows() {
        let shown = Rectangle::new(Point::new(100.0, 0.0), Size::new(200.0, 100.0));
        let whole = ControlLayer::new((200, 100), ShareZoom::FIT);
        let at = Point::new(200.0, 25.0);
        assert_eq!(whole.act_at(at, shown), ScreenAct::Move(5_000, 2_500));
        assert_eq!(
            whole.act_at(Point::new(900.0, -5.0), shown),
            ScreenAct::Move(10_000, 0)
        );
    }
}
