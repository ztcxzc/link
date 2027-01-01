// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! USB devices of the tablet on the PC: the USB/IP messages (version 1.1.1, as in the Linux kernel's
//! `Documentation/usb/usbip_protocol.rst`), the messages around them, and the checks both sides make.
//!
//! Nothing that arrives is trusted. The tablet checks what the PC asks of the device; the PC checks what the tablet
//! answers before a driver in the Windows kernel gets to see it.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{self, Read};

/// The longest single transfer. Windows allows 4 MB for bulk transfers on USB 2.0 and never asks for more.
pub const MAX_TRANSFER: u32 = 4 << 20;
/// Most requests of one device that may be open at once.
pub const MAX_OPEN: usize = 1024;
/// Most bytes of one device that may be under way to it, or expected from it.
pub const MAX_BYTES: u64 = 64 << 20;
pub const MAX_PACKETS: usize = 1024;
/// A whole message on the encrypted connection.
pub const MAX_MESSAGE: usize = 1 + HEADER + MAX_TRANSFER as usize + MAX_PACKETS * 16;
/// Devices that one PC takes at once.
pub const MAX_DEVICES: usize = 8;

pub const HEADER: usize = 48;
pub const VERSION: u16 = 0x0111;

/// Linux error numbers: USB/IP carries these, whatever the systems at both ends are.
pub mod errno {
    pub const NOENT: i32 = -2;
    pub const IO: i32 = -5;
    pub const NOMEM: i32 = -12;
    pub const NODEV: i32 = -19;
    pub const INVAL: i32 = -22;
    /// The endpoint is halted, or the device refuses a control request.
    pub const PIPE: i32 = -32;
    pub const CONNRESET: i32 = -104;
    pub const SHUTDOWN: i32 = -108;
}

fn bad(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}
fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

// ---------------------------------------------------------------- around the USB/IP messages

/// What the tablet says about a device that its owner wants to share.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Offer {
    pub maker: String,
    pub name: String,
    pub serial: String,
    /// As Linux numbers them: 1 low, 2 full, 3 high, 5 super, 6 super plus.
    pub speed: u8,
    /// The device descriptor followed by every configuration.
    pub descriptors: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// The PC's owner said no, or took the permission back.
    Declined,
    NoAnswer,
    /// The USB driver is not installed on the PC.
    NoDriver,
    OldDriver,
    /// The driver did not take the device.
    DriverFailed,
    TooMany,
    /// The device describes itself in a way that the checks refuse.
    BadDevice,
    /// Something arrived that the protocol does not allow.
    Broken,
    /// The device was unplugged.
    Gone,
    /// The owner of this side ended it.
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Note {
    Offer(Offer),
    /// The PC's owner is being asked.
    Asking,
    /// Windows has the device.
    Attached,
    End(Why),
    Alive,
}

/// One message on the encrypted connection: a note, or a USB/IP message exactly as it stands in the specification.
#[derive(Debug, PartialEq)]
pub enum Envelope<'a> { Note(Note), Usb(&'a [u8]) }

pub fn note(n: &Note) -> Vec<u8> {
    let mut v = vec![0];
    v.extend(crate::control::encode(n));
    v
}
pub fn open(m: &[u8]) -> io::Result<Envelope<'_>> {
    match m.split_first() {
        Some((0, r)) => crate::control::decode(r).map(Envelope::Note).ok_or_else(|| bad("unknown note")),
        Some((1, r)) => Ok(Envelope::Usb(r)),
        _ => Err(bad("unknown message")),
    }
}

// ---------------------------------------------------------------- USB/IP

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Packet { pub offset: u32, pub length: u32, pub actual: u32, pub status: i32 }

/// USBIP_CMD_SUBMIT
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Submit {
    pub seq: u32,
    pub devid: u32,
    pub input: bool,
    pub ep: u8,
    pub flags: u32,
    pub length: u32,
    pub start_frame: u32,
    pub interval: u32,
    pub setup: [u8; 8],
    /// Only for isochronous transfers; empty for all others.
    pub packets: Vec<Packet>,
    /// What goes to the device; empty when reading.
    pub data: Vec<u8>,
}
impl Submit {
    /// The endpoint as descriptors write it.
    pub fn address(&self) -> u8 { self.ep | (self.input as u8) << 7 }
}

/// What the PC's driver sends.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Submit(Submit),
    /// USBIP_CMD_UNLINK
    Unlink { seq: u32, devid: u32, target: u32 },
}

