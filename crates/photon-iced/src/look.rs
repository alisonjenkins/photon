//! Photon's look in iced: the theme and the shared styles, from `photon_api::style` (T091).
//!
//! The look is direction B, "floating islands": each column is a frosted glass card with a
//! hairline edge, floating with a small gap over the starfield ([`crate::backdrop`]), with one
//! blue-violet accent and a dense type scale. Bevy draws the same tokens. The colours of the
//! other looks are in `photon_api::looks`; a style finds them by the name of its theme.

use iced::theme::Base as _;
use iced::theme::palette::{Background as Shades, Pair, Palette, Seed};
use iced::widget::{button, container, text, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector};
use photon_api::accent::Accent;
use photon_api::looks::Colours;
use photon_api::looks::Look;
use photon_api::style as tokens;
use photon_api::style::Rgba;

pub use photon_api::style::radius;
pub use photon_api::style::size;
pub use photon_api::style::space;

/// A shared design token as an iced colour.
pub const fn color(rgba: Rgba) -> Color {
    Color {
        r: rgba.r,
        g: rgba.g,
        b: rgba.b,
        a: rgba.a,
    }
}

/// `top` over `under`, as the eye sees it: for the theme's opaque stand-ins of the glass.
fn over(top: Rgba, under: Rgba) -> Color {
    let mix = |t: f32, u: f32| t.mul_add(top.a, u * (1.0 - top.a));
    Color::from_rgb(mix(top.r, under.r), mix(top.g, under.g), mix(top.b, under.b))
}

/// Words and signs over a video or a picture, which are dark in every look. Elsewhere the
/// theme says the colour: [`main`], [`quiet`], [`faint`], [`accent`].
pub const TEXT: Color = color(tokens::TEXT);

/// A shade behind words, for text spans, which are coloured without a theme: the middle grey
/// shows on dark cards and on light ones.
pub const SHADE: Color = Color::from_rgba(0.5, 0.5, 0.5, 0.1);
/// A shade that stands out more than [`SHADE`].
pub const SHADE_STRONG: Color = Color::from_rgba(0.5, 0.5, 0.5, 0.29);

/// The colours of the look that `theme` is of.
fn colours(theme: &Theme) -> &'static Colours {
    let name = theme.name();
    Look::ALL
        .into_iter()
        .find(|look| name_of(*look) == name)
        .unwrap_or_default()
        .colours()
}

/// The name of `look`'s theme.
const fn name_of(look: Look) -> &'static str {
    match look {
        Look::Dark => "Photon",
        Look::Light => "Photon light",
        Look::HighContrast => "Photon high contrast",
        Look::Black => "Photon black",
    }
}

/// The accent in `theme`, for edges, tints and text.
pub fn accent(theme: &Theme) -> Color {
    theme.palette().primary.strong.color
}

/// The colour of main text in `theme`.
pub fn main(theme: &Theme) -> Color {
    color(colours(theme).text)
}

/// The colour of secondary text in `theme`.
pub fn quiet(theme: &Theme) -> Color {
    color(colours(theme).text_2)
}

/// The colour of the quietest text in `theme`.
pub fn faint(theme: &Theme) -> Color {
    color(colours(theme).text_3)
}

/// The colour in `theme` of something live.
pub fn live(theme: &Theme) -> Color {
    color(colours(theme).live)
}

/// The colour in `theme` of something that ends, destroys or went wrong.
pub fn alarm(theme: &Theme) -> Color {
    color(colours(theme).danger)
}

/// A card's or a field's edge in `theme`.
pub fn edge(theme: &Theme) -> Color {
    color(colours(theme).line_2)
}

/// The fill in `theme` of a row under the pointer.
pub fn hover(theme: &Theme) -> Color {
    color(colours(theme).hover)
}

/// A field's fill in `theme`.
pub fn field_fill(theme: &Theme) -> Color {
    color(colours(theme).field_background)
}

