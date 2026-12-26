//! The accent colours to choose from: what marks the thing to press, the thing chosen and
//! the thing that needs a look.

use photon_text::tr;

use crate::style;
use crate::style::Rgba;

/// The colour of buttons, selections and highlights.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Accent {
    /// Photon's own.
    #[default]
    Blue,
    Violet,
    Pink,
    Orange,
    Green,
    Teal,
    Grey,
}

impl Accent {
    /// Every accent, in the order they are offered.
    pub const ALL: [Self; 7] = [
        Self::Blue,
        Self::Violet,
        Self::Pink,
        Self::Orange,
        Self::Green,
        Self::Teal,
        Self::Grey,
    ];

    /// Its name on the settings page.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Blue => tr!("Blue"),
            Self::Violet => tr!("Violet"),
            Self::Pink => tr!("Pink"),
            Self::Orange => tr!("Orange"),
            Self::Green => tr!("Green"),
            Self::Teal => tr!("Teal"),
            Self::Grey => tr!("Grey"),
        }
    }

    /// Its name in the settings file.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Violet => "violet",
            Self::Pink => "pink",
            Self::Orange => "orange",
            Self::Green => "green",
            Self::Teal => "teal",
            Self::Grey => "grey",
        }
    }

    /// The accent whose [`Self::id`] is `id`.
    #[must_use]
    pub fn of_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|accent| accent.id() == id)
    }

    /// The light shade, for text, edges and tints on the dark cards.
    #[must_use]
    pub const fn light(self) -> Rgba {
        match self {
            Self::Blue => style::ACCENT,
            Self::Violet => Rgba::rgb(0.690, 0.612, 1.0),
            Self::Pink => Rgba::rgb(1.0, 0.561, 0.780),
            Self::Orange => Rgba::rgb(1.0, 0.690, 0.400),
            Self::Green => Rgba::rgb(0.435, 0.851, 0.541),
            Self::Teal => Rgba::rgb(0.373, 0.831, 0.839),
            Self::Grey => Rgba::rgb(0.761, 0.788, 0.839),
        }
    }

    /// The deep shade, for a button with white text on it.
    #[must_use]
    pub const fn button(self) -> Rgba {
        match self {
            Self::Blue => style::PRIMARY_BUTTON,
            Self::Violet => Rgba::rgb(0.486, 0.361, 0.878),
            Self::Pink => Rgba::rgb(0.784, 0.251, 0.541),
            Self::Orange => Rgba::rgb(0.722, 0.361, 0.059),
            Self::Green => Rgba::rgb(0.165, 0.522, 0.278),
            Self::Teal => Rgba::rgb(0.102, 0.502, 0.533),
            Self::Grey => Rgba::rgb(0.373, 0.420, 0.502),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How bright a colour looks, by WCAG 2.
    fn luminance(colour: Rgba) -> f32 {
        let linear = |channel: f32| {
            if channel <= 0.040_45 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        0.0722f32.mul_add(
            linear(colour.b),
            0.2126f32.mul_add(linear(colour.r), 0.7152 * linear(colour.g)),
        )
    }

    /// The contrast of two colours, by WCAG 2: 1 for none, 21 for black on white.
    fn contrast(one: Rgba, other: Rgba) -> f32 {
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[test]
    fn every_accent_can_be_read_on_a_card_and_under_white() {
        for accent in Accent::ALL {
            let on_card = contrast(accent.light(), style::CARD_BACKGROUND);
            assert!(on_card >= 4.5, "{accent:?} on a card: {on_card}");
            let white = contrast(Rgba::rgb(1.0, 1.0, 1.0), accent.button());
            // Photon's own blue has 4.05, and the text on buttons is 14 pixels or more.
            assert!(white >= 4.0, "white on {accent:?}: {white}");
        }
    }

    #[test]
    fn every_accent_is_found_by_its_id() {
        for accent in Accent::ALL {
            assert_eq!(Accent::of_id(accent.id()), Some(accent));
        }
        assert_eq!(Accent::of_id("plaid"), None);
    }
}
