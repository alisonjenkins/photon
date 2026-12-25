//! A connection straight between two people's computers, with no server in between.
//!
//! One side makes an offer, a text the other side turns into an answer. Both texts go over a
//! way that proves who wrote them: they hold the fingerprints of the keys the connection is
//! encrypted with, and the addresses of the computer that wrote them.

use std::sync::Arc;

use crate::BoxFuture;

/// The most bytes one [`Piece`] may have.
pub const LARGEST_PIECE: usize = 32 * 1024;

/// The most pieces that may wait at the other side to be read. One who sends more is cut off.
pub const MOST_WAITING: usize = 1024;

/// What goes over a [`DirectLink`], whole and in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Bytes(Vec<u8>),
    Note(String),
}

/// The computers cannot be connected, or no longer are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("there is no direct connection between the two computers")]
pub struct NoLink;

/// The connection. It ends when the last hold of it is dropped, after what was sent before that
/// has arrived.
pub trait DirectLink: Send + Sync {
    /// Sends `piece`, waiting while too much is still on its way. What is sent before the
    /// computers have found each other waits for that.
    fn send(&self, piece: Piece) -> BoxFuture<'_, Result<(), NoLink>>;

    /// The next piece from the other side, or `None` once the connection has ended or could not
    /// be made.
    fn next(&self) -> BoxFuture<'_, Option<Piece>>;
}

/// What turns the other side's answer into the connection.
pub type TakeAnswer = Box<dyn FnOnce(String) -> Result<Arc<dyn DirectLink>, NoLink> + Send>;

/// The words that answer an offer, and the connection.
pub type Answered = (String, Arc<dyn DirectLink>);

/// Makes connections.
pub trait DirectLinks: Send + Sync {
    /// An offer to send to the other side, and what takes its answer. The `servers`, as
    /// `stun:` or `turn:` addresses, tell this computer how the internet sees it; they learn
    /// nothing of the other side.
    fn offer(&self, servers: Vec<String>) -> BoxFuture<'_, Result<(String, TakeAnswer), NoLink>>;

    /// The answer to the other side's `offer`, and the connection.
    fn answer(
        &self,
        offer: String,
        servers: Vec<String>,
    ) -> BoxFuture<'_, Result<Answered, NoLink>>;
}
