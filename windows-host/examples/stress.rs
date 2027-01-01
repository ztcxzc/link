// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Loads host and stream far beyond everyday use and reports what happened: stress network|abuse|sessions|watch|all [small] [FILE.hevc]
//! With `small` the picture is small and slow, which hardly loads the PC.
//!
//! Needs a trace build. The picture is a moving pattern in graphics memory, so the desktop, its pointer and other
//! sessions are left alone, and the host listens on this PC only.

use lan_remote::agent::host::{locked, Host};
use lan_remote::agent::store::{Settings, Store};
use lanremote_client::{connect, Session, Sink};
use lanremote_proto::control::*;
use lanremote_proto::files::{State, Transfers};
use lanremote_proto::input::{Event, HostState};
use lanremote_proto::secure::{Identity, PublicKey};
use lanremote_proto::video::Frame;
use lanremote_proto::PROTOCOL_VERSION;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Eye {
    times: Mutex<Vec<Instant>>,
    bytes: AtomicU32,
    keyframes: AtomicU32,
    confirmed: AtomicU32,
    closed: AtomicBool,
    host: Mutex<HostStats>,
    file: Mutex<Option<std::fs::File>>,
}
impl Sink for Eye {
    fn frame(&self, f: Frame) {
        self.times.lock().unwrap().push(Instant::now());
        self.bytes.fetch_add(f.data.len() as u32, Relaxed);
        self.keyframes.fetch_add(f.header.keyframe as u32, Relaxed);
        if let Some(o) = &mut *self.file.lock().unwrap() { let _ = o.write_all(&f.data); }
    }
    fn pointer(&self, s: &HostState) { self.confirmed.fetch_max(s.next_input, Relaxed); }
    fn message(&self, m: ToClient) { if let ToClient::Stats(s) = m { *self.host.lock().unwrap() = s } }
    fn closed(&self, _: Option<EndReason>) { self.closed.store(true, Relaxed) }
}

struct Rig { host: Arc<Host>, addr: SocketAddr, dir: PathBuf, me: Identity, key: PublicKey, net: PathBuf, files: Arc<Transfers> }

fn hello(n: &str) -> Hello { Hello { version: PROTOCOL_VERSION, name: n.into(), model: "test".into() } }
const SMALL: StreamSettings = StreamSettings { max_width: 1280, max_height: 800, fps: 60, ..LARGE };
const LARGE: StreamSettings = StreamSettings { codec: Codec::Hevc, max_width: 2560, max_height: 1600, fps: 120, max_bitrate_mbps: 60, adaptive: true, preset: 1 };
const SCREEN: Screen = Screen { width: 2560, height: 1600, hz: 120 };

