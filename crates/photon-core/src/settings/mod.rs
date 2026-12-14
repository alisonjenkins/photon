//! Settings: what the user chose, kept between launches (spec 016, step 4).

pub mod sections;
mod service;
mod store;

pub use service::{Applied, SettingsPage, SettingsService};

pub use store::{
    FsStorage, MemoryStorage, Setting, SettingsError, SettingsStorage, parse, read, setting_path,
    write,
};
