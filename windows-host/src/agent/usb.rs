// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! USB devices that are plugged into the tablet, as devices of this PC.
//!
//! Windows lets only a driver plug in a device that is not there. usbip-win2, signed by Microsoft, brings such a driver:
//! a USB controller without hardware, which speaks USB/IP over TCP. It knows no encryption and no permission, so it
//! never gets to see the network. Here it finds, for one device and for a few seconds, an address on this PC alone with
//! a random name; everything behind that goes through the encrypted connection to the tablet. See documentation/10-usb.md.

use super::host::{drop_now, locked, Answer, FileLink, Host, Level, Look};
use super::store::{protect, unix_now, unprotect};
use lanremote_proto::secure::{random, PublicKey, Tx};
use lanremote_proto::usb::{self, describe, note, Command, Described, Envelope, Kind, Ledger, Note, Offer, Opening, Reply, Why, MAX_DEVICES};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ASKING: Duration = Duration::from_secs(45);
const ALIVE: Duration = Duration::from_secs(2);
const SILENCE: Duration = Duration::from_secs(8);
/// From the driver's start to the device in Windows. Devices that are slow to answer take a few seconds.
const ATTACH: Duration = Duration::from_secs(30);
/// Earlier versions have known crashes of Windows.
pub const OLDEST: (u32, u32, u32) = (0, 9, 8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriverState { Missing, Old, Ready }
impl DriverState {
    /// As `HostInfo` says it: 0 would be a PC that knows nothing about all this.
    pub fn code(self) -> u8 { if self == Self::Ready { 2 } else { 1 } }
}

pub trait Driver: Send + Sync {
    fn state(&self) -> DriverState;
    /// Plugs in the device that waits at this port under this name. Returns when Windows has it.
    fn attach(&self, port: u16, name: &str) -> io::Result<()>;
}

// ---------------------------------------------------------------- permissions

/// A device that the owner allowed for good. The tablet belongs to it: another one may not claim to have the same device.
/// `kinds` are the classes of its interfaces at that time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Allowed { pub from: PublicKey, pub vendor: u16, pub product: u16, pub serial: String, pub name: String, pub since: u64, pub kinds: Vec<u8> }
impl Allowed {
    fn is(&self, from: &PublicKey, d: &Described, serial: &str) -> bool { self.from == *from && (self.vendor, self.product, self.serial.as_str()) == (d.vendor, d.product, serial) }
    /// Names and numbers are easy to copy. What was allowed as a flash drive must not come back as a keyboard.
    fn covers(&self, d: &Described) -> bool { d.classes().iter().all(|c| self.kinds.contains(c)) }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Question { pub id: u32, pub from: String, pub name: String, pub category: String, pub numbers: String, pub seconds_left: u32 }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage { Asking, Attaching, Attached }

/// One device as the window shows it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct View {
    pub id: u32,
    pub from: String,
    pub name: String,
    pub maker: String,
    pub serial: String,
    pub vendor: u16,
    pub product: u16,
    pub usb: u16,
    pub speed: u8,
    pub category: String,
    /// Number, class in words, and endpoints.
    pub interfaces: Vec<(u8, String, String)>,
    pub stage: Stage,
    /// Allowed for good, not just this time.
    pub remembered: bool,
    pub seconds: u32,
    pub requests: u64,
    pub failed: u64,
    pub open: u32,
    pub received: u64,
    pub sent: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UsbView { pub driver: DriverState, pub version: String, pub devices: Vec<View>, pub allowed: Vec<Allowed>, pub question: Option<Question> }

#[derive(Default)]
struct Count { requests: AtomicU64, failed: AtomicU64, open: AtomicU32, received: AtomicU64, sent: AtomicU64 }

struct Lent {
    id: u32,
    key: PublicKey,
    offer: Offer,
    about: Described,
    from: String,
    stage: Mutex<Stage>,
    since: Instant,
    /// Since when it has been asked about, and where the answer goes.
    answer: Mutex<Option<(Instant, SyncSender<Answer>)>>,
    remembered: AtomicBool,
    count: Count,
    stop: Mutex<Option<Why>>,
    /// The driver's connection. Closing it takes the device out of Windows.
    local: Mutex<Option<TcpStream>>,
}
impl Lent {
    fn end(&self, w: Why) {
        locked(&self.stop).get_or_insert(w);
        if let Some((_, a)) = locked(&self.answer).as_ref() { let _ = a.try_send(Answer::Reject); }
        self.unplug();
    }
    fn unplug(&self) {
        if let Some(s) = locked(&self.local).as_ref() { drop_now(s) }
    }
}

pub struct Usb {
    pub driver: Box<dyn Driver>,
    lent: Mutex<Vec<Arc<Lent>>>,
    allowed: Mutex<Vec<Allowed>>,
    path: PathBuf,
    next: AtomicU32,
}

fn clean(t: &str) -> String { t.chars().filter(|c| !c.is_control()).take(64).collect::<String>().trim().into() }

impl Usb {
    pub fn new(folder: &std::path::Path) -> Self {
        let path = folder.join("usb.dat");
        let allowed = std::fs::read(&path).ok().and_then(|b| unprotect(&b).ok()).and_then(|b| postcard::from_bytes(&b).ok()).unwrap_or_default();
        Self { driver: Box::new(Installed), lent: Mutex::default(), allowed: Mutex::new(allowed), path, next: AtomicU32::new(1) }
    }
    fn save(&self, a: &[Allowed]) -> io::Result<()> {
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, protect(&postcard::to_allocvec(a).map_err(io::Error::other)?)?)?;
        std::fs::rename(&tmp, &self.path)
    }

    pub fn answer(&self, id: u32, a: Answer) {
        if let Some(l) = locked(&self.lent).iter().find(|l| l.id == id) {
            if let Some((_, s)) = locked(&l.answer).as_ref() { let _ = s.try_send(a); }
        }
    }
    pub fn disconnect(&self, id: u32) {
        if let Some(l) = locked(&self.lent).iter().find(|l| l.id == id) { l.end(Why::Stopped) }
    }
    /// Takes the permission back, at once.
    pub fn revoke(&self, host: &Host, a: &Allowed) {
        {
            let mut list = locked(&self.allowed);
            list.retain(|x| !(x.from == a.from && (x.vendor, x.product, &x.serial) == (a.vendor, a.product, &a.serial)));
            if let Err(e) = self.save(&list) { host.note(Level::Error, "USB", format!("The permissions could not be saved: {e}")) }
        }
        for l in locked(&self.lent).iter().filter(|l| a.is(&l.key, &l.about, &l.offer.serial)) { l.end(Why::Declined) }
        host.security(Level::Info, "USB permission taken back", a.name.clone());
    }
    /// Everything that came from one tablet, or from all of them.
    pub fn end(&self, from: Option<&PublicKey>, why: Why) {
        for l in locked(&self.lent).iter().filter(|l| from.is_none_or(|k| l.key == *k)) { l.end(why) }
    }
    pub fn forget(&self, from: &PublicKey) {
        self.end(Some(from), Why::Declined);
        let mut list = locked(&self.allowed);
        let n = list.len();
        list.retain(|a| a.from != *from);
        if list.len() != n { let _ = self.save(&list); }
    }
    pub fn busy(&self) -> bool { !locked(&self.lent).is_empty() }

    pub fn view(&self) -> UsbView {
        let lent = locked(&self.lent);
        let question = lent.iter().find_map(|l| {
            let g = locked(&l.answer);
            let (since, _) = g.as_ref()?;
            Some(Question { id: l.id, from: l.from.clone(), name: title(&l.offer, &l.about), category: l.about.category().into(), numbers: format!("{:04X}:{:04X}", l.about.vendor, l.about.product), seconds_left: ASKING.saturating_sub(since.elapsed()).as_secs() as u32 })
        });
        let devices = lent.iter().map(|l| View {
            id: l.id, from: l.from.clone(), name: title(&l.offer, &l.about), maker: l.offer.maker.clone(), serial: l.offer.serial.clone(), vendor: l.about.vendor, product: l.about.product, usb: l.about.usb, speed: l.offer.speed,
            category: l.about.category().into(), interfaces: interfaces(&l.about), stage: *locked(&l.stage), remembered: l.remembered.load(Relaxed), seconds: l.since.elapsed().as_secs() as u32,
            requests: l.count.requests.load(Relaxed), failed: l.count.failed.load(Relaxed), open: l.count.open.load(Relaxed), received: l.count.received.load(Relaxed), sent: l.count.sent.load(Relaxed),
        }).collect();
        let found = installed();
        UsbView { driver: self.driver.state(), version: found.map(|f| f.1).unwrap_or_default(), devices, allowed: locked(&self.allowed).clone(), question }
    }

    /// Runs one device from its offer to its end. Blocks until then.
    pub fn serve(&self, host: &Host, link: FileLink) {
        let FileLink { key, name: from, mut rx, tx, socket } = link;
        let tx = Mutex::new(tx);
        let _ = socket.set_read_timeout(Some(SILENCE));
        let Ok(Note::Offer(mut offer)) = hear(&mut rx) else { return };
        for t in [&mut offer.maker, &mut offer.name, &mut offer.serial] { *t = clean(t) }
        let refuse = |w: Why| { let _ = locked(&tx).send(&note(&Note::End(w))); };
        let about = match describe(&offer.descriptors) {
            Ok(d) if (1..=6).contains(&offer.speed) => d,
            _ => { host.security(Level::Warning, "USB device refused", format!("{from} offered one with impossible descriptors")); return refuse(Why::BadDevice) }
        };
        let called = format!("{} ({:04X}:{:04X}) at {from}", title(&offer, &about), about.vendor, about.product);
        match self.driver.state() {
            DriverState::Missing => return refuse(Why::NoDriver),
            DriverState::Old => return refuse(Why::OldDriver),
            DriverState::Ready => {}
        }
        let lent = Arc::new(Lent {
            id: self.next.fetch_add(1, Relaxed), key, about, from, stage: Mutex::new(Stage::Asking), since: Instant::now(), answer: Mutex::default(), remembered: AtomicBool::new(false),
            count: Count::default(), stop: Mutex::default(), local: Mutex::default(), offer,
        });
        {
            let mut all = locked(&self.lent);
            if all.len() >= MAX_DEVICES { drop(all); return refuse(Why::TooMany) }
            all.push(lent.clone());
        }
        let r = match self.allow(host, &lent, &tx, &called) {
            Err(w) => w,
            Ok(()) => {
                *locked(&lent.stage) = Stage::Attaching;
                (host.notify)(Look::Change);
                relay(self, host, &lent, &mut rx, &tx, &socket, &called)
            }
        };
        let why = locked(&lent.stop).unwrap_or(r);
        refuse(why);
        drop_now(&socket);
        locked(&self.lent).retain(|l| l.id != lent.id);
        let fault = matches!(why, Why::Broken | Why::DriverFailed);
        host.note(if fault { Level::Warning } else { Level::Info }, "USB device disconnected", format!("{called}: {}", say(why)));
    }

    /// The owner of this PC decides about every device once: a strange one could pretend to be a keyboard.
    fn allow(&self, host: &Host, l: &Lent, tx: &Mutex<Tx<TcpStream>>, called: &str) -> Result<(), Why> {
        if locked(&self.allowed).iter().any(|a| a.is(&l.key, &l.about, &l.offer.serial) && a.covers(&l.about)) {
            l.remembered.store(true, Relaxed);
            return Ok(());
        }
        let (send, wait) = sync_channel(1);
        *locked(&l.answer) = Some((Instant::now(), send));
        (host.notify)(Look::Window);
        let _ = locked(tx).send(&note(&Note::Asking));
        let t = Instant::now();
        let answer = loop {
            match wait.recv_timeout(ALIVE) {
                Ok(a) => break Some(a),
                Err(_) if t.elapsed() > ASKING => break None,
                // The tablet may have given up meanwhile.
                Err(_) => if locked(tx).send(&note(&Note::Alive)).is_err() { break None },
            }
        };
        *locked(&l.answer) = None;
        host.security(if matches!(answer, Some(Answer::Once | Answer::Always)) { Level::Info } else { Level::Warning }, "USB device", format!("{called}: {}", match answer { Some(Answer::Always) => "allowed", Some(Answer::Once) => "allowed once", Some(Answer::Reject) => "rejected", None => "no answer" }));
        match answer {
            Some(Answer::Once) => Ok(()),
            Some(Answer::Always) => {
                let mut list = locked(&self.allowed);
                // A phone that changes its mode has other interfaces then. What was allowed before stays allowed.
                let mut kinds = l.about.classes();
                if let Some(i) = list.iter().position(|a| a.is(&l.key, &l.about, &l.offer.serial)) { kinds.extend(list.remove(i).kinds); }
                kinds.sort();
                kinds.dedup();
                list.push(Allowed { kinds, from: l.key, vendor: l.about.vendor, product: l.about.product, serial: l.offer.serial.clone(), name: title(&l.offer, &l.about), since: unix_now() });
                if let Err(e) = self.save(&list) { host.note(Level::Error, "USB", format!("The permission could not be saved: {e}")) }
                l.remembered.store(true, Relaxed);
                Ok(())
            }
            Some(Answer::Reject) => Err(Why::Declined),
            None => Err(Why::NoAnswer),
        }
    }
}

fn hear(rx: &mut lanremote_proto::secure::Rx<TcpStream>) -> io::Result<Note> {
    match usb::open(&rx.recv(usb::MAX_DESCRIPTORS + 4096)?)? { Envelope::Note(n) => Ok(n), _ => Err(io::ErrorKind::InvalidData.into()) }
}

/// Lets the driver in, and only the driver: whoever connects has to know the name that was made up a moment ago.
fn admit(l: &TcpListener, name: &str, lent: &Lent, failed: &AtomicBool) -> io::Result<TcpStream> {
    l.set_nonblocking(true)?;
    let t = Instant::now();
    loop {
        if t.elapsed() > ATTACH || failed.load(Relaxed) || locked(&lent.stop).is_some() { return Err(io::ErrorKind::TimedOut.into()) }
        let Ok((mut s, peer)) = l.accept() else { std::thread::sleep(Duration::from_millis(5)); continue };
        if !peer.ip().is_loopback() { continue }
        s.set_nonblocking(false)?;
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(Duration::from_secs(2)))?;
        match Opening::read(&mut s) {
            Ok(Opening::Import(n)) if n.len() == name.len() && n.bytes().zip(name.bytes()).fold(0, |a, (x, y)| a | (x ^ y)) == 0 => {
                s.write_all(&usb::imported(&lent.about, name, lent.offer.speed))?;
                s.set_read_timeout(None)?;
                return Ok(s);
            }
            Ok(Opening::Import(_)) => { let _ = s.write_all(&usb::NO_SUCH_DEVICE); }
            Ok(Opening::List) => { let _ = s.write_all(&usb::empty_list()); }
            Err(_) => {}
        }
    }
}

