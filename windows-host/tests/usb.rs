// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The whole way of a USB device from the tablet's engine to the USB/IP client of this PC, over real sockets and the real
//! encryption. The device is SIMULATED and so is the driver: this tests the protocol, not hardware.

use lan_remote::agent::host::{Answer, Host};
use lan_remote::agent::store::Store;
use lan_remote::agent::usb::{Driver, DriverState, Stage};
use lanremote_client::connect;
use lanremote_client::usb::{lend, Device, Meter, News};
use lanremote_proto::control::*;
use lanremote_proto::secure::{Identity, PublicKey};
use lanremote_proto::usb::*;
use lanremote_proto::PROTOCOL_VERSION;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

// ------------------------------------------------------------------ a simulated device

/// Endpoint 0x81 returns what was written to 0x02; 0x83 only ever answers when told to; 0x84 and 0x05 are isochronous in setting 1.
#[derive(Default)]
struct Fake { state: Mutex<FakeState>, wake: Condvar, released: AtomicBool, gone: AtomicBool, room: usize }
#[derive(Default)]
struct FakeState { done: Vec<Done>, held: HashMap<u32, Submit>, echo: Vec<u8>, configured: Vec<u8>, settings: Vec<(u8, u8)>, cleared: Vec<u8>, resets: u32, halted: bool, order: Vec<u32> }
impl Fake {
    fn with_room(room: usize) -> Arc<Self> { Arc::new(Self { room, ..Default::default() }) }
    fn key(&self, seq: u32, data: &[u8]) { let mut s = self.state.lock().unwrap(); if s.held.remove(&seq).is_some() { s.done.push(Done { seq, actual: data.len() as u32, data: data.into(), ..Default::default() }); } self.wake.notify_all(); }
    /// Finishes what waits for room.
    fn flush(&self) { let mut s = self.state.lock().unwrap(); let v: Vec<u32> = s.held.keys().copied().collect(); for k in v { let u = s.held.remove(&k).unwrap(); s.done.push(Done { seq: k, actual: u.length, ..Default::default() }); } self.wake.notify_all(); }
}
impl Device for Fake {
    fn submit(&self, u: &Submit, kind: Kind) -> Result<(), i32> {
        let mut s = self.state.lock().unwrap();
        if self.room > 0 && s.held.len() >= self.room { return Err(errno::NOMEM) }
        s.order.push(u.seq);
        let mut d = Done { seq: u.seq, actual: u.length, ..Default::default() };
        match (u.address(), kind) {
            (0x80, Kind::Control) if u.setup[1] == 6 => { d.data = stick()[..(u.length as usize).min(18)].into(); d.actual = d.data.len() as u32 }
            (0x80 | 0, Kind::Control) => { d.status = errno::PIPE; d.actual = 0 }
            (2, Kind::Bulk) if self.room > 0 => { s.held.insert(u.seq, u.clone()); return Ok(()) }
            (2, Kind::Bulk) if s.halted => { d.status = errno::PIPE; d.actual = 0 }
            (2, Kind::Bulk) => s.echo.extend(&u.data),
            (0x81, Kind::Bulk) => { let n = s.echo.len().min(u.length as usize); d.data = s.echo.drain(..n).collect(); d.actual = n as u32 }
            (0x83, Kind::Interrupt) => { s.held.insert(u.seq, u.clone()); return Ok(()) }
            (0x84, Kind::Isochronous) => {
                // Every second packet comes back half full, as a camera's do.
                d.packets = u.packets.iter().enumerate().map(|(i, p)| Packet { actual: if i % 2 == 0 { p.length } else { p.length / 2 }, ..*p }).collect();
                for (i, p) in d.packets.iter().enumerate() { d.data.extend(vec![i as u8; p.actual as usize]) }
                d.actual = d.data.len() as u32;
            }
            (5, Kind::Isochronous) => d.packets = u.packets.iter().map(|p| Packet { actual: p.length, ..*p }).collect(),
            x => panic!("{x:?}"),
        }
        s.done.push(d);
        self.wake.notify_all();
        Ok(())
    }
    fn cancel(&self, seq: u32) { let mut s = self.state.lock().unwrap(); if s.held.remove(&seq).is_some() { s.done.push(Done { seq, status: errno::NOENT, ..Default::default() }); } self.wake.notify_all(); }
    fn reap(&self, out: &mut Vec<Done>) -> io::Result<()> {
        let s = self.state.lock().unwrap();
        let (mut s, _) = self.wake.wait_timeout_while(s, Duration::from_millis(200), |s| s.done.is_empty() && !self.gone.load(Relaxed)).unwrap();
        out.append(&mut s.done);
        if self.gone.load(Relaxed) { Err(io::ErrorKind::NotFound.into()) } else { Ok(()) }
    }
    fn configure(&self, v: u8) -> Result<(), i32> { self.state.lock().unwrap().configured.push(v); Ok(()) }
    fn alternate(&self, i: u8, a: u8) -> Result<(), i32> { self.state.lock().unwrap().settings.push((i, a)); Ok(()) }
    fn clear_halt(&self, e: u8) -> Result<(), i32> { let mut s = self.state.lock().unwrap(); s.cleared.push(e); s.halted = false; Ok(()) }
    fn reset(&self) -> Result<(), i32> { self.state.lock().unwrap().resets += 1; Ok(()) }
    fn release(&self) { self.released.store(true, Relaxed) }
}
fn stick() -> Vec<u8> {
    let mut c = vec![9, 2, 0, 0, 2, 1, 0, 0x80, 50, 9, 4, 0, 0, 3, 0xff, 0, 0, 0, 7, 5, 0x81, 2, 0, 2, 0, 7, 5, 2, 2, 0, 2, 0, 7, 5, 0x83, 3, 8, 0, 4];
    c.extend([9, 4, 1, 0, 0, 1, 2, 0, 0, 9, 4, 1, 1, 2, 1, 2, 0, 0, 7, 5, 0x84, 1, 0, 2, 1, 7, 5, 5, 1, 0, 2, 1]);
    c[2] = c.len() as u8;
    [vec![18, 1, 0, 2, 0, 0, 0, 64, 0x34, 0x12, 0x78, 0x56, 0, 1, 1, 2, 3, 1], c].concat()
}
fn offer(serial: &str) -> Offer { Offer { maker: "Test".into(), name: "Echo".into(), serial: serial.into(), speed: 3, descriptors: stick() } }

