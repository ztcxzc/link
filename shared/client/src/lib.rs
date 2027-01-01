// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Client side of a session: connection, pairing, video reception, input, measurements.
//!
//! No platform code. The Android app supplies a [`Sink`] that decodes and draws.

use lanremote_proto::control::*;
use lanremote_proto::datagram::{Opener, Sealer};
use lanremote_proto::input::{Event as Input, HostState, Sender};
use lanremote_proto::secure::{handshake, Identity, Pairing, PublicKey, Rx, Tx};
use lanremote_proto::fast::{is_fast, Feedback};
use lanremote_proto::video::{Assembler, Frame, Request};
use lanremote_proto::PROTOCOL_VERSION;
use std::io;
use std::net::{Shutdown, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

mod game;
pub use game::Usual;
mod nettest;
pub mod usb;

type R = Rx<TcpStream>;
type W = Tx<TcpStream>;

#[derive(Debug)]
pub enum Error {
    /// Nothing answered at this address.
    Unreachable(io::Error),
    /// The PC at this address has a different key than the one that was paired.
    KeyChanged,
    Refused(Refusal),
    Broken(io::Error),
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Broken(e)
    }
}

/// Microseconds since the first call. All client timestamps use this clock.
pub fn clock_us() -> u32 {
    clock_at(Instant::now())
}
pub fn clock_at(t: Instant) -> u32 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    // One second of margin, so that an Instant taken just before the first call is still positive.
    let s = *START.get_or_init(|| Instant::now().checked_sub(Duration::from_secs(1)).unwrap_or_else(Instant::now));
    t.saturating_duration_since(s).as_micros() as u32
}

pub struct Connection {
    pub host_key: PublicKey,
    pub host: Hello,
    pub paired: bool,
    pub info: HostInfo,
    me: PublicKey,
    binding: [u8; 32],
    rx: R,
    tx: W,
    stream: TcpStream,
}

fn say(tx: &mut W, m: &ToHost) -> io::Result<()> {
    tx.send(&encode(m))
}
fn hear(rx: &mut R) -> io::Result<ToClient> {
    decode(&rx.recv(MAX_MESSAGE)?).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "unknown message"))
}

/// Connects and identifies both sides. With `known`, any other key at that address is refused. Without
/// it, the connection always has to be paired first, whatever the host says.
/// `asking` is called when the PC's owner has to accept first.
pub fn connect(addr: SocketAddr, me: &Identity, hello: &Hello, known: Option<&PublicKey>, purpose: Purpose, asking: impl FnOnce()) -> Result<Connection, Error> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(Error::Unreachable)?;
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(8)))?;
    s.set_write_timeout(Some(Duration::from_secs(8)))?;
    let sec = handshake(&mut s, me, true)?;
    let (host_key, binding) = (sec.peer, sec.binding);
    if known.is_some_and(|k| *k != host_key) {
        return Err(Error::KeyChanged);
    }
    let (mut rx, mut tx) = sec.split(s.try_clone()?, s.try_clone()?);
    tx.send(&encode(hello))?;
    let host: Hello = decode(&rx.recv(4096)?).ok_or(Error::Refused(Refusal::Version))?;
    if host.version != PROTOCOL_VERSION {
        return Err(Error::Refused(Refusal::Version));
    }
    say(&mut tx, &if known.is_some() { ToHost::Open(purpose) } else { ToHost::Introduce(purpose) })?;
    let mut first = hear(&mut rx)?;
    if first == ToClient::Asking {
        asking();
        rx.get_ref().set_read_timeout(Some(Duration::from_secs(70)))?;
        first = hear(&mut rx)?;
        rx.get_ref().set_read_timeout(Some(Duration::from_secs(8)))?;
    }
    let (paired, info) = match first {
        ToClient::Welcome(i) if known.is_some() => (true, i),
        ToClient::Refused(Refusal::NotPaired) => (false, HostInfo::default()),
        ToClient::Refused(r) => return Err(Error::Refused(r)),
        _ => return Err(Error::Refused(Refusal::Failed)),
    };
    Ok(Connection { host_key, host, paired, info, me: me.public, binding, rx, tx, stream: s })
}

