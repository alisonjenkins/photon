//! Linux: a child confined by seccomp and Landlock, reached over a socket pair and a sealed
//! memfd.

pub mod child;
pub mod confine;
mod descriptors;
mod sandbox;

pub use sandbox::LinuxSandbox;