fn relay(u: &Usb, host: &Host, lent: &Arc<Lent>, rx: &mut lanremote_proto::secure::Rx<TcpStream>, tx: &Mutex<Tx<TcpStream>>, socket: &TcpStream, called: &str) -> Why {
    const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let name: String = random::<24>().map(|b| LETTERS[(b & 31) as usize] as char).iter().collect();
    let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) else { return Why::DriverFailed };
    let Ok(port) = listener.local_addr().map(|a| a.port()) else { return Why::DriverFailed };
    let (failed, over, done) = (AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false));
    let reason: Mutex<Option<Why>> = Mutex::default();
    // The device leaves Windows first, even if the tablet does not answer any more. Then the tablet hears why.
    let end = |w: Why| {
        let w = locked(&lent.stop).unwrap_or(w);
        lent.unplug();
        if over.swap(true, Relaxed) { return }
        *locked(&reason) = Some(w);
        let _ = locked(tx).send(&note(&Note::End(w)));
    };
    std::thread::scope(|t| {
        // Plugging in takes until Windows has read the descriptors, and for that the relay below must be running.
        t.spawn(|| {
            match u.driver.attach(port, &name) {
                Ok(()) if !over.load(Relaxed) => {
                    *locked(&lent.stage) = Stage::Attached;
                    let _ = locked(tx).send(&note(&Note::Attached));
                    host.note(Level::Info, "USB device connected", called);
                }
                Ok(()) => {}
                Err(e) => {
                    failed.store(true, Relaxed);
                    if !over.load(Relaxed) { host.note(Level::Error, "USB driver", format!("{called}: {e}")) }
                    end(Why::DriverFailed);
                }
            }
        });
        t.spawn(|| {
            let mut spoke = Instant::now();
            while !over.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(50));
                if spoke.elapsed() > ALIVE {
                    spoke = Instant::now();
                    if locked(tx).send(&note(&Note::Alive)).is_err() { end(Why::Broken) }
                }
            }
            // Closing at once could overtake the last message, so the tablet gets a moment to close its end.
            for _ in 0..50 { if !done.load(Relaxed) { std::thread::sleep(Duration::from_millis(20)) } }
            drop_now(socket);
        });
        let mut local = match admit(&listener, &name, lent, &failed) { Ok(s) => s, Err(_) => { done.store(true, Relaxed); return end(Why::DriverFailed) } };
        drop(listener);
        let (Ok(mut from_driver), Ok(copy)) = (local.try_clone(), local.try_clone()) else { done.store(true, Relaxed); return end(Why::DriverFailed) };
        *locked(&lent.local) = Some(copy);
        if locked(&lent.stop).is_some() { lent.unplug() }
        let ledger = Mutex::new(Ledger::default());
        let (ledger, end, count, over) = (&ledger, &end, &lent.count, &over);
        std::thread::scope(|t| {
            t.spawn(move || {
                let r = (|| -> io::Result<()> {
                    loop {
                        let c = Command::read(&mut from_driver)?;
                        {
                            let mut g = locked(ledger);
                            g.sent(&c)?;
                            count.open.store(g.open() as u32, Relaxed);
                        }
                        if let Command::Submit(s) = &c {
                            count.requests.fetch_add(1, Relaxed);
                            count.sent.fetch_add(s.data.len() as u64, Relaxed);
                        }
                        locked(tx).send(&usb::wrap(|v| c.write(v)))?;
                    }
                })();
                // The driver closes its end when the device is ejected or the driver is removed.
                end(if r.is_err_and(|e| e.kind() == io::ErrorKind::InvalidData) { Why::Broken } else { Why::Stopped });
            });
            let r = (|| -> io::Result<Why> {
                loop {
                    let m = rx.recv(usb::MAX_MESSAGE)?;
                    match usb::open(&m)? {
                        Envelope::Note(Note::Alive) => {}
                        Envelope::Note(Note::End(w)) => return Ok(w),
                        Envelope::Note(_) => return Err(io::ErrorKind::InvalidData.into()),
                        Envelope::Usb(_) if over.load(Relaxed) => {}
                        Envelope::Usb(b) => {
                            let r = Reply::parse(b)?;
                            {
                                let mut g = locked(ledger);
                                g.answered(&r)?;
                                count.open.store(g.open() as u32, Relaxed);
                            }
                            if let Reply::Done(d) = &r {
                                count.received.fetch_add(d.data.len() as u64, Relaxed);
                                if d.status != 0 { count.failed.fetch_add(1, Relaxed); }
                            }
                            if let Err(e) = local.write_all(b) { if over.load(Relaxed) { continue } return Err(io::Error::new(io::ErrorKind::BrokenPipe, e)) }
                        }
                    }
                }
            })();
            done.store(true, Relaxed);
            end(r.unwrap_or(Why::Broken));
        });
    });
    (host.notify)(Look::Change);
    let w = locked(&reason).unwrap_or(Why::Broken);
    w
}

