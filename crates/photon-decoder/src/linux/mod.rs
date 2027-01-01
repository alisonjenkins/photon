//! Linux: a child confined by seccomp and Landlock, reached over a socket pair and a sealed
//! memfd.

#[cfg(target_os = "linux")]
mod card;
pub mod child;
pub mod confine;
mod descriptors;
#[cfg(target_os = "linux")]
mod lent;
mod sandbox;
#[cfg(target_os = "linux")]
mod trap;

#[cfg(target_os = "android")]
pub use sandbox::set_program_directory;
pub use sandbox::LinuxSandbox;
