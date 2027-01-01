// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Messages between the host's own processes, over anonymous pipes.

use lanremote_proto::control::{ClientStats, Decoder, EndReason, GamingWishes, HostStats, HostTiming, MediaKeys, Stream, StreamSettings};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::net::IpAddr;

#[derive(Debug, Serialize, Deserialize)]
pub struct Job {
    pub client: IpAddr,
    pub video_port: u16,
    pub input_port: u16,
    pub keys: MediaKeys,
    pub settings: StreamSettings,
    /// Device name of the display; empty means the main one.
    pub display: String,
    /// The device may use mouse and keyboard.
    pub control: bool,
    /// 0 keep display and system awake, 1 system only, 2 follow the power plan.
    pub awake: u8,
    pub decoders: Vec<Decoder>,
    pub found: crate::stream::probe::Found,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ToWorker {
    Change(StreamSettings),
    Display(String),
    Resend { frame: u32, missing: Vec<(u8, u8)> },
    Keyframe,
    Stats(ClientStats),
    Stop,
    /// The host is about to close, and probably comes back.
    Close,
    Gaming(GamingWishes),
    Decoders(Vec<Decoder>),
}

#[derive(Debug, Serialize, Deserialize)]
pub enum FromWorker {
    /// The stream, and what encodes it.
    Started(Stream, String),
    Changed(Stream, String),
    Cursor { id: u32, width: u16, height: u16, hot_x: i16, hot_y: i16, rgba: Vec<u8> },
    Stats(HostStats),
    /// The tablet stopped answering on the input channel, or started again.
    Silent(bool),
    Notice(String),
    /// A game gets the gaming profile, with its name if one was found; `None` when it is over.
    Playing(Option<String>),
    Timing(HostTiming),
    Ended(EndReason, String),
}

pub fn send<T: Serialize>(w: &mut impl Write, m: &T) -> io::Result<()> {
    let b = postcard::to_allocvec(m).expect("in-memory serialisation");
    let mut v = Vec::with_capacity(b.len() + 4);
    v.extend_from_slice(&(b.len() as u32).to_le_bytes());
    v.extend_from_slice(&b);
    w.write_all(&v)?;
    w.flush()
}

pub fn recv<T: DeserializeOwned>(r: &mut impl Read) -> io::Result<T> {
    let mut n = [0; 4];
    r.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n) as usize;
    if n > 8 << 20 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut b = vec![0; n];
    r.read_exact(&mut b)?;
    postcard::from_bytes(&b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
}