impl Rig {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("lr-stress-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let net = dir.join("net.txt");
        std::env::set_var("LANREMOTE_NET", &net);
        std::env::set_var("LANREMOTE_PATTERN", "8");
        let (mut store, _) = Store::open(&dir.join("host.dat")).unwrap();
        store.set_settings(Settings { fit_display: false, show_window: false, receive_dir: dir.join("in"), awake: 2, ..Settings::default() }).unwrap();
        let exe = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("lan-remote.exe");
        let mut host = Host::new(store, exe);
        let files = Arc::new(Transfers::new(dir.join("in"), Box::new(|| {})));
        let f = files.clone();
        host.files_in = Box::new(move |l| { let s = l.socket; let _ = f.run(l.rx, l.tx, || { let _ = s.shutdown(Shutdown::Both); }); });
        let host = Arc::new(host);
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = SocketAddr::from(([127, 0, 0, 1], l.local_addr().unwrap().port()));
        let h = host.clone();
        std::thread::spawn(move || h.listen(l));
        let me = Identity::generate();
        let mut c = connect(addr, &me, &hello("Stress"), None, Purpose::Session, || {}).unwrap();
        c.pair(&host.new_code()).unwrap();
        let key = c.host_key;
        drop(c);
        // It may watch, nothing more.
        locked(&host.store).update(&me.public, |d| d.permissions.control = false).unwrap();
        Self { host, addr, dir, me, key, net, files }
    }
    fn road(&self, words: &str) { std::fs::write(&self.net, words).unwrap() }
    fn open(&self, s: StreamSettings) -> Result<(Arc<Session>, Stream, Arc<Eye>), String> {
        let eye = Arc::new(Eye::default());
        let c = connect(self.addr, &self.me, &hello("Stress"), Some(&self.key), Purpose::Session, || {}).map_err(|e| format!("{e:?}"))?;
        let (s, stream) = c.start(s, SCREEN, vec![], eye.clone()).map_err(|e| format!("{e:?}"))?;
        Ok((s, stream, eye))
    }
    fn idle(&self) -> Duration {
        let t = Instant::now();
        while locked(&self.host.live).is_some() && t.elapsed() < Duration::from_secs(10) { std::thread::sleep(Duration::from_millis(5)) }
        t.elapsed()
    }
}
impl Drop for Rig { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

/// Watches a running session for a while, pressing nothing but moving a pointer that the host ignores.
fn watch(name: &str, s: &Session, eye: &Eye, seconds: f32) -> (f32, f32) {
    let begin = Instant::now();
    eye.bytes.store(0, Relaxed); eye.keyframes.store(0, Relaxed);
    let (mut sent, mut waits, mut last) = (eye.confirmed.load(Relaxed), Vec::new(), begin);
    let mut seen = Vec::new();
    let mut lost = 0;
    let mut stat = Instant::now();
    while begin.elapsed().as_secs_f32() < seconds {
        if last.elapsed() > Duration::from_millis(50) {
            last = Instant::now();
            sent = sent.max(eye.confirmed.load(Relaxed)) + 1;
            s.input(&[Event::Move { x: (sent * 77) as u16, y: 9 }]);
            while eye.confirmed.load(Relaxed) < sent && last.elapsed() < Duration::from_secs(3) { std::thread::sleep(Duration::from_micros(500)) }
            waits.push(last.elapsed().as_secs_f32() * 1000.0);
        }
        if stat.elapsed() > Duration::from_secs(1) { stat = Instant::now(); let v = s.stats(); lost += v.lost_frames; seen.push(v); }
        std::thread::sleep(Duration::from_millis(2));
    }
    let times: Vec<_> = eye.times.lock().unwrap().drain(..).filter(|t| *t >= begin).collect();
    let mut gap = 0f32;
    let mut from = begin;
    for t in times.iter().chain([&Instant::now()]) { gap = gap.max((*t - from).as_secs_f32() * 1000.0); from = *t; }
    waits.sort_by(f32::total_cmp);
    let (fps, n) = (times.len() as f32 / seconds, seen.len().max(1) as u32);
    let at = |p: usize| waits.get((waits.len() * p / 100).min(waits.len().saturating_sub(1))).copied().unwrap_or(0.0);
    let v = seen.last().copied().unwrap_or_default();
    println!("{name:<34} {fps:>4.0} fps  longest gap {gap:>5.0} ms  lost {lost:>3}  new starts {:>2}  way {:>5.1} ms  {:>3.0} of {:>3} Mbps  touch {:>4.0}/{:>4.0} ms  sent again {:>4}",
        eye.keyframes.load(Relaxed), seen.iter().map(|v| v.network_us).sum::<u32>() as f32 / n as f32 / 1000.0,
        eye.bytes.load(Relaxed) as f32 * 8e-6 / seconds, eye.host.lock().unwrap().target_kbps / 1000, at(50), at(99), v.resends);
    (fps, gap)
}

fn network(rig: &Rig, full: StreamSettings, out: Option<&str>) {
    rig.road("");
    let (s, stream, eye) = rig.open(full).unwrap();
    println!("{stream:?}");
    *eye.file.lock().unwrap() = out.map(|p| std::fs::File::create(p).unwrap());
    std::thread::sleep(Duration::from_millis(700));
    for (name, road) in [
        ("perfect cable", ""),
        ("usual home Wi-Fi", "loss=0.3 burst=3 delay=2 jitter=3"),
        ("busy Wi-Fi", "loss=2 burst=5 delay=3 jitter=15"),
        ("two rooms away", "loss=5 burst=8 delay=4 jitter=25 mbps=40"),
        ("five percent single losses", "loss=5 burst=1"),
        ("fifteen percent lost", "loss=15 burst=4 delay=3 jitter=10"),
        ("every packet twice, all mixed up", "dup=100 jitter=12"),
        ("20 Mbps", "mbps=20 queue=150"),
        ("8 Mbps, slow hotel Wi-Fi", "mbps=8 delay=10 jitter=20 queue=300"),
        ("recovered", ""),
    ] {
        rig.road(road);
        std::thread::sleep(Duration::from_millis(if name == "recovered" { 200 } else { 1500 }));
        watch(name, &s, &eye, 5.0);
    }
    for ms in [200u64, 1000, 4000] {
        rig.road("cut=1");
        std::thread::sleep(Duration::from_millis(ms));
        rig.road("");
        let t = Instant::now();
        eye.times.lock().unwrap().clear();
        while eye.times.lock().unwrap().is_empty() && t.elapsed() < Duration::from_secs(8) { std::thread::sleep(Duration::from_millis(1)) }
        println!("nothing at all for {ms:>4} ms: picture back {:.0} ms later (up to 100 of them the test's own), still open: {}", t.elapsed().as_secs_f32() * 1000.0, !eye.closed.load(Relaxed));
        std::thread::sleep(Duration::from_millis(800));
    }
    s.close();
    println!("session over after {:?}", rig.idle());
}

fn memory(pid: u32) -> (f32, u32) {
    use windows::Win32::System::{ProcessStatus::*, Threading::*};
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, false, pid) else { return (0.0, 0) };
        let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
        let _ = GetProcessMemoryInfo(p, (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32);
        let mut h = 0;
        let _ = GetProcessHandleCount(p, &mut h);
        let _ = windows::Win32::Foundation::CloseHandle(p);
        (m.PrivateUsage as f32 / 1048576.0, h)
    }
}
fn workers() -> Vec<u32> {
    let me = std::process::id();
    let o = std::process::Command::new("wmic").args(["process", "where", &format!("ParentProcessId={me} and Name='lan-remote.exe'"), "get", "ProcessId"]).output();
    let text = match o { Ok(o) if o.status.success() => o.stdout, _ => std::process::Command::new("powershell").args(["-NoProfile", "-c", &format!("(Get-CimInstance Win32_Process -Filter \"ParentProcessId={me} and Name='lan-remote.exe'\").ProcessId")]).output().unwrap().stdout };
    String::from_utf8_lossy(&text).split_whitespace().filter_map(|w| w.parse().ok()).collect()
}

