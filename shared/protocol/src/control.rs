// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Messages on the control connection.

use crate::datagram::Key;

use serde::{Deserialize, Serialize};


#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    Hevc,
    H264,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StreamSettings {
    pub codec: Codec,
    /// Longest picture the client wants; the host scales down, never up.
    pub max_width: u16,
    pub max_height: u16,
    pub fps: u8,
    pub max_bitrate_mbps: u16,
    /// Lower the bitrate automatically when the network or the tablet cannot keep up.
    pub adaptive: bool,
    /// 0 speed, 1 balanced, 2 quality.
    pub preset: u8,
}

impl Default for StreamSettings {
    fn default() -> Self {
        Self { codec: Codec::Hevc, max_width: 2560, max_height: 1600, fps: 60, max_bitrate_mbps: 60, adaptive: true, preset: 1 }
    }
}

/// First message in each direction. Sent before pairing, so it contains nothing private.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub version: u16,
    pub name: String,
    pub model: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Purpose {
    Session,
    Files,
    /// Network test: echo and throughput.
    Test,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    Version,
    NotPaired,
    Declined,
    NoAnswer,
    Busy,
    PairingOff,
    WrongCode { attempts_left: u8 },
    CodeExpired,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct ClientStats {
    pub rtt_us: u32,
    pub jitter_us: u32,
    pub packets: u32,
    pub repaired: u32,
    pub resends: u32,
    pub lost_frames: u32,
    pub frames: u32,
    pub network_us: u32,
    pub decode_us: u32,
    pub display_us: u32,
    pub total_us: u32,
    /// Android thermal status, 0 (none) to 6.
    pub thermal: u8,
    /// A moment, on the host's clock, by which a picture has to be decoded to make the next refresh
    /// of the tablet's display. The next ones follow every `period_us`; 0 means not known.
    pub refresh_us: u32,
    pub period_us: u32,
    /// How long nearly every picture takes from the end of encoding until it is decoded.
    pub lead_us: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct HostStats {
    pub fps: f32,
    pub capture_us: u32,
    pub encode_us: u32,
    pub bitrate_kbps: u32,
    pub target_kbps: u32,
}

/// Told to paired clients only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HostInfo {
    /// Where files from the tablet end up.
    pub folder: String,
    pub wireless: bool,
    pub link_mbps: u32,
}

/// The client's own display.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Screen {
    pub width: u16,
    pub height: u16,
    pub hz: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct TestResult {
    pub sent: u32,
    pub lost: u32,
    pub average_us: u32,
    pub min_us: u32,
    pub max_us: u32,
    pub jitter_us: u32,
    pub mbps: u32,
    /// Times that three or more packets in a row stayed unanswered.
    pub interruptions: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaKeys {
    pub video: Key,
    pub input_up: Key,
    pub input_down: Key,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToHost {
    Open(Purpose),
    PairStart { spake: Vec<u8> },
    PairConfirm { mac: [u8; 32] },
    /// The client's own UDP ports. The host opens both flows, so its firewall needs no UDP rule.
    Start { settings: StreamSettings, screen: Screen, video_port: u16, input_port: u16 },
    Change(StreamSettings),
    Resend { frame: u32, missing: Vec<(u8, u8)> },
    Keyframe,
    Stats(ClientStats),
    Clipboard(String),
    /// Ctrl+Alt+Del and similar actions that cannot be sent as keys.
    SecureAttention,
    Stop,
    Ping,
    /// Asks the host to open an echo flow to this UDP port.
    Echo { port: u16 },
    /// Asks for bulk data for this long.
    Flood { ms: u16 },
    /// The result, and round trips in microseconds for drawing; lost packets are `u32::MAX`.
    Measured(TestResult, Vec<u32>),
    /// Like `Open`, from a client that does not know this host's key. Only the pairing code can tell it
    /// that this is the right PC, so it is needed even if the host still knows the client.
    Introduce(Purpose),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToClient {
    /// The host recognises this client's key.
    Welcome(HostInfo),
    /// Waiting for the owner to accept at the PC.
    Asking,
    Refused(Refusal),
    PairReply { spake: Vec<u8> },
    Paired { mac: [u8; 32] },
    Started { keys: MediaKeys, stream: Stream },
    /// The display changed; a keyframe in the new size follows on the same socket.
    Changed(Stream),
    CursorShape { id: u32, width: u16, height: u16, hot_x: i16, hot_y: i16, rgba: Vec<u8> },
    Clipboard(String),
    Stats(HostStats),
    Ended(EndReason),
    Pong,
    Echoing { up: Key, down: Key },
    Bulk(Vec<u8>),
    BulkEnd,
    /// The PC's owner wants the client to measure the path.
    RunTest,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stream {
    pub codec: Codec,
    pub width: u16,
    pub height: u16,
    /// Size of the captured display; pointer positions use this.
    pub screen_width: u16,
    pub screen_height: u16,
    pub fps: u8,
    /// The host can send Ctrl+Alt+Del and show the lock screen.
    pub attention: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndReason {
    ByHost,
    HostClosing,
    CaptureFailed,
    EncoderFailed,
    Timeout,
}

/// Largest message on the control connection; a 256x256 pointer is the biggest legitimate one,
/// apart from clipboard text, which the sender cuts to `MAX_CLIPBOARD`.
pub const MAX_MESSAGE: usize = 2 << 20;
pub const MAX_CLIPBOARD: usize = 1 << 20;

pub fn encode<T: Serialize>(m: &T) -> Vec<u8> {
    postcard::to_allocvec(m).expect("in-memory serialisation")
}
pub fn decode<'a, T: Deserialize<'a>>(b: &'a [u8]) -> Option<T> {
    postcard::from_bytes(b).ok()
}
