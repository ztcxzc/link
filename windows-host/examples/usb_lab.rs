// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Tries out a USB device that an Android device lends: usb_lab PORT FOLDER [windows] [write] [image=FILE]
//!
//! A host on this PC only, as `testhost` is, which says yes to every USB device. Without `windows` this program itself is
//! the USB/IP client in place of the driver, so nothing has to be installed: it reads the descriptors as Windows does, and
//! then talks to the device in its own language. A flash drive is read, measured and (with `write`) written at its very
//! end, where it puts back what was there; with `image` every byte is compared with what the drive is known to hold. A keyboard shows what it types. With `windows` the device goes to Windows.

use lan_remote::agent::host::{locked, Answer, Host, Look};
use lan_remote::agent::store::{Settings, Store};
use lan_remote::agent::usb::{Driver, DriverState};
use lanremote_proto::usb::*;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

struct Client { s: TcpStream, seq: u32, input: HashMap<u32, bool> }
impl Client {
    fn open(port: u16, name: &str) -> io::Result<Self> {
        let mut s = TcpStream::connect(("127.0.0.1", port))?;
        s.set_nodelay(true)?;
        let mut m = vec![1, 0x11, 0x80, 3, 0, 0, 0, 0];
        m.extend(name.as_bytes());
        m.resize(40, 0);
        s.write_all(&m)?;
        let mut r = [0; 320];
        s.read_exact(&mut r)?;
        s.set_read_timeout(Some(Duration::from_secs(8)))?;
        Ok(Self { s, seq: 0, input: HashMap::new() })
    }
    fn ask(&mut self, mut u: Submit) -> io::Result<u32> {
        self.seq += 1;
        (u.seq, u.devid) = (self.seq, 0x10001);
        self.input.insert(u.seq, u.input);
        let mut v = Vec::new();
        Command::Submit(u).write(&mut v);
        self.s.write_all(&v)?;
        Ok(self.seq)
    }
    fn next(&mut self) -> io::Result<Reply> {
        let mut h = vec![0; HEADER];
        self.s.read_exact(&mut h)?;
        let w = |i: usize| u32::from_be_bytes(h[i..i + 4].try_into().unwrap());
        let input = self.input.remove(&w(4)).unwrap_or(false);
        let mut rest = vec![0; if input { w(24) as usize } else { 0 } + if w(0) == 4 || w(32) == u32::MAX { 0 } else { w(32) as usize * 16 }];
        self.s.read_exact(&mut rest)?;
        h.extend(rest);
        Reply::parse(&h)
    }
    fn done(&mut self, u: Submit) -> io::Result<Done> {
        let s = self.ask(u)?;
        match self.next()? { Reply::Done(d) if d.seq == s => Ok(d), r => Err(io::Error::other(format!("{r:?}"))) }
    }
    fn control(&mut self, setup: [u8; 8]) -> io::Result<Vec<u8>> {
        let d = self.done(Submit { input: setup[0] & 0x80 != 0, length: u16::from_le_bytes([setup[6], setup[7]]) as u32, setup, ..Default::default() })?;
        if d.status == 0 { Ok(d.data) } else { Err(io::Error::other(format!("control request {setup:02x?}: {}", d.status))) }
    }
}
fn good(d: Done) -> io::Result<Done> { if d.status == 0 { Ok(d) } else { Err(io::Error::other(format!("status {}", d.status))) } }

