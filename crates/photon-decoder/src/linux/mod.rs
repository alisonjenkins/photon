//! Linux: a child confined by seccomp and Landlock, reached over a socket pair and a sealed
//! memfd.

mod card;
pub mod child;
pub mod confine;
mod descriptors;
mod lent;
mod sandbox;
mod trap;

pub use sandbox::LinuxSandbox;