impl Connection {
    /// Tries one code. A wrong code keeps the connection usable for another try.
    pub fn pair(&mut self, code: &str) -> Result<(), Error> {
        let (p, m) = Pairing::new(code, true, &self.me, &self.host_key, &self.binding);
        say(&mut self.tx, &ToHost::PairStart { spake: m })?;
        let spake = match hear(&mut self.rx)? {
            ToClient::PairReply { spake } => spake,
            ToClient::Refused(r) => return Err(Error::Refused(r)),
            _ => return Err(Error::Refused(Refusal::Failed)),
        };
        let proof = p.finish(&spake).ok_or(Error::Refused(Refusal::Failed))?;
        say(&mut self.tx, &ToHost::PairConfirm { mac: proof.mac(true) })?;
        match hear(&mut self.rx)? {
            // The host proves that it knew the code too; otherwise it is not the PC on the desk.
            ToClient::Paired { mac } if proof.check(false, &mac) => {
                self.paired = true;
                Ok(())
            }
            ToClient::Refused(r) => Err(Error::Refused(r)),
            _ => Err(Error::Refused(Refusal::Failed)),
        }
    }
    /// The raw encrypted channel, for file transfers.
    pub fn into_channel(self) -> (R, W, TcpStream) {
        (self.rx, self.tx, self.stream)
    }
    /// `decoders` may be empty if they are not known; the PC then assumes HEVC and H.264.
    pub fn start(mut self, settings: StreamSettings, screen: Screen, decoders: Vec<Decoder>, sink: Arc<dyn Sink>) -> Result<(Arc<Session>, Stream), Error> {
        let bind = |_| -> io::Result<UdpSocket> {
            let mut a = self.stream.local_addr()?;
            a.set_port(0);
            UdpSocket::bind(a)
        };
        let (video, input) = (bind(())?, bind(())?);
        roomy(&video);
        say(&mut self.tx, &ToHost::Start { settings, screen, video_port: video.local_addr()?.port(), input_port: input.local_addr()?.port(), decoders })?;
        self.rx.get_ref().set_read_timeout(Some(Duration::from_secs(15)))?;
        let (keys, stream) = loop {
            match hear(&mut self.rx)? {
                ToClient::Started { keys, stream } => break (keys, stream),
                ToClient::Refused(r) => return Err(Error::Refused(r)),
                ToClient::Ended(_) => return Err(Error::Refused(Refusal::Failed)),
                _ => {}
            }
        };
        self.rx.get_ref().set_read_timeout(Some(Duration::from_secs(6)))?;
        let host = self.stream.peer_addr()?.ip();
        let s = Arc::new(Session {
            tx: Mutex::new(self.tx),
            stream: self.stream,
            input,
            input_to: Mutex::new(None),
            out: Mutex::new(Outgoing { sealer: Sealer::new(&keys.input_up), queue: Sender::default(), buf: Vec::with_capacity(1200), sent: Instant::now() }),
            asm: Mutex::new(Assembler::default()),
            game: Mutex::default(),
            playing: AtomicBool::new(false),
            most_late: AtomicU32::new(16_000),
            timing: Mutex::default(),
            clock: Mutex::new(Clock::default()),
            tally: Mutex::new(Tally::default()),
            stop: AtomicBool::new(false),
            thermal: AtomicU32::new(0),
            last: Mutex::default(),
        });
        let run = |name: &str, f: Box<dyn FnOnce() + Send>| thread::Builder::new().name(name.into()).spawn(f);
        let (a, b, c, d) = (s.clone(), s.clone(), s.clone(), s.clone());
        let (sa, sb, sc) = (sink.clone(), sink.clone(), sink);
        let mut rx = self.rx;
        let (vk, ik) = (keys.video, keys.input_down);
        run("lr-video", Box::new(move || a.video_loop(video, host, Opener::new(&vk), &*sa)))?;
        run("lr-state", Box::new(move || b.state_loop(host, Opener::new(&ik), &*sb)))?;
        run("lr-timer", Box::new(move || c.timer_loop()))?;
        run("lr-control", Box::new(move || d.control_loop(&mut rx, &*sc)))?;
        Ok((s, stream))
    }
}

