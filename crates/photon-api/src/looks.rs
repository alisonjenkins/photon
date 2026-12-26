//! The looks to choose from: the colours a window is drawn in.

use photon_text::tr;

use crate::accent::Accent;
use crate::style;
use crate::style::Rgba;

/// How the window is coloured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Look {
    /// Photon's own: light words on glass cards over the night sky.
    #[default]
    Dark,
    /// Dark words on light cards.
    Light,
    /// White words on black, with edges that are easy to see.
    HighContrast,
    /// The dark look on plain black: no light where nothing is, and nothing behind the cards.
    Black,
}

/// The colours of a [`Look`]. The accent is chosen apart from it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colours {
    /// Main text.
    pub text: Rgba,
    /// Secondary text.
    pub text_2: Rgba,
    /// The quietest text.
    pub text_3: Rgba,
    /// A hairline between areas of one card.
    pub line: Rgba,
    /// A card's or a field's edge.
    pub line_2: Rgba,
    /// Something live, such as a call going on.
    pub live: Rgba,
    /// Something that ends or destroys. White text is drawn on it too.
    pub danger: Rgba,
    /// Something to be careful with.
    pub warning: Rgba,
    /// A row under the pointer.
    pub hover: Rgba,
    /// A field's fill.
    pub field_background: Rgba,
    /// A card.
    pub card_background: Rgba,
    /// Behind the cards.
    pub backdrop: Rgba,
    /// A secondary button.
    pub secondary_button: Rgba,
    /// An unread count's pill.
    pub badge: Rgba,
    /// The count on [`Self::badge`].
    pub badge_text: Rgba,
    /// An unread count that mentions the user, in white.
    pub mention_badge: Rgba,
}

const WHITE: Rgba = Rgba::rgb(1.0, 1.0, 1.0);
const BLACK: Rgba = Rgba::rgb(0.0, 0.0, 0.0);

const DARK: Colours = Colours {
    text: style::TEXT,
    text_2: style::TEXT_2,
    text_3: style::TEXT_3,
    line: style::LINE,
    line_2: style::LINE_2,
    live: style::LIVE,
    danger: style::DANGER,
    warning: Rgba::rgb(0.96, 0.70, 0.26),
    hover: style::HOVER,
    field_background: style::FIELD_BACKGROUND,
    card_background: style::CARD_BACKGROUND,
    backdrop: style::BACKDROP,
    secondary_button: style::SECONDARY_BUTTON,
    badge: style::BADGE,
    badge_text: WHITE,
    mention_badge: style::MENTION_BADGE,
};

const LIGHT: Colours = Colours {
    text: Rgba::rgb(0.086, 0.106, 0.153),
    text_2: Rgba::rgb(0.290, 0.325, 0.400),
    text_3: Rgba::rgb(0.400, 0.435, 0.510),
    line: BLACK.with_alpha(0.08),
    line_2: BLACK.with_alpha(0.16),
    live: Rgba::rgb(0.055, 0.490, 0.290),
    danger: Rgba::rgb(0.776, 0.157, 0.212),
    warning: Rgba::rgb(0.620, 0.380, 0.0),
    hover: BLACK.with_alpha(0.05),
    field_background: BLACK.with_alpha(0.035),
    card_background: WHITE.with_alpha(0.92),
    backdrop: Rgba::rgb(0.886, 0.906, 0.945),
    secondary_button: BLACK.with_alpha(0.06),
    badge: BLACK.with_alpha(0.13),
    badge_text: Rgba::rgb(0.086, 0.106, 0.153),
    mention_badge: Rgba::rgb(0.800, 0.110, 0.340),
};

const HIGH_CONTRAST: Colours = Colours {
    text: WHITE,
    text_2: Rgba::rgb(0.900, 0.910, 0.930),
    text_3: Rgba::rgb(0.780, 0.800, 0.840),
    line: WHITE.with_alpha(0.45),
    line_2: WHITE.with_alpha(0.75),
    live: Rgba::rgb(0.300, 0.950, 0.640),
    danger: Rgba::rgb(0.930, 0.300, 0.345),
    warning: Rgba::rgb(1.0, 0.800, 0.350),
    hover: WHITE.with_alpha(0.20),
    field_background: WHITE.with_alpha(0.06),
    card_background: BLACK,
    backdrop: BLACK,
    secondary_button: WHITE.with_alpha(0.14),
    badge: WHITE.with_alpha(0.30),
    badge_text: WHITE,
    mention_badge: Rgba::rgb(0.840, 0.130, 0.380),
};

const BLACK_LOOK: Colours = Colours {
    // The hairlines are all that tells one card from the next.
    line: WHITE.with_alpha(0.10),
    line_2: WHITE.with_alpha(0.18),
    text_3: Rgba::rgb(0.500, 0.530, 0.600),
    card_background: BLACK,
    backdrop: BLACK,
    ..DARK
};

/// The look the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookChoice {
    /// This one.
    Always(Look),
    /// Dark or light, as the rest of the computer is.
    Follow,
}

impl Default for LookChoice {
    fn default() -> Self {
        Self::Always(Look::default())
    }
}

