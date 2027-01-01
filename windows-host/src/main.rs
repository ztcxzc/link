#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

use lan_remote::{agent, helper, setup, stream, update, window};
use std::process::ExitCode;

fn main() -> ExitCode {
    let arg = |i| std::env::args().nth(i);
    match arg(1).as_deref() {
        Some("--stream") => stream::run(arg(2)),
        Some("--selftest") => stream::selftest::run(),
        Some("--encoder") => stream::selftest::name(),
        Some("--probe") => stream::probe::run(),
        Some("--update-check") => update::check(),
        Some("--window") => window::run(),
        Some("--helper") => helper::run(),
        Some("--setup") => return setup::step(&arg(2).unwrap_or_default()),
        Some("--uninstall") => setup::uninstall(),
        Some("--display-size") => return agent::display::size_step(),
        Some("--background") => agent::run::run(true),
        _ if named_setup() => window::setup(),
        _ => agent::run::run(false),
    }
    ExitCode::SUCCESS
}
/// The download is this same program under the name LAN-Remote-Setup.exe.
fn named_setup() -> bool {
    std::env::current_exe().is_ok_and(|p| p.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("setup")))
}
