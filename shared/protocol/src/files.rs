// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! File transfer over its own encrypted connection. Both ends run this same code and may send at
//! the same time. An interrupted file continues where it stopped, even after a reconnect.

use crate::control::{decode, encode};
use crate::secure::{random, Rx, Tx};
use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

const CHUNK: usize = 60 << 10;
const MAX_MESSAGE: usize = 128 << 10;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Msg {
    Offer { id: u64, name: String, size: u64 },
    Accept { id: u64, offset: u64 },
    Refuse { id: u64, reason: String },
    Data { id: u64, #[serde(with = "serde_bytes_vec")] bytes: Vec<u8> },
    End { id: u64, sha256: [u8; 32] },
    Done { id: u64, ok: bool },
    Pause { id: u64 },
    Resume { id: u64 },
    Cancel { id: u64 },
    Alive,
}

/// Postcard writes a `Vec<u8>` element by element; this writes it in one piece.
mod serde_bytes_vec {
    use serde::{de::Visitor, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(v)
    }
    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<Vec<u8>, D::Error> {
        struct V;
        impl Visitor<'_> for V {
            type Value = Vec<u8>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("bytes")
            }
            fn visit_bytes<E>(self, v: &[u8]) -> Result<Vec<u8>, E> {
                Ok(v.to_vec())
            }
        }
        d.deserialize_bytes(V)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum State {
    Waiting,
    Active,
    Paused,
    /// Sent completely; the other side is comparing checksums.
    Checking,
    Verified,
    Failed(String),
    Cancelled,
}
impl State {
    pub fn over(&self) -> bool {
        matches!(self, State::Verified | State::Failed(_) | State::Cancelled)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    /// Relative path with forward slashes.
    pub name: String,
    pub outgoing: bool,
    pub size: u64,
    pub done: u64,
    pub state: State,
    pub bytes_per_second: u64,
}

struct Entry {
    item: Item,
    /// Outgoing: opens the file from the start.
    source: Option<Box<dyn Fn() -> io::Result<File> + Send>>,
    offered: bool,
    accepted: Option<u64>,
    path: Option<PathBuf>,
    meter: (Instant, u64),
}

#[derive(Default)]
struct Inner {
    entries: Vec<Entry>,
    outbox: VecDeque<Msg>,
    connected: bool,
    /// Increases with every connection, so that a dying thread cannot disturb the next one.
    epoch: u64,
}

pub struct Transfers {
    inner: Mutex<Inner>,
    wake: Condvar,
    folder: Mutex<PathBuf>,
    /// Bits per second allowed for sending; 0 means unlimited.
    limit: Mutex<u64>,
    changed: Box<dyn Fn() + Send + Sync>,
}

fn is_reserved(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit())
}

/// Turns a name from the network into a path that stays inside the receive folder on both systems.
pub fn safe_name(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        let mut p: String = part.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
        while p.ends_with(['.', ' ']) {
            p.pop();
        }
        if is_reserved(&p) {
            p.insert(0, '_');
        }
        if p.is_empty() || p.len() > 240 {
            return None;
        }
        out.push(p);
    }
    let depth = out.components().count();
    (depth > 0 && depth <= 32 && out.components().all(|c| matches!(c, Component::Normal(_)))).then_some(out)
}

/// A name that does not exist yet: "a.txt", then "a (2).txt", and so on.
fn free_name(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.into();
    }
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| p.with_file_name(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap()
}

impl Transfers {
    pub fn new(folder: PathBuf, changed: Box<dyn Fn() + Send + Sync>) -> Self {
        clear_abandoned(&folder, SystemTime::now());
        Self { inner: Mutex::default(), wake: Condvar::new(), folder: Mutex::new(folder), limit: Mutex::new(0), changed }
    }
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn set_folder(&self, p: PathBuf) {
        *self.folder.lock().unwrap() = p;
    }
    pub fn set_limit(&self, bits_per_second: u64) {
        *self.limit.lock().unwrap() = bits_per_second;
    }
    pub fn items(&self) -> Vec<Item> {
        self.lock().entries.iter().map(|e| e.item.clone()).collect()
    }
    pub fn connected(&self) -> bool {
        self.lock().connected
    }
    /// Something is waiting to be sent, so a connection would be useful.
    pub fn pending(&self) -> bool {
        self.lock().entries.iter().any(|e| !e.item.state.over() && e.item.state != State::Paused)
    }

