//! Settings pages in the user's language.
//!
//! A page's labels are English where they are written, and are looked up here, in one place,
//! as the page is published. A hint with a value in it is put together with
//! [`photon_text::tr!`] where it is written; it is not found here and passes as it is. What
//! the user typed and what a row only shows are never looked up.

use photon_api::settings::{Control, Page, Row};
use photon_text::Language;

/// `page` with every text that has a translation in the user's language.
pub(super) fn in_language(page: Page) -> Page {
    let mut info = page.info;
    info.title = photon_text::tr(info.title);
    Page {
        info,
        rows: page.rows.into_iter().map(row_in_language).collect(),
    }
}

fn row_in_language(mut row: Row) -> Row {
    translate(&mut row.label);
    if let Some(hint) = &mut row.hint {
        translate(hint);
    }
    match &mut row.control {
        Control::Choice { options, .. } => options.iter_mut().for_each(translate),
        Control::Text { placeholder, .. } => translate(placeholder),
        Control::None | Control::Toggle(_) | Control::Number { .. } | Control::Value(_) => {}
    }
    for action in &mut row.actions {
        translate(&mut action.label);
    }
    row
}

/// A language's own name stays, so that everyone finds theirs in the list of them.
fn translate(text: &mut String) {
    let own_name = |language: Language| language.own_name() == text;
    if Language::ALL.into_iter().any(own_name) {
        return;
    }
    if let Some(translated) = photon_text::find(text) {
        translated.clone_into(text);
    }
}
