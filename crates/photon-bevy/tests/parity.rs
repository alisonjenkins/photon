//! What the Bevy GUI does not offer (spec 017, T006). `just parity` prints it.

use photon_api::parity::{declined_actions, declined_views, report};
use photon_bevy::frontend::BevyFrontend;

#[test]
fn the_parity_report_names_every_decline_with_its_reason() {
    let text = report::<BevyFrontend>("photon-bevy");
    println!("{text}");
    for declined in declined_views::<BevyFrontend>()
        .iter()
        .chain(&declined_actions::<BevyFrontend>())
    {
        assert!(!declined.why.is_empty(), "{} has no reason", declined.what);
        assert!(text.contains(declined.what), "{} is not reported", declined.what);
    }
}
