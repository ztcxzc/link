// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Lends one USB device of this tablet to the PC: takes USB/IP requests from the encrypted connection, runs them on
//! the real device and sends the answers back. What a device is, `Device` says; on Android that is the kernel's usbfs.

use crate::{R, W};
use lanremote_proto::usb::*;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Both sides say something at least this often, so that a dead network is noticed.
pub const ALIVE: Duration = Duration::from_secs(2);
pub const SILENCE: Duration = Duration::from_secs(8);

/// A physical device. All calls may come from several threads.
pub trait Device: Send + Sync {
    /// Starts a request and returns at once. `NOMEM` means: later, when others are finished.
    fn submit(&self, s: &Submit, kind: Kind) -> Result<(), i32>;
    /// Stops a request. It still appears in `reap`, with the status `CONNRESET` or `NOENT` if it really was stopped.
    fn cancel(&self, seq: u32);
    /// Waits for finished requests, half a second at most. An error means that the device is gone.
    fn reap(&self, out: &mut Vec<Done>) -> io::Result<()>;
    fn configure(&self, value: u8) -> Result<(), i32>;
    fn alternate(&self, interface: u8, setting: u8) -> Result<(), i32>;
    fn clear_halt(&self, address: u8) -> Result<(), i32>;
    fn reset(&self) -> Result<(), i32>;
    /// Stops everything and gives the device back to the tablet.
    fn release(&self);
}

/// What the device's page shows. The numbers only ever grow, except for `open`.
#[derive(Default)]
pub struct Meter {
    pub requests: AtomicU64,
    pub failed: AtomicU64,
    pub cancelled: AtomicU64,
    pub to_device: AtomicU64,
    pub from_device: AtomicU64,
    pub open: AtomicU32,
    /// From asking the device to its answer, smoothed, in microseconds. Without the network.
    pub answer_us: AtomicU32,
}

struct Flying { address: u8, unlink: Option<u32>, since: Instant }
struct State { flying: HashMap<u32, Flying>, waiting: VecDeque<(Submit, Kind)>, active: Active }

struct Share<'a> {
    dev: &'a dyn Device,
    about: &'a Described,
    meter: &'a Meter,
    state: Mutex<State>,
    tx: Mutex<W>,
}
fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// What the PC decided, before any request is answered.
pub enum News { Asking, Attached }

/// Offers the device and serves it until one side ends it. `shut` has to close the connection, so that a waiting read returns.
pub fn lend(mut rx: R, tx: W, dev: &dyn Device, offer: Offer, configuration: u8, meter: &Meter, stop: &AtomicBool, shut: &(dyn Fn() + Sync), news: &mut dyn FnMut(News)) -> Why {
    let Ok(about) = describe(&offer.descriptors) else { dev.release(); return Why::BadDevice };
    let s = Share { dev, about: &about, meter, tx: Mutex::new(tx), state: Mutex::new(State { flying: HashMap::new(), waiting: VecDeque::new(), active: Active::new(configuration) }) };
    let (over, closed) = (AtomicBool::new(false), AtomicBool::new(false));
    let why = Mutex::new(None);
    let end = |w: Why| { locked(&why).get_or_insert(w); over.store(true, Relaxed); };
    let _ = rx.get_ref().set_read_timeout(Some(SILENCE));
    std::thread::scope(|t| {
        t.spawn(|| {
            let mut done = Vec::new();
            let mut spoke = Instant::now();
            while !over.load(Relaxed) {
                if stop.load(Relaxed) { end(Why::Stopped); break }
                let r = s.dev.reap(&mut done);
                let sent = done.drain(..).try_for_each(|d| s.finished(d));
                s.refill();
                if sent.is_err() { end(Why::Broken); break }
                if r.is_err() { end(Why::Gone); break }
                if spoke.elapsed() > ALIVE {
                    spoke = Instant::now();
                    if locked(&s.tx).send(&note(&Note::Alive)).is_err() { end(Why::Broken); break }
                }
            }
            let w = *locked(&why);
            if let Some(w) = w { let _ = locked(&s.tx).send(&note(&Note::End(w))); }
            // Closing at once could overtake that message, so the PC gets a moment to close its end.
            for _ in 0..50 { if !closed.load(Relaxed) { std::thread::sleep(Duration::from_millis(20)) } }
            shut();
        });
        let r = (|| -> io::Result<Why> {
            locked(&s.tx).send(&note(&Note::Offer(offer)))?;
            loop {
                let m = rx.recv(MAX_MESSAGE)?;
                match open(&m)? {
                    Envelope::Note(Note::Asking) => news(News::Asking),
                    Envelope::Note(Note::Attached) => news(News::Attached),
                    Envelope::Note(Note::End(w)) => return Ok(w),
                    Envelope::Note(Note::Alive) => {}
                    // The PC's driver reads descriptors before it reports that it has the device, so requests may come before `Attached`.
                    Envelope::Usb(b) => s.ask(Command::parse(b)?)?,
                    Envelope::Note(Note::Offer(_)) => return Err(io::ErrorKind::InvalidData.into()),
                }
            }
        })();
        closed.store(true, Relaxed);
        end(r.unwrap_or(Why::Broken));
    });
    dev.release();
    let w = locked(&why).unwrap_or(Why::Broken);
    w
}

