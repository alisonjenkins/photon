//! Settings: what the user chose, kept between launches (spec 016, step 4).

mod in_language;
mod left_out;
pub mod sections;
mod service;
mod store;
pub mod transfer;

pub use left_out::IN_A_BROWSER;
pub use left_out::LeftOut;
#[cfg(not(target_arch = "wasm32"))]
pub use left_out::ON_A_PHONE;
pub use service::{Applied, SettingsPage, SettingsService};

pub use store::{
    FsStorage, MemoryStorage, PlatformStorage, Setting, SettingsError, SettingsStorage, parse,
    read, setting_path, write,
};
