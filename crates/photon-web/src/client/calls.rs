//! What a call needs from the account. Browser calls take their account from the page, not from
//! this port, so it keeps the trait's default: unsupported.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use photon_core::client_port::CallsPort;

impl CallsPort for WebClientPort {}

impl photon_core::client_port::DirectFilesPort for WebClientPort {}
