//! What somebody does with the mouse and keyboard of a screen shared with them.

/// How far a place can be across the screen, or down it.
pub const ACROSS: u16 = 10_000;
/// A wheel's notch, in the steps a scroll counts.
pub const NOTCH: i16 = 100;
/// The highest key code: an XKB keycode is 8 more, and has to fit in a byte.
pub const LAST_KEY: u16 = 247;

/// A button of the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PointerButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl PointerButton {
    /// Every button.
    pub const ALL: [Self; 5] = [
        Self::Left,
        Self::Right,
        Self::Middle,
        Self::Back,
        Self::Forward,
    ];
}

/// One thing done with the mouse or keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenAct {
    /// The pointer is here, across and down the shared screen from the top left, of [`ACROSS`].
    Move(u16, u16),
    Button {
        button: PointerButton,
        down: bool,
    },
    /// Right and down, of [`NOTCH`].
    Scroll(i16, i16),
    /// A key by its place on the keyboard, as Linux numbers them: the shared computer's layout
    /// says what it types.
    Key {
        code: u16,
        down: bool,
    },
}

impl ScreenAct {
    /// The pointer moved to `x` and `y`, which are 0 to 1 across and down the screen.
    #[must_use]
    pub fn move_to(x: f32, y: f32) -> Self {
        Self::Move(place(x), place(y))
    }
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to the range first"
)]
fn place(at: f32) -> u16 {
    (at.clamp(0.0, 1.0) * f32::from(ACROSS)).round() as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_stays_on_the_screen() {
        assert_eq!(
            ScreenAct::move_to(0.25, 0.75),
            ScreenAct::Move(2_500, 7_500)
        );
        assert_eq!(ScreenAct::move_to(-1.0, 7.0), ScreenAct::Move(0, ACROSS));
    }
}
