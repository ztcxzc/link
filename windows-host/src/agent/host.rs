// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Accepts, identifies and authorises clients, and runs their sessions through the stream worker.

use super::display::Fitter;
use super::store::{unix_now, Device, PastSession, Permissions, Store};
use crate::ipc::{self, FromWorker, Job, ToWorker};
use crate::view::Sample;
use lanremote_proto::choose::Maker;
use lanremote_proto::control::*;
use crate::stream::probe::Found;
use lanremote_proto::secure::{self, handshake, pairing_code, Pairing, PublicKey, Rx, Secured, Tx};
use lanremote_proto::PROTOCOL_VERSION;
use std::collections::VecDeque;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

type R = Rx<TcpStream>;
type W = Tx<TcpStream>;
pub type ToPipe = Box<dyn io::Write + Send>;

pub const CODE_LIFE: Duration = Duration::from_secs(300);
pub const APPROVAL_LIFE: Duration = Duration::from_secs(30);
const CODE_TRIES: u8 = 3;
/// How often strangers may make a code appear by themselves, within ten minutes.
const MAX_INVITES: usize = 5;
const MAX_CONNECTIONS: u32 = 12 + lanremote_proto::usb::MAX_DEVICES as u32;
/// Connections that have not shown a paired key yet. The oldest makes room for the next, so that
/// nobody can lock a paired tablet out by holding all of them.
const MAX_STRANGERS: usize = 4;
/// How long the display keeps the shape of a tablet that dropped out.
const AWAY: Duration = Duration::from_secs(45);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Level {
    Info,
    Warning,
    Error,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    /// Counts up; lets a reader ask for what is new.
    pub id: u32,
    pub time_ms: u64,
    pub level: Level,
    pub security: bool,
    pub event: String,
    pub detail: String,
}

/// What the owner should see now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look {
    /// Whatever is open is out of date.
    Change,
    /// The window, because it asks something.
    Window,
    /// The code an unknown device needs.
    Code,
}

/// Codes that appear because an unknown device connected. Nobody has to look for one, and still
/// nobody can guess: all of them together allow three wrong tries until the owner makes a new one.
#[derive(Default)]
struct Invites {
    shown: VecDeque<Instant>,
    wrong: u8,
    who: Option<String>,
}

struct Code {
    digits: String,
    made: Instant,
    tries: u8,
}

pub struct Approval {
    pub name: String,
    pub address: String,
    pub key: PublicKey,
    pub since: Instant,
    answer: SyncSender<Answer>,
}
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Answer {
    Reject,
    Once,
    Always,
}

pub struct Live {
    pub key: PublicKey,
    pub name: String,
    pub address: IpAddr,
    pub since: Instant,
    pub started: u64,
    pub stream: Option<Stream>,
    pub host: HostStats,
    pub client: ClientStats,
    /// Ended from this PC, so nobody is expected back.
    ended_here: bool,
    pub silent_since: Option<Instant>,
    pub fallback: Option<String>,
    /// What makes the video, for people.
    pub encoder: String,
    pub bytes: u64,
    /// In force now, and what the tablet asked for.
    pub settings: StreamSettings,
    wanted: StreamSettings,
    /// What the tablet wants for games; older versions of it say nothing.
    pub gaming: Option<GamingWishes>,
    /// The game that has the gaming profile now. Empty if it has no name.
    pub playing: Option<String>,
    /// The last second of it, here and on the tablet.
    pub timing: Option<(HostTiming, ClientTiming)>,
    pub screen: Screen,
    pub permissions: Permissions,
    rtt: (u64, u32),
    tx: Arc<Mutex<W>>,
    socket: TcpStream,
    to_worker: Arc<Mutex<ToPipe>>,
    id: u32,
}

pub struct Host {
    pub store: Mutex<Store>,
    pub paused: AtomicBool,
    pub approval: Mutex<Option<Approval>>,
    pub live: Mutex<Option<Live>>,
    pub log: Mutex<VecDeque<Entry>>,
    code: Mutex<Option<Code>>,
    invites: Mutex<Invites>,
    /// Name of the device paired last, until the next code.
    pub fresh: Mutex<Option<String>>,
    recent: Mutex<Option<(PublicKey, Instant)>>,
    pub tested: Mutex<Option<Tested>>,
    /// The last half hour of measurements, one per second.
    pub samples: Mutex<VecDeque<Sample>>,
    connections: AtomicU32,
    strangers: Mutex<Vec<(SocketAddr, TcpStream)>>,
    next_id: AtomicU32,
    fitter: Mutex<Fitter>,
    /// When to give the display its own shape back, if the tablet stays away.
    unfit: Mutex<Option<Instant>>,
    worker: PathBuf,
    pub usb: super::usb::Usb,
    /// Tells the tray and window that something changed.
    pub notify: Box<dyn Fn(Look) + Send + Sync>,
    /// Text copied on the tablet.
    pub clipboard_in: Box<dyn Fn(String) + Send + Sync>,
    /// Takes over an authorised file connection.
    pub files_in: Box<dyn Fn(FileLink) + Send + Sync>,
}

/// The last network test a tablet ran.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Tested {
    pub time: u64,
    pub device: String,
    pub result: TestResult,
    pub points: Vec<u32>,
}

pub struct FileLink {
    pub key: PublicKey,
    pub name: String,
    pub rx: R,
    pub tx: W,
    pub socket: TcpStream,
}

