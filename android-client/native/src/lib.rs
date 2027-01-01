// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Native part of the Android client: network, decryption, hardware decoding.
#![cfg(target_os = "android")]

mod bridge;
mod decoder;
mod trial;
mod usbfs;

/// Keeps the causes of failures in the app's own cache, starting anew with each run. The HONOR
/// Pad 9 drops all messages to Android's log.
pub(crate) fn note(text: &str) {
    use std::io::Write;
    use std::sync::{LazyLock, Mutex};
    static LOG: LazyLock<Mutex<(Option<std::fs::File>, usize)>> = LazyLock::new(|| Mutex::new((std::fs::File::create("/data/data/dev.lanremote.client/cache/native.log").ok(), 0)));
    let mut g = LOG.lock().unwrap_or_else(|e| e.into_inner());
    if g.1 < 64 << 10 {
        g.1 += text.len();
        if let Some(f) = &mut g.0 {
            let _ = writeln!(f, "{:.3} {text}", decoder::monotonic_ns() as f64 / 1e9);
        }
    }
}