/// What comes back from the device.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// USBIP_RET_SUBMIT
    Done(Done),
    /// USBIP_RET_UNLINK
    Unlinked { seq: u32, status: i32 },
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Done {
    pub seq: u32,
    pub status: i32,
    /// Bytes that really went over the cable.
    pub actual: u32,
    pub start_frame: u32,
    pub errors: u32,
    pub packets: Vec<Packet>,
    /// What came from the device. Isochronous packets stand one after the other without gaps.
    pub data: Vec<u8>,
}

fn head(v: &mut Vec<u8>, words: [u32; 5]) {
    for w in words { v.extend(w.to_be_bytes()) }
}
fn packets(v: &mut Vec<u8>, p: &[Packet]) {
    for p in p {
        for w in [p.offset, p.length, p.actual, p.status as u32] { v.extend(w.to_be_bytes()) }
    }
}
fn read_packets(b: &[u8]) -> Vec<Packet> {
    b.chunks_exact(16).map(|c| Packet { offset: be32(c, 0), length: be32(c, 4), actual: be32(c, 8), status: be32(c, 12) as i32 }).collect()
}

/// A checked header, with the number of bytes that follow it.
fn command_head(h: &[u8; HEADER]) -> io::Result<(Command, usize, usize)> {
    let (seq, devid, direction, ep) = (be32(h, 4), be32(h, 8), be32(h, 12), be32(h, 16));
    match be32(h, 0) {
        1 => {
            if direction > 1 { return Err(bad("direction")) }
            if ep > 15 { return Err(bad("endpoint")) }
            let (length, n) = (be32(h, 24), be32(h, 32));
            if length > MAX_TRANSFER { return Err(bad("transfer too long")) }
            // The specification says 0xffffffff for everything but isochronous transfers; Linux sends 0.
            let n = if n == u32::MAX { 0 } else { n as usize };
            if n > MAX_PACKETS { return Err(bad("too many packets")) }
            let setup: [u8; 8] = h[40..48].try_into().unwrap();
            if ep == 0 {
                let asked = u16::from_le_bytes([setup[6], setup[7]]) as u32;
                if n > 0 || length > asked || (length > 0 && (setup[0] & 0x80 != 0) != (direction == 1)) { return Err(bad("control request")) }
            }
            let s = Submit { seq, devid, input: direction == 1, ep: ep as u8, flags: be32(h, 20), length, start_frame: be32(h, 28), interval: be32(h, 36), setup, packets: Vec::new(), data: Vec::new() };
            Ok((Command::Submit(s), if direction == 0 { length as usize } else { 0 }, n))
        }
        2 => Ok((Command::Unlink { seq, devid, target: be32(h, 20) }, 0, 0)),
        _ => Err(bad("unknown command")),
    }
}
/// Packets have to lie behind each other and fill the transfer exactly or leave its end unused.
fn lie_well(p: &[Packet], length: u32) -> bool {
    let mut at = 0u64;
    for p in p {
        if p.offset as u64 != at { return false }
        at += p.length as u64;
    }
    at <= length as u64
}

impl Command {
    pub fn seq(&self) -> u32 { match self { Command::Submit(s) => s.seq, Command::Unlink { seq, .. } => *seq } }

    /// Reads one command from the driver's connection.
    pub fn read(r: &mut impl Read) -> io::Result<Self> {
        let mut h = [0; HEADER];
        r.read_exact(&mut h)?;
        let (mut c, data, n) = command_head(&h)?;
        if let Command::Submit(s) = &mut c {
            s.data = vec![0; data];
            r.read_exact(&mut s.data)?;
            let mut p = vec![0; n * 16];
            r.read_exact(&mut p)?;
            s.packets = read_packets(&p);
            if n > 0 && !lie_well(&s.packets, s.length) { return Err(bad("packets")) }
        }
        Ok(c)
    }
    pub fn parse(mut b: &[u8]) -> io::Result<Self> {
        let c = Self::read(&mut b)?;
        if b.is_empty() { Ok(c) } else { Err(bad("bytes left over")) }
    }
    /// Appends the message.
    pub fn write(&self, v: &mut Vec<u8>) {
        match self {
            Command::Submit(s) => {
                head(v, [1, s.seq, s.devid, s.input as u32, s.ep as u32]);
                head(v, [s.flags, s.length, s.start_frame, if s.packets.is_empty() { u32::MAX } else { s.packets.len() as u32 }, s.interval]);
                v.extend(s.setup);
                v.extend(&s.data);
                packets(v, &s.packets);
            }
            Command::Unlink { seq, devid, target } => {
                head(v, [2, *seq, *devid, 0, 0]);
                v.extend(target.to_be_bytes());
                v.extend([0; 24]);
            }
        }
    }
}

impl Reply {
    pub fn seq(&self) -> u32 { match self { Reply::Done(d) => d.seq, Reply::Unlinked { seq, .. } => *seq } }

