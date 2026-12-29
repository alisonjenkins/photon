//! Photon's design tokens, shared by every GUI (spec 017, research R8, T090).
//!
//! Plain data: colours as sRGB with alpha, sizes and radii in logical pixels, durations in
//! milliseconds. Each GUI converts them once into its own types, so Bevy and iced draw the
//! same look from one place. The look is direction B, "floating islands": frosted glass
//! cards with hairline edges over the backdrop, one blue-violet accent, a small type scale.
//! The reference renders are in the project files under `redesign/`.

/// A colour in sRGB, each channel and alpha from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    /// An opaque colour.
    #[must_use]
    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    /// A colour with alpha.
    #[must_use]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// The same colour with alpha `a`.
    #[must_use]
    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }
}

/// Main text.
pub const TEXT: Rgba = Rgba::rgb(0.906, 0.922, 0.953);
/// Secondary text: room names that have nothing new, labels.
pub const TEXT_2: Rgba = Rgba::rgb(0.604, 0.639, 0.710);
/// Quietest text: section headings, times, hints.
pub const TEXT_3: Rgba = Rgba::rgb(0.490, 0.522, 0.594);
/// A hairline between areas of one card.
pub const LINE: Rgba = Rgba::new(1.0, 1.0, 1.0, 0.07);
/// A card's or a field's edge.
pub const LINE_2: Rgba = Rgba::new(1.0, 1.0, 1.0, 0.12);
/// The accent, a soft blue.
pub const ACCENT: Rgba = Rgba::rgb(0.416, 0.659, 1.0);
/// The violet the accent's gradient runs to.
pub const ACCENT_2: Rgba = Rgba::rgb(0.541, 0.490, 1.0);
/// Something live, such as a call going on.
pub const LIVE: Rgba = Rgba::rgb(0.239, 0.863, 0.592);
/// Something that ends or destroys, such as leaving a call.
pub const DANGER: Rgba = Rgba::rgb(0.886, 0.298, 0.341);
/// A row under the pointer.
pub const HOVER: Rgba = Rgba::new(1.0, 1.0, 1.0, 0.05);
/// A field's fill: a faint frost on the card.
pub const FIELD_BACKGROUND: Rgba = Rgba::new(1.0, 1.0, 1.0, 0.045);
/// The frosted card; the backdrop shows through it.
pub const CARD_BACKGROUND: Rgba = Rgba::new(0.063, 0.078, 0.125, 0.93);
/// Behind the cards where there is no backdrop to draw: the night sky's colour.
pub const BACKDROP: Rgba = Rgba::rgb(0.024, 0.031, 0.059);
/// A primary button: deep enough for white text on it.
pub const PRIMARY_BUTTON: Rgba = Rgba::rgb(0.25, 0.47, 0.95);
/// A secondary button.
pub const SECONDARY_BUTTON: Rgba = Rgba::new(1.0, 1.0, 1.0, 0.06);
/// A selected row: the accent, faint.
pub const SELECTED_ROW: Rgba = ACCENT.with_alpha(0.14);
/// A selected row's edge: the accent, a little stronger.
pub const SELECTED_GLOW: Rgba = ACCENT.with_alpha(0.22);
/// An unread count's pill.
pub const BADGE: Rgba = Rgba::new(1.0, 1.0, 1.0, 0.14);
/// An unread count that mentions the user.
pub const MENTION_BADGE: Rgba = Rgba::rgb(1.0, 0.361, 0.541);

/// The type scale, in logical pixels.
pub mod size {
    /// Section headings, badges.
    pub const CAPTION: f32 = 10.5;
    /// Times, hints, secondary lines.
    pub const SMALL: f32 = 12.0;
    /// Rows and controls.
    pub const BODY: f32 = 13.5;
    /// Message text, a touch larger to read at length.
    pub const MESSAGE: f32 = 14.0;
    /// A panel's heading.
    pub const TITLE: f32 = 15.0;
    /// The signed-out screen's heading.
    pub const DISPLAY: f32 = 28.0;
}

/// Corner radii, in logical pixels.
pub mod radius {
    pub const CARD: f32 = 12.0;
    pub const CONTROL: f32 = 8.0;
    pub const ROW: f32 = 6.0;
}

/// Spacing, in logical pixels.
pub mod space {
    /// Between two floating cards, and between a card and the window's edge.
    pub const GAP: f32 = 10.0;
    /// Inside a card, around what it holds.
    pub const CARD_PADDING: f32 = 8.0;
    /// Between a list and the scroll bar beside it.
    pub const BESIDE_BAR: f32 = 4.0;
    /// A list row's height.
    pub const ROW: f32 = 30.0;
    /// An avatar in a list row.
    pub const LIST_AVATAR: f32 = 20.0;
    /// An avatar beside a message.
    pub const MESSAGE_AVATAR: f32 = 32.0;
}

