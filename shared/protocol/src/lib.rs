// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Protocol shared by the Windows host and the Android client.
//!
//! Everything here is plain blocking `std`: no async runtime, no background threads, no global state.

pub mod beacon;
pub mod choose;
pub mod control;
pub mod datagram;
pub mod fast;
pub mod files;
pub mod input;
pub mod secure;
pub mod usb;
pub mod video;

/// Bumped on every incompatible change; both sides refuse a different number.
pub const PROTOCOL_VERSION: u16 = 1;

/// The only port the host listens on. Media sockets are opened from the host towards the client.
pub const CONTROL_PORT: u16 = 52712;
pub const VIDEO_PORT: u16 = 52710;
pub const INPUT_PORT: u16 = 52711;
/// Host announcements are broadcast to this port.
pub const BEACON_PORT: u16 = 52714;
pub const SERVICE_TYPE: &str = "_lanremote._tcp";