/// The fill in `theme` of an unread count's pill.
pub fn badge(theme: &Theme) -> Color {
    color(colours(theme).badge)
}

/// The fill in `theme` of a pill that counts mentions.
pub fn mention(theme: &Theme) -> Color {
    color(colours(theme).mention_badge)
}

/// The colour in `theme` of the count on a pill: on [`mention`] when `mentioned`, else on
/// [`badge`].
pub fn count(theme: &Theme, mentioned: bool) -> Color {
    if mentioned {
        Color::WHITE
    } else {
        color(colours(theme).badge_text)
    }
}

/// Text in the colour that `pick` finds in the theme.
pub fn in_colour(pick: fn(&Theme) -> Color) -> impl Fn(&Theme) -> text::Style {
    move |theme| text::Style {
        color: Some(pick(theme)),
        ..text::default(theme)
    }
}

/// Main text.
#[must_use]
pub fn main_text(theme: &Theme) -> text::Style {
    in_colour(main)(theme)
}

/// Secondary text.
#[must_use]
pub fn quiet_text(theme: &Theme) -> text::Style {
    in_colour(quiet)(theme)
}

/// The quietest text.
#[must_use]
pub fn faint_text(theme: &Theme) -> text::Style {
    in_colour(faint)(theme)
}

/// Text about something that ends, destroys or went wrong.
#[must_use]
pub fn alarm_text(theme: &Theme) -> text::Style {
    in_colour(alarm)(theme)
}

/// Text in the accent.
#[must_use]
pub fn accent_text(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(accent(theme)),
        ..text::default(theme)
    }
}

/// Photon's iced theme with its own look and accent.
#[must_use]
pub fn theme() -> Theme {
    theme_with(Look::default(), Accent::default())
}

/// Photon's iced theme in `look`, `accent` as primary. Widgets this module does not style
/// (scrollbars, pickers, sliders, toggles) take their colours from it.
#[must_use]
pub fn theme_with(look: Look, accent: Accent) -> Theme {
    let its = look.colours();
    let text = color(its.text);
    let card = over(its.card_background, its.backdrop);
    let seed = Seed {
        background: card,
        text,
        primary: color(accent.button()),
        success: color(its.live),
        warning: color(its.warning),
        danger: color(its.danger),
    };
    Theme::custom_with_fn(name_of(look), seed, move |seed| {
        let mut palette = Palette::generate(seed);
        // Raised surfaces (pickers, menus, scrollbar rails) a frost lighter than the card.
        palette.background = Shades {
            weak: Pair::new(over(its.field_background, its.card_background), text),
            ..palette.background
        };
        let edge = match look {
            Look::HighContrast => Some(its.line_2),
            Look::Black => Some(its.line_2.with_alpha(0.35)),
            Look::Dark | Look::Light => None,
        };
        if let Some(edge) = edge {
            // Checkboxes, the lines of tables and what moves in a scrollbar, which are nearly
            // black else.
            let edge = Pair::new(over(edge, its.card_background), color(its.backdrop));
            palette.background.strong = edge;
            palette.background.stronger = edge;
            palette.background.strongest = edge;
        }
        // Where [`accent`] finds it.
        palette.primary.strong = Pair::new(color(look.accent(accent)), color(its.backdrop));
        palette
    })
}

/// The window behind the backdrop.
#[must_use]
pub fn window(theme: &Theme) -> iced::theme::Style {
    iced::theme::Style {
        background_color: color(colours(theme).backdrop),
        text_color: main(theme),
    }
}

/// Whether the night sky is behind the cards in `theme`, not one plain colour.
#[must_use]
pub fn has_sky(theme: &Theme) -> bool {
    colours(theme) == Look::Dark.colours()
}

/// What a floating island is filled with.
pub fn island_fill(theme: &Theme) -> Color {
    color(colours(theme).card_background)
}

