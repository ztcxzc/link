// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! What the agent tells its window, and what the window may ask for.

use crate::agent::discovery::Adapter;
use crate::agent::host::{Answer, Entry, Tested};
use crate::agent::store::{Device, Permissions, Settings};
use crate::agent::usb::{Allowed, UsbView};
use crate::update::Newer;
use lanremote_proto::control::{ClientStats, ClientTiming, HostStats, HostTiming, Screen, Stream, StreamSettings};
use lanremote_proto::files::Item;
use lanremote_proto::secure::PublicKey;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Page {
    Dashboard,
    Connection,
    Network,
    Streaming,
    Encoder,
    Performance,
    Devices,
    Usb,
    Security,
    Files,
    Diagnostics,
    Settings,
    /// Opened from Settings.
    Licenses,
    // The steps of the setup, and the question about an update.
    Install,
    GetApp,
    Code,
    Ready,
    Update,
}
impl Page {
    pub fn is_step(self) -> bool { self as u8 >= Self::Install as u8 }
}

/// Roughly one per second while a session runs.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Sample {
    pub time_ms: u64,
    pub host: HostStats,
    pub client: ClientStats,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LiveView {
    pub key: PublicKey,
    pub name: String,
    pub address: String,
    pub seconds: u32,
    pub stream: Option<Stream>,
    pub settings: StreamSettings,
    pub screen: Screen,
    pub host: HostStats,
    pub client: ClientStats,
    /// Seconds since the tablet stopped answering.
    pub silent: Option<u32>,
    /// Why another codec than the wanted one is in use.
    pub fallback: Option<String>,
    pub encoder: String,
    /// The game that has Gaming Mode now. Empty if it has no name.
    pub playing: Option<String>,
    /// The last second of it.
    pub timing: Option<(HostTiming, ClientTiming)>,
    /// What the device decodes the running format with.
    pub decoder: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApprovalView {
    pub name: String,
    pub address: String,
    pub fingerprint: String,
    pub seconds_left: u32,
}

/// What is known about newer versions.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UpdateView {
    pub newer: Option<Newer>,
    pub looking: bool,
    /// When GitHub answered last.
    pub looked: Option<u64>,
    /// Why it did not, the last time.
    pub trouble: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub pc: String,
    pub fingerprint: String,
    pub port: u16,
    /// Why no port could be opened.
    pub blocked: Option<String>,
    pub adapters: Vec<Adapter>,
    pub paused: bool,
    pub settings: Settings,
    pub devices: Vec<Device>,
    pub code: Option<(String, u32)>,
    /// The code was typed wrong three times and needs the owner to go on.
    pub burned: bool,
    /// The unknown device that made the code appear.
    pub asking: Option<String>,
    /// The device that has just been paired.
    pub fresh: Option<String>,
    pub update: UpdateView,
    pub approval: Option<ApprovalView>,
    pub live: Option<LiveView>,
    /// Name of a tablet that dropped out, and seconds since then.
    pub missing: Option<(String, u32)>,
    pub transfers: Vec<Item>,
    pub files_connected: bool,
    pub tested: Option<Tested>,
    pub usb: UsbView,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ToWindow {
    State(Box<State>),
    Samples(Vec<Sample>),
    Log(Vec<Entry>),
    Show(Option<Page>),
    Close,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Command {
    NewCode,
    /// The page showing it needs the next one; does not forgive wrong tries.
    RenewCode,
    CancelCode,
    Answer(Answer),
    /// About a USB device, by its number.
    AnswerUsb(u32, Answer),
    EndUsb(u32),
    RevokeUsb(Box<Allowed>),
    EndSession,
    Pause(bool),
    Forget(PublicKey),
    Permissions(PublicKey, Permissions),
    Settings(Box<Settings>),
    Send(Vec<PathBuf>),
    PauseFile(u64),
    ResumeFile(u64),
    CancelFile(u64),
    ClearFiles,
    RunTest,
    /// Ask GitHub now, and show what comes out.
    LookForUpdate,
    /// Not this version today.
    Later,
    Quit,
}