/// Callbacks. Each comes from its own thread, so a slow decoder never delays the pointer.
pub trait Sink: Send + Sync {
    fn frame(&self, f: Frame);
    fn pointer(&self, s: &HostState);
    fn message(&self, m: ToClient);
    /// The connection is gone. `None` means it broke rather than being ended on purpose.
    fn closed(&self, reason: Option<EndReason>);
    fn thread_started(&self, _video: bool) {}
    /// How much longer than usual the oldest unfinished picture has been in the decoder, in microseconds.
    fn late(&self) -> u32 { 0 }
}

/// Room for some tens of milliseconds of video. One picture of a game can be larger than what systems give by default
/// (64 KB on Windows), and whatever does not fit while this thread is busy is lost. The system may grant less.
fn roomy(s: &UdpSocket) {
    let size = 4i32 << 20;
    #[cfg(windows)]
    unsafe {
        use std::os::windows::io::AsRawSocket;
        extern "system" { fn setsockopt(s: usize, level: i32, name: i32, value: *const i32, len: i32) -> i32; }
        setsockopt(s.as_raw_socket() as usize, 0xffff, 0x1002, &size, 4); // SOL_SOCKET, SO_RCVBUF
    }
    #[cfg(any(target_os = "android", target_os = "linux"))]
    unsafe {
        use std::os::fd::AsRawFd;
        extern "C" { fn setsockopt(s: i32, level: i32, name: i32, value: *const i32, len: u32) -> i32; }
        setsockopt(s.as_raw_fd(), 1, 8, &size, 4); // the same two on Linux
    }
}

/// Between waiting as in everyday use and as `soon` does.
fn hurry(s: &UdpSocket, on: bool) -> io::Result<()> {
    #[cfg(unix)]
    return s.set_nonblocking(on);
    #[cfg(not(unix))]
    s.set_read_timeout(Some(Duration::from_millis(if on { 1 } else { 4 })))
}
/// The next datagram, or an error after one millisecond without any. Linux rounds the time limit of a socket up to its
/// clock ticks, usually 4 to 8 ms, which would be a whole picture; `poll` keeps to it.
fn soon(s: &UdpSocket, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
    let got = s.recv_from(buf);
    #[cfg(unix)]
    if got.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock) {
        use std::os::fd::AsRawFd;
        #[repr(C)]
        struct Poll { fd: i32, events: i16, revents: i16 }
        #[cfg(target_os = "android")]
        type Count = std::ffi::c_uint;
        #[cfg(not(target_os = "android"))]
        type Count = std::ffi::c_ulong;
        extern "C" { fn poll(fds: *mut Poll, n: Count, ms: i32) -> i32; }
        let mut p = Poll { fd: s.as_raw_fd(), events: 1, revents: 0 }; // POLLIN
        if unsafe { poll(&mut p, 1, 1) } > 0 { return s.recv_from(buf) }
    }
    got
}

struct Outgoing {
    sealer: Sealer,
    queue: Sender,
    buf: Vec<u8>,
    sent: Instant,
}

/// Difference between the two devices' clocks, from the fastest recent round trip.
#[derive(Default)]
struct Clock {
    samples: std::collections::VecDeque<(Instant, u32, i32)>,
    last_rtt: u32,
    rtt_sum: u64,
    jitter_sum: u64,
    count: u32,
}
impl Clock {
    fn add(&mut self, now: Instant, sent: u32, got: u32, host: u32) {
        let rtt = got.wrapping_sub(sent);
        if rtt > 5_000_000 {
            return;
        }
        // host clock minus client clock, assuming both directions take equally long
        let offset = host.wrapping_sub(sent.wrapping_add(rtt / 2)) as i32;
        self.samples.retain(|s| now.duration_since(s.0) < Duration::from_secs(20));
        if self.samples.len() >= 256 {
            self.samples.pop_front();
        }
        self.samples.push_back((now, rtt, offset));
        self.rtt_sum += rtt as u64;
        if self.count > 0 {
            self.jitter_sum += rtt.abs_diff(self.last_rtt) as u64;
        }
        self.last_rtt = rtt;
        self.count += 1;
    }
    fn offset(&self) -> Option<i32> {
        self.samples.iter().min_by_key(|s| s.1).map(|s| s.2)
    }
}

