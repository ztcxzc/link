// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! LAN-Remote host. One executable, three roles; see documentation/04-architecture.md.

pub mod agent;
pub mod helper;
pub mod ipc;
pub mod setup;
pub mod stream;
pub mod update;
pub mod view;
pub mod window;

/// Whether this edition of Windows has a system library. Those listed in build.rs load when first used, and one that is
/// missing would end the program.
pub fn has(dll: &str) -> bool {
    use windows::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    unsafe { LoadLibraryExW(&windows::core::HSTRING::from(dll), None, LOAD_LIBRARY_SEARCH_SYSTEM32).is_ok() }
}

/// Barlow and IBM Plex Mono, both under the SIL Open Font License.
pub static FONTS: [&[u8]; 5] = [
    include_bytes!("../res/fonts/barlow_regular.ttf"),
    include_bytes!("../res/fonts/barlow_medium.ttf"),
    include_bytes!("../res/fonts/barlow_semibold.ttf"),
    include_bytes!("../res/fonts/ibmplexmono_regular.ttf"),
    include_bytes!("../res/fonts/ibmplexmono_medium.ttf"),
];
