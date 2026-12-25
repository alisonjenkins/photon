//! Hearing which game the person plays.

use std::any::Any;
use std::sync::Arc;

use crate::BoxFuture;

/// A game on Steam.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    pub name: String,
    /// Its number on Steam.
    pub app: u32,
}

/// Called with the name of the game that runs now, or `None` once none does. May run on any
/// thread, so it must only hand the news on.
pub type GameSink = Arc<dyn Fn(Option<String>) + Send + Sync>;

/// Keeps a watch going until it is dropped.
pub type Watching = Box<dyn Any + Send + Sync>;

/// Tells which game the person plays on this computer.
pub trait GameWatch: Send + Sync {
    /// Starts watching and calls `on_change` with each change, first for a game that already
    /// runs. Watching stops when the returned guard is dropped.
    fn watch(&self, on_change: GameSink) -> Watching;

    /// The game that runs now. Looks once, whether or not anybody watches.
    fn now(&self) -> BoxFuture<'static, Option<Game>>;
}
