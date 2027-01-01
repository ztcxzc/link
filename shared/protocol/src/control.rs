// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Messages on the control connection.

use crate::datagram::Key;

use serde::{de::DeserializeOwned, Deserialize, Serialize};


#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    Hevc,
    H264,
    /// Only for games, and only with a client that named a decoder for it.
    Av1,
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
    /// Lends one USB device to the PC; see `usb`. Only for a PC whose `HostInfo` speaks of it.
    Usb,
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
    /// The PC understands `ToHost::Gaming`.
    pub gaming: bool,
    /// Game controllers: 0 if the PC does not know about them, 1 if it lacks the driver, 2 if they work.
    pub pads: u8,
    /// The PC understands `ToHost::Device`.
    pub adapts: bool,
    /// USB devices: 0 if the PC does not know about them, 1 if it lacks the driver, 2 if they work.
    pub usb: u8,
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
    Start {
        settings: StreamSettings, screen: Screen, video_port: u16, input_port: u16,
        /// For everyday use, at the size of `settings`. Empty from older clients.
        decoders: Vec<Decoder>,
    },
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
    /// How games are to be streamed. Only for hosts that set `HostInfo::gaming`; from then on the client gets
    /// the messages below `ToClient::Playing`, and `Stream::gaming` may become true.
    Gaming(GamingWishes),
    /// Once per second while a game is streamed.
    Played(ClientTiming),
    /// The client is shown on another screen, was folded or unfolded, or a decoder has failed. Only for hosts that set
    /// `HostInfo::adapts`.
    Device { screen: Screen, decoders: Vec<Decoder> },
}

/// When a game gets the gaming profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum When {
    #[default]
    Automatic,
    Always,
    Never,
}

/// What the client's hardware decodes, as its system reports it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Decoder {
    pub codec: Codec,
    pub name: String,
    pub max_width: u16,
    pub max_height: u16,
    /// At the largest size the client wants.
    pub max_fps: u16,
    pub low_latency: bool,
    /// Measured here earlier: most pictures were decoded within this time. 0 if never tried.
    pub decode_us: u32,
}

/// Settings of the gaming profile. They never touch `StreamSettings`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GamingWishes {
    pub when: When,
    /// `None` leaves the choice to the two devices.
    pub codec: Option<Codec>,
    pub max_width: u16,
    pub max_height: u16,
    pub fps: u8,
    pub max_bitrate_mbps: u16,
    pub adaptive: bool,
    /// 0 speed, 1 balanced, 2 quality.
    pub preset: u8,
    pub decoders: Vec<Decoder>,
}
impl Default for GamingWishes {
    fn default() -> Self {
        Self { when: When::Automatic, codec: None, max_width: 2560, max_height: 1600, fps: 120, max_bitrate_mbps: 150, adaptive: true, preset: 1, decoders: Vec::new() }
    }
}

/// 50 %, 90 %, 95 %, 99 % of all values are at most this, and the largest one. Microseconds.
pub type Spread = [u32; 5];
/// Sorts the values. Zeros if there are none.
pub fn spread(v: &mut [u32]) -> Spread {
    v.sort_unstable();
    let at = |p: usize| v.get((v.len() * p).div_ceil(100).saturating_sub(1)).copied().unwrap_or(0);
    [at(50), at(90), at(95), at(99), at(100)]
}

/// The PC's side of a second of gaming.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HostTiming {
    pub pictures: u32,
    /// New pictures by Windows that were not sent because a newer one came first.
    pub skipped: u32,
    pub bitrate_kbps: u32,
    /// The busiest tenth of this second.
    pub peak_kbps: u32,
    pub target_kbps: u32,
    pub repair_percent: u8,
    pub repeated: u32,
    /// Pictures built around a loss, and complete new starts.
    pub bridges: u32,
    pub starts: u32,
    /// From Windows showing a picture until we had it, its colours, its encoding, and its datagrams.
    pub capture: Spread,
    pub colour: Spread,
    pub encode: Spread,
    pub send: Spread,
    /// Between two encoded pictures.
    pub interval: Spread,
    /// From a datagram with input arriving until Windows had been told.
    pub input: Spread,
}