pub fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // The data stays usable even if some thread panicked while holding it.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Private, link-local and loopback addresses only: the host never talks to the internet.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_link_local() || a.is_loopback(),
        IpAddr::V6(a) => a.to_ipv4_mapped().map_or(a.is_loopback() || (a.segments()[0] & 0xffc0) == 0xfe80 || (a.segments()[0] & 0xfe00) == 0xfc00, |v| is_local(IpAddr::V4(v))),
    }
}

fn say(tx: &Mutex<W>, m: &ToClient) -> io::Result<()> {
    locked(tx).send(&encode(m))
}
fn hear(rx: &mut R) -> io::Result<ToHost> {
    decode(&rx.recv(MAX_MESSAGE)?).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
pub fn pc_name() -> String {
    // The environment only has the name in capitals.
    use windows::Win32::System::SystemInformation::{ComputerNamePhysicalDnsHostname, GetComputerNameExW};
    let mut b = [0u16; 256];
    let mut n = b.len() as u32;
    let ok = unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, Some(windows::core::PWSTR(b.as_mut_ptr())), &mut n) };
    match ok { Ok(()) if n > 0 => String::from_utf16_lossy(&b[..n as usize]), _ => std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".into()) }
}

impl Host {
    pub fn new(store: Store, worker: PathBuf) -> Self {
        Self {
            usb: super::usb::Usb::new(store.folder()),
            fitter: Mutex::new(Fitter::new(store.folder())),
            unfit: Mutex::default(),
            store: Mutex::new(store),
            paused: AtomicBool::new(false),
            approval: Mutex::default(),
            live: Mutex::default(),
            log: Mutex::default(),
            code: Mutex::default(),
            invites: Mutex::default(),
            fresh: Mutex::default(),
            recent: Mutex::default(),
            tested: Mutex::default(),
            samples: Mutex::default(),
            connections: AtomicU32::new(0),
            strangers: Mutex::default(),
            next_id: AtomicU32::new(1),
            worker,
            notify: Box::new(|_| {}),
            clipboard_in: Box::new(|_| {}),
            files_in: Box::new(|_| {}),
        }
    }

    pub fn note(&self, level: Level, event: &str, detail: impl Into<String>) {
        self.write_log(level, false, event, detail.into());
    }
    pub fn security(&self, level: Level, event: &str, detail: impl Into<String>) {
        self.write_log(level, true, event, detail.into());
    }
    fn write_log(&self, level: Level, security: bool, event: &str, detail: String) {
        let time_ms = now_ms();
        let mut l = locked(&self.log);
        let id = l.back().map_or(1, |e| e.id + 1);
        if l.len() >= 200 {
            l.pop_front();
        }
        l.push_back(Entry { id, time_ms, level, security, event: event.into(), detail });
        drop(l);
        (self.notify)(Look::Change);
    }

    // ---------------------------------------------------------------- pairing code

    /// Makes a new code because the owner wants one. The previous one stops working.
    pub fn new_code(&self) -> String {
        *locked(&self.invites) = Invites::default();
        self.renew_code().unwrap_or_default()
    }
    /// Makes the next code without forgiving wrong tries. `None` after too many of them.
    pub fn renew_code(&self) -> Option<String> { self.make_code(false) }
    fn make_code(&self, keep: bool) -> Option<String> {
        let tries = CODE_TRIES.saturating_sub(locked(&self.invites).wrong);
        if tries == 0 { return None }
        let digits = {
            let mut c = locked(&self.code);
            // One that has been read already must not change.
            if let Some(old) = c.as_ref().filter(|c| keep && c.made.elapsed() < CODE_LIFE) { return Some(old.digits.clone()) }
            c.insert(Code { digits: pairing_code(), made: Instant::now(), tries }).digits.clone()
        };
        *locked(&self.fresh) = None;
        (self.notify)(Look::Change);
        Some(digits)
    }
    /// An unknown device wants to connect: its code appears by itself.
    fn invite(&self, who: &str) {
        {
            let mut i = locked(&self.invites);
            while i.shown.front().is_some_and(|t| t.elapsed() > Duration::from_secs(600)) { i.shown.pop_front(); }
            if i.shown.len() >= MAX_INVITES || i.wrong >= CODE_TRIES { return }
            i.shown.push_back(Instant::now());
            i.who = Some(who.into());
        }
        if self.make_code(true).is_some() { (self.notify)(Look::Code) }
    }
    /// The device that made the code appear, and whether wrong tries have used it up.
    pub fn invited(&self) -> (Option<String>, bool) {
        let i = locked(&self.invites);
        (i.who.clone(), i.wrong >= CODE_TRIES)
    }
    pub fn cancel_code(&self) {
        *locked(&self.code) = None;
        locked(&self.invites).who = None;
    }
    /// The active code and the seconds it has left.
    pub fn code(&self) -> Option<(String, u32)> {
        let c = locked(&self.code);
        let c = c.as_ref()?;
        let left = CODE_LIFE.checked_sub(c.made.elapsed())?;
        Some((c.digits.clone(), left.as_secs() as u32))
    }
    /// Takes one attempt. Counted before the answer is known, so breaking off early gains nothing.
    fn use_code(&self) -> Result<(String, u8), Refusal> {
        let mut g = locked(&self.code);
        let c = g.as_mut().ok_or(Refusal::PairingOff)?;
        if c.made.elapsed() > CODE_LIFE {
            *g = None;
            return Err(Refusal::CodeExpired);
        }
        c.tries -= 1;
        let r = (c.digits.clone(), c.tries);
        if c.tries == 0 {
            *g = None;
        }
        Ok(r)
    }

