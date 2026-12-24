//! The core's implementation of each `photon-api` feature trait, one file per trait.
//!
//! A PR that adds methods to one trait edits that trait's file here, not `lib.rs`, so lanes
//! working on different features stay out of each other's way. A new trait gets a new file,
//! listed below in alphabetical order.

mod account_notify;
mod call_log;
mod call_reactions;
mod call_trust;
mod calls;
mod camera_effects;
mod chat_log;
mod close_room;
mod commands;
mod connection;
mod delete_several;
mod device_check;
mod drafts;
mod edit_room;
mod edits;
mod emoji;
mod events;
mod explore;
mod export;
mod identity_reset;
mod ignore;
mod invite;
mod invite_block;
mod forward;
mod find_server;
mod join;
mod join_requests;
mod jump;
mod kept_drafts;
mod jump_date;
mod key_check;
mod keymap;
mod keys;
mod leave;
mod link_device;
mod links;
mod mark_all_read;
mod members;
mod moderation;
mod people;
mod phone_sign_in;
mod pins;
mod playing;
mod polls;
mod profiles;
mod removed;
mod report;
mod ring_in;
mod ringing;
mod room_files;
mod room_info;
mod room_menu;
mod room_notify;
mod saved;
mod search;
mod server_page;
mod session;
mod sessions;
mod settings;
mod share;
mod smaller;
mod sounds;
mod source;
mod spaces;
mod spelling;
mod status_end;
mod streamer;
mod strings;
mod thread_list;
mod unreadable;
mod voice;

