//! What a call needs from the account. The fake has no homeserver behind it, so it keeps the
//! trait's default: calling is unsupported.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::FakePort;
use crate::client_port::CallsPort;

impl CallsPort for FakePort {}
