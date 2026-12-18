//! The help card's group titles, as the card shows them, with no GUI.

use photon_api::keymap::ActionGroup;
use photon_core::keymap::group_title;

#[test]
fn each_help_group_is_titled_as_the_card_shows_it() {
    assert_eq!(group_title(ActionGroup::Navigation), "Navigation");
    assert_eq!(group_title(ActionGroup::Messages), "Messages");
    assert_eq!(group_title(ActionGroup::Calls), "Calls");
    assert_eq!(group_title(ActionGroup::Window), "Window");
    assert_eq!(group_title(ActionGroup::Account), "Account");
}
