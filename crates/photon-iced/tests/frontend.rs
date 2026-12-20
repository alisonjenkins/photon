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
            "keymap",
            "profile",
            "members"
        ],
        "the built areas changed"
    );
}

#[test]
fn every_unbuilt_area_says_why() {
    let mut gui = IcedFrontend::new::<photon_core::FakeCore>();
    assert_eq!(
        gui.screen_share().why(),
        "this GUI has not built this area yet"
    );
}

/// Each area the `Frontend` trait hands out must be the one `view()` draws, or a core that
/// shows a view-model through the trait would change nothing on screen. (The unbuilt
/// areas and the notifications area hold no state, so there is nothing to hand out wrongly.)
#[test]
fn the_trait_hands_out_the_areas_the_window_draws() {
    let mut gui = Gui::new::<photon_core::FakeCore>();
    macro_rules! same_area {
        ($name:literal, $trait_way:ident, $own_way:ident) => {{
            let through_trait: *const _ = Frontend::$trait_way(&mut gui);
            let drawn: *const _ = gui.$own_way();
            assert!(
                std::ptr::eq(through_trait, drawn),
                "the {} the trait hands out is not the one drawn",
                $name
            );
        }};
    }
    same_area!("sign in", sign_in, sign_in_area);
    same_area!("timeline", timeline, timeline_area);
    same_area!("composer", composer, composer_area);
    same_area!("encryption", encryption, encryption_area);
    same_area!("call", call, call_area);
    same_area!("settings", settings, settings_area);
    same_area!("profile", profile, profile_area_mut);
    let through_trait: *const _ = Frontend::room_list(&mut gui);
    assert!(
        std::ptr::eq(through_trait, gui.room_list_area()),
        "the room list the trait hands out is not the one drawn"
    );
}
