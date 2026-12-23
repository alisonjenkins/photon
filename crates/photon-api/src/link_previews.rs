//! What a link in a message leads to: its page's title, a few words and a picture.
//!
//! The homeserver reads the page, so the site never learns who asked. It does tell the
//! homeserver which link it was, so an encrypted room gets no previews unless the person asked
//! for them there. The core decides which links to look up; a GUI draws the card
//! [`LinkPreviewsVm::of`] a row.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::Observable;
use crate::RoomId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::RowKind;
use crate::timeline::TimelineRow;

/// What one link leads to.
#[derive(Clone, PartialEq, Eq)]
pub struct LinkPreview {
    pub title: Arc<str>,
    /// Such as "Wikipedia".
    pub site: Option<Arc<str>>,
    pub description: Option<Arc<str>>,
    /// Names the page's picture, as an avatar's key does.
    pub picture: Option<Arc<str>>,
}

// What people link to stays out of logs.
impl fmt::Debug for LinkPreview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkPreview")
            .field("picture", &self.picture.is_some())
            .finish_non_exhaustive()
    }
}

/// The previews of the links in one room.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkPreviewsVm {
    pub room: Option<RoomId>,
    /// By the link's address.
    pub cards: Arc<HashMap<Arc<str>, LinkPreview>>,
}

impl LinkPreviewsVm {
    /// The preview to draw under `row`, a message of `room`, and the address it opens.
    #[must_use]
    pub fn of<'a>(
        &'a self,
        room: Option<&RoomId>,
        row: &TimelineRow,
    ) -> Option<(&'a Arc<str>, &'a LinkPreview)> {
        if self.cards.is_empty() || self.room.as_ref() != room {
            return None;
        }
        self.cards.get_key_value(previewed_link(row)?)
    }
}

/// The link of `row` that gets a preview: the first to a web page. Links to rooms, people and
/// messages get none.
#[must_use]
pub fn previewed_link(row: &TimelineRow) -> Option<&Arc<str>> {
    if row.kind != RowKind::Message {
        return None;
    }
    row.links.iter().map(|link| &link.href).find(|href| {
        let page = href
            .strip_prefix("https://")
            .or_else(|| href.strip_prefix("http://"));
        page.is_some_and(|page| !page.starts_with("matrix.to/"))
    })
}

/// The previews of links in the open room.
pub trait LinkPreviewsApi: Sized {
    fn link_previews(&self) -> &Observable<LinkPreviewsVm>;

    /// Look up some of the links shown that have no preview yet. What is found arrives through
    /// [`Self::link_previews`], and the GUI then asks for the rest.
    ///
    /// `None` when there is nothing to look up: while a look-up runs, and where previews are
    /// turned off.
    fn load_link_previews(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;
}
