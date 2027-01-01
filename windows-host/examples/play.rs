// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Both streaming profiles on the same moving picture, one after the other, through a real host and a real client on
//! this PC: play [seconds] [WORDS...]
//!
//!     codec=hevc,av1,h264   formats for the gaming profile       mbps=100   size=2560x1600   fps=120
//!     road=NAME,...         only these ways, see ROADS           out=DIR    keeps the pictures and has ffmpeg check them
//!     stall=MS              a pretended decoder that takes 3 ms per picture and stands still for so long once per second
//!     late=8,16,33          how late it may be before pictures are skipped, one run each (formats and everyday use are left out)
//!
//!     screen=1              captures the real screen, where something has to move
//!
//! Needs a trace build (cargo build --release --features lan-remote/trace -p lan-remote --example play --target-dir target/trace).
//! Colours, encoder, encryption and repair are the real ones. The picture is drawn in graphics memory instead of being
//! captured from the screen, the network is this PC's own, made worse on purpose, nobody decodes, and the display is an imaginary one with 120 Hz on which a picture appears at the next
//! refresh after it arrived: nothing here says how a tablet performs.

use lan_remote::agent::host::{locked, Host};
use lan_remote::agent::store::{Settings, Store};
use lanremote_client::{clock_us, connect, Session, Sink};
use lanremote_proto::control::*;
use lanremote_proto::input::{Event, HostState};
use lanremote_proto::secure::Identity;
use lanremote_proto::video::Frame;
use lanremote_proto::PROTOCOL_VERSION;
use std::io::Write;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const ROADS: [(&str, &str); 8] = [
    ("good", ""), ("loss1", "loss=1 burst=1 delay=1"), ("rows8", "loss=1 burst=8 delay=1"), ("rows40", "loss=1 burst=40 delay=1"), ("jitter", "delay=1 jitter=6"), ("narrow", "mbps=60 queue=100 delay=1"), ("wild", "loss=12 burst=60 delay=1 jitter=3"), ("radio", "loss=5 lasts=8 delay=1 jitter=3"),
];

/// The last refresh of an imaginary display with 120 Hz, and its period: pictures are timed to arrive just before one.
fn refreshed(now: u32) -> (u32, u32) {
    static BEGAN: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    (now.wrapping_sub(now.wrapping_sub(*BEGAN.get_or_init(|| now)) % 8333), 8333)
}

