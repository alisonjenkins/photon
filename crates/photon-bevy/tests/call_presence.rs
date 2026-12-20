//! The hint text for the number of people in a room's call.

use photon_bevy::call::presence::hint_text;

#[test]
fn the_hint_says_how_many_are_in_the_call() {
    let keys = Some("Ctrl+Shift+H");
    assert_eq!(hint_text(0, keys), "Ctrl+Shift+H to start a call");
    assert_eq!(
        hint_text(1, keys),
        "Call in progress \u{b7} 1 person \u{2014} Ctrl+Shift+H to join"
    );
    assert_eq!(
        hint_text(3, keys),
        "Call in progress \u{b7} 3 people \u{2014} Ctrl+Shift+H to join"
    );
}

#[test]
fn the_hint_names_no_chord_when_the_call_shortcut_is_unbound() {
    assert_eq!(hint_text(0, None), "No call yet");
    assert_eq!(hint_text(2, None), "Call in progress \u{b7} 2 people");
}