fn abuse(rig: &Rig, full: StreamSettings, only: &str) {
    rig.road("");
    let me = std::process::id();
    let before = memory(me);
    println!("host {:.1} MB, {} handles before", before.0, before.1);

    // Coming and going.
    for round in 1..=3 {
    let (t, mut slow, mut failed) = (Instant::now(), Duration::ZERO, 0);
    for _ in 0..15 {
        let t = Instant::now();
        match rig.open(full) { Ok((s, _, eye)) => { while eye.times.lock().unwrap().is_empty() && t.elapsed() < Duration::from_secs(5) { std::thread::sleep(Duration::from_millis(1)) } s.close(); } Err(_) => failed += 1 }
        slow = slow.max(t.elapsed());
    }
    println!("round {round}, 15 sessions, each up to the first picture: {:?} in all, slowest {slow:?}, {failed} failed, over after {:?}", t.elapsed(), rig.idle());
    std::thread::sleep(Duration::from_millis(400));
    let m = memory(me);
    println!("  host {:.1} MB, {} handles", m.0, m.1);
    }
    if only == "sessions" { return }

    let (s, _, eye) = rig.open(full).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let worker = workers();
    println!("workers alive: {} (one expected)", worker.len());
    let w0 = memory(worker[0]);
    watch("nothing special", &s, &eye, 4.0);

    // Strangers.
    let (stop, addr) = (Arc::new(AtomicBool::new(false)), rig.addr);
    let made = Arc::new(AtomicU32::new(0));
    let crowd: Vec<_> = (0..8u32).map(|n| { let (stop, made) = (stop.clone(), made.clone()); std::thread::spawn(move || {
        let mut seed = n * 7919 + 1;
        while !stop.load(Relaxed) {
            if let Ok(mut c) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
                let junk: Vec<u8> = (0..1500).map(|_| { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (seed >> 24) as u8 }).collect();
                let _ = c.write_all(&junk[..(seed as usize % 1500)]);
                if seed % 3 == 0 { let _ = c.set_read_timeout(Some(Duration::from_millis(50))); let _ = c.read(&mut [0; 64]); }
                made.fetch_add(1, Relaxed);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }) }).collect();
    watch("strangers sending garbage", &s, &eye, 6.0);
    let known = rig.open(full).map(|(s, ..)| s.close()).err();
    stop.store(true, Relaxed);
    for c in crowd { let _ = c.join(); }
    println!("  {} connections; a known device meanwhile: {}", made.load(Relaxed), known.unwrap_or("got in and took over".into()));
    s.close(); rig.idle();

    let (s, _, eye) = rig.open(full).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    // Garbage at the video and input ports.
    let stop = Arc::new(AtomicBool::new(false));
    let ports: Vec<u16> = { let o = std::process::Command::new("netstat").args(["-ano", "-p", "UDP"]).output().unwrap(); let w = workers(); String::from_utf8_lossy(&o.stdout).lines().filter(|l| w.iter().any(|p| l.trim_end().ends_with(&format!(" {p}")))).filter_map(|l| l.split_whitespace().nth(1)?.rsplit(':').next()?.parse().ok()).collect() };
    let flood: Vec<_> = ports.iter().map(|&p| { let stop = stop.clone(); std::thread::spawn(move || {
        let u = UdpSocket::bind("127.0.0.1:0").unwrap();
        let (mut n, junk) = (0u32, [0xA5u8; 1400]);
        while !stop.load(Relaxed) { let _ = u.send_to(&junk[..(n % 1400) as usize], ("127.0.0.1", p)); n += 1; if n % 64 == 0 { std::thread::sleep(Duration::from_millis(1)) } }
        n
    }) }).collect();
    watch(&format!("garbage at {} media ports", ports.len()), &s, &eye, 5.0);
    stop.store(true, Relaxed);
    println!("  {} datagrams", flood.into_iter().map(|f| f.join().unwrap()).sum::<u32>());

    // Settings that never rest.
    let t = Instant::now();
    for i in 0..30 {
        let n = [full, StreamSettings { max_width: 1280, max_height: 800, ..full }, StreamSettings { codec: Codec::H264, ..full }, StreamSettings { fps: 60, preset: 2, ..full }, StreamSettings { fps: 30, max_width: 1920, max_height: 1200, max_bitrate_mbps: 10, ..full }][i % 5];
        s.send(&ToHost::Change(n));
        std::thread::sleep(Duration::from_millis(120));
    }
    s.send(&ToHost::Change(full));
    println!("30 changes of size, codec and speed in {:?}, still open: {}", t.elapsed(), !eye.closed.load(Relaxed));
    std::thread::sleep(Duration::from_secs(1));
    watch("after the changes", &s, &eye, 3.0);

    // Files at the same time.
    let big = rig.dir.join("big.bin");
    { let mut f = std::fs::File::create(&big).unwrap(); let block: Vec<u8> = (0..1u32 << 20).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect(); for _ in 0..if full.fps > 60 { 1500 } else { 500 } { f.write_all(&block).unwrap() } }
    let c = connect(rig.addr, &rig.me, &hello("Stress"), Some(&rig.key), Purpose::Files, || {}).unwrap();
    let mine = Arc::new(Transfers::new(rig.dir.join("mine"), Box::new(|| {})));
    let (rx, tx, sock) = c.into_channel();
    let m = mine.clone();
    std::thread::spawn(move || { let _ = m.run(rx, tx, || { let _ = sock.shutdown(Shutdown::Both); }); });
    mine.send_path(&big).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    watch("big file at the same time", &s, &eye, 5.0);
    let t = Instant::now();
    while !mine.items().iter().all(|i| i.state.over()) && t.elapsed() < Duration::from_secs(40) { std::thread::sleep(Duration::from_millis(50)) }
    println!("  file: {:?}, {} received", mine.items().iter().map(|i| i.state.clone()).collect::<Vec<State>>(), rig.files.items().len());

    // The worker dies.
    let w = workers();
    let w1 = memory(w[0]);
    println!("worker {:.1} MB, {} handles at first, {:.1} MB, {} handles after all this", w0.0, w0.1, w1.0, w1.1);
    let t = Instant::now();
    unsafe { use windows::Win32::System::Threading::*; let p = OpenProcess(PROCESS_TERMINATE, false, w[0]).unwrap(); TerminateProcess(p, 1).unwrap(); }
    while !eye.closed.load(Relaxed) && t.elapsed() < Duration::from_secs(10) { std::thread::sleep(Duration::from_millis(1)) }
    let gone = t.elapsed();
    let again = loop { match rig.open(full) { Ok(x) => break Some(x), Err(_) if t.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(100)), Err(_) => break None } };
    if let Some((s, _, eye)) = again {
        while eye.times.lock().unwrap().is_empty() && t.elapsed() < Duration::from_secs(10) { std::thread::sleep(Duration::from_millis(1)) }
        println!("streaming process killed: noticed after {gone:?}, picture back after {:?}", t.elapsed());
        s.close();
    } else { println!("streaming process killed: NOT recovered") }
    rig.idle();
    std::thread::sleep(Duration::from_millis(1500));
    let after = memory(me);
    println!("host {:.1} MB, {} handles after; {} workers left", after.0, after.1, workers().len());
}