    /// Whether it fits the request is for `Ledger` to say.
    pub fn parse(b: &[u8]) -> io::Result<Self> {
        if b.len() < HEADER { return Err(bad("short message")) }
        let (seq, status) = (be32(b, 4), be32(b, 20) as i32);
        if status > 0 { return Err(bad("status")) }
        match be32(b, 0) {
            3 => {
                let n = be32(b, 32);
                let n = if n == u32::MAX { 0 } else { n as usize };
                if n > MAX_PACKETS || b.len() < HEADER + n * 16 { return Err(bad("packets")) }
                let (data, p) = b[HEADER..].split_at(b.len() - HEADER - n * 16);
                Ok(Reply::Done(Done { seq, status, actual: be32(b, 24), start_frame: be32(b, 28), errors: be32(b, 36), packets: read_packets(p), data: data.to_vec() }))
            }
            4 if b.len() == HEADER => Ok(Reply::Unlinked { seq, status }),
            _ => Err(bad("unknown reply")),
        }
    }
    pub fn write(&self, v: &mut Vec<u8>) {
        match self {
            Reply::Done(d) => {
                head(v, [3, d.seq, 0, 0, 0]);
                head(v, [d.status as u32, d.actual, d.start_frame, if d.packets.is_empty() { u32::MAX } else { d.packets.len() as u32 }, d.errors]);
                v.extend([0; 8]);
                v.extend(&d.data);
                packets(v, &d.packets);
            }
            Reply::Unlinked { seq, status } => {
                head(v, [4, *seq, 0, 0, 0]);
                v.extend(status.to_be_bytes());
                v.extend([0; 24]);
            }
        }
    }
}

/// As a message for the encrypted connection.
pub fn wrap(write: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut v = vec![1];
    write(&mut v);
    v
}

// ---------------------------------------------------------------- the PC's check of every answer

struct Asked { input: bool, length: u32, packets: Vec<u32> }

/// The requests that the driver is waiting for. An answer has to belong to one of them and to fit it, once.
#[derive(Default)]
pub struct Ledger {
    open: HashMap<u32, Asked>,
    /// Number of the UNLINK, and the request that it is about.
    unlinks: HashMap<u32, u32>,
    bytes: u64,
}
impl Ledger {
    pub fn open(&self) -> usize { self.open.len() }

    pub fn sent(&mut self, c: &Command) -> io::Result<()> {
        if self.open.contains_key(&c.seq()) || self.unlinks.contains_key(&c.seq()) { return Err(bad("number used twice")) }
        match c {
            Command::Submit(s) => {
                self.bytes += s.length as u64;
                if self.open.len() >= MAX_OPEN || self.bytes > MAX_BYTES { return Err(bad("too much at once")) }
                self.open.insert(s.seq, Asked { input: s.input, length: s.length, packets: s.packets.iter().map(|p| p.length).collect() });
            }
            Command::Unlink { seq, target, .. } => {
                if self.unlinks.len() >= MAX_OPEN { return Err(bad("too much at once")) }
                self.unlinks.insert(*seq, *target);
            }
        }
        Ok(())
    }
    fn close(&mut self, seq: u32) -> Option<Asked> {
        let a = self.open.remove(&seq)?;
        self.bytes -= a.length as u64;
        Some(a)
    }
    pub fn answered(&mut self, r: &Reply) -> io::Result<()> {
        match r {
            Reply::Done(d) => {
                let a = self.close(d.seq).ok_or_else(|| bad("answer to nothing"))?;
                let fits = d.actual <= a.length && d.packets.len() == a.packets.len()
                    && d.packets.iter().zip(&a.packets).all(|(p, l)| p.length == *l && p.actual <= *l && p.status <= 0)
                    && lie_well(&d.packets, a.length)
                    && d.data.len() as u64 == match (a.input, d.packets.is_empty()) {
                        (false, _) => 0,
                        (true, true) => d.actual as u64,
                        (true, false) => d.packets.iter().map(|p| p.actual as u64).sum(),
                    }
                    && (!a.input || d.packets.is_empty() || d.data.len() == d.actual as usize);
                if fits { Ok(()) } else { Err(bad("answer does not fit the request")) }
            }
            Reply::Unlinked { seq, status } => {
                let target = self.unlinks.remove(seq).ok_or_else(|| bad("answer to nothing"))?;
                // With 0 the request was answered before; with anything else it never will be.
                if *status != 0 { self.close(target); }
                Ok(())
            }
        }
    }
}

// ---------------------------------------------------------------- the start of a USB/IP connection