// ------------------------------------------------------------------ a simulated driver

struct Plug { to: Mutex<Sender<Client>>, state: DriverState, fails: bool }
impl Driver for Plug {
    fn state(&self) -> DriverState { self.state }
    fn attach(&self, port: u16, name: &str) -> io::Result<()> {
        if self.fails { return Err(io::Error::other("no ports left")) }
        // Somebody else on this PC who tries first gets nothing.
        let mut s = TcpStream::connect(("127.0.0.1", port))?;
        s.write_all(&[1, 0x11, 0x80, 5, 0, 0, 0, 0])?;
        let mut b = Vec::new();
        s.read_to_end(&mut b)?;
        assert_eq!(b, empty_list(), "no device is listed");
        assert!(Client::import(port, "wrong").is_err());
        let c = Client::import(port, name)?;
        self.to.lock().unwrap().send(c).unwrap();
        Ok(())
    }
}
struct Client { s: TcpStream, seq: u32, early: Vec<(u32, Reply)>, input: HashMap<u32, bool> }
impl Client {
    fn import(port: u16, name: &str) -> io::Result<Self> {
        let mut s = TcpStream::connect(("127.0.0.1", port))?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut m = vec![1, 0x11, 0x80, 3, 0, 0, 0, 0];
        m.extend(name.as_bytes());
        m.resize(40, 0);
        s.write_all(&m)?;
        let mut h = [0; 8];
        s.read_exact(&mut h)?;
        if h[4..] != [0; 4] { return Err(io::ErrorKind::NotFound.into()) }
        let mut d = [0; 312];
        s.read_exact(&mut d)?;
        assert_eq!(&d[300..304], &[0x12, 0x34, 0x56, 0x78]);
        Ok(Self { s, seq: 0, early: Vec::new(), input: HashMap::new() })
    }
    fn send(&mut self, c: Command) { let mut v = Vec::new(); c.write(&mut v); self.s.write_all(&v).unwrap() }
    fn ask(&mut self, mut u: Submit) -> u32 { self.seq += 1; u.seq = self.seq; u.devid = 0x10001; self.input.insert(u.seq, u.input); self.send(Command::Submit(u)); self.seq }
    fn cancel(&mut self, target: u32) -> u32 { self.seq += 1; self.send(Command::Unlink { seq: self.seq, devid: 0x10001, target }); self.seq }
    /// Reads like the driver: what follows depends on what was asked.
    fn next(&mut self) -> io::Result<Reply> {
        let mut h = vec![0; HEADER];
        self.s.read_exact(&mut h)?;
        let w = |i: usize| u32::from_be_bytes(h[i..i + 4].try_into().unwrap());
        let input = self.input.get(&w(4)).copied().unwrap_or(false);
        let (n, actual) = (if w(0) == 4 || w(32) == u32::MAX { 0 } else { w(32) as usize }, if input && w(0) == 3 { w(24) as usize } else { 0 });
        let mut rest = vec![0; actual + n * 16];
        self.s.read_exact(&mut rest)?;
        h.extend(rest);
        Reply::parse(&h)
    }
    fn answer(&mut self, seq: u32) -> Reply {
        if let Some(i) = self.early.iter().position(|e| e.0 == seq) { return self.early.remove(i).1 }
        loop {
            let r = self.next().unwrap();
            if r.seq() == seq { return r }
            self.early.push((r.seq(), r));
        }
    }
    fn done(&mut self, u: Submit) -> Done { let s = self.ask(u); match self.answer(s) { Reply::Done(d) => d, r => panic!("{r:?}") } }
    fn closed(&mut self) -> bool { let t = Instant::now(); let r = self.next(); r.is_err() && t.elapsed() < Duration::from_secs(4) }
}
fn read(ep: u8, length: u32) -> Submit { Submit { input: true, ep, length, ..Default::default() } }
fn write(ep: u8, data: Vec<u8>) -> Submit { Submit { ep, length: data.len() as u32, data, ..Default::default() } }
fn control(setup: [u8; 8]) -> Submit { let n = u16::from_le_bytes([setup[6], setup[7]]) as u32; Submit { input: setup[0] & 0x80 != 0, length: n, setup, ..Default::default() } }

