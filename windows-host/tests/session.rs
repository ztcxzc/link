// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Host and client together, over real sockets on this PC.

use lan_remote::agent::host::Host;
use lan_remote::agent::store::Store;
use lanremote_client::{connect, Error, Sink};
use lanremote_proto::control::*;
use lanremote_proto::input::{Event, HostState};
use lanremote_proto::secure::Identity;
use lanremote_proto::video::Frame;
use lanremote_proto::PROTOCOL_VERSION;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Rig {
    host: Arc<Host>,
    addr: SocketAddr,
    dir: std::path::PathBuf,
}
impl Rig {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("lr-{name}-{}", std::process::id()));
        let (store, _) = Store::open(&dir.join("host.dat")).unwrap();
        let host = Arc::new(Host::new(store, env!("CARGO_BIN_EXE_lan-remote").into()));
        // Loopback only, so that Windows Firewall does not ask about each test program.
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = SocketAddr::from(([127, 0, 0, 1], l.local_addr().unwrap().port()));
        let h = host.clone();
        std::thread::spawn(move || h.listen(l));
        Self { host, addr, dir }
    }
}
impl Rig {
    /// The code that an unknown device makes appear.
    fn appeared(&self) -> String {
        for _ in 0..200 {
            if let Some((c, _)) = self.host.code() { return c }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no code appeared")
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn hello() -> Hello {
    Hello { version: PROTOCOL_VERSION, name: "Test tablet".into(), model: "test".into() }
}

#[test]
fn pairing_rules() {
    let rig = Rig::new("pair");
    let me = Identity::generate();
    let open = |known| connect(rig.addr, &me, &hello(), known, Purpose::Session, || {});
    let refused = |r: Result<(), Error>, want: Refusal| assert!(matches!(&r, Err(Error::Refused(x)) if *x == want), "{r:?}, wanted {want:?}");

    let mut c = open(None).unwrap();
    assert!(!c.paired);
    let code = rig.appeared();
    let wrong = if code == "000000" { "000001" } else { "000000" };
    refused(c.pair(wrong), Refusal::WrongCode { attempts_left: 2 });
    refused(c.pair(wrong), Refusal::WrongCode { attempts_left: 1 });
    refused(c.pair(wrong), Refusal::WrongCode { attempts_left: 0 });
    refused(c.pair(&code), Refusal::PairingOff); // the right code is dead after three wrong ones
    // From here on only the owner can open the door again.
    assert_eq!((rig.host.renew_code(), rig.host.invited()), (None, (Some("Test tablet".into()), true)));
    let mut c = open(None).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(rig.host.code().is_none(), "strangers get no further codes");
    refused(c.pair("123456"), Refusal::PairingOff);
    let code = rig.host.new_code();
    c.pair(&code).unwrap();
    assert!(rig.host.code().is_none(), "a code works once");
    let key = c.host_key;
    drop(c);

    assert!(open(Some(&key)).unwrap().paired);
    assert!(matches!(open(Some(&[9; 32])), Err(Error::KeyChanged)));
    // A tablet that no longer knows this PC cannot take its word for being the right one.
    let mut c = open(None).unwrap();
    assert!(!c.paired);
    c.pair(&rig.appeared()).unwrap();
    assert_eq!(rig.host.fresh.lock().unwrap().as_deref(), Some("Test tablet"));
    drop(c);
    rig.host.forget(&me.public);
    assert!(!open(Some(&key)).unwrap().paired);
}

/// Guessing spread over many connections and codes gets no more tries than guessing at one.
#[test]
fn guessing_has_an_end() {
    let rig = Rig::new("guess");
    let (mut tries, mut seen) = (0, std::collections::HashSet::new());
    for _ in 0..8 {
        let mut c = connect(rig.addr, &Identity::generate(), &hello(), None, Purpose::Session, || {}).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        if let Some((code, _)) = rig.host.code() {
            seen.insert(code.clone());
            let wrong = if code == "000000" { "000001" } else { "000000" };
            assert!(matches!(c.pair(wrong), Err(Error::Refused(Refusal::WrongCode { .. }))));
            tries += 1;
            // The page on the PC asks for the next code when one runs out.
            rig.host.cancel_code();
            rig.host.renew_code();
        }
    }
    assert_eq!(tries, 3, "{} codes", seen.len());
}

/// Someone who opens connections and says nothing must not keep the paired tablet out.
#[test]
fn silent_strangers_cannot_lock_the_tablet_out() {
    let rig = Rig::new("crowd");
    let me = Identity::generate();
    let mut c = connect(rig.addr, &me, &hello(), None, Purpose::Session, || {}).unwrap();
    c.pair(&rig.host.new_code()).unwrap();
    let _crowd: Vec<_> = (0..40).map(|_| {
        std::thread::sleep(Duration::from_millis(5));
        std::net::TcpStream::connect(rig.addr).unwrap()
    }).collect();
    for _ in 0..3 {
        assert!(connect(rig.addr, &me, &hello(), Some(&c.host_key), Purpose::Session, || {}).unwrap().paired);
    }
}

/// Reading the code off the PC and typing it takes longer than the usual timeouts.
#[test]
fn slow_typing_is_fine() {
    let rig = Rig::new("slow");
    let mut c = connect(rig.addr, &Identity::generate(), &hello(), None, Purpose::Session, || {}).unwrap();
    std::thread::sleep(Duration::from_secs(10));
    c.pair(&rig.host.new_code()).unwrap();
}

#[test]
fn owner_can_be_asked_every_time() {
    use lan_remote::agent::host::{locked, Answer};
    let rig = Rig::new("ask");
    let me = Identity::generate();
    let mut c = connect(rig.addr, &me, &hello(), None, Purpose::Session, || {}).unwrap();
    c.pair(&rig.host.new_code()).unwrap();
    let key = c.host_key;
    drop(c);
    {
        let mut s = locked(&rig.host.store);
        let n = lan_remote::agent::store::Settings { ask_always: true, ..s.settings().clone() };
        s.set_settings(n).unwrap();
    }
    for (a, ok) in [(Answer::Reject, false), (Answer::Once, true)] {
        let h = rig.host.clone();
        let t = std::thread::spawn(move || {
            while locked(&h.approval).is_none() { std::thread::sleep(Duration::from_millis(5)); }
            h.answer(a);
        });
        let mut asked = false;
        let r = connect(rig.addr, &me, &hello(), Some(&key), Purpose::Session, || asked = true);
        assert!(asked && r.is_ok() == ok, "{:?}", r.err());
        t.join().unwrap();
    }
}

#[derive(Default)]
struct Got {
    frames: Mutex<Vec<(Instant, Frame)>>,
    pointer: Mutex<Option<HostState>>,
    messages: Mutex<Vec<ToClient>>,
    closed: Mutex<Option<Option<EndReason>>>,
}
impl Sink for Got {
    fn frame(&self, f: Frame) { self.frames.lock().unwrap().push((Instant::now(), f)) }
    fn pointer(&self, s: &HostState) { *self.pointer.lock().unwrap() = Some(*s) }
    fn message(&self, m: ToClient) { self.messages.lock().unwrap().push(m) }
    fn closed(&self, r: Option<EndReason>) { *self.closed.lock().unwrap() = Some(r) }
}

/// Captures this PC's real screen and moves its real pointer for a few seconds.
/// Set LR_STREAM_OUT to a file name to keep the video.
#[test]
#[ignore = "needs a desktop and an AMD encoder"]
fn real_stream_and_control() {
    use windows::Win32::{Foundation::POINT, UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos}};
    use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }; // real pixels, not scaled ones
    let rig = Rig::new("stream");
    let me = Identity::generate();
    let mut c = connect(rig.addr, &me, &hello(), None, Purpose::Session, || {}).unwrap();
    c.pair(&rig.host.new_code()).unwrap();
    let key = c.host_key;
    let got = Arc::new(Got::default());
    let t = Instant::now();
    let (s, stream) = c.start(StreamSettings::default(), Screen { width: 2560, height: 1600, hz: 60 }, got.clone()).unwrap();
    println!("{stream:?} after {:?}", t.elapsed());
    let mut before = POINT::default();
    unsafe { GetCursorPos(&mut before).unwrap() };
    let end = Instant::now() + Duration::from_secs(4);
    let mut i = 0u32;
    while Instant::now() < end {
        i += 1;
        let v = 20_000 + (i * 97 % 20_000) as u16;
        s.input(&[Event::Move { x: v, y: v }]);
        std::thread::sleep(Duration::from_millis(8));
    }
    s.input(&[Event::Move { x: 32768, y: 32768 }]);
    std::thread::sleep(Duration::from_millis(150));
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p).unwrap(); SetCursorPos(before.x, before.y).unwrap() };
    let stats = s.stats();
    println!("client {stats:?}\npointer {:?}", got.pointer.lock().unwrap());
    let frames = got.frames.lock().unwrap();
    println!("{} frames, first keyframe {}, {} bytes", frames.len(), frames[0].1.header.keyframe, frames.iter().map(|f| f.1.data.len()).sum::<usize>());
    if let Some(m) = got.messages.lock().unwrap().iter().rev().find(|m| matches!(m, ToClient::Stats(_))) {
        println!("host {m:?}");
    }
    if let Ok(f) = std::env::var("LR_STREAM_OUT") {
        std::fs::write(f, frames.iter().flat_map(|f| f.1.data.clone()).collect::<Vec<_>>()).unwrap();
    }
    assert!((p.x - stream.screen_width as i32 / 2).abs() <= 1 && (p.y - stream.screen_height as i32 / 2).abs() <= 1, "pointer at {p:?}");
    assert!(frames[0].1.header.keyframe);
    drop(frames);
    let over = || {
        let t = Instant::now();
        while lan_remote::agent::host::locked(&rig.host.live).is_some() {
            assert!(t.elapsed() < Duration::from_secs(3), "session must end");
            std::thread::sleep(Duration::from_millis(10));
        }
        rig.host.missing().is_some()
    };
    s.close();
    assert!(!over(), "a tablet that said goodbye is not missed");

    // Ended from the PC: nobody waits for the tablet to come back.
    let c = connect(rig.addr, &me, &hello(), Some(&key), Purpose::Session, || {}).unwrap();
    let _s = c.start(StreamSettings::default(), Screen { width: 2560, height: 1600, hz: 60 }, got).unwrap();
    rig.host.end_session();
    assert!(!over(), "the owner ended it");
}