/// What a USB/IP client may ask before the device is its own.
#[derive(Debug, PartialEq)]
pub enum Opening { List, Import(String) }
impl Opening {
    pub fn read(r: &mut impl Read) -> io::Result<Self> {
        let mut h = [0; 8];
        r.read_exact(&mut h)?;
        if u16::from_be_bytes([h[0], h[1]]) != VERSION { return Err(bad("another USB/IP version")) }
        match u16::from_be_bytes([h[2], h[3]]) {
            0x8005 => Ok(Opening::List),
            0x8003 => {
                let mut b = [0; 32];
                r.read_exact(&mut b)?;
                let n = b.iter().position(|c| *c == 0).ok_or_else(|| bad("bus id"))?;
                String::from_utf8(b[..n].into()).map(Opening::Import).map_err(|_| bad("bus id"))
            }
            _ => Err(bad("unknown request")),
        }
    }
}
/// Nobody gets to see a list: a device is for the one who knows its number.
pub fn empty_list() -> Vec<u8> {
    [&VERSION.to_be_bytes()[..], &[0, 5, 0, 0, 0, 0, 0, 0, 0, 0]].concat()
}
pub const NO_SUCH_DEVICE: [u8; 8] = [1, 0x11, 0, 3, 0, 0, 0, 4];
/// OP_REP_IMPORT with the description of the device.
pub fn imported(d: &Described, bus_id: &str, speed: u8) -> Vec<u8> {
    let mut v = [&VERSION.to_be_bytes()[..], &[0, 3, 0, 0, 0, 0]].concat();
    let fixed = |t: &str, n: usize| { let mut b = t.as_bytes()[..t.len().min(n - 1)].to_vec(); b.resize(n, 0); b };
    v.extend(fixed("/lan-remote", 256));
    v.extend(fixed(bus_id, 32));
    for w in [1, 1, speed as u32] { v.extend(w.to_be_bytes()) }
    for w in [d.vendor, d.product, d.release] { v.extend(w.to_be_bytes()) }
    let c = d.configurations.first();
    v.extend([d.class, d.subclass, d.protocol, c.map_or(0, |c| c.value), d.configurations.len() as u8, c.map_or(0, |c| c.count)]);
    v
}

// ---------------------------------------------------------------- descriptors

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Control, Isochronous, Bulk, Interrupt }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint { pub address: u8, pub kind: Kind, pub size: u16, pub interval: u8 }
#[derive(Clone, Debug, PartialEq)]
pub struct Interface { pub number: u8, pub alternate: u8, pub class: u8, pub subclass: u8, pub protocol: u8, pub endpoints: Vec<Endpoint> }
#[derive(Clone, Debug, PartialEq)]
pub struct Configuration { pub value: u8, pub count: u8, pub interfaces: Vec<Interface> }
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Described {
    /// 0x0200 is USB 2.0.
    pub usb: u16,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    pub vendor: u16,
    pub product: u16,
    pub release: u16,
    pub configurations: Vec<Configuration>,
}

const MAX_CONFIGURATIONS: usize = 8;
const MAX_INTERFACES: usize = 32;
/// Interfaces with all their alternate settings. Some sound cards have dozens.
const MAX_SETTINGS: usize = 256;
pub const MAX_DESCRIPTORS: usize = 256 << 10;