#[derive(Default)]
struct Eye {
    session: Mutex<Weak<Session>>,
    /// When each picture came and how long it had been under way since it was encoded, if it was a new one.
    seen: Mutex<Vec<(Instant, u32, bool)>>,
    file: Mutex<Option<std::fs::File>>,
    host: Mutex<Vec<HostTiming>>,
    every: Mutex<Vec<HostStats>>,
    gaming: AtomicBool,
    /// What the host said it sends, after the last change.
    stream: Mutex<Option<Stream>>,
    log: Mutex<Vec<String>>,
    pretend: Option<Arc<Pretend>>,
}
/// A decoder that only takes time.
#[derive(Default)]
struct Pretend {
    /// Captured, encoded, arrived (on our clock).
    inside: Mutex<std::collections::VecDeque<(u32, u32, u32)>>,
    /// From arrival to decoded, and when that was.
    took: Mutex<Vec<(u32, Instant)>>,
}
impl Pretend {
    const USUAL: u32 = 3000;
    fn run(self: Arc<Self>, eye: Weak<Eye>, stall: u64) {
        let mut next = Instant::now() + Duration::from_secs(1);
        while let Some(eye) = eye.upgrade() {
            if Instant::now() > next { std::thread::sleep(Duration::from_millis(stall)); next += Duration::from_secs(1); }
            let Some((captured, encoded, came)) = self.inside.lock().unwrap().front().copied() else { std::thread::sleep(Duration::from_micros(500)); continue };
            let t = Instant::now();
            while t.elapsed() < Duration::from_micros(Self::USUAL as u64) { std::thread::yield_now() }
            self.inside.lock().unwrap().pop_front();
            let now = clock_us();
            self.took.lock().unwrap().push((now.wrapping_sub(came), Instant::now()));
            if let Some(s) = eye.session.lock().unwrap().upgrade() { s.frame_done(captured, encoded, came, now, Some(refreshed(now).0.wrapping_add(8333)), refreshed(now)) }
        }
    }
}
impl Sink for Eye {
    fn late(&self) -> u32 {
        self.pretend.as_ref().and_then(|p| p.inside.lock().unwrap().front().map(|f| clock_us().wrapping_sub(f.2).saturating_sub(Pretend::USUAL))).unwrap_or(0)
    }
    fn frame(&self, f: Frame) {
        // Both ends run on this PC but have clocks of their own; `frame_done` works that out, this keeps the order.
        self.seen.lock().unwrap().push((Instant::now(), f.data.len() as u32, f.header.keyframe));
        if let Some(o) = &mut *self.file.lock().unwrap() { let _ = o.write_all(&f.data); }
        let now = clock_us();
        if let Some(p) = &self.pretend { return p.inside.lock().unwrap().push_back((f.header.captured_us, f.header.captured_us.wrapping_add(f.header.encoded_after_us), now)) }
        if let Some(s) = self.session.lock().unwrap().upgrade() { s.frame_done(f.header.captured_us, f.header.captured_us.wrapping_add(f.header.encoded_after_us), now, now, Some(refreshed(now).0.wrapping_add(8333)), refreshed(now)) }
    }
    fn pointer(&self, _: &HostState) {}
    fn message(&self, m: ToClient) {
        match m {
            ToClient::Timing(t) => self.host.lock().unwrap().push(t),
            ToClient::Stats(s) => self.every.lock().unwrap().push(s),
            ToClient::Changed(s) => { self.gaming.store(s.gaming, Relaxed); *self.stream.lock().unwrap() = Some(s.clone()); self.log.lock().unwrap().push(format!("{:?} {}x{} gaming={}", s.codec, s.width, s.height, s.gaming)) }
            ToClient::Playing(p) => self.log.lock().unwrap().push(format!("playing {p:?}")),
            _ => {}
        }
    }
    fn closed(&self, r: Option<EndReason>) { self.log.lock().unwrap().push(format!("closed {r:?}")) }
}

