//! The call bar on a phone in German, whose words are longer. The language is set once for a
//! whole process, so this cannot share one with the English tests.
#![allow(clippy::panic)]

mod phone_bar;
mod support;

#[test]
fn the_bar_fits_in_german() {
    assert!(photon_text::speak(photon_text::Language::German), "another language was set first");
    phone_bar::fits();
    phone_bar::warns();
}