    pub fn send(&self, name: String, size: u64, source: Box<dyn Fn() -> io::Result<File> + Send>) -> u64 {
        let id = u64::from_le_bytes(random()) | 1;
        self.lock().entries.push(Entry {
            item: Item { id, name, outgoing: true, size, done: 0, state: State::Waiting, bytes_per_second: 0 },
            source: Some(source),
            offered: false,
            accepted: None,
            path: None,
            meter: (Instant::now(), 0),
        });
        self.notify();
        id
    }
    /// Queues a file, or everything inside a folder.
    pub fn send_path(&self, p: &Path) -> io::Result<()> {
        fn walk(t: &Transfers, p: &Path, name: String, depth: u32) -> io::Result<()> {
            let m = std::fs::symlink_metadata(p)?;
            if m.is_dir() && depth < 32 {
                for e in std::fs::read_dir(p)? {
                    let e = e?;
                    walk(t, &e.path(), format!("{name}/{}", e.file_name().to_string_lossy()), depth + 1)?;
                }
            } else if m.is_file() {
                let q = p.to_path_buf();
                t.send(name, m.len(), Box::new(move || File::open(&q)));
            }
            Ok(())
        }
        let name = p.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy().into_owned();
        walk(self, p, name, 0)
    }
    pub fn pause(&self, id: u64) {
        self.steer(id, Msg::Pause { id }, |e| if !e.item.state.over() { e.item.state = State::Paused });
    }
    pub fn resume(&self, id: u64) {
        self.steer(id, Msg::Resume { id }, |e| if e.item.state == State::Paused { e.item.state = if e.accepted.is_some() || !e.item.outgoing { State::Active } else { State::Waiting } });
    }
    pub fn cancel(&self, id: u64) {
        // While connected, the receiving thread removes the partial file it still has open.
        if !self.connected() {
            let part = self.with(id, |e| (!e.item.outgoing && !e.item.state.over()).then(|| e.path.take())).flatten().flatten();
            if let Some(p) = part {
                let _ = std::fs::remove_file(p);
            }
        }
        self.steer(id, Msg::Cancel { id }, |e| if !e.item.state.over() { e.item.state = State::Cancelled });
    }
    pub fn clear_finished(&self) {
        self.lock().entries.retain(|e| !e.item.state.over());
        self.notify();
    }
    fn steer(&self, id: u64, m: Msg, f: impl FnOnce(&mut Entry)) {
        let mut g = self.lock();
        if let Some(e) = g.entries.iter_mut().find(|e| e.item.id == id) {
            f(e);
            e.item.bytes_per_second = 0;
            if g.connected {
                g.outbox.push_back(m);
            }
        }
        drop(g);
        self.notify();
    }
    fn notify(&self) {
        self.wake.notify_all();
        (self.changed)();
    }
    fn with<T>(&self, id: u64, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        self.lock().entries.iter_mut().find(|e| e.item.id == id).map(f)
    }
    fn progress(&self, id: u64, n: u64) {
        let tick = self.with(id, |e| {
            e.item.done += n;
            e.meter.1 += n;
            let t = e.meter.0.elapsed();
            let due = t > Duration::from_millis(500);
            if due {
                e.item.bytes_per_second = (e.meter.1 as f64 / t.as_secs_f64()) as u64;
                e.meter = (Instant::now(), 0);
            }
            due
        });
        if tick == Some(true) {
            (self.changed)();
        }
    }
    fn finish(&self, id: u64, s: State) {
        self.with(id, |e| {
            e.item.state = s;
            e.item.bytes_per_second = 0;
        });
        self.notify();
    }