/// Reads the device descriptor and every configuration behind it. Anything that contradicts itself is refused.
pub fn describe(b: &[u8]) -> io::Result<Described> {
    if b.len() > MAX_DESCRIPTORS || b.len() < 18 || b[0] != 18 || b[1] != 1 { return Err(bad("device descriptor")) }
    let le = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let mut d = Described { usb: le(b, 2), class: b[4], subclass: b[5], protocol: b[6], vendor: le(b, 8), product: le(b, 10), release: le(b, 12), configurations: Vec::new() };
    let count = b[17] as usize;
    if count == 0 || count > MAX_CONFIGURATIONS { return Err(bad("number of configurations")) }
    let mut rest = &b[18..];
    while !rest.is_empty() {
        if rest.len() < 9 || rest[0] < 9 || rest[1] != 2 { return Err(bad("configuration descriptor")) }
        let total = le(rest, 2) as usize;
        if total < rest[0] as usize || total > rest.len() { return Err(bad("configuration length")) }
        let (this, next) = rest.split_at(total);
        rest = next;
        let c = configuration(this)?;
        if d.configurations.iter().any(|o| o.value == c.value) { return Err(bad("configuration twice")) }
        d.configurations.push(c);
    }
    // Linux leaves out configurations that it cannot read, so there may be fewer than announced, never more.
    if d.configurations.is_empty() || d.configurations.len() > count { return Err(bad("number of configurations")) }
    Ok(d)
}
fn configuration(b: &[u8]) -> io::Result<Configuration> {
    let mut c = Configuration { value: b[5], count: b[4], interfaces: Vec::new() };
    let mut wanted = 0;
    let mut r = &b[b[0] as usize..];
    while !r.is_empty() {
        let n = r[0] as usize;
        if n < 2 || n > r.len() { return Err(bad("descriptor length")) }
        let (x, next) = r.split_at(n);
        r = next;
        match x[1] {
            4 => {
                if n < 9 { return Err(bad("interface descriptor")) }
                if wanted != 0 { return Err(bad("endpoints missing")) }
                if c.interfaces.len() >= MAX_SETTINGS { return Err(bad("too many interfaces")) }
                if c.interfaces.iter().any(|i| (i.number, i.alternate) == (x[2], x[3])) { return Err(bad("interface twice")) }
                wanted = x[4];
                if wanted > 30 { return Err(bad("number of endpoints")) }
                c.interfaces.push(Interface { number: x[2], alternate: x[3], class: x[5], subclass: x[6], protocol: x[7], endpoints: Vec::new() });
            }
            5 => {
                if n < 7 { return Err(bad("endpoint descriptor")) }
                let i = c.interfaces.last_mut().filter(|_| wanted > 0).ok_or_else(|| bad("endpoint without interface"))?;
                wanted -= 1;
                let address = x[2];
                if address & 0x70 != 0 || address & 15 == 0 || i.endpoints.iter().any(|e| e.address == address) { return Err(bad("endpoint address")) }
                let kind = [Kind::Control, Kind::Isochronous, Kind::Bulk, Kind::Interrupt][(x[3] & 3) as usize];
                i.endpoints.push(Endpoint { address, kind, size: u16::from_le_bytes([x[4], x[5]]), interval: x[6] });
            }
            1 | 2 => return Err(bad("descriptor in the wrong place")),
            _ => {}
        }
    }
    if wanted != 0 { return Err(bad("endpoints missing")) }
    if c.numbers().len() > MAX_INTERFACES { return Err(bad("too many interfaces")) }
    Ok(c)
}
impl Configuration {
    /// Each interface once, however many alternate settings it has.
    pub fn numbers(&self) -> Vec<u8> {
        let mut v: Vec<u8> = self.interfaces.iter().map(|i| i.number).collect();
        v.sort();
        v.dedup();
        v
    }
}
impl Described {
    /// The classes of all interfaces, each once.
    pub fn classes(&self) -> Vec<u8> {
        let mut v: Vec<u8> = self.configurations.iter().flat_map(|c| &c.interfaces).map(|i| i.class).collect();
        v.sort();
        v.dedup();
        v
    }
    /// A word that a person understands.
    pub fn category(&self) -> &'static str {
        if self.vendor == 0x05ac && self.configurations.iter().any(|c| c.interfaces.iter().any(|i| i.class == 6 || i.class == 0xff)) { return "iPhone or iPad" }
        let first = |c: u8| match c {
            1 => Some("Sound"), 2 | 10 => Some("Serial or network"), 3 => Some("Keyboard, mouse or other input"), 6 => Some("Camera or phone"), 7 => Some("Printer"),
            8 => Some("Storage"), 9 => Some("Hub"), 11 => Some("Smart card"), 14 => Some("Video"), 0xe0 => Some("Wireless"), _ => None,
        };
        first(self.class).or_else(|| {
            // A webcam has a microphone and a headset has buttons: the more telling interface counts.
            let all: Vec<u8> = self.configurations.iter().flat_map(|c| &c.interfaces).map(|i| i.class).collect();
            [14, 8, 7, 6, 1, 2, 10, 11, 0xe0, 3].into_iter().find(|c| all.contains(c)).and_then(first)
        }).unwrap_or("Other device")
    }
}