/// A client that comes back at the very moment the picture restarts, as when the app returns to the front.
fn back(rig: &Rig, full: StreamSettings) {
    rig.road("");
    let (s, _, eye) = rig.open(full).unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let mut stuck = 0;
    for i in 0..8u64 {
        rig.road("cut=1");
        std::thread::sleep(Duration::from_millis(1900));
        let away = locked(&rig.host.live).as_ref().is_some_and(|l| l.silent_since.is_some());
        rig.road("");
        std::thread::sleep(Duration::from_millis(i * 12));
        s.send(&ToHost::Change(StreamSettings { fps: if i % 2 == 0 { 30 } else { full.fps }, ..full }));
        std::thread::sleep(Duration::from_millis(1200));
        let still = locked(&rig.host.live).as_ref().is_none_or(|l| l.silent_since.is_some());
        stuck += still as u32;
        println!("noticed that it was away: {away}, still said to be away: {still}, {} Mbps", eye.host.lock().unwrap().target_kbps / 1000);
    }
    println!("stuck {stuck} of 8 times");
    s.close();
    rig.idle();
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let what = a.get(1).map_or("all", |s| s.as_str());
    let rig = Rig::new();
    let full = if a.iter().any(|s| s == "small") { SMALL } else { LARGE };
    if what == "network" || what == "all" { network(&rig, full, a.iter().find(|s| s.ends_with(".hevc")).map(|s| s.as_str())) }
    if what == "watch" {
        rig.road("");
        let (s, stream, eye) = rig.open(full).unwrap();
        println!("{stream:?}");
        *eye.file.lock().unwrap() = a.iter().find(|s| s.ends_with(".hevc")).map(|p| std::fs::File::create(p).unwrap());
        s.send(&ToHost::Keyframe);
        std::thread::sleep(Duration::from_millis(500));
        watch("", &s, &eye, 4.0);
        s.close();
        rig.idle();
    } else if what == "back" { back(&rig, full) } else if what != "network" { abuse(&rig, full, what) }
}