    /// Serves one connection until it closes. Unfinished files wait for the next one.
    pub fn run<R: Read, W: Write + Send + 'static>(self: &Arc<Self>, mut rx: Rx<R>, tx: Tx<W>, hang_up: impl Fn()) -> io::Result<()> {
        let epoch = {
            let mut g = self.lock();
            g.connected = true;
            g.epoch += 1;
            g.outbox.clear();
            for e in g.entries.iter_mut().filter(|e| !e.item.state.over()) {
                (e.offered, e.accepted) = (false, None);
                if e.item.outgoing && e.item.state != State::Paused {
                    e.item.state = State::Waiting;
                }
            }
            g.epoch
        };
        self.notify();
        let me = self.clone();
        let writer = std::thread::Builder::new().name("lr-files".into()).stack_size(256 << 10).spawn(move || me.writer(tx, epoch))?;
        let mut incoming = HashMap::new();
        let r = loop {
            match rx.recv(MAX_MESSAGE) {
                Err(e) => break Err(e),
                Ok(b) => match decode::<Msg>(&b) {
                    None => break Err(io::ErrorKind::InvalidData.into()),
                    Some(m) => {
                        if let Err(e) = self.handle(m, &mut incoming) {
                            break Err(e);
                        }
                    }
                },
            }
        };
        {
            let mut g = self.lock();
            if g.epoch == epoch {
                g.connected = false;
                g.epoch += 1;
                for e in g.entries.iter_mut().filter(|e| e.item.state == State::Active) {
                    e.item.state = State::Waiting;
                    e.item.bytes_per_second = 0;
                }
            }
        }
        self.notify();
        hang_up();
        let _ = writer.join();
        r
    }

    fn reply(&self, m: Msg) {
        self.lock().outbox.push_back(m);
        self.wake.notify_all();
    }

    fn handle(&self, m: Msg, incoming: &mut HashMap<u64, Incoming>) -> io::Result<()> {
        match m {
            Msg::Offer { id, name, size } => {
                let folder = self.folder.lock().unwrap().clone();
                match Incoming::open(&folder, id, &name, size) {
                    Ok(i) => {
                        let offset = i.at;
                        let mut g = self.lock();
                        let paused = match g.entries.iter_mut().find(|e| e.item.id == id && !e.item.outgoing) {
                            Some(e) if e.item.state.over() => {
                                // It was cancelled or finished while the other side was away.
                                let done = e.item.state == State::Verified;
                                g.outbox.push_back(if done { Msg::Done { id, ok: true } } else { Msg::Cancel { id } });
                                drop(g);
                                drop(i);
                                self.wake.notify_all();
                                return Ok(());
                            }
                            Some(e) => {
                                e.item.done = offset;
                                e.path = Some(i.part.clone());
                                if e.item.state != State::Paused { e.item.state = State::Active }
                                e.item.state == State::Paused
                            }
                            None => {
                                let shown = safe_name(&name).unwrap_or_default().to_string_lossy().replace('\\', "/");
                                g.entries.push(Entry {
                                    item: Item { id, name: shown, outgoing: false, size, done: offset, state: State::Active, bytes_per_second: 0 },
                                    source: None, offered: true, accepted: Some(offset), path: Some(i.part.clone()), meter: (Instant::now(), 0),
                                });
                                false
                            }
                        };
                        g.outbox.push_back(Msg::Accept { id, offset });
                        if paused { g.outbox.push_back(Msg::Pause { id }) }
                        drop(g);
                        incoming.insert(id, i);
                        self.notify();
                    }
                    Err(e) => self.reply(Msg::Refuse { id, reason: e.to_string() }),
                }
            }
            Msg::Data { id, bytes } => {
                if let Some(i) = incoming.get_mut(&id) {
                    if let Err(e) = i.write(&bytes) {
                        incoming.remove(&id);
                        self.reply(Msg::Cancel { id });
                        self.finish(id, State::Failed(e.to_string()));
                    } else {
                        self.progress(id, bytes.len() as u64);
                    }
                }
            }
            Msg::End { id, sha256 } => {
                if let Some(i) = incoming.remove(&id) {
                    let r = i.close(&sha256);
                    self.reply(Msg::Done { id, ok: r.is_ok() });
                    match r {
                        Ok(p) => { self.with(id, |e| e.path = Some(p)); self.finish(id, State::Verified) }
                        Err(e) => self.finish(id, State::Failed(e.to_string())),
                    }
                }
            }
            Msg::Accept { id, offset } => {
                self.with(id, |e| {
                    if e.item.outgoing && offset <= e.item.size {
                        e.accepted = Some(offset);
                        e.item.done = offset;
                        if e.item.state == State::Waiting { e.item.state = State::Active }
                    }
                });
                self.notify();
            }
            Msg::Refuse { id, reason } => self.finish(id, State::Failed(reason.chars().take(200).collect())),
            Msg::Done { id, ok } => self.finish(id, if ok { State::Verified } else { State::Failed("The checksum did not match".into()) }),
            Msg::Pause { id } => {
                self.with(id, |e| if !e.item.state.over() { e.item.state = State::Paused; e.item.bytes_per_second = 0 });
                self.notify();
            }
            Msg::Resume { id } => {
                self.with(id, |e| if e.item.state == State::Paused { e.item.state = if e.accepted.is_some() { State::Active } else { State::Waiting } });
                self.notify();
            }
            Msg::Cancel { id } => {
                if let Some(i) = incoming.remove(&id) {
                    i.discard();
                }
                self.with(id, |e| if !e.item.state.over() { e.item.state = State::Cancelled });
                self.notify();
            }
            Msg::Alive => {}
        }
        // Cancelled on this side: nobody needs the partial file any more.
        let unwanted: Vec<u64> = incoming.keys().copied().filter(|&id| self.with(id, |e| e.item.state == State::Cancelled) != Some(false)).collect();
        for i in unwanted.iter().filter_map(|id| incoming.remove(id)) {
            i.discard();
        }
        Ok(())
    }

    fn writer<W: Write>(&self, mut tx: Tx<W>, epoch: u64) {
        let mut open: Option<(u64, File, Context, u64, u64)> = None; // id, file, hash, sent, size
        let mut buf = vec![0; CHUNK];
        let (mut allowance, mut last) = (0f64, Instant::now());
        loop {
            // Decide under the lock, then read and send without it.
            enum Job { Say(Msg), Open(u64, u64, u64), Chunk(u64) }
            let job = {
                let mut g = self.lock();
                loop {
                    if g.epoch != epoch {
                        return;
                    }
                    if let Some(m) = g.outbox.pop_front() {
                        break Job::Say(m);
                    }
                    let mut job = None;
                    if let Some(e) = g.entries.iter_mut().find(|e| e.item.outgoing && matches!(e.item.state, State::Waiting | State::Active)) {
                        let id = e.item.id;
                        if !e.offered {
                            e.offered = true;
                            job = Some(Job::Say(Msg::Offer { id, name: e.item.name.clone(), size: e.item.size }));
                        } else if let Some(at) = e.accepted {
                            job = Some(if open.as_ref().is_some_and(|o| o.0 == id) { Job::Chunk(id) } else { Job::Open(id, at, e.item.size) });
                        }
                    }
                    if let Some(j) = job {
                        break j;
                    }
                    let (n, t) = self.wake.wait_timeout(g, Duration::from_secs(2)).unwrap_or_else(|e| e.into_inner());
                    g = n;
                    if t.timed_out() {
                        break Job::Say(Msg::Alive);
                    }
                }
            };
            let sent = match job {
                Job::Say(m) => tx.send(&encode(&m)),
                Job::Open(id, at, size) => {
                    // `accepted` stays at the offset; `done` is what has really been sent.
                    let from = self.with(id, |e| e.item.done).unwrap_or(at);
                    let r = self.with(id, |e| e.source.as_ref().map(|s| s())).flatten().unwrap_or_else(|| Err(io::ErrorKind::NotFound.into())).and_then(|mut f| {
                        let mut h = Context::new(&SHA256);
                        f.seek(SeekFrom::Start(0))?;
                        // The checksum covers the whole file, including what was sent earlier.
                        let mut left = from;
                        while left > 0 {
                            let n = f.read(&mut buf[..(left as usize).min(CHUNK)])?;
                            if n == 0 { return Err(io::Error::other("The file became shorter")) }
                            h.update(&buf[..n]);
                            left -= n as u64;
                        }
                        Ok((f, h))
                    });
                    match r {
                        Ok((f, h)) => { open = Some((id, f, h, from, size)); Ok(()) }
                        Err(e) => { self.finish(id, State::Failed(e.to_string())); tx.send(&encode(&Msg::Cancel { id })) }
                    }
                }
                Job::Chunk(id) => {
                    let (_, f, h, sent, size) = open.as_mut().unwrap();
                    let want = (*size - *sent).min(CHUNK as u64) as usize;
                    if want == 0 {
                        let (_, _, h, _, _) = open.take().unwrap();
                        self.with(id, |e| if !e.item.state.over() { e.item.state = State::Checking; e.item.bytes_per_second = 0 });
                        let sha256 = h.finish().as_ref().try_into().unwrap();
                        let r = tx.send(&encode(&Msg::End { id, sha256 }));
                        self.notify();
                        r
                    } else {
                        match f.read(&mut buf[..want]) {
                            Ok(n) if n > 0 => {
                                h.update(&buf[..n]);
                                *sent += n as u64;
                                self.progress(id, n as u64);
                                let r = tx.send(&encode(&Msg::Data { id, bytes: buf[..n].to_vec() }));
                                let limit = *self.limit.lock().unwrap() as f64 / 8.0;
                                if limit > 0.0 {
                                    allowance = (allowance + last.elapsed().as_secs_f64() * limit).min(limit / 50.0) - n as f64;
                                    last = Instant::now();
                                    if allowance < 0.0 {
                                        std::thread::sleep(Duration::from_secs_f64(-allowance / limit));
                                    }
                                }
                                r
                            }
                            r => {
                                open = None;
                                self.finish(id, State::Failed(r.err().map_or("The file became shorter".into(), |e| e.to_string())));
                                tx.send(&encode(&Msg::Cancel { id }))
                            }
                        }
                    }
                }
            };
            if sent.is_err() {
                return;
            }
            // Another file took over, or this one was paused or cancelled.
            if let Some(o) = &open {
                if self.with(o.0, |e| e.item.state == State::Active) != Some(true) {
                    open = None;
                }
            }
        }
    }
}