fn main() {
    // The client looks for gaps every millisecond; without this Windows would make that sixteen.
    unsafe { windows::Win32::Media::timeBeginPeriod(1) };
    let a: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str, d: &str| a.iter().find_map(|x| x.strip_prefix(k)?.strip_prefix('=').map(str::to_string)).unwrap_or(d.into());
    let seconds: f32 = a.first().and_then(|s| s.parse().ok()).unwrap_or(4.0);
    let (w, h) = { let s = get("size", "2560x1600"); let (w, h) = s.split_once('x').unwrap(); (w.parse::<u16>().unwrap(), h.parse::<u16>().unwrap()) };
    let (fps, mbps): (u8, u16) = (get("fps", "120").parse().unwrap(), get("mbps", "100").parse().unwrap());
    let (out, roads) = (get("out", ""), get("road", "good,loss1,rows8,rows40,jitter,narrow"));
    let stall: u64 = get("stall", "0").parse().unwrap();
    let lates: Vec<u32> = get("late", "8,16,33").split(',').map(|l| l.parse().unwrap()).collect();
    let codecs: Vec<Codec> = get("codec", "hevc").split(',').map(|c| match c { "av1" => Codec::Av1, "h264" => Codec::H264, _ => Codec::Hevc }).collect();

    let dir = std::env::temp_dir().join(format!("lr-play-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let net = dir.join("net.txt");
    std::env::set_var("LANREMOTE_NET", &net);
    if get("screen", "").is_empty() { std::env::set_var("LANREMOTE_PATTERN", "8") }
    let (mut store, _) = Store::open(&dir.join("host.dat")).unwrap();
    store.set_settings(Settings { fit_display: false, show_window: false, receive_dir: dir.join("in"), awake: 2, ..Settings::default() }).unwrap();
    let host = Arc::new(Host::new(store, std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("lan-remote.exe")));
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], l.local_addr().unwrap().port()));
    let listener = host.clone();
    std::thread::spawn(move || listener.listen(l));
    let me = Identity::generate();
    let hello = Hello { version: PROTOCOL_VERSION, name: "Play".into(), model: "test".into() };
    let mut c = connect(addr, &me, &hello, None, Purpose::Session, || {}).unwrap();
    c.pair(&host.new_code()).unwrap();
    let key = c.host_key;
    drop(c);
    // It may watch, nothing more.
    locked(&host.store).update(&me.public, |d| d.permissions.control = false).unwrap();

    let decoders = [Codec::Hevc, Codec::Av1, Codec::H264].map(|codec| Decoder { codec, name: "test".into(), max_width: 4096, max_height: 2304, max_fps: 240, low_latency: true, decode_us: 0 }).to_vec();
    for (road, words) in ROADS.iter().filter(|r| roads.split(',').any(|x| x == r.0)) {
        let ways: Vec<(Option<Codec>, u32)> = if stall > 0 { lates.iter().map(|l| (Some(codecs[0]), *l)).collect() } else { std::iter::once(None).chain(codecs.iter().copied().map(Some)).map(|w| (w, 16)).collect() };
        for (way, late) in ways {
            std::fs::write(&net, "").unwrap();
            let eye = Arc::new(Eye { pretend: (stall > 0).then(Arc::default), ..Default::default() });
            if let Some(p) = eye.pretend.clone() { let e = Arc::downgrade(&eye); std::thread::spawn(move || p.run(e, stall)); }
            let c = connect(addr, &me, &hello, Some(&key), Purpose::Session, || {}).unwrap();
            assert!(c.info.gaming);
            let s = StreamSettings { codec: Codec::Hevc, max_width: w, max_height: h, fps, max_bitrate_mbps: mbps, adaptive: true, preset: 1 };
            let (session, first) = c.start(s, Screen { width: w, height: h, hz: fps }, vec![], eye.clone()).unwrap();
            *eye.session.lock().unwrap() = Arc::downgrade(&session);
            session.set_most_late(late * 1000);
            std::thread::sleep(Duration::from_millis(500));
            if let Some(codec) = way {
                session.send(&ToHost::Gaming(GamingWishes { when: When::Always, codec: Some(codec), max_width: w, max_height: h, fps, max_bitrate_mbps: mbps, adaptive: true, preset: 1, decoders: decoders.clone() }));
                let t = Instant::now();
                while !eye.gaming.load(Relaxed) && t.elapsed() < Duration::from_secs(4) { std::thread::sleep(Duration::from_millis(5)) }
            }
            std::thread::sleep(Duration::from_millis(1000));
            std::fs::write(&net, words).unwrap();
            std::thread::sleep(Duration::from_millis(400));
            let name = way.map_or("everyday".into(), |c| format!("gaming-{c:?}").to_lowercase());
            let file = (!out.is_empty()).then(|| std::path::Path::new(&out).join(format!("{name}-{road}.{}", match way { Some(Codec::H264) => "h264", Some(Codec::Av1) => "obu", _ => "hevc" })));
            if let (Some(f), Some(_)) = (&file, way) {
                // From a new start on, so that a player can read it.
                *eye.file.lock().unwrap() = Some(std::fs::File::create(f).unwrap());
                session.decoder_restarted();
                std::thread::sleep(Duration::from_millis(200));
            }
            eye.seen.lock().unwrap().clear();
            (eye.host.lock().unwrap().clear(), eye.every.lock().unwrap().clear());
            if let Some(p) = &eye.pretend { p.took.lock().unwrap().clear() }
            let _ = session.stats();
            let (began, mut total, mut net_us) = (Instant::now(), Vec::new(), Vec::new());
            while began.elapsed().as_secs_f32() < seconds {
                session.input(&[Event::MoveBy { dx: 1, dy: 0 }]);
                std::thread::sleep(Duration::from_millis(20));
                if began.elapsed().as_millis() % 1000 < 20 { let t = session.timing(); total.push(t.total); net_us.push(t.network) }
            }
            let (seen, host_side, every, stats, t) = (std::mem::take(&mut *eye.seen.lock().unwrap()), eye.host.lock().unwrap().clone(), eye.every.lock().unwrap().clone(), session.stats(), session.timing());
            *eye.file.lock().unwrap() = None;
            if let Some(p) = &eye.pretend {
                let took = std::mem::take(&mut *p.took.lock().unwrap());
                let mut gaps: Vec<u32> = took.windows(2).map(|w| (w[1].1 - w[0].1).as_micros() as u32).collect();
                println!("{{\"pretended_decoder\":true,\"road\":\"{road}\",\"stall_ms\":{stall},\"late_ms\":{late},\"fps\":{:.1},\"arrived_to_decoded_us\":{:?},\"gap_us\":{:?},\"pictures\":{},\"late_pictures\":{}}}",
                    took.len() as f32 / seconds, spread(&mut took.iter().map(|t| t.0).collect::<Vec<_>>()), spread(&mut gaps), took.len(), took.iter().filter(|t| t.0 > 20_000).count());
                session.close();
                std::thread::sleep(Duration::from_millis(400));
                continue;
            }
            let gaps: Vec<u32> = seen.windows(2).map(|w| (w[1].0 - w[0].0).as_micros() as u32).collect();
            let frozen = gaps.iter().filter(|g| **g > 2_500_000 / fps as u32).map(|g| *g as f32 / 1000.0).sum::<f32>();
            let g = spread(&mut gaps.clone());
            let now = eye.stream.lock().unwrap().clone().unwrap_or_else(|| first.clone());
            println!("{{\"loopback\":true,\"road\":\"{road}\",\"way\":\"{name}\",\"codec\":\"{:?}\",\"size\":\"{}x{}\",\"fps\":{:.1},\"gap_us\":{g:?},\"frozen_ms\":{frozen:.0},\"starts\":{},\"everyday_fps\":{:.1},\"client\":{},\"host\":{},\"mbps\":{:.1}}}",
                now.codec, now.width, now.height, seen.len() as f32 / began.elapsed().as_secs_f32().min(seconds + 0.05), seen.iter().filter(|s| s.2).count(),
                every.last().map_or(0.0, |s| s.fps),
                if way.is_some() { format!("{{\"total\":{:?},\"network\":{:?},\"round_trip\":{:?},\"breaks\":{},\"dropped\":{},\"lost\":{},\"packets\":{}}}", t.total, t.network, t.round_trip, t.breaks, t.dropped, t.lost, t.packets) } else { format!("{{\"total_average\":{},\"network_average\":{},\"lost_frames\":{}}}", stats.total_us, stats.network_us, stats.lost_frames) },
                host_side.last().map_or("null".into(), |h| format!("{{\"capture\":{:?},\"colour\":{:?},\"encode\":{:?},\"send\":{:?},\"interval\":{:?},\"bridges\":{},\"starts\":{},\"repeated\":{},\"repair_percent\":{},\"target_kbps\":{}}}", h.capture, h.colour, h.encode, h.send, h.interval,
                    host_side.iter().map(|h| h.bridges as u32).sum::<u32>(), host_side.iter().map(|h| h.starts as u32).sum::<u32>(), host_side.iter().map(|h| h.repeated as u32).sum::<u32>(), h.repair_percent,
                    host_side.iter().map(|h| h.target_kbps as u64).sum::<u64>() / host_side.len() as u64)),
                seen.iter().map(|s| s.1 as u64).sum::<u64>() as f32 * 8.0 / 1e6 / seconds);
            // Going back must bring the everyday stream back as it was.
            if way.is_some() {
                session.send(&ToHost::Gaming(GamingWishes { when: When::Never, decoders: decoders.clone(), ..Default::default() }));
                std::thread::sleep(Duration::from_millis(900));
                let n = eye.seen.lock().unwrap().len();
                std::thread::sleep(Duration::from_millis(500));
                let after = (eye.seen.lock().unwrap().len() - n) * 2;
                eprintln!("{road} {name}: {} pictures per second afterwards; {}", after, eye.log.lock().unwrap().join(" | "));
            }
            session.close();
            std::thread::sleep(Duration::from_millis(400));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
