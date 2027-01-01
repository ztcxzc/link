// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The always-running part: listener, pairing, device list, discovery. Loads no graphics code.

pub mod discovery;
pub mod display;
pub mod host;
mod menu;
pub mod run;
mod nettest;
pub mod store;
pub mod usb;
