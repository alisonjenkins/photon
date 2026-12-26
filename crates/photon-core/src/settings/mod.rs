//! Settings: what the user chose, kept between launches (spec 016, step 4).

mod in_language;
pub mod sections;
mod service;
mod store;
pub mod transfer;

pub use service::{Applied, SettingsPage, SettingsService};

pub use store::{
    FsStorage, MemoryStorage, PlatformStorage, Setting, SettingsError, SettingsStorage, parse,
    read, setting_path, write,
};