impl Share<'_> {
    fn reply(&self, r: Reply) -> io::Result<()> { locked(&self.tx).send(&wrap(|v| r.write(v))) }
    fn fail(&self, seq: u32, packets: Vec<Packet>, status: i32) -> io::Result<()> {
        self.meter.failed.fetch_add(1, Relaxed);
        // An isochronous answer names its packets even if nothing was transferred.
        let packets = packets.into_iter().map(|p| Packet { actual: 0, status, ..p }).collect::<Vec<_>>();
        self.reply(Reply::Done(Done { seq, status, errors: packets.len() as u32, packets, ..Default::default() }))
    }

    fn ask(&self, c: Command) -> io::Result<()> {
        let s = match c {
            Command::Submit(s) => s,
            Command::Unlink { seq, target, .. } => return self.unlink(seq, target),
        };
        self.meter.requests.fetch_add(1, Relaxed);
        if s.ep == 0 {
            if let Some(r) = self.special(&s) {
                return match r {
                    Ok(()) => self.reply(Reply::Done(Done { seq: s.seq, ..Default::default() })),
                    Err(e) => self.fail(s.seq, Vec::new(), e),
                };
            }
        }
        let mut st = locked(&self.state);
        if st.flying.contains_key(&s.seq) || st.waiting.iter().any(|w| w.0.seq == s.seq) { return Err(io::Error::new(io::ErrorKind::InvalidData, "number used twice")) }
        if st.flying.len() + st.waiting.len() >= MAX_OPEN { return Err(io::Error::new(io::ErrorKind::InvalidData, "too much at once")) }
        let kind = if s.ep == 0 { Some(Kind::Control) } else { st.active.endpoint(self.about, s.address()).map(|e| e.kind) };
        let Some(kind) = kind.filter(|k| (*k == Kind::Isochronous) != s.packets.is_empty()) else {
            drop(st);
            return self.fail(s.seq, s.packets, errno::NOENT);
        };
        // Requests of one endpoint never overtake each other.
        if st.waiting.iter().any(|w| w.0.address() == s.address()) {
            st.waiting.push_back((s, kind));
            return Ok(());
        }
        match self.start(&mut st, &s, kind) {
            Ok(()) => Ok(()),
            Err(errno::NOMEM) if !st.flying.is_empty() => { st.waiting.push_back((s, kind)); Ok(()) }
            Err(e) => { drop(st); self.fail(s.seq, s.packets, e) }
        }
    }
    /// The lock is held meanwhile, so that an answer cannot be collected before the request is on the list.
    fn start(&self, st: &mut State, s: &Submit, kind: Kind) -> Result<(), i32> {
        self.dev.submit(s, kind)?;
        st.flying.insert(s.seq, Flying { address: s.address(), unlink: None, since: Instant::now() });
        self.meter.to_device.fetch_add(s.data.len() as u64, Relaxed);
        self.meter.open.store(st.flying.len() as u32, Relaxed);
        Ok(())
    }
    /// Requests that had to wait for memory.
    fn refill(&self) {
        let mut failed = Vec::new();
        {
            let mut st = locked(&self.state);
            let mut held: Vec<u8> = Vec::new();
            for _ in 0..st.waiting.len() {
                let Some((s, kind)) = st.waiting.pop_front() else { break };
                if !held.contains(&s.address()) {
                    match self.start(&mut st, &s, kind) {
                        Ok(()) => continue,
                        Err(errno::NOMEM) if !st.flying.is_empty() => held.push(s.address()),
                        Err(e) => { failed.push((s, e)); continue }
                    }
                }
                st.waiting.push_back((s, kind));
            }
        }
        for (s, e) in failed { let _ = self.fail(s.seq, s.packets, e); }
    }

    /// Requests that change what the device is must go through the tablet's kernel, which has to know about them.
    fn special(&self, s: &Submit) -> Option<Result<(), i32>> {
        let (value, index) = (u16::from_le_bytes([s.setup[2], s.setup[3]]), u16::from_le_bytes([s.setup[4], s.setup[5]]));
        match (s.setup[0], s.setup[1]) {
            (0, 9) => Some(u8::try_from(value).map_err(|_| errno::INVAL).and_then(|v| {
                if v != 0 && !self.about.configurations.iter().any(|c| c.value == v) { return Err(errno::PIPE) }
                self.dev.configure(v)?;
                locked(&self.state).active = Active::new(v);
                Ok(())
            })),
            (1, 11) => Some(match (u8::try_from(index), u8::try_from(value)) {
                (Ok(i), Ok(a)) => self.dev.alternate(i, a).map(|()| locked(&self.state).active.set(i, a)),
                _ => Err(errno::INVAL),
            }),
            (2, 1) if value == 0 => Some(self.dev.clear_halt(index as u8)),
            // USB/IP writes a reset of the device as a reset of the port that it is plugged into.
            (0x23, 3) if value == 4 => Some(self.dev.reset()),
            // The address belongs to the cable between the device and the tablet.
            (0, 5) => Some(Err(errno::PIPE)),
            _ => None,
        }
    }

    fn unlink(&self, seq: u32, target: u32) -> io::Result<()> {
        let mut st = locked(&self.state);
        if let Some(f) = st.flying.get_mut(&target) {
            f.unlink = Some(seq);
            drop(st);
            self.dev.cancel(target);
            return Ok(());
        }
        let waiting = st.waiting.iter().position(|w| w.0.seq == target);
        if let Some(i) = waiting { st.waiting.remove(i); }
        drop(st);
        self.reply(Reply::Unlinked { seq, status: if waiting.is_some() { self.meter.cancelled.fetch_add(1, Relaxed); errno::CONNRESET } else { 0 } })
    }

    fn finished(&self, d: Done) -> io::Result<()> {
        let f = {
            let mut st = locked(&self.state);
            let f = st.flying.remove(&d.seq);
            self.meter.open.store(st.flying.len() as u32, Relaxed);
            f
        };
        let Some(f) = f else { return Ok(()) };
        if let (Some(seq), errno::CONNRESET | errno::NOENT) = (f.unlink, d.status) {
            self.meter.cancelled.fetch_add(1, Relaxed);
            return self.reply(Reply::Unlinked { seq, status: errno::CONNRESET });
        }
        if d.status != 0 { self.meter.failed.fetch_add(1, Relaxed); }
        self.meter.from_device.fetch_add(d.data.len() as u64, Relaxed);
        // An open read of a keyboard waits for a key; only what moves data says something about speed.
        if d.status == 0 && f.address & 15 != 0 && d.packets.is_empty() {
            let (old, new) = (self.meter.answer_us.load(Relaxed), f.since.elapsed().as_micros().min(u32::MAX as u128) as u32);
            self.meter.answer_us.store(if old == 0 { new } else { (old as u64 * 15 / 16 + new as u64 / 16) as u32 }, Relaxed);
        }
        self.reply(Reply::Done(d))?;
        // Finished before it could be stopped: the answer counts, and there is nothing to cancel.
        match f.unlink { Some(seq) => self.reply(Reply::Unlinked { seq, status: 0 }), None => Ok(()) }
    }
}

/// A device together with what belongs to it, as the tablet's app keeps it.
#[derive(Default)]
pub struct Lent { pub meter: Meter, pub stop: AtomicBool }
pub type Shared = Arc<Lent>;