/// Animation lengths, in milliseconds.
pub mod motion {
    /// A new message rising into place.
    pub const ARRIVAL_MS: u64 = 180;
    /// The timeline fading between rooms.
    pub const ROOM_FADE_MS: u64 = 140;
}

/// Avatar fills, picked by a stable hash so a room or person keeps its colour. A white letter
/// reads on each.
pub const AVATAR_COLORS: [Rgba; 12] = [
    Rgba::rgb(0.25, 0.47, 0.95),
    Rgba::rgb(0.08, 0.56, 0.62),
    Rgba::rgb(0.55, 0.36, 0.92),
    Rgba::rgb(0.84, 0.38, 0.29),
    Rgba::rgb(0.20, 0.56, 0.35),
    Rgba::rgb(0.70, 0.48, 0.10),
    Rgba::rgb(0.86, 0.30, 0.52),
    Rgba::rgb(0.13, 0.52, 0.80),
    Rgba::rgb(0.74, 0.32, 0.80),
    Rgba::rgb(0.42, 0.54, 0.12),
    Rgba::rgb(0.38, 0.47, 0.58),
    Rgba::rgb(0.62, 0.44, 0.34),
];

/// The avatar fill for a room or user id. The same id always gets the same colour, on every
/// run, platform and GUI.
#[must_use]
pub fn avatar_color(id: &str) -> Rgba {
    // FNV-1a: tiny, stable across runs and platforms, unlike the std hasher.
    let hash = id.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    let index = usize::try_from(hash)
        .unwrap_or_default()
        .checked_rem(AVATAR_COLORS.len())
        .unwrap_or_default();
    AVATAR_COLORS.get(index).copied().unwrap_or(PRIMARY_BUTTON)
}

/// The letter on an avatar: the name's first letter or digit, upper case, skipping the `#`
/// or `@` that room aliases and user ids start with. `?` when there is none.
#[must_use]
pub fn initial(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_keeps_its_avatar_colour_and_ids_spread_over_the_palette() {
        assert_eq!(
            avatar_color("!a:example.org"),
            avatar_color("!a:example.org")
        );
        let used: std::collections::HashSet<_> = (0..60)
            .map(|n| format!("!room{n}:example.org"))
            .filter_map(|id| AVATAR_COLORS.iter().position(|c| *c == avatar_color(&id)))
            .collect();
        assert_eq!(used.len(), AVATAR_COLORS.len(), "{used:?}");
    }

    #[test]
    fn avatar_colours_do_not_move_between_releases() {
        // A person's colour is part of how others recognise them: pin a few.
        let index = |id: &str| AVATAR_COLORS.iter().position(|c| *c == avatar_color(id));
        assert_eq!(index(""), Some(1));
        assert_eq!(index("a"), Some(4));
        assert_eq!(index("b"), Some(1));
        assert_eq!(index("c"), Some(2));
        assert_eq!(index("@ada:example.org"), Some(9));
    }

    #[test]
    fn a_white_letter_reads_on_every_avatar_colour() {
        for fill in AVATAR_COLORS {
            let seen = contrast(Rgba::rgb(1.0, 1.0, 1.0), fill);
            assert!(seen >= 3.5, "{fill:?}: {seen}");
        }
    }

    #[test]
    fn the_initial_is_the_first_letter_upper_cased() {
        assert_eq!(initial("general"), "G");
        assert_eq!(initial("#releases:example.org"), "R");
        assert_eq!(initial("@ada:example.org"), "A");
        assert_eq!(initial("7 wonders"), "7");
        assert_eq!(initial("élan"), "É");
        assert_eq!(initial("  #"), "?");
    }

    #[test]
    fn with_alpha_keeps_the_colour() {
        let faint = ACCENT.with_alpha(0.25);
        assert_eq!(faint, Rgba::new(ACCENT.r, ACCENT.g, ACCENT.b, 0.25));
        assert_eq!(Rgba::rgb(0.1, 0.2, 0.3), Rgba::new(0.1, 0.2, 0.3, 1.0));
    }

    #[test]
    fn text_reads_on_the_card() {
        // WCAG contrast of each text colour on the card over the backdrop: all pass
        // AA for body text (4.5).
        let card = over(CARD_BACKGROUND, BACKDROP);
        assert!(contrast(TEXT, card) >= 4.5, "{}", contrast(TEXT, card));
        assert!(contrast(TEXT_2, card) >= 4.5, "{}", contrast(TEXT_2, card));
        assert!(contrast(TEXT_3, card) >= 4.5, "{}", contrast(TEXT_3, card));
    }

    fn over(top: Rgba, under: Rgba) -> Rgba {
        let mix = |t: f32, u: f32| t.mul_add(top.a, u * (1.0 - top.a));
        Rgba::rgb(mix(top.r, under.r), mix(top.g, under.g), mix(top.b, under.b))
    }

    fn luminance(c: Rgba) -> f32 {
        let lin = |v: f32| {
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126f32.mul_add(lin(c.r), 0.7152f32.mul_add(lin(c.g), 0.0722 * lin(c.b)))
    }

    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }
}