// ---------------------------------------------------------------- words

fn title(o: &Offer, d: &Described) -> String {
    match (o.maker.as_str(), o.name.as_str()) {
        ("", "") => d.category().into(),
        ("", n) | (n, "") => n.into(),
        (m, n) if n.to_lowercase().starts_with(&m.to_lowercase()) => n.into(),
        (m, n) => format!("{m} {n}"),
    }
}
pub fn say(w: Why) -> &'static str {
    match w {
        Why::Declined => "not allowed",
        Why::NoAnswer => "nobody answered",
        Why::NoDriver => "the USB driver is not installed",
        Why::OldDriver => "the USB driver is too old",
        Why::DriverFailed => "the USB driver did not take it",
        Why::TooMany => "too many devices",
        Why::BadDevice => "its description is broken",
        Why::Broken => "the connection was lost",
        Why::Gone => "unplugged",
        Why::Stopped => "ended",
    }
}
fn interfaces(d: &Described) -> Vec<(u8, String, String)> {
    let class = |c: u8| match c { 1 => "Audio", 2 => "Communication", 3 => "Input (HID)", 6 => "Still image", 7 => "Printer", 8 => "Mass storage", 9 => "Hub", 10 => "Data", 11 => "Smart card", 14 => "Video", 0xe0 => "Wireless", 0xfe => "Application", 0xff => "Vendor", _ => "Other" };
    let mut v: Vec<(u8, String, String)> = Vec::new();
    for c in d.configurations.iter().take(1) {
        for n in c.numbers() {
            // The setting with the most endpoints says what the interface can do.
            let Some(i) = c.interfaces.iter().filter(|i| i.number == n).max_by_key(|i| i.endpoints.len()) else { continue };
            let e: Vec<String> = i.endpoints.iter().map(|e| format!("{:02X} {}", e.address, match e.kind { Kind::Bulk => "bulk", Kind::Interrupt => "interrupt", Kind::Isochronous => "isochronous", Kind::Control => "control" })).collect();
            v.push((n, class(i.class).into(), if e.is_empty() { "none".into() } else { e.join(", ") }));
        }
    }
    v
}