// ------------------------------------------------------------------ both ends

struct Rig { host: Arc<Host>, addr: SocketAddr, me: Identity, key: PublicKey, dir: std::path::PathBuf, plugged: Receiver<Client> }
impl Rig {
    fn new(name: &str, state: DriverState, fails: bool) -> Self {
        let dir = std::env::temp_dir().join(format!("lr-usb-{name}-{}", std::process::id()));
        let (store, _) = Store::open(&dir.join("host.dat")).unwrap();
        let mut host = Host::new(store, env!("CARGO_BIN_EXE_lan-remote").into());
        let (to, plugged) = channel();
        host.usb.driver = Box::new(Plug { to: Mutex::new(to), state, fails });
        let host = Arc::new(host);
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = host.clone();
        std::thread::spawn(move || h.listen(l));
        let me = Identity::generate();
        let hello = Hello { version: PROTOCOL_VERSION, name: "Test tablet".into(), model: "test".into() };
        let mut c = connect(addr, &me, &hello, None, Purpose::Session, || {}).unwrap();
        let code = host.new_code();
        c.pair(&code).unwrap();
        Self { host, addr, me: Identity { public: me.public, private: me.private }, key: c.host_key, dir, plugged }
    }
    fn lend(&self, dev: Arc<Fake>, offer: Offer) -> Lending {
        let hello = Hello { version: PROTOCOL_VERSION, name: "Test tablet".into(), model: "test".into() };
        let c = connect(self.addr, &self.me, &hello, Some(&self.key), Purpose::Usb, || {}).unwrap();
        let (rx, tx, s) = c.into_channel();
        let (stop, meter, news) = (Arc::new(AtomicBool::new(false)), Arc::new(Meter::default()), Arc::new(AtomicUsize::new(0)));
        let (a, b, n) = (stop.clone(), meter.clone(), news.clone());
        let t = std::thread::spawn(move || lend(rx, tx, &*dev, offer, 1, &b, &a, &|| { let _ = s.shutdown(std::net::Shutdown::Both); }, &mut |x| n.store(match x { News::Asking => 1, News::Attached => 2 }, Relaxed)));
        Lending { t, stop, meter, news }
    }
    fn answer(&self, a: Answer) {
        let t = Instant::now();
        loop {
            if let Some(q) = self.host.usb.view().question { assert_eq!((q.name.as_str(), q.numbers.as_str()), ("Test Echo", "1234:5678")); return self.host.usb.answer(q.id, a) }
            assert!(t.elapsed() < Duration::from_secs(5), "no question");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn client(&self) -> Client { self.plugged.recv_timeout(Duration::from_secs(5)).expect("plugged in") }
}
impl Drop for Rig { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }
struct Lending { t: std::thread::JoinHandle<Why>, stop: Arc<AtomicBool>, meter: Arc<Meter>, news: Arc<AtomicUsize> }
fn until(what: &str, f: impl Fn() -> bool) { let t = Instant::now(); while !f() { assert!(t.elapsed() < Duration::from_secs(5), "{what}"); std::thread::sleep(Duration::from_millis(5)) } }

#[test]
fn every_kind_of_transfer_works() {
    let rig = Rig::new("kinds", DriverState::Ready, false);
    let dev = Fake::with_room(0);
    let l = rig.lend(dev.clone(), offer("1"));
    rig.answer(Answer::Always);
    let mut c = rig.client();
    until("attached", || l.news.load(Relaxed) == 2 && rig.host.usb.view().devices.first().is_some_and(|d| d.stage == Stage::Attached));
    // Control: descriptors, a refused request, and those that the kernel has to hear about.
    assert_eq!(c.done(control([0x80, 6, 0, 1, 0, 0, 18, 0])).data, stick()[..18]);
    assert_eq!(c.done(control([0xc0, 99, 0, 0, 0, 0, 4, 0])).status, errno::PIPE);
    assert_eq!(c.done(control([0, 9, 1, 0, 0, 0, 0, 0])).status, 0);
    assert_eq!(c.done(control([0, 9, 7, 0, 0, 0, 0, 0])).status, errno::PIPE, "a configuration that is not there");
    assert_eq!(c.done(control([0x23, 3, 4, 0, 1, 0, 0, 0])).status, 0);
    // Bulk, small and large, there and back.
    for n in [1usize, 512, 513, 70_000, 1 << 20] {
        let data: Vec<u8> = (0..n).map(|i| (i * 7 % 251) as u8).collect();
        assert_eq!(c.done(write(2, data.clone())).actual as usize, n);
        assert!(c.done(read(1, n as u32 + 100)).data == data, "{n}");
    }
    // A halted endpoint says so until the PC clears it.
    dev.state.lock().unwrap().halted = true;
    assert_eq!(c.done(write(2, vec![1])).status, errno::PIPE);
    assert_eq!(c.done(control([2, 1, 0, 0, 2, 0, 0, 0])).status, 0);
    assert_eq!(c.done(write(2, vec![1])).status, 0);
    // Interrupt: the answer comes when something happens.
    let k = c.ask(read(3, 8));
    std::thread::sleep(Duration::from_millis(30));
    dev.key(k, &[0, 0, 4, 0, 0, 0, 0, 0]);
    assert!(matches!(c.answer(k), Reply::Done(Done { actual: 8, data, .. }) if data[2] == 4));
    // Isochronous endpoints exist only in the other setting.
    let packets: Vec<Packet> = (0..300).map(|i| Packet { offset: i * 192, length: 192, ..Default::default() }).collect();
    let camera = Submit { packets: packets.clone(), ..read(4, 300 * 192) };
    assert_eq!(c.done(camera.clone()).status, errno::NOENT);
    assert_eq!(c.done(control([1, 11, 1, 0, 1, 0, 0, 0])).status, 0);
    let d = c.done(camera);
    assert_eq!((d.status, d.packets.len(), d.actual, d.packets[1].actual, d.data[192]), (0, 300, 150 * 288, 96, 1));
    let d = c.done(Submit { packets, ..write(5, vec![9; 300 * 192]) });
    assert_eq!((d.status, d.packets[299].actual, d.data.len()), (0, 192, 0));
    {
        let s = dev.state.lock().unwrap();
        assert_eq!((s.configured.as_slice(), s.settings.as_slice(), s.cleared.as_slice(), s.resets), (&[1][..], &[(1, 1)][..], &[2][..], 1));
    }
    let v = &rig.host.usb.view().devices[0];
    assert!(v.remembered && v.requests > 15 && v.failed == 4 && v.open == 0 && v.received > 1 << 20, "{v:?}");
    assert_eq!(l.meter.failed.load(Relaxed), 4);
    // Ended on the tablet: Windows loses the device, the tablet gets it back.
    l.stop.store(true, Relaxed);
    assert!(c.closed());
    assert_eq!(l.t.join().unwrap(), Why::Stopped);
    assert!(dev.released.load(Relaxed));
    until("forgotten", || rig.host.usb.view().devices.is_empty());
}

#[test]
fn cancelled_requests_end_once() {
    let rig = Rig::new("cancel", DriverState::Ready, false);
    let dev = Fake::with_room(0);
    let l = rig.lend(dev.clone(), offer("1"));
    rig.answer(Answer::Once);
    let mut c = rig.client();
    // One that waits is cancelled, and never answered.
    let k = c.ask(read(3, 8));
    let u = c.cancel(k);
    assert_eq!(c.answer(u), Reply::Unlinked { seq: u, status: errno::CONNRESET });
    // One that is long finished, and one that never was.
    let d = c.done(read(1, 8));
    let u = c.cancel(d.seq);
    assert_eq!(c.answer(u), Reply::Unlinked { seq: u, status: 0 });
    // The race itself: the key is pressed at the moment the PC gives up. Either way both sides agree afterwards.
    let (mut answered, mut stopped) = (0, 0);
    for i in 0..400 {
        let k = c.ask(read(3, 8));
        let d = dev.clone();
        let t = std::thread::spawn(move || { if i % 2 == 0 { std::thread::sleep(Duration::from_micros(i * 2)) } d.key(k, &[1; 8]) });
        let u = c.cancel(k);
        let Reply::Unlinked { status, .. } = c.answer(u) else { panic!() };
        let got = c.early.iter().position(|e| e.0 == k).map(|i| c.early.remove(i));
        match (status, got) { (0, _) => answered += 1, (errno::CONNRESET, None) => stopped += 1, x => panic!("{x:?}") }
        t.join().unwrap();
        dev.key(k, &[1; 8]);
        // If the device had not seen the key in time, nothing may be left open.
    }
    until("nothing open", || { let v = rig.host.usb.view(); v.devices[0].open == 0 });
    println!("{answered} answered, {stopped} cancelled");
    assert_eq!(answered + stopped, 400);
    l.stop.store(true, Relaxed);
    l.t.join().unwrap();
}

#[test]
fn requests_wait_for_room_and_keep_their_order() {
    let rig = Rig::new("room", DriverState::Ready, false);
    let dev = Fake::with_room(3);
    let l = rig.lend(dev.clone(), offer("1"));
    rig.answer(Answer::Once);
    let mut c = rig.client();
    let all: Vec<u32> = (0..40).map(|i| c.ask(write(2, vec![i; 100]))).collect();
    let cancelled = all[30];
    let u = c.cancel(cancelled);
    assert_eq!(c.answer(u), Reply::Unlinked { seq: u, status: errno::CONNRESET }, "cancelled while it waited");
    let d = dev.clone();
    let over = Arc::new(AtomicBool::new(false));
    let o = over.clone();
    let t = std::thread::spawn(move || while !o.load(Relaxed) { d.flush(); std::thread::sleep(Duration::from_millis(1)) });
    for s in all.iter().filter(|s| **s != cancelled) { assert!(matches!(c.answer(*s), Reply::Done(Done { status: 0, actual: 100, .. }))) }
    over.store(true, Relaxed);
    t.join().unwrap();
    assert_eq!(dev.state.lock().unwrap().order, all.into_iter().filter(|s| *s != cancelled).collect::<Vec<_>>());
    l.stop.store(true, Relaxed);
    l.t.join().unwrap();
}

#[test]
fn the_owner_decides() {
    let rig = Rig::new("owner", DriverState::Ready, false);
    let l = rig.lend(Fake::with_room(0), offer("1"));
    rig.answer(Answer::Reject);
    assert_eq!(l.t.join().unwrap(), Why::Declined);
    let l = rig.lend(Fake::with_room(0), offer("1"));
    until("asked", || l.news.load(Relaxed) == 1);
    rig.answer(Answer::Always);
    let mut c = rig.client();
    assert_eq!(rig.host.usb.view().allowed.len(), 1);
    // Taking the permission back ends it at once, and the next time there is a question again.
    let a = rig.host.usb.view().allowed[0].clone();
    rig.host.usb.revoke(&rig.host, &a);
    assert!(c.closed());
    assert_eq!(l.t.join().unwrap(), Why::Declined);
    let l = rig.lend(Fake::with_room(0), offer("1"));
    rig.answer(Answer::Always);
    rig.client();
    l.stop.store(true, Relaxed);
    l.t.join().unwrap();
    // Known now, also after a restart; another of the same kind is another device.
    let again = lan_remote::agent::usb::Usb::new(&rig.dir);
    assert_eq!(again.view().allowed.len(), 1);
    let l = rig.lend(Fake::with_room(0), offer("1"));
    rig.client();
    l.stop.store(true, Relaxed);
    l.t.join().unwrap();
    let l = rig.lend(Fake::with_room(0), offer("2"));
    rig.answer(Answer::Reject);
    l.t.join().unwrap();
    // The same names and numbers, but now it has a keyboard as well.
    let mut o = offer("1");
    let at = o.descriptors.windows(9).position(|w| w[..6] == [9, 4, 1, 0, 0, 1]).unwrap();
    o.descriptors[at + 5] = 3;
    let l = rig.lend(Fake::with_room(0), o);
    rig.answer(Answer::Reject);
    assert_eq!(l.t.join().unwrap(), Why::Declined);
    // Removing the tablet removes everything.
    let l = rig.lend(Fake::with_room(0), offer("1"));
    let mut c = rig.client();
    rig.host.forget(&rig.me.public);
    assert!(c.closed());
    l.t.join().unwrap();
    assert!(rig.host.usb.view().allowed.is_empty());
}

#[test]
fn several_devices_do_not_disturb_each_other() {
    let rig = Rig::new("many", DriverState::Ready, false);
    let mut all = Vec::new();
    for i in 0..MAX_DEVICES {
        let dev = Fake::with_room(0);
        let l = rig.lend(dev.clone(), offer(&i.to_string()));
        rig.answer(Answer::Once);
        all.push((dev, l, rig.client()));
    }
    let extra = rig.lend(Fake::with_room(0), offer("x"));
    assert_eq!(extra.t.join().unwrap(), Why::TooMany);
    for (i, (_, _, c)) in all.iter_mut().enumerate() { c.ask(write(2, vec![i as u8; 1000])); }
    // One is pulled out in the middle of an open request.
    let (dev, l, mut c) = all.remove(3);
    c.ask(read(3, 8));
    dev.gone.store(true, Relaxed);
    dev.wake.notify_all();
    assert_eq!(l.t.join().unwrap(), Why::Gone);
    while c.next().is_ok() {}
    for (i, (_, l, c)) in all.iter_mut().enumerate() {
        let i = if i < 3 { i } else { i + 1 };
        assert_eq!(c.done(read(1, 1000)).data, vec![i as u8; 1000]);
        l.stop.store(true, Relaxed);
    }
}

#[test]
fn a_driver_that_is_missing_or_fails_is_named() {
    for (state, fails, why) in [(DriverState::Missing, false, Why::NoDriver), (DriverState::Old, false, Why::OldDriver), (DriverState::Ready, true, Why::DriverFailed)] {
        let rig = Rig::new(&format!("driver-{why:?}"), state, fails);
        let l = rig.lend(Fake::with_room(0), offer("1"));
        if fails { rig.answer(Answer::Once) }
        assert_eq!(l.t.join().unwrap(), why);
    }
}

#[test]
fn a_tablet_that_cheats_is_thrown_out() {
    let rig = Rig::new("cheat", DriverState::Ready, false);
    let hello = Hello { version: PROTOCOL_VERSION, name: "Test tablet".into(), model: "test".into() };
    let open_it = || connect(rig.addr, &rig.me, &hello, Some(&rig.key), Purpose::Usb, || {}).unwrap().into_channel();
    // Descriptors that lie never reach the driver, nor the owner.
    let (mut rx, mut tx, _s) = open_it();
    let mut o = offer("1");
    o.descriptors[20] = 250;
    tx.send(&note(&Note::Offer(o))).unwrap();
    assert!(matches!(open(&rx.recv(1000).unwrap()).unwrap(), Envelope::Note(Note::End(Why::BadDevice))));
    // An answer to something that was never asked.
    let (_rx, mut tx, _s) = open_it();
    tx.send(&note(&Note::Offer(offer("1")))).unwrap();
    rig.answer(Answer::Once);
    let mut c = rig.client();
    tx.send(&wrap(|v| Reply::Done(Done { seq: 77, ..Default::default() }).write(v))).unwrap();
    assert!(c.closed());
    // Somebody who is not paired gets nowhere near.
    let s = connect(rig.addr, &Identity::generate(), &hello, None, Purpose::Usb, || {}).unwrap();
    assert!(!s.paired);
}

/// Not hardware speed: what encryption, checks and copies allow on this PC.
#[test]
fn it_is_fast_enough_for_the_cable() {
    let rig = Rig::new("speed", DriverState::Ready, false);
    let l = rig.lend(Fake::with_room(0), offer("1"));
    rig.answer(Answer::Once);
    let mut c = rig.client();
    let t = Instant::now();
    for _ in 0..200 { c.done(write(2, vec![5; 256 << 10])); c.done(read(1, 256 << 10)); }
    let mb = 100.0 / t.elapsed().as_secs_f64();
    let t = Instant::now();
    for _ in 0..1000 { c.done(control([0x80, 6, 0, 1, 0, 0, 18, 0])); }
    println!("{mb:.0} MB/s one after the other, {:.0} us per small request, simulated device on one PC", t.elapsed().as_micros() as f64 / 1000.0);
    l.stop.store(true, Relaxed);
    l.t.join().unwrap();
}
