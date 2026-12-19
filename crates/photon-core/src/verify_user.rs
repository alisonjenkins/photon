//! Who the verification panel offers to verify.
//!
//! In a direct message the panel can verify the other person instead of this account's other
//! sessions. The rule lives in `photon-api`, so every frontend picks that person the same way.

pub use photon_api::encryption::{DirectPerson, direct_person};
