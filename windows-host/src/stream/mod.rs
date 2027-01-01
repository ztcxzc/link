// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The stream worker: capture, encode, send, and apply input. Lives only as long as a session.

mod capture;
#[cfg(not(feature = "trace"))]
mod color;
#[cfg(feature = "trace")]
pub mod color;
mod encoder;
pub mod gaming;
mod input;
mod mf;
mod pace;
pub mod pad;
pub mod probe;
mod rate;
mod road;
pub mod selftest;

use crate::ipc::{self, FromWorker, Job, ToWorker};
use capture::{Capture, Next};
use encoder::{Encoder, Way};
use lanremote_proto::choose;
use lanremote_proto::control::{Decoder, EndReason, HostStats, Stream, StreamSettings};
use lanremote_proto::datagram::Sealer;
use lanremote_proto::video::{Packetizer, Resend};
use pace::Pace;
use rate::Rate;
use std::io::{self, Write};
use road::Road;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

fn qpc_us(ticks: i64) -> u32 {
    static FREQ: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    let f = *FREQ.get_or_init(|| { let mut f = 0; unsafe { let _ = QueryPerformanceFrequency(&mut f); } f.max(1) });
    (ticks as i128 * 1_000_000 / f as i128) as u32
}
/// The host clock used in every timestamp sent to the client. Wraps after 71 minutes.
pub fn clock_us() -> u32 {
    let mut t = 0;
    unsafe { let _ = QueryPerformanceCounter(&mut t); }
    qpc_us(t)
}

type Out = Arc<Mutex<Box<dyn Write + Send>>>;
fn tell(out: &Out, m: FromWorker) {
    // If the agent is gone, stdin closes too and ends the session.
    let _ = ipc::send(&mut *out.lock().unwrap(), &m);
}

fn socket(local: u16, client: IpAddr, port: u16) -> io::Result<UdpSocket> {
    let here = if client.is_loopback() { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED };
    let any = |p| UdpSocket::bind(SocketAddr::from((here, p)));
    let s = any(local).or_else(|_| any(0))?;
    s.connect((client, port))?;
    Ok(s)
}

/// Asks Windows to mark what this socket sends as live video. A Wi-Fi router then sends it ahead of
/// downloads and web pages: measured 3 to 4 ms sooner on the tablet, with a third of the losses.
/// Without it everything still works, so failure is not reported.
fn mark(s: &UdpSocket) {
    use std::os::windows::io::AsRawSocket;
    use windows::Win32::NetworkManagement::QoS::*;
    unsafe {
        let mut handle = Default::default();
        if crate::has("qwave.dll") && QOSCreateHandle(&QOS_VERSION { MajorVersion: 1, MinorVersion: 0 }, &mut handle).as_bool() {
            // The handle stays open for as long as this process, which lives for one session.
            let _ = QOSAddSocketToFlow(handle, windows::Win32::Networking::WinSock::SOCKET(s.as_raw_socket() as usize), None, QOSTrafficTypeAudioVideo, Some(QOS_NON_ADAPTIVE_FLOW), &mut 0);
        }
    }
}

/// Set when this process may see and control the lock screen.
static EVERYWHERE: AtomicBool = AtomicBool::new(false);
/// Moves this thread to whichever desktop is in front, if we may.
fn follow() -> bool {
    let on = EVERYWHERE.load(Relaxed);
    if on {
        crate::helper::follow_desktop();
    }
    on
}

