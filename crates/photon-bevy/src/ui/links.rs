//! Links in messages: opening the one pressed, and copying a Matrix permalink to a message.
//!
//! The core finds a message's links (`TimelineRow::links`), says where a press on one goes
//! (`LinksApi::classify_link`) and makes permalinks (`LinksApi::copy_permalink`).
//!
//! [`LinksPlugin`] handles the two requests the timeline makes: [`OpenLinkRequested`] when a
//! link is pressed, and [`CopyLinkRequested`] from a message's hover bar, which puts a
//! `matrix.to` permalink to the message on the clipboard.

use std::sync::Arc;

use bevy::prelude::*;

/// Ask for a link to be opened: in Photon when it names a room this account is in, otherwise
/// in the system browser.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct OpenLinkRequested {
    pub href: String,
}

/// Ask for a permalink to a message of the open room to be put on the clipboard.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct CopyLinkRequested {
    pub event_id: String,
}

/// Opens one link outside Photon.
pub type OpenExternal = dyn Fn(&str) -> std::io::Result<()> + Send + Sync;

/// Opens a link in the system browser or mail app (a new tab in the browser build). Tests
/// swap in one that only records.
#[derive(Resource, Clone)]
pub struct LinkOpener(pub Arc<OpenExternal>);

impl Default for LinkOpener {
    fn default() -> Self {
        Self(Arc::new(open_external))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn open_external(href: &str) -> std::io::Result<()> {
    open::that_detached(href)
}

#[cfg(target_arch = "wasm32")]
fn open_external(href: &str) -> std::io::Result<()> {
    let window = web_sys::window().ok_or_else(|| std::io::Error::other("no browser window"))?;
    window
        .open_with_url_and_target_and_features(href, "_blank", "noopener,noreferrer")
        .map(|_| ())
        .map_err(|_| std::io::Error::other("the browser refused to open the link"))
}

/// Writes text to the clipboard, given the app's clipboard when it has one. Tests swap in
/// one that only records.
pub type WriteClipboard =
    dyn Fn(Option<&mut bevy::clipboard::Clipboard>, &str) -> Result<(), String> + Send + Sync;

/// Puts a copied link on the clipboard: the system's on the desktop, the page's in a browser.
#[derive(Resource, Clone)]
pub struct LinkClipboard(pub Arc<WriteClipboard>);

impl Default for LinkClipboard {
    fn default() -> Self {
        Self(Arc::new(
            |clipboard: Option<&mut bevy::clipboard::Clipboard>, text: &str| {
                let Some(clipboard) = clipboard else {
                    return Err("no clipboard".to_owned());
                };
                clipboard
                    .set_text(text)
                    .map_err(|error| format!("{error:?}"))
            },
        ))
    }
}

/// A message to bring into view once its room's timeline has it: opened from a link.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq)]
pub struct JumpTarget {
    /// The room and message sought; `None` when there is nothing to find.
    pub sought: Option<(String, String)>,
    /// Older pages still to ask for before giving up.
    pub pages_left: u8,
    /// The message is in the timeline: the view scrolls to it and lights it up.
    pub found: bool,
}

/// How many pages of older history a link may load looking for its message.
pub const JUMP_PAGES: u8 = 20;

/// Opening and copying links. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct LinksPlugin;

impl Plugin for LinksPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenLinkRequested>()
            .add_message::<CopyLinkRequested>()
            .init_resource::<LinkOpener>()
            .init_resource::<LinkClipboard>()
            .init_resource::<JumpTarget>()
            .init_resource::<systems::LinksToCopy>()
            .add_systems(
                Update,
                (open_links, copy_links, copy_answered_links, seek_jump)
                    .chain()
                    .after(crate::client_bridge::BridgeSet),
            );
    }
}

mod systems;
use systems::{copy_answered_links, copy_links, open_links, seek_jump};

