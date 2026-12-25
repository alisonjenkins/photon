//! The contract between the Photon core and every GUI (spec 016).
//!
//! This crate depends on `photon-types` only: no async runtime, no GUI toolkit, no
//! Matrix SDK. GUIs depend on it and never on `photon-core`.

pub mod accent;
pub mod account_notify;
pub mod actions;
pub mod addresses;
pub mod call_log;
pub mod call_reactions;
pub mod call_trust;
pub mod calls;
pub mod camera_effects;
pub mod capabilities;
pub mod chat_log;
pub mod close_room;
pub mod commands;
pub mod connection;
#[cfg(any(test, feature = "contract-tests"))]
pub mod contract;
mod core_api;
pub mod delete_several;
pub mod device_check;
pub mod drafts;
pub mod edit_room;
pub mod emoji;
pub mod encryption;
pub mod events;
pub mod find_server;
pub mod formatted;
pub mod forward;
pub mod frames;
pub mod explore;
pub mod export;
pub mod frontend;
pub mod ids;
pub mod identity_reset;
pub mod ignore;
pub mod invite;
pub mod invite_block;
pub mod join;
pub mod join_requests;
pub mod jump;
pub mod kept_drafts;
pub mod jump_date;
pub mod key_check;
pub mod keymap;
pub mod keymap_search;
pub mod keys;
pub mod leave;
pub mod link_previews;
pub mod link_device;
pub mod links;
pub mod mark_all_read;
pub mod media;
pub mod members;
pub mod message_keys;
pub mod moderation;
pub mod navigation;
pub mod new_sessions;
pub mod observable;
pub mod parity;
pub mod parts;
pub mod people;
pub mod readers;
pub mod polls;
pub mod picture_edit;
pub mod phone_sign_in;
pub mod pins;
pub mod profiles;
pub mod quote;
pub mod recording;
pub mod removed;
pub mod report;
pub mod ring_ask;
pub mod ring_in;
pub mod ringing;
pub mod room_access;
pub mod room_files;
pub mod room_info;
pub mod room_menu;
pub mod room_notify;
pub mod room_rules;
pub mod rooms;
pub mod scheduled;
pub mod saved;
pub mod search;
pub mod server_page;
pub mod session;
pub mod sessions;
pub mod settings;
pub mod settings_search;
pub mod share;
pub mod share_cut;
pub mod share_zoom;
pub mod smaller;
pub mod sounds;
pub mod edits;
pub mod source;
pub mod space_folders;
pub mod spaces;
pub mod spelling;
pub mod status_end;
pub mod streamer;
pub mod strings;
pub mod style;
pub mod sync;
pub mod text_file;
pub mod thread_list;
pub mod timeline;
pub mod unread_from;
pub mod unreadable;
pub mod vault;
pub mod verification_ended;
pub mod voice;
pub mod voice_messages;
pub mod watch_calm;

pub use core_api::PhotonCore;
pub use frontend::{Frontend, Reason, Unsupported};
pub use ids::{DeviceId, DraftId, EventId, Millis, RoomId, UnsentId, UserId, Volume};
pub use observable::{ListDiff, ListError, ListOp, Observable, ObservableList};

/// The seal on [`PhotonCore`]. Present only for the crate that implements the core.
#[cfg(feature = "implementor")]
pub mod sealed {
    pub use crate::core_api::Sealed;
}