/// Orders come through stdin, or through a named pipe when the helper service started us.
pub fn run(pipe: Option<String>) {
    let (mut orders, out): (Box<dyn io::Read + Send>, Box<dyn Write + Send>) = match &pipe {
        None => (Box::new(io::stdin()), Box::new(io::stdout())),
        Some(p) => match crate::helper::connect(p) {
            Ok((from, to)) => (Box::new(from), Box::new(to)),
            Err(_) => return,
        },
    };
    EVERYWHERE.store(pipe.is_some(), Relaxed);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
        // Waits of a few milliseconds would otherwise take up to 16.
        windows::Win32::Media::timeBeginPeriod(1);
    }
    let out: Out = Arc::new(Mutex::new(out));
    let Ok(job) = ipc::recv::<Job>(&mut orders) else { return };
    let awake = match job.awake { 0 => ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED, 1 => ES_SYSTEM_REQUIRED, _ => Default::default() };
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | awake) };
    let (tx, commands) = channel();
    let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(move || {
        while let Ok(m) = ipc::recv::<ToWorker>(&mut orders) {
            if tx.send(m).is_err() {
                break;
            }
        }
    });
    let sockets = socket(lanremote_proto::VIDEO_PORT, job.client, job.video_port)
        .and_then(|v| Ok((v, socket(lanremote_proto::INPUT_PORT, job.client, job.input_port)?)));
    let (video, input) = match sockets {
        Ok(s) => s,
        Err(e) => return tell(&out, FromWorker::Ended(EndReason::CaptureFailed, format!("cannot open a network socket: {e}"))),
    };
    mark(&video);
    mark(&input);
    let link = Arc::new(input::Link::new(input, &job.keys, job.control));
    let (l, k) = (link.clone(), job.keys.clone());
    let hands = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
        unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL); }
        l.run(&k)
    });
    unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST); }
    let (why, text) = Session { out: out.clone(), link: link.clone(), video: Arc::new(Road::new(video)), sealer: Sealer::new(&job.keys.video), settings: job.settings, display: job.display, commands, game: Default::default(), decoders: job.decoders, found: job.found }.run();
    link.stop.store(true, Relaxed);
    if let Ok(h) = hands {
        let _ = h.join();
    }
    tell(&out, FromWorker::Ended(why, text));
    let _ = out.lock().unwrap().flush();
}

struct Session {
    out: Out,
    link: Arc<input::Link>,
    video: Arc<Road>,
    sealer: Sealer,
    settings: StreamSettings,
    display: String,
    commands: Receiver<ToWorker>,
    game: gaming::Gaming,
    /// What the client can unpack, and what this PC's encoders have shown they can do.
    decoders: Vec<Decoder>,
    found: probe::Found,
}

/// After the desktop stops changing, the last picture is sent this many times more, so that a
/// frame that was compressed hard during motion sharpens up completely.
const REFINE: u32 = 12;

