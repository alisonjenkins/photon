//! With German chosen, texts come out in German. A test program of its own, because the
//! language holds for the whole program.

use photon_text::Language;
use photon_text::speak;
use photon_text::tr;

#[test]
fn the_first_language_chosen_holds_and_missing_texts_stay_english() {
    assert!(speak(Language::German));
    assert!(!speak(Language::English), "a second choice came too late");
    assert_eq!(tr!("Appearance"), "Darstellung");
    assert_eq!(tr!("No such text"), "No such text");
    assert_eq!(tr!("No such {thing}", thing = "text"), "No such text");
}