impl LookChoice {
    /// Every choice, in the order they are offered.
    pub const ALL: [Self; 5] = [
        Self::Always(Look::Dark),
        Self::Always(Look::Light),
        Self::Always(Look::HighContrast),
        Self::Always(Look::Black),
        Self::Follow,
    ];

    /// Its name on the settings page.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Always(Look::Dark) => tr!("Dark"),
            Self::Always(Look::Light) => tr!("Light"),
            Self::Always(Look::HighContrast) => tr!("High contrast"),
            Self::Always(Look::Black) => tr!("Black"),
            Self::Follow => tr!("Same as the computer"),
        }
    }

    /// Its name in the settings file.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Always(Look::Dark) => "dark",
            Self::Always(Look::Light) => "light",
            Self::Always(Look::HighContrast) => "high-contrast",
            Self::Always(Look::Black) => "black",
            Self::Follow => "follow",
        }
    }

    /// The choice whose [`Self::id`] is `id`.
    #[must_use]
    pub fn of_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.id() == id)
    }

    /// The look to draw in, on a computer that is `light` or not.
    #[must_use]
    pub const fn on(self, light: bool) -> Look {
        match self {
            Self::Always(look) => look,
            Self::Follow if light => Look::Light,
            Self::Follow => Look::Dark,
        }
    }
}

impl Look {
    /// Every look.
    pub const ALL: [Self; 4] = [Self::Dark, Self::Light, Self::HighContrast, Self::Black];

    /// Its colours.
    #[must_use]
    pub const fn colours(self) -> &'static Colours {
        match self {
            Self::Dark => &DARK,
            Self::Light => &LIGHT,
            Self::HighContrast => &HIGH_CONTRAST,
            Self::Black => &BLACK_LOOK,
        }
    }

    /// The shade of `accent` for text, edges and tints on this look's cards.
    #[must_use]
    pub const fn accent(self, accent: Accent) -> Rgba {
        match self {
            Self::Dark | Self::HighContrast | Self::Black => accent.light(),
            // A little deeper than a button, whose words are white and larger.
            Self::Light => {
                let deep = accent.button();
                Rgba::new(deep.r * 0.85, deep.g * 0.85, deep.b * 0.85, deep.a)
            }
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

    fn over(top: Rgba, under: Rgba) -> Rgba {
        let mix = |t: f32, u: f32| t.mul_add(top.a, u * (1.0 - top.a));
        Rgba::rgb(mix(top.r, under.r), mix(top.g, under.g), mix(top.b, under.b))
    }

    #[test]
    fn words_can_be_read_in_every_look() {
        for look in Look::ALL {
            let its = look.colours();
            let card = over(its.card_background, its.backdrop);
            // The high-contrast look passes WCAG AAA, the others AA; the quietest words of the
            // dark look pass as large text only.
            let (words, quietest) = match look {
                Look::Dark => (4.5, 3.0),
                Look::Light | Look::Black => (4.5, 4.5),
                Look::HighContrast => (7.0, 7.0),
            };
            let mut pairs = vec![
                ("text", its.text, card, words),
                ("text 2", its.text_2, card, words),
                ("text 3", its.text_3, card, quietest),
                ("live", its.live, card, 4.5),
                ("danger", its.danger, card, 4.0),
                ("warning", its.warning, card, 4.5),
                ("white on danger", WHITE, its.danger, 3.5),
                ("count", its.badge_text, over(its.badge, card), 4.5),
                ("text on a field", its.text, over(its.field_background, card), words),
                ("text on a button", its.text, over(its.secondary_button, card), words),
            ];
            for accent in Accent::ALL {
                pairs.push((accent.label(), look.accent(accent), card, 4.5));
            }
            for (name, one, other, least) in pairs {
                let found = contrast(one, other);
                assert!(found >= least, "{look:?}, {name}: {found} is under {least}");
            }
        }
    }

    #[test]
    fn high_contrast_edges_stand_out() {
        let its = Look::HighContrast.colours();
        // WCAG asks 3 of the edges of controls.
        assert!(contrast(over(its.line_2, BLACK), BLACK) >= 3.0);
    }

    #[test]
    fn the_black_look_lights_nothing_where_nothing_is() {
        let its = Look::Black.colours();
        assert_eq!([its.card_background, its.backdrop], [BLACK; 2]);
        assert!(its.text != WHITE, "that is the high-contrast look");
    }

    #[test]
    fn every_choice_is_found_by_its_id() {
        for choice in LookChoice::ALL {
            assert_eq!(LookChoice::of_id(choice.id()), Some(choice));
        }
        assert_eq!(LookChoice::of_id("plaid"), None);
    }

    #[test]
    fn only_the_choice_that_follows_the_computer_changes_with_it() {
        for look in Look::ALL {
            let choice = LookChoice::Always(look);
            assert_eq!([choice.on(true), choice.on(false)], [look; 2]);
        }
        assert_eq!(LookChoice::Follow.on(true), Look::Light);
        assert_eq!(LookChoice::Follow.on(false), Look::Dark);
    }
}
