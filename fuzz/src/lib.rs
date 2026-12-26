//! The parsers of photon-core that read what strangers write, compiled from its own files.
//!
//! Building all of photon-core with the sanitizer takes most of an hour and more memory than CI
//! has, as the Matrix SDK comes with it. These files need little of that.
#![allow(dead_code, reason = "photon-core uses the rest of these files")]

// What the files call photon-client, so that it need not be built.
extern crate self as photon_client;

#[path = "../../crates/photon-core/src/emoticon.rs"]
pub mod emoticon;
#[path = "../../crates/photon-core/src/formatted.rs"]
pub mod formatted;
#[path = "../../crates/photon-core/src/image_packs.rs"]
pub mod image_packs;
#[path = "../../crates/photon-core/src/link_disguise.rs"]
mod link_disguise;
#[path = "../../crates/photon-core/src/links.rs"]
mod links;
#[path = "../../crates/photon-core/src/moving.rs"]
mod moving;
#[path = "../../crates/photon-core/src/picture.rs"]
mod picture;

mod timeline {
    use photon_api::UserId;

    /// As in photon-core's `timeline.rs`.
    pub fn parse_user_id(text: &str) -> Option<UserId> {
        text.strip_prefix('@')
            .and_then(|rest| rest.split_once(':'))
            .is_some_and(|(local, server)| !local.is_empty() && !server.is_empty())
            .then(|| UserId::new(text))
    }
}

/// As in photon-client.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackId {
    pub room_id: String,
    pub key: String,
}

/// As in photon-client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPack {
    pub id: PackId,
    pub content: String,
    pub old: bool,
}

/// As in photon-client.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StickerInfo {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bytes: Option<u32>,
    pub mimetype: Option<String>,
}