// ---------------------------------------------------------------- usbip-win2

struct Installed;

/// Where its setup put the program, and its version.
fn installed() -> Option<(PathBuf, String)> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let key = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{199505b0-b93d-4521-a8c7-897818e0205a}_is1");
    let text = |name: &str| unsafe {
        let (mut b, mut n) = ([0u16; 600], 1200);
        let name = HSTRING::from(name);
        RegGetValueW(HKEY_LOCAL_MACHINE, key, PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).is_ok().then(|| String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
    };
    let exe = PathBuf::from(text("InstallLocation")?).join("usbip.exe");
    exe.is_file().then(|| (exe, text("DisplayVersion").unwrap_or_default()))
}
fn recent(version: &str) -> bool {
    let mut p = version.split('.').map(|x| x.parse::<u32>().unwrap_or(0));
    (p.next().unwrap_or(0), p.next().unwrap_or(0), p.next().unwrap_or(0)) >= OLDEST
}

impl Driver for Installed {
    fn state(&self) -> DriverState {
        const CONTROLLER: windows::core::GUID = windows::core::GUID::from_u128(0xB4030C06_DC5F_4FCC_87EB_E5515A0935C0);
        match installed() {
            None => DriverState::Missing,
            Some((_, v)) if !recent(&v) => DriverState::Old,
            Some(_) if crate::stream::pad::interface(&CONTROLLER).is_none() => DriverState::Missing,
            Some(_) => DriverState::Ready,
        }
    }
    fn attach(&self, port: u16, name: &str) -> io::Result<()> {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        let (exe, _) = installed().ok_or(io::ErrorKind::NotFound)?;
        // Without --once it would go on trying for ever after the device is gone.
        let mut c = Command::new(exe).args(["--tcp-port", &port.to_string(), "attach", "--remote", "127.0.0.1", "--bus-id", name, "--once", "--receive-mode", "low-latency"])
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).creation_flags(0x0800_0000).spawn()?;
        let t = Instant::now();
        let status = loop {
            if let Some(s) = c.try_wait()? { break s }
            if t.elapsed() > ATTACH {
                let _ = c.kill();
                let _ = c.wait();
                return Err(io::Error::new(io::ErrorKind::TimedOut, "no answer in time"));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        if status.success() { return Ok(()) }
        let mut said = Vec::new();
        if let Some(e) = c.stderr.as_mut() { let _ = io::Read::read_to_end(&mut io::Read::take(e, 2000), &mut said); }
        Err(io::Error::other(clean(&String::from_utf8_lossy(&said))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_are_compared_as_numbers() {
        for (v, ok) in [("0.9.8.1", true), ("0.9.10", true), ("1.0", true), ("0.9.7.8", false), ("", false), ("x", false)] { assert_eq!(recent(v), ok, "{v}") }
    }
    #[test]
    fn names_are_not_said_twice() {
        let d = Described::default();
        let t = |m: &str, n: &str| title(&Offer { maker: m.into(), name: n.into(), ..Default::default() }, &d);
        assert_eq!((t("SanDisk", "Ultra"), t("Apple Inc.", "iPhone"), t("Logitech", "Logitech USB Mouse"), t("", "")), ("SanDisk Ultra".into(), "Apple Inc. iPhone".into(), "Logitech USB Mouse".into(), "Other device".into()));
    }
}