/// What is switched on in the device right now: which endpoint exists, and of what kind it is.
#[derive(Clone, Debug)]
pub struct Active { pub configuration: u8, alternates: HashMap<u8, u8> }
impl Active {
    pub fn new(configuration: u8) -> Self { Self { configuration, alternates: HashMap::new() } }
    pub fn set(&mut self, interface: u8, alternate: u8) { self.alternates.insert(interface, alternate); }
    pub fn endpoint(&self, d: &Described, address: u8) -> Option<Endpoint> {
        let c = d.configurations.iter().find(|c| c.value == self.configuration)?;
        c.interfaces.iter().filter(|i| i.alternate == self.alternates.get(&i.number).copied().unwrap_or(0)).flat_map(|i| &i.endpoints).find(|e| e.address == address).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flash drive: one interface, bulk in and out.
    pub fn stick() -> Vec<u8> {
        let mut v = vec![18, 1, 0, 2, 0, 0, 0, 64, 0x81, 7, 0x67, 0x55, 0, 1, 1, 2, 3, 1];
        v.extend([9, 2, 32, 0, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, 2, 8, 6, 0x50, 0, 7, 5, 0x81, 2, 0, 2, 0, 7, 5, 2, 2, 0, 2, 0]);
        v
    }
    /// A camera: control interface, and a picture interface with two alternate settings.
    fn camera() -> Vec<u8> {
        let mut c = vec![9, 2, 0, 0, 2, 1, 0, 0x80, 250];
        c.extend([8, 11, 0, 2, 14, 3, 0, 0]);
        c.extend([9, 4, 0, 0, 1, 14, 1, 0, 0, 13, 0x24, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 7, 5, 0x83, 3, 16, 0, 6]);
        c.extend([9, 4, 1, 0, 0, 14, 2, 0, 0, 9, 4, 1, 1, 1, 14, 2, 0, 0, 7, 5, 0x81, 5, 0, 0x14, 1]);
        let n = c.len() as u16;
        c[2..4].copy_from_slice(&n.to_le_bytes());
        [vec![18, 1, 0, 2, 0xef, 2, 1, 64, 0x6d, 4, 0x2d, 8, 0x11, 0, 0, 0, 0, 1], c].concat()
    }

    fn submit(input: bool, length: u32) -> Submit {
        Submit { seq: 7, devid: 0x10001, input, ep: 1, length, data: if input { vec![] } else { (0..length).map(|i| i as u8).collect() }, ..Default::default() }
    }

    /// The examples of the specification's tables, byte by byte.
    #[test]
    fn messages_look_as_specified() {
        let mut v = Vec::new();
        Command::Submit(Submit { seq: 1, devid: 0x10002, input: true, ep: 0, flags: 0x200, length: 0x40, setup: [0x80, 6, 0, 1, 0, 0, 0x40, 0], ..Default::default() }).write(&mut v);
        assert_eq!(v, [0, 0, 0, 1, 0, 0, 0, 1, 0, 1, 0, 2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0x40, 0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 0x80, 6, 0, 1, 0, 0, 0x40, 0]);
        let mut v = Vec::new();
        Command::Unlink { seq: 9, devid: 0x10002, target: 5 }.write(&mut v);
        assert_eq!((v.len(), &v[..8], &v[20..24]), (48, &[0, 0, 0, 2, 0, 0, 0, 9][..], &[0, 0, 0, 5][..]));
        let mut v = Vec::new();
        Reply::Unlinked { seq: 9, status: errno::CONNRESET }.write(&mut v);
        assert_eq!((v.len(), &v[..8], &v[20..24]), (48, &[0, 0, 0, 4, 0, 0, 0, 9][..], &[255, 255, 255, 0x98][..]));
        let mut v = Vec::new();
        Reply::Done(Done { seq: 1, actual: 3, data: vec![1, 2, 3], ..Default::default() }).write(&mut v);
        assert_eq!((v.len(), &v[..8], &v[24..28], &v[48..]), (51, &[0, 0, 0, 3, 0, 0, 0, 1][..], &[0, 0, 0, 3][..], &[1, 2, 3][..]));
    }

    #[test]
    fn messages_survive_the_way() {
        let iso = Submit { packets: vec![Packet { offset: 0, length: 100, ..Default::default() }, Packet { offset: 100, length: 50, ..Default::default() }], ..submit(false, 150) };
        for c in [Command::Submit(submit(true, 512)), Command::Submit(submit(false, 700)), Command::Submit(iso), Command::Unlink { seq: 3, devid: 1, target: 2 }] {
            let mut v = Vec::new();
            c.write(&mut v);
            assert_eq!(Command::parse(&v).unwrap(), c);
            assert!(Command::parse(&v[..v.len() - 1]).is_err(), "cut off");
            v.push(0);
            assert!(Command::parse(&v).is_err(), "too long");
        }
        let iso = Done { seq: 4, actual: 30, errors: 1, packets: vec![Packet { length: 20, actual: 20, ..Default::default() }, Packet { offset: 20, length: 20, actual: 10, status: -71 }], data: vec![5; 30], ..Default::default() };
        for r in [Reply::Done(iso), Reply::Done(Done { seq: 1, status: errno::PIPE, ..Default::default() }), Reply::Unlinked { seq: 2, status: 0 }] {
            let mut v = Vec::new();
            r.write(&mut v);
            assert_eq!(Reply::parse(&v).unwrap(), r);
        }
    }

    #[test]
    fn malformed_commands_are_refused() {
        let good = |f: &dyn Fn(&mut Vec<u8>)| { let mut v = Vec::new(); Command::Submit(submit(true, 512)).write(&mut v); f(&mut v); Command::parse(&v) };
        assert!(good(&|_| ()).is_ok());
        assert!(good(&|v| v[3] = 9).is_err(), "unknown command");
        assert!(good(&|v| v[3] = 3).is_err(), "a reply is not a command");
        assert!(good(&|v| v[15] = 2).is_err(), "direction");
        assert!(good(&|v| v[19] = 16).is_err(), "endpoint");
        assert!(good(&|v| v[24] = 0x7f).is_err(), "two gigabytes");
        assert!(good(&|v| v[24..28].copy_from_slice(&(MAX_TRANSFER + 1).to_be_bytes())).is_err());
        assert!(good(&|v| v[32..36].copy_from_slice(&5000u32.to_be_bytes())).is_err(), "packets");
        assert!(good(&|v| { v[32..36].copy_from_slice(&1u32.to_be_bytes()); v.extend([0, 0, 0, 9, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]) }).is_err(), "a packet outside");
        // A control request that says one length and brings another, or goes the other way.
        let control = |setup, input, length| { let mut v = Vec::new(); Command::Submit(Submit { ep: 0, setup, input, ..submit(input, length) }).write(&mut v); Command::parse(&v) };
        assert!(control([0x80, 6, 0, 1, 0, 0, 18, 0], true, 18).is_ok());
        assert!(control([0x80, 6, 0, 1, 0, 0, 18, 0], true, 19).is_err());
        assert!(control([0x80, 6, 0, 1, 0, 0, 18, 0], false, 18).is_err());
    }

    #[test]
    fn nothing_makes_the_readers_panic() {
        let mut x = 0x1234_5678u32;
        let mut next = || { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x };
        let seeds = [stick(), camera(), { let mut v = Vec::new(); Command::Submit(submit(false, 64)).write(&mut v); v }, { let mut v = Vec::new(); Reply::Done(Done { seq: 1, actual: 9, data: vec![1; 9], ..Default::default() }).write(&mut v); v }];
        for i in 0..200_000 {
            let mut v = seeds[i % 4].clone();
            for _ in 0..1 + next() % 4 { let n = v.len() as u32; v[(next() % n) as usize] = next() as u8; }
            if next() % 4 == 0 { v.truncate((next() % v.len() as u32) as usize); }
            let (_, _, _, _) = (describe(&v), Command::parse(&v), Reply::parse(&v), open(&v));
            let _ = Opening::read(&mut &v[..]);
        }
    }

    #[test]
    fn answers_have_to_fit() {
        let mut l = Ledger::default();
        let ask = |l: &mut Ledger, seq, input| l.sent(&Command::Submit(Submit { seq, ..submit(input, 512) }));
        let done = |seq, actual, n| Reply::Done(Done { seq, actual, data: vec![0; n], ..Default::default() });
        ask(&mut l, 1, true).unwrap();
        assert!(ask(&mut l, 1, true).is_err(), "number in use");
        l.answered(&done(1, 512, 512)).unwrap();
        assert!(l.answered(&done(1, 512, 512)).is_err(), "answered twice");
        for (input, actual, n) in [(true, 513, 513), (true, 100, 99), (true, 100, 101), (false, 512, 512), (false, 513, 0)] {
            let mut l = Ledger::default();
            ask(&mut l, 2, input).unwrap();
            assert!(l.answered(&done(2, actual, n)).is_err(), "{input} {actual} {n}");
        }
        ask(&mut l, 3, false).unwrap();
        l.answered(&done(3, 512, 0)).unwrap();
        assert!(l.answered(&done(99, 0, 0)).is_err(), "never asked");
        assert_eq!((l.open(), l.bytes), (0, 0));
    }

    #[test]
    fn cancelling_closes_exactly_one() {
        let mut l = Ledger::default();
        for seq in [1, 2] { l.sent(&Command::Submit(Submit { seq, ..submit(true, 64) })).unwrap() }
        l.sent(&Command::Unlink { seq: 3, devid: 1, target: 1 }).unwrap();
        l.answered(&Reply::Unlinked { seq: 3, status: errno::CONNRESET }).unwrap();
        assert_eq!(l.open(), 1);
        assert!(l.answered(&Reply::Done(Done { seq: 1, ..Default::default() })).is_err(), "cancelled and answered");
        // The answer was already under way when the request was cancelled.
        l.sent(&Command::Unlink { seq: 4, devid: 1, target: 2 }).unwrap();
        l.answered(&Reply::Done(Done { seq: 2, ..Default::default() })).unwrap();
        l.answered(&Reply::Unlinked { seq: 4, status: 0 }).unwrap();
        assert!(l.answered(&Reply::Unlinked { seq: 4, status: 0 }).is_err());
        assert_eq!(l.open(), 0);
    }

    #[test]
    fn there_is_a_limit_to_everything() {
        let mut l = Ledger::default();
        let n = (1..).take_while(|i| l.sent(&Command::Submit(Submit { seq: *i, ..submit(true, MAX_TRANSFER) })).is_ok()).count();
        assert_eq!(n as u64, MAX_BYTES / MAX_TRANSFER as u64);
        let mut l = Ledger::default();
        assert_eq!((1..).take_while(|i| l.sent(&Command::Submit(Submit { seq: *i, ..submit(true, 8) })).is_ok()).count(), MAX_OPEN);
    }

    #[test]
    fn devices_are_described() {
        let d = describe(&stick()).unwrap();
        assert_eq!((d.vendor, d.product, d.usb, d.category()), (0x781, 0x5567, 0x200, "Storage"));
        assert_eq!(d.configurations[0].interfaces[0].endpoints[0], Endpoint { address: 0x81, kind: Kind::Bulk, size: 512, interval: 0 });
        let d = describe(&camera()).unwrap();
        assert_eq!((d.category(), d.configurations[0].numbers()), ("Video", vec![0, 1]));
        // The picture's endpoint exists only after its alternate setting is chosen.
        let mut a = Active::new(1);
        assert_eq!(a.endpoint(&d, 0x81), None);
        assert_eq!(a.endpoint(&d, 0x83).unwrap().kind, Kind::Interrupt);
        a.set(1, 1);
        assert_eq!(a.endpoint(&d, 0x81).unwrap().kind, Kind::Isochronous);
        let m = imported(&describe(&stick()).unwrap(), "abc", 3);
        assert_eq!((m.len(), &m[..8], &m[8 + 256..8 + 259], &m[8 + 288 + 8..8 + 288 + 12]), (8 + 312, &[1, 0x11, 0, 3, 0, 0, 0, 0][..], &b"abc"[..], &[0, 0, 0, 3][..]));
    }

    #[test]
    fn lying_descriptors_are_refused() {
        let with = |f: &dyn Fn(&mut Vec<u8>)| { let mut v = stick(); f(&mut v); describe(&v) };
        assert!(with(&|_| ()).is_ok());
        assert!(with(&|v| v[0] = 17).is_err(), "device length");
        assert!(with(&|v| v[17] = 0).is_err(), "no configuration");
        assert!(with(&|v| v[20] = 200).is_err(), "longer than it is");
        assert!(with(&|v| v[20] = 8).is_err(), "shorter than itself");
        assert!(with(&|v| v[27] = 0).is_err(), "a descriptor without length would never end");
        assert!(with(&|v| v[31] = 3).is_err(), "an endpoint missing");
        assert!(with(&|v| v[31] = 1).is_err(), "an endpoint too many");
        assert!(with(&|v| v[38] = 2).is_err(), "the same endpoint twice");
        assert!(with(&|v| v[38] = 0x80).is_err(), "endpoint zero");
        assert!(with(&|v| { let c = v[18..].to_vec(); v.extend(c) }).is_err(), "more configurations than announced");
        assert!(describe(&stick()[..18]).is_err(), "nothing but the device");
    }

    #[test]
    fn the_start_of_a_connection() {
        let mut m = vec![1, 0x11, 0x80, 3, 0, 0, 0, 0];
        m.extend(b"token");
        m.resize(40, 0);
        assert_eq!(Opening::read(&mut &m[..]).unwrap(), Opening::Import("token".into()));
        assert_eq!(Opening::read(&mut &[1, 0x11, 0x80, 5, 0, 0, 0, 0][..]).unwrap(), Opening::List);
        assert!(Opening::read(&mut &[1, 6, 0x80, 5, 0, 0, 0, 0][..]).is_err(), "another version");
        m[8..].fill(b'x');
        assert!(Opening::read(&mut &m[..]).is_err(), "a name without an end");
        assert_eq!(empty_list().len(), 12);
    }

    #[test]
    fn notes_and_messages_do_not_mix() {
        let n = Note::End(Why::Gone);
        assert_eq!(open(&note(&n)).unwrap(), Envelope::Note(n));
        assert_eq!(open(&wrap(|v| v.extend([1, 2]))).unwrap(), Envelope::Usb(&[1, 2]));
        assert!(open(&[]).is_err() && open(&[7, 1]).is_err());
    }
}