/// A floating island: the frosted glass card each column sits on.
#[must_use]
pub fn island(theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(main(theme)),
        background: Some(Background::Color(island_fill(theme))),
        border: Border {
            color: edge(theme),
            width: 1.0,
            radius: radius::CARD.into(),
        },
        shadow: Shadow {
            color: shade(theme, 0.35),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..container::Style::default()
    }
}

/// What a video in the chat is drawn on.
#[must_use]
pub fn video(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Color::BLACK.into()),
        border: iced::border::rounded(8),
        ..container::Style::default()
    }
}

/// A card over the others, such as a dialog: an island that stands out a little more.
#[must_use]
pub fn raised(theme: &Theme) -> container::Style {
    let island = island(theme);
    container::Style {
        background: Some(Background::Color(over(
            colours(theme).card_background.with_alpha(0.96),
            colours(theme).backdrop,
        ))),
        shadow: Shadow {
            color: shade(theme, 0.55),
            offset: Vector::new(0.0, 12.0),
            blur_radius: 32.0,
        },
        ..island
    }
}

/// A card's shadow, `strong` on dark. On light the same black would look like dirt.
fn shade(theme: &Theme, strong: f32) -> Color {
    let strong = if theme.palette().is_dark { strong } else { strong * 0.3 };
    Color::BLACK.scale_alpha(strong)
}

/// The fill of something selected: the accent, faint.
pub fn selected_fill(theme: &Theme) -> Color {
    fade(accent(theme), tokens::SELECTED_ROW.a)
}

/// A list row's button: clear until hovered, the faint accent while `selected`.
pub fn row(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let fill = match (selected, status) {
            (true, _) => Some(selected_fill(theme)),
            (false, button::Status::Hovered | button::Status::Pressed) => {
                Some(hover(theme))
            }
            (false, button::Status::Active | button::Status::Disabled) => None,
        };
        button::Style {
            background: fill.map(Background::Color),
            text_color: if selected { main(theme) } else { quiet(theme) },
            border: Border {
                color: if selected {
                    fade(accent(theme), tokens::SELECTED_GLOW.a)
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: radius::ROW.into(),
            },
            ..button::Style::default()
        }
    }
}

/// A highlighted row in a picker or a list: [`row`] while selected.
#[must_use]
pub fn selected_row(theme: &Theme, status: button::Status) -> button::Style {
    row(true)(theme, status)
}

/// A row in a picker or a list that is not highlighted: [`row`] while not selected.
#[must_use]
pub fn plain_row(theme: &Theme, status: button::Status) -> button::Style {
    row(false)(theme, status)
}

/// A quiet control: a faint frost, brighter under the pointer.
#[must_use]
pub fn secondary(theme: &Theme, status: button::Status) -> button::Style {
    let fill = match status {
        button::Status::Hovered | button::Status::Pressed => badge(theme),
        button::Status::Active | button::Status::Disabled => color(colours(theme).secondary_button),
    };
    button::Style {
        background: Some(Background::Color(fill)),
        text_color: if status == button::Status::Disabled {
            faint(theme)
        } else {
            main(theme)
        },
        border: Border {
            color: edge(theme),
            width: 1.0,
            radius: radius::CONTROL.into(),
        },
        ..button::Style::default()
    }
}

/// A control over a video or a picture: the same in every look, as what is behind it is.
#[must_use]
pub fn over_video(_theme: &Theme, status: button::Status) -> button::Style {
    let strength = match status {
        button::Status::Hovered | button::Status::Pressed => 0.75,
        button::Status::Active | button::Status::Disabled => 0.55,
    };
    button::Style {
        background: Some(Background::Color(Color::BLACK.scale_alpha(strength))),
        text_color: Color::WHITE,
        border: Border {
            color: Color::WHITE.scale_alpha(0.12),
            width: 1.0,
            radius: radius::CONTROL.into(),
        },
        ..button::Style::default()
    }
}