/// SCSI commands in the bulk-only wrapping of flash drives.
struct Disk<'a> { c: &'a mut Client, input: u8, output: u8, tag: u32 }
impl Disk<'_> {
    fn run(&mut self, cdb: &[u8], length: u32, out: Option<Vec<u8>>) -> io::Result<Vec<u8>> {
        self.tag += 1;
        let mut w = b"USBC".to_vec();
        w.extend(self.tag.to_le_bytes());
        w.extend(length.to_le_bytes());
        w.extend([if out.is_some() { 0 } else { 0x80 }, 0, cdb.len() as u8]);
        w.extend(cdb);
        w.resize(31, 0);
        good(self.c.done(Submit { ep: self.output, length: 31, data: w, ..Default::default() })?)?;
        let mut data = Vec::new();
        if let Some(o) = out { good(self.c.done(Submit { ep: self.output, length, data: o, ..Default::default() })?)?; }
        else if length > 0 {
            let d = self.c.done(Submit { ep: self.input, input: true, length, ..Default::default() })?;
            // A short answer may end in a halt, which has to be cleared before the status can be read.
            if d.status == errno::PIPE { self.c.control([2, 1, 0, 0, 0x80 | self.input, 0, 0, 0])?; } else if d.status != 0 { good(d.clone())?; }
            data = d.data;
        }
        let s = good(self.c.done(Submit { ep: self.input, input: true, length: 13, ..Default::default() })?)?.data;
        if s.len() != 13 || &s[..4] != b"USBS" || s[4..8] != self.tag.to_le_bytes() { return Err(io::Error::other("bad status block")) }
        if s[12] != 0 {
            // The disk says why: sense key, and two numbers that refine it.
            let why = if cdb[0] == 3 { vec![0; 18] } else { self.run(&[3, 0, 0, 0, 18, 0], 18, None)? };
            return Err(io::Error::other(format!("command {:02x} failed: {:02x} {:02x} {:02x}", cdb[0], why[2] & 15, why[12], why[13])));
        }
        Ok(data)
    }
    fn move_blocks(&mut self, block: u32, size: u32, n: u16, out: Option<Vec<u8>>) -> io::Result<Vec<u8>> {
        let (b, n2) = (block.to_be_bytes(), n.to_be_bytes());
        self.run(&[if out.is_some() { 0x2a } else { 0x28 }, 0, b[0], b[1], b[2], b[3], 0, n2[0], n2[1], 0], size * n as u32, out)
    }
}

fn try_out(mut c: Client, write: bool, image: Option<Vec<u8>>) -> io::Result<()> {
    let first = c.control([0x80, 6, 0, 1, 0, 0, 18, 0])?;
    let head = c.control([0x80, 6, 0, 2, 0, 0, 9, 0])?;
    let whole = c.control([0x80, 6, 0, 2, 0, 0, head[2], head[3]])?;
    let d = describe(&[first, whole].concat())?;
    println!("DEVICE {:04X}:{:04X} {}", d.vendor, d.product, d.category());
    for i in 1..=3u8 {
        if let Ok(s) = c.control([0x80, 6, i, 3, 9, 4, 255, 0]) { println!("TEXT {i} {}", String::from_utf16_lossy(&s[2..].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>())) }
    }
    c.control([0, 9, d.configurations[0].value, 0, 0, 0, 0, 0])?;
    println!("CONFIGURED");
    let Some(i) = d.configurations[0].interfaces.iter().find(|i| i.class == 8 || i.class == 3) else { return Ok(()) };
    let ep = |input: bool| i.endpoints.iter().find(|e| (e.address & 0x80 != 0) == input).map(|e| e.address & 15);
    if i.class == 3 {
        c.s.set_read_timeout(None)?;
        for _ in 0..2 { c.ask(Submit { ep: ep(true).unwrap(), input: true, length: 8, ..Default::default() })?; }
        loop {
            if let Reply::Done(k) = c.next()? { println!("KEYS {} {:02x?}", k.status, k.data); good(k)?; }
            c.ask(Submit { ep: ep(true).unwrap(), input: true, length: 8, ..Default::default() })?;
        }
    }
    let (Some(a), Some(b)) = (ep(true), ep(false)) else { return Ok(()) };
    let mut k = Disk { c: &mut c, input: a, output: b, tag: 0 };
    let who = k.run(&[0x12, 0, 0, 0, 36, 0], 36, None)?;
    println!("DISK {}", String::from_utf8_lossy(&who[8..32]).split_whitespace().collect::<Vec<_>>().join(" "));
    for _ in 0..5 { if k.run(&[0, 0, 0, 0, 0, 0], 0, None).is_ok() { break } let _ = k.run(&[3, 0, 0, 0, 18, 0], 18, None); }
    let cap = k.run(&[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0], 8, None)?;
    let (last, size) = (u32::from_be_bytes(cap[..4].try_into().unwrap()), u32::from_be_bytes(cap[4..].try_into().unwrap()));
    println!("SIZE {} MB, blocks of {size}", (last as u64 + 1) * size as u64 / 1_000_000);
    for kb in [4u32, 64, 256, 1024] {
        let (n, t) = ((kb * 1024 / size) as u16, Instant::now());
        let (mut block, mut total, mut wrong) = (0, 0u64, 0u64);
        while t.elapsed() < Duration::from_secs(2) && block + n as u32 <= last && total < 64 << 20 {
            let v = k.move_blocks(block, size, n, None)?;
            if let Some(i) = &image { wrong += v.iter().zip(&i[block as usize * size as usize..]).filter(|(a, b)| a != b).count() as u64; }
            (block, total) = (block + n as u32, total + v.len() as u64);
        }
        println!("READ {kb} KB at a time: {:.1} MB/s, {:.2} ms each, {} MB{}", total as f64 / 1e6 / t.elapsed().as_secs_f64(), t.elapsed().as_secs_f64() * 1000.0 / (total / (kb as u64 * 1024)).max(1) as f64, total / 1_000_000, if image.is_some() { format!(", {wrong} bytes wrong") } else { String::new() });
    }
    if write {
        let (n, at) = ((65536 / size) as u16, last + 1 - 65536 / size);
        let old = k.move_blocks(at, size, n, None)?;
        let new: Vec<u8> = old.iter().enumerate().map(|(i, b)| b ^ (i as u8 | 1)).collect();
        k.move_blocks(at, size, n, Some(new.clone()))?;
        let same = k.move_blocks(at, size, n, None)? == new;
        k.move_blocks(at, size, n, Some(old.clone()))?;
        println!("WRITE {}", if same && k.move_blocks(at, size, n, None)? == old { "right, and put back" } else { "WRONG" });
    }
    Ok(())
}