struct Incoming {
    file: File,
    hash: Context,
    at: u64,
    size: u64,
    part: PathBuf,
    target: PathBuf,
}

/// Removes what is left of transfers whose sender never came back. Recent ones may still continue.
fn clear_abandoned(folder: &Path, now: SystemTime) {
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = e.file_name();
        let ours = name.to_str().and_then(|n| n.strip_prefix('.')?.strip_suffix(".part")).is_some_and(|id| id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()));
        let old = || e.metadata().ok().filter(|m| m.is_file())?.modified().ok().and_then(|t| now.duration_since(t).ok());
        if ours && old().is_some_and(|d| d > Duration::from_secs(24 * 3600)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

impl Incoming {
    fn open(folder: &Path, id: u64, name: &str, size: u64) -> io::Result<Self> {
        let target = folder.join(safe_name(name).ok_or_else(|| io::Error::other("The name is not allowed"))?);
        let dir = target.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let part = folder.join(format!(".{id:016x}.part"));
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&part)?;
        let mut hash = Context::new(&SHA256);
        let (mut at, mut buf) = (0u64, vec![0; 1 << 16]);
        if file.metadata()?.len() > size {
            file.set_len(0)?;
        }
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 { break }
            hash.update(&buf[..n]);
            at += n as u64;
        }
        Ok(Self { file, hash, at, size, part, target })
    }
    fn write(&mut self, b: &[u8]) -> io::Result<()> {
        if self.at + b.len() as u64 > self.size {
            return Err(io::Error::other("More data than announced"));
        }
        self.file.write_all(b)?;
        self.hash.update(b);
        self.at += b.len() as u64;
        Ok(())
    }
    fn close(self, sha256: &[u8; 32]) -> io::Result<PathBuf> {
        let Self { file, hash, at, size, part, target } = self;
        file.sync_all()?;
        drop(file);
        if at != size || hash.finish().as_ref() != sha256 {
            let _ = std::fs::remove_file(&part);
            return Err(io::Error::other("The checksum did not match"));
        }
        let t = free_name(&target);
        std::fs::rename(&part, &t)?;
        Ok(t)
    }
    fn discard(self) {
        drop(self.file);
        let _ = std::fs::remove_file(self.part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secure::{handshake, Identity};
    use std::net::{Shutdown, TcpListener, TcpStream};

    #[test]
    fn names_cannot_escape() {
        let ok = |a: &str, b: &str| assert_eq!(safe_name(a).unwrap(), PathBuf::from(b), "{a}");
        ok("a/b.txt", "a/b.txt");
        ok("/etc/passwd", "etc/passwd");
        ok("C:\\Windows\\x", "C_/Windows/x");
        ok("a.txt:stream", "a.txt_stream");
        ok("con.txt", "_con.txt");
        ok("COM1", "_COM1");
        ok("trailing. ", "trailing");
        ok("صورة.png", "صورة.png");
        for bad in ["", "..", "a/../../b", "..\\x", "/", "...", " . "] {
            assert_eq!(safe_name(bad), None, "{bad}");
        }
    }

    struct Side { t: Arc<Transfers>, dir: PathBuf }
    fn side(n: &str) -> Side {
        let dir = std::env::temp_dir().join(format!("lr-files-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Side { t: Arc::new(Transfers::new(dir.clone(), Box::new(|| {}))), dir }
    }
    /// Connects both; returns sockets that cut the line when shut down.
    fn join(a: &Side, b: &Side) -> TcpStream {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let mut h = l.accept().unwrap().0;
        let (ta, tb, cut) = (a.t.clone(), b.t.clone(), c.try_clone().unwrap());
        std::thread::spawn(move || {
            let s = handshake(&mut h, &Identity::generate(), false).unwrap();
            let (r, w) = s.split(h.try_clone().unwrap(), h.try_clone().unwrap());
            let _ = tb.run(r, w, || { let _ = h.shutdown(Shutdown::Both); });
        });
        std::thread::spawn(move || {
            let s = handshake(&mut c, &Identity::generate(), true).unwrap();
            let (r, w) = s.split(c.try_clone().unwrap(), c.try_clone().unwrap());
            let _ = ta.run(r, w, || { let _ = c.shutdown(Shutdown::Both); });
        });
        cut
    }
    fn wait(what: &str, f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(15), "timed out: {what}");
            std::thread::sleep(Duration::from_millis(3));
        }
    }
    fn noise(n: usize) -> Vec<u8> {
        let mut x = 88172645463325252u64;
        (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
    }
    fn no_parts(d: &Path) -> bool {
        std::fs::read_dir(d).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".part"))
    }

    #[test]
    fn only_old_leftovers_of_our_own_are_removed() {
        let s = side("old");
        let names = [".00112233445566ff.part", ".notes.part", "00112233445566ff.part", ".00112233445566zz.part"];
        for n in names { std::fs::write(s.dir.join(n), b"x").unwrap() }
        let left = || names.map(|n| s.dir.join(n).exists());
        clear_abandoned(&s.dir, SystemTime::now());
        assert_eq!(left(), [true; 4]);
        clear_abandoned(&s.dir, SystemTime::now() + Duration::from_secs(25 * 3600));
        assert_eq!(left(), [false, true, true, true]);
    }

    #[test]
    fn folder_both_ways_and_same_name() {
        let (a, b, src) = (side("a1"), side("b1"), side("s1"));
        std::fs::create_dir_all(src.dir.join("deep/er")).unwrap();
        let big = noise(3_000_000);
        std::fs::write(src.dir.join("deep/er/big.bin"), &big).unwrap();
        std::fs::write(src.dir.join("deep/empty"), b"").unwrap();
        a.t.send_path(&src.dir.join("deep")).unwrap();
        b.t.send_path(&src.dir.join("deep")).unwrap();
        a.t.send_path(&src.dir.join("deep/empty")).unwrap();
        a.t.send_path(&src.dir.join("deep/empty")).unwrap();
        join(&a, &b);
        wait("all verified", || [&a, &b].iter().all(|s| s.t.items().len() == 6 && s.t.items().iter().all(|i| i.state == State::Verified)));
        assert!(std::fs::read(a.dir.join("deep/er/big.bin")).unwrap() == big);
        assert!(std::fs::read(b.dir.join("deep/er/big.bin")).unwrap() == big);
        assert!(b.dir.join("empty").exists() && b.dir.join("empty (2)").exists() && no_parts(&b.dir.join("deep/er")));
        for s in [a, b, src] { std::fs::remove_dir_all(s.dir).unwrap() }
    }

    #[test]
    fn continues_after_the_line_was_cut() {
        let (a, b, src) = (side("a2"), side("b2"), side("s2"));
        let big = noise(8_000_000);
        std::fs::write(src.dir.join("f"), &big).unwrap();
        a.t.set_limit(160_000_000);
        a.t.send_path(&src.dir.join("f")).unwrap();
        let cut = join(&a, &b);
        wait("some progress", || b.t.items().first().is_some_and(|i| i.done > 1_000_000));
        cut.shutdown(Shutdown::Both).unwrap();
        wait("both noticed", || !a.t.connected() && !b.t.connected());
        let had = b.t.items()[0].done;
        assert!(had < big.len() as u64 && a.t.pending());
        a.t.set_limit(0);
        join(&a, &b);
        wait("verified", || b.t.items()[0].state == State::Verified && a.t.items()[0].state == State::Verified);
        assert!(std::fs::read(b.dir.join("f")).unwrap() == big && b.t.items().len() == 1);
        for s in [a, b, src] { std::fs::remove_dir_all(s.dir).unwrap() }
    }

    #[test]
    fn pause_resume_and_cancel_from_either_side() {
        let (a, b, src) = (side("a3"), side("b3"), side("s3"));
        std::fs::write(src.dir.join("one"), noise(6_000_000)).unwrap();
        std::fs::write(src.dir.join("two"), noise(50_000)).unwrap();
        a.t.set_limit(80_000_000);
        a.t.send_path(&src.dir.join("one")).unwrap();
        a.t.send_path(&src.dir.join("two")).unwrap();
        join(&a, &b);
        wait("started", || b.t.items().first().is_some_and(|i| i.done > 100_000));
        let id = b.t.items()[0].id;
        b.t.pause(id);
        wait("the other file overtakes", || a.t.items()[1].state == State::Verified);
        assert_eq!(a.t.items()[0].state, State::Paused);
        a.t.resume(id);
        wait("moving again", || b.t.items()[0].state == State::Active);
        let at = b.t.items()[0].done;
        wait("more data", || b.t.items()[0].done > at);
        b.t.cancel(id);
        wait("cancelled", || a.t.items()[0].state == State::Cancelled);
        wait("partial file removed", || no_parts(&b.dir));
        assert!(!b.dir.join("one").exists());
        for s in [a, b, src] { std::fs::remove_dir_all(s.dir).unwrap() }
    }

    #[test]
    fn limit_is_kept() {
        let (a, b, src) = (side("a4"), side("b4"), side("s4"));
        std::fs::write(src.dir.join("f"), noise(5_000_000)).unwrap();
        a.t.set_limit(40_000_000);
        a.t.send_path(&src.dir.join("f")).unwrap();
        let t = Instant::now();
        join(&a, &b);
        wait("verified", || a.t.items()[0].state == State::Verified);
        assert!((0.85..1.6).contains(&t.elapsed().as_secs_f64()), "5 MB at 40 Mbps should take 1 s, took {:?}", t.elapsed());
        for s in [a, b, src] { std::fs::remove_dir_all(s.dir).unwrap() }
    }
}