#[test]
fn network_test_measures_the_real_path() {
    use lan_remote::agent::host::locked;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let rig = Rig::new("net");
    let me = Identity::generate();
    let mut c = connect(rig.addr, &me, &hello(), None, Purpose::Test, || {}).unwrap();
    c.pair(&rig.host.new_code()).unwrap();
    let key = c.host_key;
    let mut n = 0;
    let r = c.test(Duration::from_secs(1), Duration::from_millis(20), &AtomicBool::new(false), |_, _| n += 1).unwrap();
    assert!((45..=51).contains(&r.sent) && r.lost == 0 && n == r.sent, "{r:?}");
    assert!(r.mbps > 100 && r.average_us < 20_000 && r.min_us <= r.average_us, "{r:?}");
    let t = Instant::now();
    while locked(&rig.host.tested).is_none() && t.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(locked(&rig.host.tested).as_ref().unwrap().result, r, "the PC sees the same result");

    // Stopping early still gives a result, and tells about the receive folder first.
    let c = connect(rig.addr, &me, &hello(), Some(&key), Purpose::Test, || {}).unwrap();
    assert!(c.info.folder.ends_with("LAN Remote"));
    let stop = AtomicBool::new(false);
    let r = c.test(Duration::from_secs(30), Duration::from_millis(20), &stop, |n, _| if n == 5 { stop.store(true, Relaxed) }).unwrap();
    assert!(r.sent < 12 && r.mbps == 0, "{r:?}");
}