struct Us { write: bool, image: Option<Vec<u8>> }
impl Driver for Us {
    fn state(&self) -> DriverState { DriverState::Ready }
    fn attach(&self, port: u16, name: &str) -> io::Result<()> {
        let (c, write, image) = (Client::open(port, name)?, self.write, self.image.clone());
        std::thread::spawn(move || println!("{}", match try_out(c, write, image) { Ok(()) => "FINISHED".into(), Err(e) => format!("ENDED {e}") }));
        Ok(())
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |w: &str| args.iter().any(|a| a == w);
    let folder = PathBuf::from(&args[2]);
    let (mut store, _) = Store::open(&folder.join("host.dat")).unwrap();
    store.set_settings(Settings { fit_display: false, awake: 2, ..Settings::default() }).unwrap();
    let exe = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("lan-remote.exe");
    let mut host = Host::new(store, exe);
    if !has("windows") { host.usb.driver = Box::new(Us { write: has("write"), image: args.iter().find_map(|a| a.strip_prefix("image=")).map(|p| std::fs::read(p).unwrap()) }) }
    static HOST: OnceLock<Arc<Host>> = OnceLock::new();
    host.notify = Box::new(|look| if let (Some(h), Look::Code) = (HOST.get(), look) { println!("CODE {}", h.code().unwrap().0) });
    let host = Arc::new(host);
    let _ = HOST.set(host.clone());
    let l = std::net::TcpListener::bind(("127.0.0.1", args[1].parse::<u16>().unwrap())).unwrap();
    let h = host.clone();
    std::thread::spawn(move || h.listen(l));
    println!("READY, the driver is {:?}", host.usb.driver.state());
    let mut seen = 0;
    loop {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(q) = host.usb.view().question { println!("ASKED {} {} ({})", q.name, q.numbers, q.category); host.usb.answer(q.id, Answer::Always) }
        for e in locked(&host.log).iter().filter(|e| e.id > seen) { println!("{:?} {}: {}", e.level, e.event, e.detail) }
        seen = locked(&host.log).back().map_or(seen, |e| e.id);
    }
}
