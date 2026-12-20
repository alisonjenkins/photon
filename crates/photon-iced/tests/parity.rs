//! What iced does not offer yet (spec 017, T006). `just parity` prints it.

use photon_api::actions::UserAction;
use photon_api::parity::{declined_actions, declined_views, report};
use photon_iced::IcedFrontend;

#[test]
fn the_parity_report_names_every_decline_with_its_reason() {
    let text = report::<IcedFrontend>("photon-iced");
    println!("{text}");
    for declined in declined_views::<IcedFrontend>()
        .iter()
        .chain(&declined_actions::<IcedFrontend>())
    {
        assert!(!declined.why.is_empty(), "{} has no reason", declined.what);
        assert!(text.contains(declined.what), "{} is not reported", declined.what);
    }
    assert!(declined_actions::<IcedFrontend>().len() <= UserAction::ALL.len());
}