/// The one control that should draw the eye: the accent.
#[must_use]
pub fn primary(theme: &Theme, status: button::Status) -> button::Style {
    let base = theme.palette().primary.base.color;
    let fill = match status {
        button::Status::Hovered => lighten(base, 0.08),
        button::Status::Pressed => lighten(base, -0.06),
        button::Status::Active => base,
        button::Status::Disabled => fade(base, 0.4),
    };
    button::Style {
        background: Some(Background::Color(fill)),
        text_color: Color::WHITE,
        border: Border::default().rounded(radius::CONTROL),
        ..button::Style::default()
    }
}

/// A control that ends something, such as leaving a call.
#[must_use]
pub fn danger(theme: &Theme, status: button::Status) -> button::Style {
    let fill = match status {
        button::Status::Hovered => lighten(alarm(theme), 0.08),
        button::Status::Pressed => lighten(alarm(theme), -0.06),
        button::Status::Active => alarm(theme),
        button::Status::Disabled => fade(alarm(theme), 0.4),
    };
    button::Style {
        background: Some(Background::Color(fill)),
        text_color: Color::WHITE,
        border: Border::default().rounded(radius::CONTROL),
        ..button::Style::default()
    }
}

/// A button with no frame, only its text: links, toggles in a heading.
#[must_use]
pub fn ghost(theme: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: matches!(status, button::Status::Hovered | button::Status::Pressed)
            .then(|| Background::Color(hover(theme))),
        text_color: match status {
            button::Status::Hovered | button::Status::Pressed => main(theme),
            button::Status::Active => quiet(theme),
            button::Status::Disabled => faint(theme),
        },
        border: Border::default().rounded(radius::ROW),
        ..button::Style::default()
    }
}

/// A button that is all picture, such as a tile of a call: no fill and no edge.
#[must_use]
pub fn bare(theme: &Theme, _: button::Status) -> button::Style {
    button::Style {
        text_color: main(theme),
        ..button::Style::default()
    }
}

/// A text field: a faint frost on the card, its edge the accent while focused.
#[must_use]
pub fn field(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let edge = match status {
        text_input::Status::Focused { .. } => fade(accent(theme), 0.6),
        text_input::Status::Hovered => fade(edge(theme), 1.6),
        text_input::Status::Active | text_input::Status::Disabled => edge(theme),
    };
    text_input::Style {
        background: Background::Color(field_fill(theme)),
        border: Border {
            color: edge,
            width: 1.0,
            radius: radius::CONTROL.into(),
        },
        placeholder: faint(theme),
        value: main(theme),
        selection: fade(accent(theme), 0.35),
    }
}

/// A hairline between areas of one card.
#[must_use]
pub fn hairline(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(color(colours(theme).line))),
        ..container::Style::default()
    }
}

/// The icon of a button that has nothing to do yet.
pub fn resting(theme: &Theme) -> Color {
    fade(faint(theme), 0.55)
}

/// `base` with its alpha times `factor`.
fn fade(base: Color, factor: f32) -> Color {
    Color {
        a: (base.a * factor).min(1.0),
        ..base
    }
}