#[derive(Default)]
struct Tally {
    frames: u32,
    network: u64,
    decoded: u32,
    decode: u64,
    shown: u32,
    display: u64,
    total: u64,
    /// From the end of encoding to the end of decoding, per picture.
    leads: Vec<u32>,
    /// What nearly all pictures of the second before took at most.
    lead: u32,
    /// A deadline of the display on `clock_us`, and the time between two.
    refresh: (u32, u32),
}

pub struct Session {
    tx: Mutex<W>,
    stream: TcpStream,
    input: UdpSocket,
    input_to: Mutex<Option<SocketAddr>>,
    out: Mutex<Outgoing>,
    asm: Mutex<Assembler>,
    game: Mutex<game::Game>,
    /// A game is being streamed.
    playing: AtomicBool,
    /// During a game, a picture is thrown away when the decoder is this many microseconds behind.
    most_late: AtomicU32,
    timing: Mutex<ClientTiming>,
    clock: Mutex<Clock>,
    tally: Mutex<Tally>,
    stop: AtomicBool,
    thermal: AtomicU32,
    last: Mutex<ClientStats>,
}

impl Session {
    pub fn send(&self, m: &ToHost) -> bool {
        say(&mut self.tx.lock().unwrap(), m).is_ok()
    }
    /// Sends input right away, on the calling thread.
    pub fn input(&self, events: &[Input]) {
        let mut o = self.out.lock().unwrap();
        events.iter().for_each(|e| o.queue.push(*e));
        let last = o.queue.last();
        self.flush(&mut o, None);
        drop(o);
        if self.playing.load(Relaxed) { self.game.lock().unwrap().sent_input(last, clock_us()) }
    }
    /// Games are about to be shown, or are over. The PC says so before the first picture.
    fn play(&self, on: bool) {
        if self.playing.swap(on, Relaxed) != on { self.game.lock().unwrap().switch() }
    }
    /// How much longer than usual a picture may wait in the decoder before newer ones are dropped.
    pub fn set_most_late(&self, us: u32) { self.most_late.store(us.clamp(2000, 200_000), Relaxed) }
    /// Percentiles of the last second of a game.
    pub fn timing(&self) -> ClientTiming { *self.timing.lock().unwrap() }
    pub fn is_playing(&self) -> bool { self.playing.load(Relaxed) }
    fn flush(&self, o: &mut Outgoing, f: Option<&Feedback>) {
        let Some(to) = *self.input_to.lock().unwrap() else { return };
        let Outgoing { sealer, queue, buf, sent } = o;
        sealer.seal(buf, |b| {
            queue.write(clock_us().max(1), b);
            if let Some(f) = f { f.write(b) }
        });
        let _ = self.input.send_to(buf, to);
        *sent = Instant::now();
    }
    /// The decoder lost its state and needs a keyframe.
    pub fn decoder_restarted(&self) {
        self.asm.lock().unwrap().restart();
        if self.playing.load(Relaxed) { self.game.lock().unwrap().collector.restart() }
    }
    pub fn set_thermal(&self, status: u8) {
        self.thermal.store(status as u32, Relaxed);
    }
    /// Reports when a frame left the decoder and when it reached the display, on `clock_us`.
    /// `sent_us` is the end of encoding on the host's clock, `refresh` a deadline of the display and its period.
    pub fn frame_done(&self, captured_us: u32, sent_us: u32, handed_over: u32, decoded: u32, shown: Option<u32>, refresh: (u32, u32)) {
        let offset = self.clock.lock().unwrap().offset();
        if self.playing.load(Relaxed) { self.game.lock().unwrap().done(captured_us, handed_over, decoded, shown, offset) }
        let mut t = self.tally.lock().unwrap();
        t.decoded += 1;
        t.decode += decoded.wrapping_sub(handed_over) as u64;
        t.refresh = refresh;
        if let Some(o) = offset {
            let lead = decoded.wrapping_add(o as u32).wrapping_sub(sent_us);
            if lead < 1_000_000 {
                t.leads.push(lead);
            }
        }
        if let (Some(s), Some(o), true) = (shown, offset, captured_us != 0) {
            let total = s.wrapping_add(o as u32).wrapping_sub(captured_us);
            if total < 5_000_000 {
                t.shown += 1;
                t.display += s.wrapping_sub(decoded) as u64;
                t.total += total as u64;
            }
        }
    }
    pub fn close(&self) {
        if !self.stop.swap(true, Relaxed) {
            let _ = self.send(&ToHost::Stop);
            let _ = self.stream.shutdown(Shutdown::Both);
        }
    }