    // ---------------------------------------------------------------- connections

    pub fn listen(self: &Arc<Self>, listener: TcpListener) {
        for s in listener.incoming() {
            let Ok(s) = s else {
                thread::sleep(Duration::from_millis(200));
                continue;
            };
            let Ok(peer) = s.peer_addr() else { continue };
            if !is_local(peer.ip()) || self.paused.load(Relaxed) || self.connections.load(Relaxed) >= MAX_CONNECTIONS {
                continue;
            }
            let wanted = locked(&self.store).settings().interface.clone();
            if !wanted.is_empty() && s.local_addr().map_or(true, |a| a.ip().to_string() != wanted) {
                continue;
            }
            if let Ok(copy) = s.try_clone() {
                let mut l = locked(&self.strangers);
                l.push((peer, copy));
                if l.len() > MAX_STRANGERS {
                    drop_now(&l.remove(0).1);
                }
            }
            self.connections.fetch_add(1, Relaxed);
            let me = self.clone();
            let r = thread::Builder::new().stack_size(256 << 10).spawn(move || {
                if let Err(e) = me.serve(s, peer) {
                    // Port scans and dropped connections are not worth more than a line.
                    if e.kind() == io::ErrorKind::InvalidData {
                        me.security(Level::Warning, "Connection refused", format!("{}: {e}", peer.ip()));
                    }
                }
                me.known(peer);
                me.connections.fetch_sub(1, Relaxed);
            });
            if r.is_err() {
                self.connections.fetch_sub(1, Relaxed);
            }
        }
    }

    fn known(&self, peer: SocketAddr) {
        locked(&self.strangers).retain(|(p, _)| *p != peer);
    }

    fn serve(self: &Arc<Self>, mut s: TcpStream, peer: SocketAddr) -> io::Result<()> {
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(Duration::from_secs(8)))?;
        s.set_write_timeout(Some(Duration::from_secs(5)))?;
        let me = locked(&self.store).identity();
        let sec: Secured = handshake(&mut s, &me, false)?;
        let (key, binding) = (sec.peer, sec.binding);
        let (mut rx, mut tx) = sec.split(s.try_clone()?, s.try_clone()?);
        let hello: Hello = decode(&rx.recv(4096)?).ok_or(io::ErrorKind::InvalidData)?;
        tx.send(&encode(&Hello { version: PROTOCOL_VERSION, name: pc_name(), model: "Windows".into() }))?;
        if hello.version != PROTOCOL_VERSION {
            return Ok(());
        }
        let clean = |t: &str| t.chars().filter(|c| !c.is_control()).take(40).collect::<String>();
        let (name, model) = (clean(&hello.name), clean(&hello.model));
        // Some tablets are called " ." or nothing at all.
        let name = if name.chars().any(char::is_alphanumeric) { name.trim().to_string() } else { model.clone() };
        let (purpose, introduce) = match hear(&mut rx)? {
            ToHost::Open(p) => (p, false),
            ToHost::Introduce(p) => (p, true),
            _ => return Err(io::ErrorKind::InvalidData.into()),
        };
        let tx = Arc::new(Mutex::new(tx));

