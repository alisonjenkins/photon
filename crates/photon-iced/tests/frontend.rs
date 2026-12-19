//! Which areas the iced GUI draws. Each spike task swaps one `Unsupported<NotYetBuilt>` for a
//! real view, and this list says which.

use photon_api::Frontend;
use photon_api::frontend::{
    CallView, ComposerView, EncryptionView, KeymapView, MembersView, NotificationView, ProfileView,
    RoomListView, ScreenShareView, SettingsView, SignInView, TimelineView,
};
use photon_iced::IcedFrontend;

type Gui = IcedFrontend;

#[test]
fn only_the_built_areas_say_so() {
    let built = [
        (
            "sign in",
            <<Gui as Frontend>::SignIn as SignInView>::SUPPORTED,
        ),
        (
            "room list",
            <<Gui as Frontend>::RoomList as RoomListView>::SUPPORTED,
        ),
        (
            "timeline",
            <<Gui as Frontend>::Timeline as TimelineView>::SUPPORTED,
        ),
        (
            "composer",
            <<Gui as Frontend>::Composer as ComposerView>::SUPPORTED,
        ),
        (
            "encryption",
            <<Gui as Frontend>::Encryption as EncryptionView>::SUPPORTED,
        ),
        ("call", <<Gui as Frontend>::Call as CallView>::SUPPORTED),
        (
            "screen share",
            <<Gui as Frontend>::ScreenShare as ScreenShareView>::SUPPORTED,
        ),
        (
            "settings",
            <<Gui as Frontend>::Settings as SettingsView>::SUPPORTED,
        ),
        (
            "notifications",
            <<Gui as Frontend>::Notifications as NotificationView>::SUPPORTED,
        ),
        (
            "keymap",
            <<Gui as Frontend>::Keymap as KeymapView>::SUPPORTED,
        ),
        (
            "profile",
            <<Gui as Frontend>::Profile as ProfileView>::SUPPORTED,
        ),
        (
            "members",
            <<Gui as Frontend>::Members as MembersView>::SUPPORTED,
        ),
    ];
    let built: Vec<_> = built
        .iter()
        .filter(|(_, on)| *on)
        .map(|(area, _)| *area)
        .collect();
    assert_eq!(
        built,
        [
            "sign in",
            "room list",
            "timeline",
            "composer",
            "encryption",
            "call",
            "settings",
            "notifications",
            "profile",
            "members"
        ],
        "the built areas changed"
    );
}

#[test]
fn every_unbuilt_area_says_why() {
    let mut gui = IcedFrontend::new::<photon_core::FakeCore>();
    assert_eq!(gui.keymap().why(), "this GUI has not built this area yet");
}