impl Session {
    fn run(mut self) -> (EndReason, String) {
        let mut packets = Packetizer::default();
        let mut rate = Rate::new(&self.settings);
        let (mut buf, mut frame, mut shape_id) = (Vec::with_capacity(1500), 0u32, 0u32);
        let (mut started, mut lost_since) = (false, None::<Instant>);
        // Outlives a reopening, or nobody would hear that the client is back.
        let mut silent = false;
        // How many ways to encode have been given up on, see `encoder::Way`; in the end only the processor is left.
        let (mut skip, mut processor) = (0, false);
        #[cfg(feature = "trace")]
        if let Some(n) = std::env::var("LANREMOTE_ENCODER").ok().and_then(|v| v.parse().ok()) { (skip, processor) = (n, n >= 4) }
        let mut told = None;
        // Reopens capture and encoder after a desktop switch or a settings change.
        'open: loop {
            if started && self.game.now().is_some() {
                // What is set and learned here stays as it is, and counts again when the game is over.
                let before = self.settings;
                if let Some(end) = self.play() { return end }
                if self.settings != before { rate.settings(&self.settings) }
                shape_id = self.link.shape.load(Relaxed);
            }
            let mut s = self.settings;
            let wanted = (s.codec, s.max_width, s.max_height, s.fps, s.preset);
            if processor {
                // What a processor can do beside its other work.
                (s.max_width, s.max_height, s.fps) = (s.max_width.min(1920), s.max_height.min(1200), s.fps.min(30));
            }
            follow();
            let mut cap = match Capture::open(&self.display, s.max_width as u32, s.max_height as u32) {
                Ok(c) => c,
                Err(e) => {
                    let since = *lost_since.get_or_insert_with(Instant::now);
                    if !started && since.elapsed() > Duration::from_secs(5) {
                        return (EndReason::CaptureFailed, format!("cannot capture the screen: {}", e.message()));
                    }
                    if let Some(end) = self.idle_commands(&mut rate) {
                        return end;
                    }
                    std::thread::sleep(Duration::from_millis(150));
                    continue;
                }
            };
            lost_since = None;
            let makers = self.found.on(&cap.device);
            let codecs = choose::everyday(s.codec, &self.decoders, makers, cap.out_size, s.fps as u32);
            let ways = Way::all(&codecs);
            if !processor && skip == 0 {
                // A chip that is too slow for this size would make the picture jerk.
                let (w, h) = choose::affordable(makers, codecs[0], cap.out_size, s.fps as u32);
                if (w, h) != cap.out_size {
                    drop(cap);
                    cap = match Capture::open(&self.display, w, h) { Ok(c) => c, Err(_) => continue };
                }
            }
            let (w, h) = cap.out_size;
            let first = if processor { ways.len() - 1 } else { skip };
            let (mut enc, way, why) = match Encoder::best(&cap.device, &ways, first, w, h, s.fps as u32, rate.target_bps(), s.preset) {
                Ok(x) => x,
                Err(e) if processor => return (EndReason::EncoderFailed, e),
                Err(e) => {
                    tell(&self.out, FromWorker::Notice(format!("This PC's graphics chip cannot make the video, so the processor does it, with a smaller picture at 30 per second: {e}")));
                    processor = true;
                    continue;
                }
            };
            let codec = ways[way].codec();
            if codec != codecs[0] && !processor && told != Some(codec) {
                told = Some(codec);
                tell(&self.out, FromWorker::Notice(format!("{:?} is unavailable, using {codec:?}: {why}", codecs[0])));
            }
            self.link.set_rect(&cap.rect);
            let r = cap.rect;
            let stream = Stream { codec, width: w as u16, height: h as u16, screen_width: (r.right - r.left) as u16, screen_height: (r.bottom - r.top) as u16, fps: s.fps, attention: EVERYWHERE.load(Relaxed), gaming: false };
            tell(&self.out, if started { FromWorker::Changed(stream, enc.name()) } else { FromWorker::Started(stream, enc.name()) });
            started = true;

            // How many pictures per second the network has room for. The encoder counts bits per picture.
            let mut slower = rate.slower(w * h, s.fps);
            let bits = |rate: &Rate, slower: u8| rate.target_bps() * slower as i64;
            enc.set_bitrate(bits(&rate, slower));
            let mut pace = Pace::new(s.fps / slower);
            // Datagrams since the last report, and how many may be sent again. A crowded network must not
            // get more to carry because it is crowded.
            let (mut sent, mut again) = (0u32, 200u32);
            // Until when a new start is on its way, and asking for another one changes nothing.
            let (mut coming, mut rtt) = (None::<Instant>, Duration::ZERO);
            let (mut due, mut pending, mut refine, mut force_key) = (clock_us(), None::<u32>, 0u32, true);
            let mut have_picture = false;
            let mut meter = Meter::new();
            let (mut refining, mut moved) = (false, clock_us());
            loop {
                loop {
                    match self.commands.try_recv() {
                        Ok(ToWorker::Keyframe) => if coming.is_none_or(|t| Instant::now() >= t) { force_key = true; refine = refine.max(2) }
                        Ok(ToWorker::Resend { frame, missing }) => {
                            for p in packets.resend(&Resend { frame, missing }).take(again as usize) {
                                self.sealer.seal(&mut buf, |o| o.extend_from_slice(p));
                                self.video.send(&buf);
                                (sent, again) = (sent + 1, again - 1);
                            }
                        }
                        Ok(ToWorker::Stats(c)) => {
                            #[cfg(feature = "trace")]
                            trace(&c, rate.target_bps(), rate.parity_percent());
                            pace.client(&c);
                            rtt = Duration::from_micros(c.rtt_us as u64);
                            again = (sent / 4).max(200);
                            let changed = rate.update(&c, std::mem::take(&mut sent));
                            let n = rate.slower(w * h, s.fps);
                            if n != slower {
                                slower = n;
                                pace.set_fps(s.fps / n);
                                enc.set_bitrate(bits(&rate, slower));
                            } else if changed {
                                enc.set_bitrate(bits(&rate, slower));
                            }
                        }
                        Ok(ToWorker::Change(n)) => {
                            self.settings = n;
                            rate.settings(&n);
                            // With the other codec as a stand-in, any change is a chance to get the wanted one back.
                            if codec != codecs[0] || (n.codec, n.max_width, n.max_height, n.fps, n.preset) != wanted {
                                (skip, processor, told) = (0, false, None);
                                continue 'open;
                            }
                            enc.set_bitrate(bits(&rate, slower));
                        }
                        Ok(ToWorker::Display(d)) => {
                            if d != self.display {
                                self.display = d;
                                continue 'open;
                            }
                        }
                        Ok(ToWorker::Gaming(w)) => self.game.set(w),
                        Ok(ToWorker::Decoders(d)) => {
                            self.decoders = d;
                            // Only another answer is worth a break in the picture.
                            if choose::everyday(s.codec, &self.decoders, self.found.on(&cap.device), (w, h), s.fps as u32) != codecs {
                                (skip, processor, told) = (0, false, None);
                                continue 'open;
                            }
                        }
                        Ok(ToWorker::Stop) => return (EndReason::ByHost, String::new()),
                        Ok(ToWorker::Close) | Err(TryRecvError::Disconnected) => return (EndReason::HostClosing, String::new()),
                        Err(TryRecvError::Empty) => break,
                    }
                }
                if self.game.now().is_some() { continue 'open }
                let is_silent = self.link.silent.load(Relaxed);
                if is_silent != silent {
                    silent = is_silent;
                    tell(&self.out, FromWorker::Silent(silent));
                    rate.silent(silent);
                    enc.set_bitrate(bits(&rate, slower));
                    force_key |= !silent;
                    refine = refine.max(2);
                }
                let now = clock_us();
                // Sharpening waits until the picture has really stopped. In motion it would only take the
                // place, and the bandwidth, of the next picture.
                let still = now.wrapping_sub(moved) >= 2 * pace.interval_us();
                let wants = have_picture && (pending.is_some() || force_key || refine > 0 && still) && !silent;
                // New content does not wait for the slot of a picture that only adds sharpness.
                let left = if pending.is_some() && refining { 0 } else { (due.wrapping_sub(now) as i32).max(0) as u32 };
                if wants && left < 1000 {
                    let t0 = clock_us();
                    let shown = pending.take();
                    refining = shown.is_none();
                    if refining { refine = refine.saturating_sub(1) } else { refine = REFINE; moved = t0 }
                    let captured = shown.map_or(0, |t| t.max(1));
                    let result = cap.picture().map_err(|e| e.message()).and_then(|p| enc.encode(p, force_key));
                    let (data, key) = match result {
                        Ok(x) => x,
                        Err(e) => {
                            tell(&self.out, FromWorker::Notice(format!("encoder restarted: {e}")));
                            if rate.encoder_failed() {
                                // This way does not work after all. The next one may.
                                if processor { return (EndReason::EncoderFailed, e) }
                                skip = way + 1;
                                processor = skip == ways.len() - 1;
                            }
                            continue 'open;
                        }
                    };
                    force_key = false;
                    if key {
                        let travel = Duration::from_secs_f64(data.len() as f64 * 8.0 / rate.target_bps() as f64);
                        coming = Some(Instant::now() + (rtt + travel + Duration::from_millis(20)).min(Duration::from_millis(600)));
                    }
                    let t1 = clock_us();
                    for p in packets.split(frame, captured, t1.wrapping_sub(captured), key, data, rate.parity_percent() * if key { 2 } else { 1 }) {
                        self.sealer.seal(&mut buf, |o| o.extend_from_slice(p));
                        self.video.send(&buf);
                        sent += 1;
                    }
                    pace.encoded(t1.wrapping_sub(t0));
                    meter.frame(shown.map(|c| t0.wrapping_sub(c)), t1.wrapping_sub(t0), data.len());
                    frame = frame.wrapping_add(1);
                    // After a pause, or when a new picture jumped the queue, the rhythm starts from here.
                    let on_time = (now.wrapping_sub(due) as i32 + 1000) as u32 <= pace.interval_us();
                    due = pace.after(if on_time { due } else { now });
                    if let Some(m) = meter.report(rate.target_bps()) {
                        tell(&self.out, FromWorker::Stats(m));
                    }
                    continue;
                }
                // Commands such as resends must not wait long, hence the short upper bound.
                let wait = if wants { (left / 1000).clamp(1, 8) } else { 8 };
                match cap.next(wait) {
                    Next::Nothing => {}
                    Next::Lost => continue 'open,
                    Next::Update(u) => {
                        if let Some(t) = u.presented {
                            pending = Some(qpc_us(t));
                            meter.offered += 1;
                            have_picture = true;
                        }
                        if let Some(s) = u.shape {
                            shape_id += 1;
                            tell(&self.out, FromWorker::Cursor { id: shape_id, width: s.width as u16, height: s.height as u16, hot_x: s.hot.0 as i16, hot_y: s.hot.1 as i16, rgba: s.rgba });
                            self.link.shape.store(shape_id, Relaxed);
                        }
                        if u.pointer_moved {
                            self.link.report(0);
                        }
                    }
                }
                if let Some(m) = meter.report(rate.target_bps()) {
                    tell(&self.out, FromWorker::Stats(m));
                }
            }
        }
    }