        if introduce || locked(&self.store).device(&key).is_none() {
            say(&tx, &ToClient::Refused(Refusal::NotPaired))?;
            self.invite(&name);
            rx.get_ref().set_read_timeout(Some(CODE_LIFE))?;
            self.pair(&mut rx, &tx, key, &me.public, &binding, (&name, &model), peer)?;
            rx.get_ref().set_read_timeout(Some(Duration::from_secs(8)))?;
            self.known(peer);
        } else {
            self.known(peer);
            match self.authorise(&key, &name, peer, &tx)? {
                None => say(&tx, &ToClient::Welcome(self.info(s.local_addr()?.ip())))?,
                Some(r) => {
                    self.security(Level::Warning, "Connection refused", format!("{name} ({}): {r:?}", peer.ip()));
                    return say(&tx, &ToClient::Refused(r));
                }
            }
        }
        let _ = locked(&self.store).update(&key, |d| {
            d.last_seen = unix_now();
            d.address = peer.ip().to_string();
            d.name = name.clone();
        });
        let permissions = locked(&self.store).device(&key).map(|d| d.permissions).ok_or(io::ErrorKind::PermissionDenied)?;
        match purpose {
            Purpose::Files if permissions.files => {
                let tx = Arc::into_inner(tx).ok_or(io::ErrorKind::Other)?.into_inner().unwrap_or_else(|e| e.into_inner());
                (self.files_in)(FileLink { key, name, rx, tx, socket: s });
                Ok(())
            }
            // A USB device can be a keyboard, so it takes the same permission as controlling the PC.
            Purpose::Usb if permissions.control => {
                let tx = Arc::into_inner(tx).ok_or(io::ErrorKind::Other)?.into_inner().unwrap_or_else(|e| e.into_inner());
                self.usb.serve(self, FileLink { key, name, rx, tx, socket: s });
                Ok(())
            }
            Purpose::Test => {
                let mut tx = Arc::into_inner(tx).ok_or(io::ErrorKind::Other)?.into_inner().unwrap_or_else(|e| e.into_inner());
                super::nettest::serve(self, &mut rx, &mut tx, &s, &name)
            }
            Purpose::Session if permissions.view => self.session(rx, tx, s, key, name, peer, permissions),
            _ => say(&tx, &ToClient::Refused(Refusal::Declined)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pair(&self, rx: &mut R, tx: &Mutex<W>, key: PublicKey, me: &PublicKey, binding: &[u8; 32], (name, model): (&str, &str), peer: SocketAddr) -> io::Result<()> {
        loop {
            let ToHost::PairStart { spake } = hear(rx)? else { return Err(io::ErrorKind::InvalidData.into()) };
            let (digits, left) = match self.use_code() {
                Ok(c) => c,
                Err(r) => {
                    say(tx, &ToClient::Refused(r))?;
                    continue;
                }
            };
            let (p, m) = Pairing::new(&digits, false, &key, me, binding);
            let proof = p.finish(&spake).ok_or(io::ErrorKind::InvalidData)?;
            say(tx, &ToClient::PairReply { spake: m })?;
            let ToHost::PairConfirm { mac } = hear(rx)? else { return Err(io::ErrorKind::InvalidData.into()) };
            if !proof.check(true, &mac) {
                locked(&self.invites).wrong += 1;
                self.security(Level::Warning, "Wrong pairing code", format!("{name} ({}), {left} tries left", peer.ip()));
                say(tx, &ToClient::Refused(Refusal::WrongCode { attempts_left: left }))?;
                continue;
            }
            self.cancel_code();
            *locked(&self.invites) = Invites::default();
            let now = unix_now();
            // A tablet that forgot this PC gets back what the owner had set for it.
            let old = locked(&self.store).device(&key).cloned();
            let (permissions, history) = old.map(|d| (d.permissions, d.history)).unwrap_or_default();
            locked(&self.store).add(Device {
                key,
                name: name.into(),
                model: model.into(),
                address: peer.ip().to_string(),
                paired: now,
                last_seen: now,
                trusted: true,
                permissions,
                screen: Screen::default(),
                history,
            })?;
            *locked(&self.fresh) = Some(name.into());
            self.security(Level::Info, "Device paired", format!("{name} ({})", peer.ip()));
            return say(tx, &ToClient::Paired { mac: proof.mac(false) });
        }
    }

    /// `None` means allowed.
    fn authorise(&self, key: &PublicKey, name: &str, peer: SocketAddr, tx: &Mutex<W>) -> io::Result<Option<Refusal>> {
        let (trusted, ask) = {
            let s = locked(&self.store);
            (s.device(key).is_some_and(|d| d.trusted), s.settings().ask_always)
        };
        // Coming back shortly after the Wi-Fi dropped is still the same visit.
        let returning = locked(&self.recent).is_some_and(|(k, t)| k == *key && t.elapsed() < Duration::from_secs(600))
            || locked(&self.live).as_ref().is_some_and(|l| l.key == *key);
        if (trusted && !ask) || returning {
            return Ok(None);
        }
        let (send, wait) = sync_channel(1);
        {
            let mut a = locked(&self.approval);
            if a.is_some() {
                return Ok(Some(Refusal::Busy));
            }
            *a = Some(Approval { name: name.into(), address: peer.ip().to_string(), key: *key, since: Instant::now(), answer: send });
        }
        (self.notify)(Look::Window);
        let said = say(tx, &ToClient::Asking);
        let answer = wait.recv_timeout(APPROVAL_LIFE);
        *locked(&self.approval) = None;
        (self.notify)(Look::Change);
        said?;
        let r = match answer {
            Ok(Answer::Always) => { let _ = locked(&self.store).update(key, |d| d.trusted = true); None }
            Ok(Answer::Once) => None,
            Ok(Answer::Reject) => Some(Refusal::Declined),
            Err(_) => Some(Refusal::NoAnswer),
        };
        self.security(if r.is_none() { Level::Info } else { Level::Warning }, "Approval prompt", format!("{name} ({}): {}", peer.ip(), match r { None => "allowed", Some(Refusal::NoAnswer) => "no answer", _ => "rejected" }));
        Ok(r)
    }
    fn info(&self, local: IpAddr) -> HostInfo {
        let a = super::discovery::adapters().into_iter().find(|a| IpAddr::V4(a.address) == local);
        HostInfo {
            folder: locked(&self.store).settings().receive_dir.display().to_string(),
            wireless: a.as_ref().is_some_and(|a| a.wireless),
            link_mbps: a.map_or(0, |a| a.mbps),
            gaming: true,
            adapts: true,
            pads: 1 + crate::stream::pad::possible() as u8,
            usb: self.usb.driver.state().code(),
        }
    }
    pub fn answer(&self, a: Answer) {
        if let Some(p) = locked(&self.approval).as_ref() {
            let _ = p.answer.try_send(a);
        }
    }

    // ---------------------------------------------------------------- session

    /// The stream worker, able to show the lock screen if the user has allowed that.
    fn spawn_worker(&self) -> io::Result<(Option<Child>, ToPipe, Box<dyn io::Read + Send>)> {
        use std::os::windows::process::CommandExt;
        if crate::setup::installed() && crate::helper::enabled() {
            match crate::helper::worker() {
                Ok((to, from)) => return Ok((None, Box::new(to), Box::new(from))),
                Err(e) => self.note(Level::Warning, "Lock screen access", format!("Not available in this session: {e}")),
            }
        }
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new(&self.worker).arg("--stream").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW).spawn().map(|mut c| {
            let (to, from) = (c.stdin.take().unwrap(), c.stdout.take().unwrap());
            (Some(c), Box::new(to) as ToPipe, Box::new(from) as _)
        })
    }

    /// Lets a process of its own find out what the graphics chip encodes, if that is not known yet. Blocks for some seconds.
    pub fn probe(&self) {
        use std::os::windows::process::CommandExt;
        let (folder, display) = { let s = locked(&self.store); (s.folder().to_path_buf(), s.settings().display.clone()) };
        let Ok(mut c) = Command::new(&self.worker).arg("--probe").arg(folder).arg(display).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn() else { return };
        let from = c.stdout.take();
        // A driver that hangs must not leave it behind for ever.
        let end = Instant::now() + Duration::from_secs(40);
        while matches!(c.try_wait(), Ok(None)) && Instant::now() < end { thread::sleep(Duration::from_millis(200)) }
        let _ = c.kill();
        let _ = c.wait();
        if let Some(l) = from.and_then(|mut f| ipc::recv::<Vec<Maker>>(&mut f).ok()) {
            let t: Vec<_> = l.iter().map(|m| format!("{} {:.1} ms", m.name, m.encode_us as f32 / 1000.0)).collect();
            self.note(Level::Info, "Encoders tried", if t.is_empty() { "None in the graphics chip works; the processor will do it".into() } else { format!("{} at 1920 x 1080", t.join("; ")) });
        }
    }

    /// What the tablet asked for, within the limits set on this PC.
    fn limited(&self, mut s: StreamSettings, screen: Screen) -> StreamSettings {
        let st = locked(&self.store);
        let set = st.settings();
        if set.profile != 0 {
            s = set.stream;
        }
        // Only games may use this one, and they have settings of their own.
        if s.codec == Codec::Av1 { s.codec = Codec::Hevc }
        s.max_bitrate_mbps = s.max_bitrate_mbps.clamp(5, 200);
        s.max_width = s.max_width.clamp(320, 4096);
        s.max_height = s.max_height.clamp(240, 4096);
        // More pictures than the tablet can show would only cost power.
        s.fps = s.fps.min(if screen.hz == 0 { 120 } else { screen.hz.max(30) }).clamp(15, 120);
        // 3 leaves the choice to whoever chose the rest.
        s.preset = if set.preset < 3 { set.preset } else { s.preset.min(2) };
        s
    }

    /// The same for games. Their data rate has its own limit, so that the one above stays what it is.
    fn limited_game(&self, mut g: GamingWishes, screen: Screen) -> GamingWishes {
        g.max_bitrate_mbps = g.max_bitrate_mbps.clamp(5, 500);
        g.max_width = g.max_width.clamp(320, 4096);
        g.max_height = g.max_height.clamp(240, 4096);
        g.fps = g.fps.min(if screen.hz == 0 { 120 } else { screen.hz.max(30) }).clamp(30, 240);
        g.preset = g.preset.min(2);
        g.decoders.truncate(16);
        g
    }

    #[allow(clippy::too_many_arguments)]
    fn session(self: &Arc<Self>, mut rx: R, tx: Arc<Mutex<W>>, s: TcpStream, key: PublicKey, name: String, peer: SocketAddr, permissions: Permissions) -> io::Result<()> {
        let (wanted, mut screen, video_port, input_port, mut decoders) = loop {
            match hear(&mut rx)? {
                ToHost::Start { settings, screen, video_port, input_port, decoders } => break (settings, screen, video_port, input_port, decoders),
                ToHost::Ping => say(&tx, &ToClient::Pong)?,
                _ => return Err(io::ErrorKind::InvalidData.into()),
            }
        };
        // The same tablet coming back replaces its own dead session; another one has to wait.
        let old = {
            let l = locked(&self.live);
            l.as_ref().map(|l| Ok::<_, io::Error>((l.key == key, l.socket.try_clone()?))).transpose()?
        };
        let old = match old {
            Some((false, _)) => return say(&tx, &ToClient::Refused(Refusal::Busy)),
            Some((true, s)) => Some(s),
            None => None,
        };
        if let Some(o) = old {
            let _ = o.shutdown(Shutdown::Both);
            let t = Instant::now();
            while locked(&self.live).is_some() && t.elapsed() < Duration::from_secs(3) {
                thread::sleep(Duration::from_millis(20));
            }
        }
        decoders.truncate(16);
        let settings = self.limited(wanted, screen);
        let _ = locked(&self.store).update(&key, |d| d.screen = screen);
        self.fit(Some(screen));
        let keys = MediaKeys { video: secure::random(), input_up: secure::random(), input_down: secure::random() };
        let (child, stdin, mut stdout) = self.spawn_worker()?;
        let to_worker = Arc::new(Mutex::new(stdin));
        let (awake, display, found) = {
            let s = locked(&self.store);
            (s.settings().awake, s.settings().display.clone(), Found::read(s.folder()))
        };
        ipc::send(&mut *locked(&to_worker), &Job { client: peer.ip(), video_port, input_port, keys: keys.clone(), settings, display, control: permissions.control, awake, decoders, found })?;
        let id = self.next_id.fetch_add(1, Relaxed);
        *locked(&self.live) = Some(Live {
            key, name: name.clone(), address: peer.ip(), since: Instant::now(), started: unix_now(), stream: None,
            host: HostStats::default(), client: ClientStats::default(), silent_since: None, ended_here: false, fallback: None, encoder: String::new(), bytes: 0, gaming: None, playing: None, timing: None, settings, wanted, screen, permissions,
            rtt: (0, 0), tx: tx.clone(), socket: s.try_clone()?, to_worker: to_worker.clone(), id,
        });
        (self.notify)(Look::Change);

        let (me, tx2, s2, name2) = (self.clone(), tx.clone(), s.try_clone()?, name.clone());
        let from_worker = thread::Builder::new().stack_size(128 << 10).spawn(move || {
            let mut why = EndReason::EncoderFailed;
            while let Ok(m) = ipc::recv::<FromWorker>(&mut stdout) {
                let ok = match m {
                    FromWorker::Started(stream, encoder) => {
                        me.with_live(id, |l| (l.stream, l.encoder) = (Some(stream), encoder.clone()));
                        me.note(Level::Info, "Session started", format!("{name2} connected from {}, {}x{} at {} fps, {encoder}", peer.ip(), stream.width, stream.height, stream.fps));
                        say(&tx2, &ToClient::Started { keys: keys.clone(), stream })
                    }
                    FromWorker::Changed(stream, encoder) => {
                        me.with_live(id, |l| (l.stream, l.encoder) = (Some(stream), encoder.clone()));
                        me.note(Level::Info, "Picture changed", format!("{}x{} at {} fps, {encoder}", stream.width, stream.height, stream.fps));
                        say(&tx2, &ToClient::Changed(stream))
                    }
                    FromWorker::Cursor { id, width, height, hot_x, hot_y, rgba } => say(&tx2, &ToClient::CursorShape { id, width, height, hot_x, hot_y, rgba }),
                    FromWorker::Stats(h) => {
                        let (mut before, mut playing) = (0, false);
                        let mut now = None;
                        me.with_live(id, |l| {
                            now = Some(l.client);
                            (before, playing) = (l.host.target_kbps, l.playing.is_some());
                            l.host = h;
                            l.bytes += h.bitrate_kbps as u64 * 1000 / 8 / 2; // one report every half second
                        });
                        if let Some(client) = now {
                            me.sample(h, client);
                        }
                        // A game's rate moves all the time, and the diagnostics page shows it.
                        if before != 0 && before.abs_diff(h.target_kbps) * 10 > before && !playing {
                            me.note(Level::Info, "Bitrate adjusted", format!("Target set to {} Mbps", h.target_kbps / 1000));
                        }
                        say(&tx2, &ToClient::Stats(h))
                    }
                    FromWorker::Playing(game) => {
                        me.with_live(id, |l| (l.playing, l.timing) = (game.clone(), None));
                        match &game {
                            Some(n) if n.is_empty() => me.note(Level::Info, "Gaming Mode", "On"),
                            Some(n) => me.note(Level::Info, "Gaming Mode", format!("On for {n}")),
                            None => me.note(Level::Info, "Gaming Mode", "Off"),
                        }
                        say(&tx2, &ToClient::Playing(game))
                    }
                    FromWorker::Timing(t) => {
                        me.with_live(id, |l| l.timing = Some((t, l.timing.map_or_else(Default::default, |x| x.1))));
                        say(&tx2, &ToClient::Timing(t))
                    }
                    FromWorker::Silent(q) => {
                        me.with_live(id, |l| l.silent_since = q.then(Instant::now));
                        if q { me.note(Level::Warning, "Device not answering", format!("No input packets from {} for 1.5 s", peer.ip())) } else { me.note(Level::Info, "Device is back", "") }
                        Ok(())
                    }
                    FromWorker::Notice(t) => {
                        if t.contains("unavailable, using") || t.contains("the processor does it") {
                            me.with_live(id, |l| l.fallback = Some(t.clone()));
                        }
                        me.note(Level::Warning, "Encoder", t);
                        Ok(())
                    }
                    FromWorker::Ended(r, text) => {
                        why = r;
                        if !text.is_empty() {
                            me.note(Level::Error, "Stream stopped", text);
                        }
                        break;
                    }
                };
                if ok.is_err() {
                    break;
                }
            }
            let _ = say(&tx2, &ToClient::Ended(why));
            let _ = s2.shutdown(Shutdown::Both);
        });

        let expiry = locked(&self.store).settings().expiry_hours;
        let end = Instant::now() + Duration::from_secs(if expiry == 0 { 10 * 365 * 86400 } else { expiry as u64 * 3600 });
        let work = |m| ipc::send(&mut *locked(&to_worker), &m);
        // The client sends something at least every two seconds; the read timeout notices its absence.
        let result = loop {
            if Instant::now() > end {
                let _ = say(&tx, &ToClient::Ended(EndReason::Timeout));
                break Ok(());
            }
            let r = match hear(&mut rx) {
                Err(e) => break Err(e),
                Ok(ToHost::Stop) => break Ok(()),
                Ok(ToHost::Ping) => say(&tx, &ToClient::Pong),
                Ok(ToHost::Keyframe) => work(ToWorker::Keyframe),
                Ok(ToHost::Resend { frame, missing }) => work(ToWorker::Resend { frame, missing }),
                Ok(ToHost::Stats(c)) => {
                    self.with_live(id, |l| {
                        l.client = c;
                        l.rtt = (l.rtt.0 + c.rtt_us as u64, l.rtt.1 + 1);
                    });
                    work(ToWorker::Stats(c))
                }
                Ok(ToHost::Change(n)) => {
                    self.with_live(id, |l| l.wanted = n);
                    let n = self.limited(n, screen);
                    self.with_live(id, |l| l.settings = n);
                    work(ToWorker::Change(n))
                }
                Ok(ToHost::Gaming(g)) => {
                    let g = self.limited_game(g, screen);
                    self.with_live(id, |l| l.gaming = Some(g.clone()));
                    work(ToWorker::Gaming(g))
                }
                Ok(ToHost::Device { screen: new, mut decoders }) => {
                    decoders.truncate(16);
                    if new != screen {
                        screen = new;
                        let _ = locked(&self.store).update(&key, |d| d.screen = new);
                        self.with_live(id, |l| l.screen = new);
                        // A driver can take seconds for another size, and the picture must go on meanwhile.
                        let me = self.clone();
                        let _ = thread::Builder::new().stack_size(128 << 10).spawn(move || {
                            if locked(&me.live).as_ref().is_some_and(|l| l.id == id) { me.fit(Some(new)) }
                        });
                    }
                    work(ToWorker::Decoders(decoders))
                }
                Ok(ToHost::Played(t)) => {
                    self.with_live(id, |l| if let Some(x) = &mut l.timing { x.1 = t });
                    Ok(())
                }
                Ok(ToHost::Clipboard(t)) => {
                    if permissions.clipboard && t.len() <= MAX_CLIPBOARD {
                        (self.clipboard_in)(t);
                    }
                    Ok(())
                }
                Ok(ToHost::SecureAttention) => {
                    if permissions.control {
                        if let Err(e) = crate::helper::attention() {
                            self.note(Level::Warning, "Ctrl+Alt+Del", format!("Not possible: {e}"));
                        }
                    }
                    Ok(())
                }
                Ok(_) => break Err(io::ErrorKind::InvalidData.into()),
            };
            if let Err(e) = r {
                break Err(e);
            }
        };
        let _ = work(ToWorker::Stop);
        let gone = Instant::now();
        match child {
            Some(mut c) => {
                while !matches!(c.try_wait(), Ok(Some(_))) && gone.elapsed() < Duration::from_secs(2) {
                    thread::sleep(Duration::from_millis(10));
                }
                let _ = c.kill();
                let _ = c.wait();
            }
            // Not ours to stop. It ends when told to, or when its pipe closes together with `Live`.
            None => while from_worker.as_ref().is_ok_and(|h| !h.is_finished()) && gone.elapsed() < Duration::from_secs(2) {
                thread::sleep(Duration::from_millis(10));
            },
        }
        let _ = s.shutdown(Shutdown::Both);
        if let Ok(h) = from_worker {
            let _ = h.join();
        }
        let l = locked(&self.live).take();
        let ended_here = l.as_ref().is_some_and(|l| l.ended_here);
        if let Some(l) = l {
            let past = PastSession { started: l.started, seconds: l.since.elapsed().as_secs() as u32, rtt_us: (l.rtt.0 / l.rtt.1.max(1) as u64) as u32, bytes: l.bytes };
            let _ = locked(&self.store).update(&key, |d| {
                d.history.insert(0, past);
                d.last_seen = unix_now();
            });
        }
        let lost = result.is_err() && !ended_here;
        // A tablet that merely dropped out is back in seconds; do not make the display flicker for it.
        *locked(&self.unfit) = Some(Instant::now() + if lost { AWAY } else { Duration::ZERO });
        self.tick();
        *locked(&self.recent) = lost.then(|| (key, Instant::now()));
        self.note(Level::Info, "Session ended", match &result { _ if ended_here => format!("{name} was disconnected from this PC"), Ok(()) => format!("{name} disconnected"), Err(_) => format!("Connection to {name} was lost") });
        Ok(())
    }

    fn sample(&self, host: HostStats, client: ClientStats) {
        let time_ms = now_ms();
        let mut s = locked(&self.samples);
        // The worker reports twice per second.
        if s.back().is_none_or(|l| time_ms.saturating_sub(l.time_ms) >= 900) {
            if s.len() >= 1800 {
                s.pop_front();
            }
            s.push_back(Sample { time_ms, host, client });
        }
    }
    fn with_live(&self, id: u32, f: impl FnOnce(&mut Live)) {
        if let Some(l) = locked(&self.live).as_mut().filter(|l| l.id == id) {
            f(l);
        }
        (self.notify)(Look::Change);
    }
    /// Gives the display the tablet's shape if the owner wants that, otherwise its own.
    fn fit(&self, tablet: Option<Screen>) {
        let (on, display) = { let s = locked(&self.store); (s.settings().fit_display, s.settings().display.clone()) };
        *locked(&self.unfit) = None;
        let mut f = locked(&self.fitter);
        match tablet.filter(|_| on) {
            Some(t) => match f.fit(&display, t) {
                Ok(Some(m)) => self.note(Level::Info, "Display fitted", format!("{} x {} at {} Hz while the device is connected", m.w, m.h, m.hz)),
                Ok(None) => {}
                Err(e) => self.note(Level::Warning, "Display not fitted", e),
            },
            None => if f.restore() { self.note(Level::Info, "Display restored", "") },
        }
    }
    /// Called every few seconds and at the end of a session.
    pub fn tick(&self) {
        let due = locked(&self.unfit).is_some_and(|t| Instant::now() >= t);
        if due && locked(&self.live).is_none() {
            self.fit(None);
        }
    }
    /// The program is about to end.
    pub fn leave_display(&self) {
        self.fit(None);
    }
    /// Applies changed stream settings to the running session.
    pub fn refresh(&self) {
        let live = locked(&self.live).as_ref().map(|l| (l.wanted, l.screen, l.to_worker.clone(), l.id));
        self.fit(live.as_ref().map(|l| l.1));
        let Some((wanted, screen, worker, id)) = live else { return };
        let (n, display) = (self.limited(wanted, screen), locked(&self.store).settings().display.clone());
        self.with_live(id, |l| l.settings = n);
        let mut w = locked(&worker);
        let _ = ipc::send(&mut *w, &ToWorker::Change(n));
        let _ = ipc::send(&mut *w, &ToWorker::Display(display));
    }
    /// Asks the connected tablet to run a network test. False if none is connected.
    pub fn ask_for_test(&self) -> bool {
        let tx = locked(&self.live).as_ref().map(|l| l.tx.clone());
        tx.is_some_and(|tx| say(&tx, &ToClient::RunTest).is_ok())
    }
    /// The tablet that dropped out and may be on its way back, with the time since then.
    pub fn missing(&self) -> Option<(PublicKey, Duration)> {
        locked(&self.recent).map(|(k, t)| (k, t.elapsed())).filter(|(_, t)| *t < Duration::from_secs(60))
    }
    /// Ends the running session at once.
    pub fn end_session(&self) {
        self.stop_session(ToWorker::Stop);
    }
    /// Ends it because this program closes, for an update or a restart. The tablet waits for us.
    pub fn close(&self) {
        self.stop_session(ToWorker::Close);
    }
    fn stop_session(&self, how: ToWorker) {
        let g = locked(&self.live).as_mut().map(|l| {
            l.ended_here = true;
            (l.to_worker.clone(), l.socket.try_clone())
        });
        *locked(&self.recent) = None;
        if let Some((w, s)) = g {
            if ipc::send(&mut *locked(&w), &how).is_err() {
                if let Ok(s) = s {
                    let _ = s.shutdown(Shutdown::Both);
                }
            }
        }
    }
    /// Sends text copied on the PC, if the tablet may have it.
    pub fn clipboard_out(&self, text: String) {
        let tx = locked(&self.live).as_ref().filter(|l| l.permissions.clipboard).map(|l| l.tx.clone());
        if let (Some(tx), true) = (tx, text.len() <= MAX_CLIPBOARD) {
            let _ = say(&tx, &ToClient::Clipboard(text));
        }
    }
    pub fn forget(&self, key: &PublicKey) {
        if locked(&self.live).as_ref().is_some_and(|l| l.key == *key) {
            self.end_session();
        }
        self.usb.forget(key);
        let name = locked(&self.store).device(key).map(|d| d.name.clone());
        let _ = locked(&self.store).remove(key);
        *locked(&self.recent) = None;
        if let Some(n) = name {
            self.security(Level::Info, "Device removed", n);
        }
    }
}

/// Closes a connection another thread is waiting on. Shutting it down alone does not wake that
/// thread on Windows while the other end stays silent.
pub(super) fn drop_now(s: &TcpStream) {
    use std::os::windows::io::AsRawSocket;
    let _ = s.shutdown(Shutdown::Both);
    let _ = unsafe { windows::Win32::System::IO::CancelIoEx(windows::Win32::Foundation::HANDLE(s.as_raw_socket() as _), None) };
}

pub fn bind(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_that_was_shown_stays() {
        let dir = std::env::temp_dir().join(format!("lr-shown-{}", std::process::id()));
        let (store, _) = Store::open(&dir.join("host.dat")).unwrap();
        let host = Host::new(store, PathBuf::new());
        // The owner asks for a code at the moment a device does.
        for round in 0..10_000 {
            *locked(&host.code) = None;
            *locked(&host.invites) = Default::default();
            let start = std::sync::Barrier::new(2);
            let shown = std::thread::scope(|s| {
                s.spawn(|| { start.wait(); host.invite("Test tablet") });
                start.wait();
                for _ in 0..round % 200 { std::hint::spin_loop() }
                host.new_code()
            });
            assert_eq!(host.code().unwrap().0, shown, "round {round}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_local_addresses() {
        for ok in ["192.168.1.67", "10.1.2.3", "172.16.0.1", "169.254.1.1", "127.0.0.1", "fe80::1", "::ffff:192.168.1.1", "fd00::5"] {
            assert!(is_local(ok.parse().unwrap()), "{ok}");
        }
        for bad in ["8.8.8.8", "172.32.0.1", "192.169.0.1", "2001:db8::1", "::ffff:8.8.8.8"] {
            assert!(!is_local(bad.parse().unwrap()), "{bad}");
        }
    }
}
