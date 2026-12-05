#![allow(
    unused_imports,
    reason = "each module takes what it needs from the shared set"
)]
use crate::basics::*;
use crate::composer::*;
use crate::focus::*;
use crate::older_history::*;
use crate::read_receipts::*;
use crate::sign_in_form::*;
use crate::sso::*;
use crate::support::*;
use crate::threads::*;
use crate::timeline_rows::*;
use crate::timeline_sending::*;

// ---- shortcuts ----------------------------------------------------------------------------

pub fn saves_requested(app: &mut App) -> usize {
    app.world_mut()
        .resource_mut::<Messages<SaveDiagnostics>>()
        .drain()
        .count()
}

#[test]
pub fn ctrl_alt_shift_d_asks_to_save_diagnostics() {
    let mut app = signed_in_app(&fake());

    tap(
        &mut app,
        &[
            KeyCode::ControlLeft,
            KeyCode::AltLeft,
            KeyCode::ShiftLeft,
            KeyCode::KeyD,
        ],
    );

    assert_eq!(saves_requested(&mut app), 1);
}

#[test]
pub fn d_without_all_three_modifiers_does_not_save_diagnostics() {
    let mut app = signed_in_app(&fake());

    tap(&mut app, &[KeyCode::KeyD]);
    tap(&mut app, &[KeyCode::ControlLeft, KeyCode::KeyD]);
    tap(&mut app, &[KeyCode::ShiftLeft, KeyCode::KeyD]);
    // Ctrl+Shift+D is left for deafen.
    tap(
        &mut app,
        &[KeyCode::ControlLeft, KeyCode::ShiftLeft, KeyCode::KeyD],
    );

    assert_eq!(saves_requested(&mut app), 0);
}

#[test]
pub fn the_diagnostics_status_reads_as_a_line_of_text() {
    use elementium_app::ui::save_diagnostics::{
        SaveDiagnosticsStatus, SaveFailure, diagnostics_text,
    };
    assert_eq!(diagnostics_text(&SaveDiagnosticsStatus::Idle), "");
    assert_eq!(
        diagnostics_text(&SaveDiagnosticsStatus::Saved("/tmp/d.txt".into())),
        "Diagnostics saved to /tmp/d.txt"
    );
    assert_eq!(
        diagnostics_text(&SaveDiagnosticsStatus::Failed(SaveFailure::NoDirectory)),
        "this device has no place to save diagnostics"
    );
}

#[test]
pub fn the_password_never_appears_in_debug_output() {
    let request = sign_in_request(USER, PASSWORD);
    let text = format!("{request:?}");
    assert!(!text.contains(PASSWORD), "{text}");
    assert!(text.contains("redacted"), "{text}");
}
