//! Photon on iced (spec 016, user story 6): a second GUI over the same core, built to compare
//! with the Bevy one by numbers. It implements `photon_api::Frontend` and draws every
//! area; an action it does not offer yet is declined in `IcedFrontend::way_in`.

pub mod alerts;
pub mod attach;
pub mod backdrop;
pub mod banner;
pub mod call;
pub mod call_bar;
pub mod cards;
pub mod composer;
pub mod device_check;
pub mod device_picker;
pub mod diagnostics;
pub mod dialogs;
pub mod emoji_picker;
pub mod emoji_suggestions;
pub mod encryption;
pub mod events;
pub mod explore;
pub mod focusable_button;
pub mod focusable_controls;
pub mod formatted;
pub mod frontend;
pub mod gpu;
pub mod icons;
pub mod image_viewer;
pub mod inert;
pub mod invite;
pub mod join;
pub mod jump;
pub mod launch;
pub mod layout;
pub mod leave;
pub mod look;
pub mod media;
#[cfg(all(feature = "bin", not(target_arch = "wasm32")))]
pub mod logging;
pub mod members;
pub mod mentions;
pub mod near_rows;
pub mod panels;
pub mod people;
#[cfg(all(feature = "bin", target_os = "linux"))]
pub mod platform;
pub mod profile;
pub mod rail;
pub mod ringing;
pub mod room_info;
pub mod room_list;
pub mod search;
pub mod settings;
pub mod share;
pub mod share_window;
pub mod share_zoom;
pub mod shell;
pub mod shortcuts;
pub mod sign_out;
pub mod side;
pub mod sign_in;
pub mod stage;
pub mod suggestions;
pub mod switcher;
#[cfg(feature = "test-account")]
pub mod test_account;
pub mod tile;
pub mod tile_chrome;
pub mod timeline;
pub mod unsent;
pub mod vault_gate;
pub mod video;
pub mod visibility;
pub mod voice;
pub mod watch;
pub mod windows;

pub use frontend::IcedFrontend;