/// The client's side of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClientTiming {
    pub pictures: u32,
    pub dropped: u32,
    pub breaks: u32,
    pub packets: u32,
    pub lost: u32,
    pub repaired: u32,
    /// From the end of encoding until complete; the clocks are compared, so this is an estimate.
    pub network: Spread,
    pub decode: Spread,
    /// From decoded until visible, as the system predicts it.
    pub display: Spread,
    pub total: Spread,
    /// There and back, for input.
    pub round_trip: Spread,
    /// From an input until the first picture that can show its effect is visible; an estimate as well.
    pub response: Spread,
    /// Between two decoded pictures.
    pub interval: Spread,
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
    /// A game gets the gaming profile, and its name if there is one; `None` when it is over.
    Playing(Option<String>),
    Timing(HostTiming),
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
    /// Pictures come as `fast` describes.
    pub gaming: bool,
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
/// Newer versions may add fields at the end of a message. Older ones do not see them, and what an older one did not
/// send reads as zero.
pub fn decode<T: DeserializeOwned>(b: &[u8]) -> Option<T> {
    postcard::from_bytes(b).ok().or_else(|| postcard::from_bytes(&[b, &[0; 8]].concat()).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Messages as versions before the gaming profile wrote and read them.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct OldInfo { folder: String, wireless: bool, link_mbps: u32 }
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct OldStream { codec: Codec, width: u16, height: u16, screen_width: u16, screen_height: u16, fps: u8, attention: bool }

    #[test]
    fn old_and_new_versions_understand_each_other() {
        let old = OldStream { codec: Codec::H264, width: 2560, height: 1600, screen_width: 1920, screen_height: 1200, fps: 120, attention: true };
        let new = Stream { codec: Codec::H264, width: 2560, height: 1600, screen_width: 1920, screen_height: 1200, fps: 120, attention: true, gaming: false };
        assert_eq!(decode::<Stream>(&encode(&old)), Some(new));
        assert_eq!(postcard::from_bytes::<OldStream>(&encode(&new)).unwrap(), old);
        let (old, new) = (OldInfo { folder: "x".into(), wireless: true, link_mbps: 9 }, HostInfo { folder: "x".into(), wireless: true, link_mbps: 9, gaming: true, pads: 2, adapts: true, usb: 2 });
        assert_eq!(decode::<HostInfo>(&encode(&old)), Some(HostInfo { gaming: false, pads: 0, adapts: false, usb: 0, ..new.clone() }));
        assert_eq!(postcard::from_bytes::<OldInfo>(&encode(&new)).unwrap(), old);

        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        enum OldToHost { Open(Purpose), PairStart { spake: Vec<u8> }, PairConfirm { mac: [u8; 32] }, Start { settings: StreamSettings, screen: Screen, video_port: u16, input_port: u16 } }
        let (settings, screen) = (StreamSettings::default(), Screen { width: 2400, height: 1080, hz: 120 });
        let start = |decoders| ToHost::Start { settings, screen, video_port: 7, input_port: 8, decoders };
        let old = OldToHost::Start { settings, screen, video_port: 7, input_port: 8 };
        assert_eq!(decode::<ToHost>(&encode(&old)), Some(start(vec![])));
        let d = Decoder { codec: Codec::Hevc, name: "x".into(), max_width: 4096, max_height: 2304, max_fps: 120, low_latency: true, decode_us: 9000 };
        assert_eq!(postcard::from_bytes::<OldToHost>(&encode(&start(vec![d]))).unwrap(), old);
    }

    #[test]
    fn spreads() {
        assert_eq!(spread(&mut []), [0; 5]);
        assert_eq!(spread(&mut [7]), [7; 5]);
        assert_eq!(spread(&mut (1..=200).rev().collect::<Vec<_>>()), [100, 180, 190, 198, 200]);
    }
}
