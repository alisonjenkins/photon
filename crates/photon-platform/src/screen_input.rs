//! Doing on this computer what somebody else in the call does with its mouse and keyboard, while
//! its user lets them (spec 021 B41).
//!
//! Linux: a virtual pointer and keyboard of the Wayland compositor. Elsewhere none yet.

use photon_types::screen_act::ScreenAct;

use crate::{MaybeSend, MaybeSync};

/// The mouse and keyboard of one shared monitor. Nothing is taken hold of before
/// [`Self::take`].
pub trait ScreenInput: MaybeSend + MaybeSync {
    /// Takes hold of them, until what this returns is dropped. Must not wait for the desktop.
    fn take(&self) -> Box<dyn HeldInput>;
}

/// The mouse and keyboard while they are held.
///
/// Whoever holds them lets go of each key and button they pressed before dropping this.
pub trait HeldInput: MaybeSend {
    /// Does `acts`, in order. Must not wait for the desktop.
    fn act(&mut self, acts: &[ScreenAct]);

    /// The desktop does what it is told: `false` once it refused or went away, for good.
    fn works(&self) -> bool;
}
