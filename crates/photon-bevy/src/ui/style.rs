//! The look shared by every panel.
//!
//! Frosted glass cards with hairline edges over the backdrop, one accent, and a small type
//! scale. The redesign's reference renders are in the
//! project files under `redesign/` (direction B, "floating islands").

use bevy::prelude::*;
use bevy::text::FontWeight;
pub use photon_api::rooms::badge_text;
pub use photon_api::style::initial;
use photon_api::style as tokens;
use photon_api::style::Rgba;

/// A shared design token as a Bevy colour.
#[must_use]
pub const fn token(rgba: Rgba) -> Color {
    Color::srgba(rgba.r, rgba.g, rgba.b, rgba.a)
}

/// Main text.
pub const TEXT: Color = token(tokens::TEXT);
/// Secondary text: room names that have nothing new, labels.
pub const TEXT_2: Color = token(tokens::TEXT_2);
/// Quietest text: section headings, times, hints.
pub const TEXT_3: Color = token(tokens::TEXT_3);
/// A hairline between areas of one card.
pub const LINE: Color = token(tokens::LINE);
/// A card's or a field's edge.
pub const LINE_2: Color = token(tokens::LINE_2);
/// The accent, a soft blue, and the violet its gradient runs to.
pub const ACCENT: Color = token(tokens::ACCENT);
pub const ACCENT_2: Color = token(tokens::ACCENT_2);
/// Something live, such as a call going on.
pub const LIVE: Color = token(tokens::LIVE);
/// A row under the pointer.
pub const HOVER: Color = token(tokens::HOVER);

/// A field's fill: a faint frost on the card.
pub const FIELD_BACKGROUND: Color = token(tokens::FIELD_BACKGROUND);
/// The frosted card; the backdrop shows through it.
pub const CARD_BACKGROUND: Color = token(tokens::CARD_BACKGROUND);
/// A card's edge.
pub const EDGE_COLOR: Color = LINE_2;
/// A primary button: deep enough for white text on it.
pub const PRIMARY_BUTTON: Color = token(tokens::PRIMARY_BUTTON);
pub const SECONDARY_BUTTON: Color = token(tokens::SECONDARY_BUTTON);
/// A selected row: the accent, faint.
pub const SELECTED_ROW: Color = token(tokens::SELECTED_ROW);
/// A selected row's edge: the accent, a little stronger.
pub const SELECTED_GLOW: Color = token(tokens::SELECTED_GLOW);
/// Quieter text: labels, times, notices.
pub const MUTED_TEXT: Color = TEXT_2;
/// An unread count's pill.
pub const BADGE: Color = token(tokens::BADGE);
/// An unread count that mentions the user.
pub const MENTION_BADGE: Color = token(tokens::MENTION_BADGE);

/// The type scale, in pixels, with each panel drawn a pixel for a window pixel.
pub use photon_api::style::size;

/// Corner radii, in pixels.
pub use photon_api::style::radius;

/// The UI's sans-serif face at `size` pixels and `weight`.
#[must_use]
pub fn text_font(size: f32, weight: FontWeight) -> TextFont {
    TextFont {
        font: FontSource::sans_serif(),
        font_size: FontSize::Px(size),
        weight,
        ..default()
    }
}

/// The accent gradient, for the one or two things on screen that should draw the eye.
#[must_use]
pub fn accent_gradient() -> BackgroundGradient {
    BackgroundGradient::from(LinearGradient::to_bottom_right(vec![
        ColorStop::auto(ACCENT),
        ColorStop::auto(ACCENT_2),
    ]))
}

/// Round a card's corners and edge it, for a root node filling a glass panel.
///
/// The card may be smaller than what it holds. A root node is otherwise at least as large as
/// its content, so a long list grows the card past the foot of its panel's texture, where it
/// is cut off, instead of scrolling inside it; a narrow panel likewise cuts off its right side.
#[must_use]
pub fn card(node: Node) -> (Node, BackgroundColor, BorderColor) {
    (
        Node {
            border: px(1).all(),
            border_radius: BorderRadius::all(px(radius::CARD)),
            min_width: px(0),
            min_height: px(0),
            ..node
        },
        BackgroundColor(CARD_BACKGROUND),
        BorderColor::all(EDGE_COLOR),
    )
}

/// Round and edge a field or button node.
#[must_use]
pub fn rounded(node: Node, radius: f32) -> (Node, BorderColor) {
    (
        Node {
            border: px(1).all(),
            border_radius: BorderRadius::all(px(radius)),
            ..node
        },
        BorderColor::all(EDGE_COLOR),
    )
}

/// The avatar fill for a room or user id. The same id always gets the same colour.
#[must_use]
pub fn avatar_color(id: &str) -> Color {
    token(tokens::avatar_color(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_come_from_the_shared_tokens() {
        assert_eq!(TEXT, Color::srgba(tokens::TEXT.r, tokens::TEXT.g, tokens::TEXT.b, 1.0));
        assert_eq!(avatar_color("!a:example.org"), token(tokens::avatar_color("!a:example.org")));
    }

    #[test]
    fn a_card_adds_a_rounded_border_and_background_while_keeping_node_fields() {
        let (node, background, border) = card(Node {
            width: Val::Px(10.0),
            ..default()
        });
        assert_eq!(node.border, UiRect::all(px(1)));
        assert_eq!(node.border_radius, BorderRadius::all(px(radius::CARD)));
        assert_eq!(node.width, Val::Px(10.0));
        assert_eq!(background, BackgroundColor(CARD_BACKGROUND));
        assert_eq!(border, BorderColor::all(EDGE_COLOR));
    }

    #[test]
    fn a_card_may_be_smaller_than_what_it_holds() {
        let (node, _, _) = card(Node {
            height: percent(100),
            ..default()
        });
        assert_eq!(node.min_height, px(0));
        assert_eq!(node.min_width, px(0));
        assert_eq!(node.height, percent(100));
    }

    #[test]
    fn rounded_sets_a_thin_border_and_the_requested_corner_radius() {
        let (node, border) = rounded(Node::default(), 12.0);
        assert_eq!(node.border, px(1).all());
        assert_eq!(node.border_radius, BorderRadius::all(px(12.0)));
        assert_eq!(border, BorderColor::all(EDGE_COLOR));
    }
}