/// `base` lighter by `amount` (darker when negative), keeping its alpha.
fn lighten(base: Color, amount: f32) -> Color {
    let shift = |channel: f32| (channel + amount).clamp(0.0, 1.0);
    Color {
        r: shift(base.r),
        g: shift(base.g),
        b: shift(base.b),
        a: base.a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_convert_channel_for_channel() {
        assert_eq!(
            color(Rgba::new(0.1, 0.2, 0.3, 0.4)),
            Color::from_rgba(0.1, 0.2, 0.3, 0.4)
        );
    }

    #[test]
    fn the_theme_is_dark_with_the_accent_as_primary() {
        let theme = theme();
        let palette = theme.palette();
        assert!(palette.is_dark);
        assert_eq!(palette.primary.base.color, color(tokens::PRIMARY_BUTTON));
        assert_eq!(palette.background.base.text, TEXT);
    }

    #[test]
    fn checkboxes_and_scrollbars_show_on_black() {
        for look in [Look::HighContrast, Look::Black] {
            let edge = theme_with(look, Accent::Blue).palette().background.strong.color;
            assert!(edge.r > 0.3, "{look:?}: {edge:?}");
        }
    }

    #[test]
    fn a_style_finds_the_colours_of_its_theme() {
        for look in Look::ALL {
            let theme = theme_with(look, Accent::Blue);
            let its = look.colours();
            assert_eq!(main(&theme), color(its.text));
            assert_eq!(island(&theme).background, Some(Background::Color(color(its.card_background))));
            assert_eq!(window(&theme).background_color, color(its.backdrop));
            assert_eq!(theme.palette().is_dark, look != Look::Light);
            assert_eq!(has_sky(&theme), look == Look::Dark);
        }
        // One that is not Photon's gets the usual look.
        assert_eq!(main(&Theme::Dracula), color(Look::Dark.colours().text));
    }

    #[test]
    fn a_control_over_a_video_is_the_same_in_every_look() {
        let [dark, light] = [Look::Dark, Look::Light].map(|look| {
            over_video(&theme_with(look, Accent::Blue), button::Status::Active).background
        });
        assert_eq!(dark, light);
    }

    #[test]
    fn a_chosen_accent_colours_buttons_selections_and_focus() {
        for chosen in Accent::ALL {
            let theme = theme_with(Look::Dark, chosen);
            let light = color(chosen.light());
            assert_eq!(accent(&theme), light);
            assert_eq!(accent_text(&theme).color, Some(light));
            assert_eq!(
                primary(&theme, button::Status::Active).background,
                Some(Background::Color(color(chosen.button())))
            );
            assert_eq!(
                selected_row(&theme, button::Status::Active).background,
                Some(Background::Color(light.scale_alpha(0.14)))
            );
            assert_eq!(
                field(&theme, text_input::Status::Focused { is_hovered: false })
                    .border
                    .color,
                light.scale_alpha(0.6)
            );
        }
    }

    #[test]
    fn a_selected_row_is_lit_and_a_plain_one_only_under_the_pointer() {
        let theme = theme();
        let lit = row(true)(&theme, button::Status::Active);
        assert_eq!(
            lit.background,
            Some(Background::Color(color(tokens::SELECTED_ROW)))
        );
        let plain = row(false)(&theme, button::Status::Active);
        assert_eq!(plain.background, None);
        let hovered = row(false)(&theme, button::Status::Hovered);
        assert_eq!(
            hovered.background,
            Some(Background::Color(color(tokens::HOVER)))
        );
        assert_eq!(lit.text_color, TEXT);
        assert_eq!(plain.text_color, color(tokens::TEXT_2));
    }

    #[test]
    fn an_island_is_the_rounded_frosted_card() {
        let style = island(&theme());
        assert_eq!(
            style.background,
            Some(Background::Color(color(tokens::CARD_BACKGROUND)))
        );
        assert_eq!(
            style.border,
            Border {
                color: color(tokens::LINE_2),
                width: 1.0,
                radius: radius::CARD.into(),
            }
        );
    }

    #[test]
    fn a_focused_field_edges_in_the_accent() {
        let theme = theme();
        let focused = field(&theme, text_input::Status::Focused { is_hovered: false });
        let idle = field(&theme, text_input::Status::Active);
        assert_ne!(focused.border.color, idle.border.color);
        assert_eq!(idle.placeholder, color(tokens::TEXT_3));
    }

    #[test]
    fn button_states_move_their_fill() {
        let theme = theme();
        for style in [primary, danger, secondary] {
            let active = style(&theme, button::Status::Active).background;
            let hovered = style(&theme, button::Status::Hovered).background;
            assert_ne!(active, hovered);
        }
        assert_eq!(ghost(&theme, button::Status::Active).background, None);
        assert_eq!(lighten(Color::WHITE, 0.5), Color::WHITE);
        assert_eq!(lighten(Color::BLACK, -0.5), Color::BLACK);
    }
}