    /// While there is no desktop to capture, only a few commands matter.
    fn idle_commands(&mut self, rate: &mut Rate) -> Option<(EndReason, String)> {
        loop {
            match self.commands.try_recv() {
                Ok(ToWorker::Stop) => return Some((EndReason::ByHost, String::new())),
                Ok(ToWorker::Close) => return Some((EndReason::HostClosing, String::new())),
                Ok(ToWorker::Change(n)) => { self.settings = n; rate.settings(&n) }
                Ok(ToWorker::Display(d)) => self.display = d,
                Ok(ToWorker::Gaming(w)) => self.game.set(w),
                Ok(ToWorker::Decoders(d)) => self.decoders = d,
                Ok(_) => {}
                Err(TryRecvError::Disconnected) => return Some((EndReason::HostClosing, String::new())),
                Err(TryRecvError::Empty) => return None,
            }
        }
    }
}

#[cfg(feature = "trace")]
fn trace(c: &lanremote_proto::control::ClientStats, target: i64, parity: u32) {
    let Some(p) = std::env::var_os("LANREMOTE_TRACE") else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{},{},{},{},{},{},{},{},{},{},{},{target},{parity},{}", clock_us(), c.packets, c.repaired, c.resends, c.lost_frames, c.frames, c.network_us, c.decode_us, c.display_us, c.total_us, c.rtt_us, c.period_us);
    }
}