    fn video_loop(&self, socket: UdpSocket, host: std::net::IpAddr, mut opener: Opener, sink: &dyn Sink) {
        sink.thread_started(true);
        let mut buf = [0u8; 2048];
        let _ = socket.set_read_timeout(Some(Duration::from_millis(4)));
        let mut fine = false;
        while !self.stop.load(Relaxed) {
            let got = if fine { soon(&socket, &mut buf) } else { socket.recv_from(&mut buf) };
            let now = Instant::now();
            let plain = match got {
                Ok((n, from)) if from.ip() == host => opener.open(&mut buf[..n]).map(|p| &*p),
                _ => None,
            };
            if self.playing.load(Relaxed) {
                // Looking for gaps takes finer steps than everyday repair.
                if !fine { fine = hurry(&socket, true).is_ok() }
                self.game_step(plain.filter(|p| is_fast(p).is_some()), now, sink);
                continue;
            }
            if fine { fine = hurry(&socket, false).is_err() }
            let mut asm = self.asm.lock().unwrap();
            if let Some(p) = plain {
                asm.push(p, now);
            }
            while let Some(f) = asm.pop() {
                drop(asm);
                self.count_frame(&f);
                sink.frame(f);
                asm = self.asm.lock().unwrap();
            }
            let requests = asm.poll(now);
            drop(asm);
            for r in requests {
                let ok = match r {
                    Request::Keyframe => self.send(&ToHost::Keyframe),
                    Request::Resend(r) => self.send(&ToHost::Resend { frame: r.frame, missing: r.missing }),
                };
                if !ok {
                    break;
                }
            }
        }
    }
    fn game_step(&self, plain: Option<&[u8]>, now: Instant, sink: &dyn Sink) {
        let offset = self.clock.lock().unwrap().offset();
        // The decoder is asked before `game` is locked: one that restarts holds itself and wants `game`.
        let mut late = sink.late();
        let mut g = self.game.lock().unwrap();
        if let Some(p) = plain { g.collector.push(p, now) }
        loop {
            let Some((_, f)) = g.pop(late, self.most_late.load(Relaxed), offset, clock_at) else { break };
            drop(g);
            self.count_frame(&f);
            sink.frame(f);
            late = sink.late();
            g = self.game.lock().unwrap();
        }
        let display = {
            let t = self.tally.lock().unwrap();
            offset.filter(|_| t.refresh.1 > 0).map_or((0, 0, 0), |o| (t.refresh.0.wrapping_add(o as u32), t.refresh.1, t.lead))
        };
        let f = g.speak(now, display);
        drop(g);
        if let Some(f) = f { self.flush(&mut self.out.lock().unwrap(), Some(&f)) }
    }
    fn count_frame(&self, f: &Frame) {
        if let Some(o) = self.clock.lock().unwrap().offset() {
            let sent = f.header.captured_us.wrapping_add(f.header.encoded_after_us);
            let net = clock_at(f.complete).wrapping_add(o as u32).wrapping_sub(sent) as i32;
            let mut t = self.tally.lock().unwrap();
            t.frames += 1;
            // Clock estimates can be off by a fraction of a millisecond.
            t.network += net.clamp(0, 5_000_000) as u64;
        }
    }
    fn state_loop(&self, host: std::net::IpAddr, mut opener: Opener, sink: &dyn Sink) {
        sink.thread_started(false);
        let mut buf = [0u8; 256];
        let _ = self.input.set_read_timeout(Some(Duration::from_millis(200)));
        while !self.stop.load(Relaxed) {
            let Ok((n, from)) = self.input.recv_from(&mut buf) else { continue };
            let (got, now) = (clock_us(), Instant::now());
            if from.ip() != host {
                continue;
            }
            let Some(s) = opener.open(&mut buf[..n]).and_then(|p| HostState::read(p)) else { continue };
            // Only an authentic datagram may choose where our input goes.
            let first = self.input_to.lock().unwrap().replace(from).is_none();
            if s.echo_us != 0 {
                self.clock.lock().unwrap().add(now, s.echo_us, got, s.host_clock_us);
                if self.playing.load(Relaxed) {
                    let (us, usual) = (got.wrapping_sub(s.echo_us), self.stats().rtt_us);
                    self.game.lock().unwrap().round_trip(us, if usual == 0 { us } else { usual });
                }
            }
            {
                let mut o = self.out.lock().unwrap();
                o.queue.acked(s.next_input);
                if first {
                    self.flush(&mut o, None);
                }
            }
            sink.pointer(&s);
        }
    }
    /// Repeats unconfirmed input, keeps the round trip measured, and reports once per second.
    fn timer_loop(&self) {
        let (mut report, mut ping) = (Instant::now(), Instant::now());
        while !self.stop.load(Relaxed) {
            let pending = {
                let mut o = self.out.lock().unwrap();
                let pending = o.queue.pending() > 0;
                if o.sent.elapsed() > Duration::from_millis(if pending { 12 } else { 100 }) {
                    self.flush(&mut o, None);
                }
                pending
            };
            if report.elapsed() >= Duration::from_secs(1) {
                report = Instant::now();
                let s = self.take_stats();
                self.send(&ToHost::Stats(s));
                if self.playing.load(Relaxed) {
                    let t = self.game.lock().unwrap().timing();
                    *self.timing.lock().unwrap() = t;
                    self.send(&ToHost::Played(t));
                }
            } else if ping.elapsed() >= Duration::from_secs(2) {
                ping = Instant::now();
                self.send(&ToHost::Ping);
            }
            thread::sleep(Duration::from_millis(if pending { 4 } else { 10 }));
        }
    }
    fn take_stats(&self) -> ClientStats {
        let v = self.asm.lock().unwrap().take_stats();
        let t = {
            let mut g = self.tally.lock().unwrap();
            let mut t = std::mem::take(&mut *g);
            t.leads.sort_unstable();
            let lead = if t.leads.len() >= 10 { t.leads[t.leads.len() * 19 / 20] } else { t.lead };
            (g.lead, g.refresh) = (lead, t.refresh);
            t
        };
        let mut c = self.clock.lock().unwrap();
        let avg = |sum: u64, n: u32| (sum / n.max(1) as u64) as u32;
        // A few pictures say too little about how long most of them take.
        let known = c.offset().filter(|_| t.refresh.1 > 0 && t.leads.len() >= 10);
        let s = ClientStats {
            rtt_us: avg(c.rtt_sum, c.count),
            jitter_us: avg(c.jitter_sum, c.count.saturating_sub(1)),
            packets: v.received,
            repaired: v.repaired,
            resends: v.resends,
            lost_frames: v.lost_frames,
            frames: t.frames,
            network_us: avg(t.network, t.frames),
            decode_us: avg(t.decode, t.decoded),
            display_us: avg(t.display, t.shown),
            total_us: avg(t.total, t.shown),
            thermal: self.thermal.load(Relaxed) as u8,
            refresh_us: known.map_or(0, |o| t.refresh.0.wrapping_add(o as u32)),
            period_us: known.map_or(0, |_| t.refresh.1),
            lead_us: known.map_or(0, |_| t.leads[t.leads.len() * 19 / 20]),
        };
        (c.rtt_sum, c.jitter_sum, c.count) = (0, 0, 0);
        *self.last.lock().unwrap() = s;
        s
    }
    /// The most recent report, renewed once per second.
    pub fn stats(&self) -> ClientStats {
        *self.last.lock().unwrap()
    }
    fn control_loop(&self, rx: &mut R, sink: &dyn Sink) {
        let reason = loop {
            match hear(rx) {
                Ok(ToClient::Pong) => {}
                Ok(ToClient::Ended(r)) => break Some(r),
                Ok(m) => {
                    let gaming = match &m { ToClient::Changed(s) => Some(s.gaming), _ => None };
                    // The decoder first, so that nobody asks for pictures it cannot take yet.
                    sink.message(m);
                    if let Some(g) = gaming { self.play(g) }
                }
                Err(_) => break None,
            }
        };
        let ours = self.stop.swap(true, Relaxed);
        let _ = self.stream.shutdown(Shutdown::Both);
        if !ours {
            sink.closed(reason);
        }
    }
}