struct Meter {
    since: Instant,
    capture: u64,
    captured: u32,
    encode: u64,
    frames: u32,
    bytes: u64,
    /// New pictures Windows had for us.
    offered: u32,
}
impl Meter {
    fn new() -> Self {
        Self { since: Instant::now(), capture: 0, captured: 0, encode: 0, frames: 0, bytes: 0, offered: 0 }
    }
    fn frame(&mut self, capture_us: Option<u32>, encode_us: u32, bytes: usize) {
        if let Some(c) = capture_us {
            self.capture += c as u64;
            self.captured += 1;
        }
        self.encode += encode_us as u64;
        self.frames += 1;
        self.bytes += bytes as u64;
    }
    fn report(&mut self, target: i64) -> Option<HostStats> {
        let t = self.since.elapsed();
        if t < Duration::from_millis(500) {
            return None;
        }
        let s = HostStats {
            fps: self.frames as f32 / t.as_secs_f32(),
            capture_us: (self.capture / self.captured.max(1) as u64) as u32,
            encode_us: (self.encode / self.frames.max(1) as u64) as u32,
            bitrate_kbps: (self.bytes as f64 * 8.0 / t.as_secs_f64() / 1000.0) as u32,
            target_kbps: (target / 1000) as u32,
        };
        #[cfg(feature = "trace")]
        if let Some(mut f) = std::env::var_os("LANREMOTE_TRACE").and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(std::path::Path::new(&p).with_extension("host")).ok()) {
            let _ = writeln!(f, "{:.0} fps, {:.0} offered, capture {} encode {} us, {} kbps", s.fps, self.offered as f32 / t.as_secs_f32(), s.capture_us, s.encode_us, s.bitrate_kbps);
        }
        *self = Self::new();
        Some(s)
    }
}
