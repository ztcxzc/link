// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! A USB device through the Linux kernel's usbfs, on the file that Android opens for an app once the user has allowed
//! the device (`UsbDeviceConnection.getFileDescriptor`). Android's own Java interface can neither do isochronous transfers
//! nor tell apart why a transfer failed; the kernel's can, and it is the way that libusb goes as well.
//!
//! Structures and numbers are those of `linux/usbdevice_fs.h`.

use lanremote_client::usb::Device;
use lanremote_proto::usb::{describe, Described, Done, Kind, Packet, Submit, MAX_DESCRIPTORS};
use std::collections::HashMap;
use std::ffi::c_void;
use std::io;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[repr(C)]
struct Urb { kind: u8, endpoint: u8, status: i32, flags: u32, buffer: *mut c_void, buffer_length: i32, actual_length: i32, start_frame: i32, packets: i32, error_count: i32, signal: u32, context: *mut c_void }
#[repr(C)]
#[derive(Clone, Copy)]
struct Iso { length: u32, actual: u32, status: u32 }
#[repr(C)]
struct Control { kind: u8, request: u8, value: u16, index: u16, length: u16, timeout: u32, data: *mut c_void }
#[repr(C)]
struct Setting { interface: u32, alternate: u32 }
#[repr(C)]
struct Claim { interface: u32, flags: u32, driver: [u8; 256] }
#[repr(C)]
struct Inner { interface: i32, code: i32, data: *mut c_void }

const fn code(dir: u32, n: u32, size: usize) -> u32 { dir << 30 | (size as u32) << 16 | 0x55 << 8 | n }
const CONTROL: u32 = code(3, 0, size_of::<Control>());
const SET_INTERFACE: u32 = code(2, 4, size_of::<Setting>());
const SET_CONFIGURATION: u32 = code(2, 5, 4);
const SUBMIT: u32 = code(2, 10, size_of::<Urb>());
const DISCARD: u32 = code(0, 11, 0);
const REAP_NOW: u32 = code(1, 13, size_of::<*mut c_void>());
const RELEASE: u32 = code(2, 16, 4);
const INNER: u32 = code(3, 18, size_of::<Inner>());
const RESET: u32 = code(0, 20, 0);
const CLEAR_HALT: u32 = code(2, 21, 4);
const CONNECT: u32 = code(0, 23, 0);
const DISCONNECT_CLAIM: u32 = code(2, 27, size_of::<Claim>());
const GET_SPEED: u32 = code(0, 31, 0);

/// More packets than this the kernel does not take in one request.
const PACKETS: usize = 128;

struct Flight {
    /// Headers with their packet lists. In words, so that they are aligned.
    urbs: Vec<Box<[u64]>>,
    buffer: Vec<u8>,
    left: usize,
    input: bool,
    control: bool,
    length: u32,
    packets: Vec<Packet>,
    /// A later part could not be started.
    failed: i32,
}
// The pointers inside lead into the flight's own memory.
unsafe impl Send for Flight {}

pub struct Usbfs { fd: i32, about: Described, flights: Mutex<HashMap<u32, Flight>>, claimed: Mutex<Vec<u8>>, configuration: Mutex<u8> }

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

impl Usbfs {
    /// The file stays the caller's, who keeps it open until this is dropped. Takes the device away from the tablet's own drivers.
    pub fn open(fd: i32) -> io::Result<(Self, Vec<u8>, u8, u8)> {
        let mut d = vec![0; MAX_DESCRIPTORS];
        let n = unsafe { libc::pread(fd, d.as_mut_ptr().cast(), d.len(), 0) };
        if n <= 0 { return Err(io::Error::last_os_error()) }
        d.truncate(n as usize);
        let about = describe(&d)?;
        let mut s = Self { fd, about, flights: Mutex::default(), claimed: Mutex::default(), configuration: Mutex::new(0) };
        let mut now = [0u8; 1];
        let mut c = Control { kind: 0x80, request: 8, value: 0, index: 0, length: 1, timeout: 1000, data: now.as_mut_ptr().cast() };
        let value = if s.ask(CONTROL, &mut c as *mut _ as usize).is_ok() { now[0] } else { s.about.configurations[0].value };
        *s.configuration.get_mut().unwrap() = value;
        let speed = match s.ask(GET_SPEED, 0) { Ok(n @ 1..=6) => n as u8, _ => s.guess() };
        s.claim().map_err(io::Error::from_raw_os_error)?;
        Ok((s, d, value, speed))
    }
    /// Kernels before 5.2 do not tell. Packets of more than 64 bytes exist from high speed on.
    fn guess(&self) -> u8 {
        let big = self.about.configurations.iter().flat_map(|c| &c.interfaces).flat_map(|i| &i.endpoints).map(|e| e.size & 0x7ff).max().unwrap_or(0);
        if self.about.usb >= 0x300 && big >= 1024 { 5 } else if self.about.usb >= 0x200 && big > 64 { 3 } else { 2 }
    }
    /// The positive error number on failure.
    fn ask(&self, what: u32, with: usize) -> Result<i32, i32> {
        loop {
            let r = unsafe { libc::ioctl(self.fd, what as _, with) };
            if r >= 0 { return Ok(r) }
            let e = io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO);
            if e != libc::EINTR { return Err(e) }
        }
    }
    fn number(&self, what: u32, n: u32) -> Result<(), i32> { self.ask(what, &n as *const u32 as usize).map(|_| ()).map_err(|e| -e) }

    /// Every interface of the running configuration, also those that a driver of the tablet holds.
    fn claim(&self) -> Result<(), i32> {
        let value = *locked(&self.configuration);
        let Some(c) = self.about.configurations.iter().find(|c| c.value == value) else { return Ok(()) };
        let mut mine = locked(&self.claimed);
        for i in c.numbers() {
            let mut c = Claim { interface: i as u32, flags: 0, driver: [0; 256] };
            self.ask(DISCONNECT_CLAIM, &mut c as *mut _ as usize)?;
            mine.push(i);
        }
        Ok(())
    }
    fn unclaim(&self) -> Vec<u8> {
        let v = std::mem::take(&mut *locked(&self.claimed));
        for i in &v { let _ = self.number(RELEASE, *i as u32); }
        v
    }

    fn collect(&self, out: &mut Vec<Done>) -> io::Result<()> {
        loop {
            let mut urb: *mut Urb = std::ptr::null_mut();
            match self.ask(REAP_NOW, &mut urb as *mut _ as usize) {
                Ok(_) => {}
                Err(libc::EAGAIN) => return Ok(()),
                Err(e) => return Err(io::Error::from_raw_os_error(e)),
            }
            // What the kernel returns is one of the headers below, which live until all parts are back.
            let seq = unsafe { (*urb).context } as usize as u32;
            let mut all = locked(&self.flights);
            let Some(f) = all.get_mut(&seq) else { continue };
            f.left -= 1;
            if f.left == 0 { out.push(all.remove(&seq).unwrap().done(seq)); }
        }
    }
    /// Parts that are finished already, or were never started, the kernel does not mind.
    fn discard(&self, f: &Flight) { for u in &f.urbs { let _ = self.ask(DISCARD, u.as_ptr() as usize); } }
}

const HEAD: usize = size_of::<Urb>();
fn header(u: &[u64]) -> &Urb { unsafe { &*u.as_ptr().cast() } }
fn list(u: &[u64], n: usize) -> &[Iso] { unsafe { std::slice::from_raw_parts(u.as_ptr().cast::<u8>().add(HEAD).cast(), n) } }

impl Flight {
    fn done(self, seq: u32) -> Done {
        let first = header(&self.urbs[0]);
        let mut d = Done { seq, status: first.status, start_frame: first.start_frame as u32, ..Default::default() };
        if self.packets.is_empty() {
            let n = (first.actual_length.max(0) as u32).min(self.length);
            d.actual = n;
            let from = if self.control { 8 } else { 0 };
            if self.input { d.data = self.buffer[from..from + n as usize].to_vec(); }
            return d;
        }
        d.packets = self.packets;
        for (i, p) in d.packets.iter_mut().enumerate() {
            let (u, k) = (&self.urbs[i / PACKETS], i % PACKETS);
            let (h, started) = (header(u), self.failed == 0 || i / PACKETS < self.urbs.len());
            let iso = list(u, h.packets as usize)[k];
            (p.actual, p.status) = if started { (iso.actual.min(p.length), (iso.status as i32).min(0)) } else { (0, self.failed) };
            if p.status != 0 { d.errors += 1; }
            if self.input { d.data.extend(&self.buffer[p.offset as usize..][..p.actual as usize]); }
            d.actual += p.actual;
        }
        d.status = self.urbs.iter().map(|u| header(u).status).find(|s| *s != 0).unwrap_or(self.failed);
        d
    }
}

impl Device for Usbfs {
    fn submit(&self, s: &Submit, kind: Kind) -> Result<(), i32> {
        let control = kind == Kind::Control;
        let mut buffer = if control {
            let mut b = s.setup.to_vec();
            // The kernel wants room for as much as the request names, even if the PC expects less.
            if s.input { b.resize(8 + u16::from_le_bytes([s.setup[6], s.setup[7]]) as usize, 0) } else { b.extend(&s.data) }
            b
        } else if s.input { vec![0; s.length as usize] } else { s.data.clone() };
        let (number, wanted) = match kind { Kind::Isochronous => (0, 2), Kind::Interrupt => (1, s.flags & 1), Kind::Control => (2, s.flags & 1), Kind::Bulk => (3, s.flags & 0x41) };
        let base = buffer.as_mut_ptr();
        let make = |from: usize, length: usize, packets: &[Packet]| {
            let mut u = vec![0u64; (HEAD + packets.len() * size_of::<Iso>()).div_ceil(8)].into_boxed_slice();
            unsafe {
                u.as_mut_ptr().cast::<Urb>().write(Urb {
                    kind: number, endpoint: if control { 0 } else { s.address() }, status: 0, flags: wanted, buffer: base.add(from).cast(), buffer_length: length as i32, actual_length: 0,
                    start_frame: 0, packets: packets.len() as i32, error_count: 0, signal: 0, context: s.seq as usize as *mut c_void,
                });
                let l = u.as_mut_ptr().cast::<u8>().add(HEAD).cast::<Iso>();
                for (i, p) in packets.iter().enumerate() { l.add(i).write(Iso { length: p.length, actual: 0, status: 0 }) }
            }
            u
        };
        let mut urbs = Vec::new();
        if s.packets.is_empty() { urbs.push(make(0, buffer.len(), &[])) }
        for p in s.packets.chunks(PACKETS) { urbs.push(make(p[0].offset as usize, p.iter().map(|p| p.length as usize).sum(), p)) }
        let mut f = Flight { left: 0, urbs, buffer, input: s.input, control, length: s.length, packets: s.packets.clone(), failed: 0 };
        // Under the lock, so that no part can come back before the flight is on the list.
        let mut all = locked(&self.flights);
        for u in &mut f.urbs {
            match self.ask(SUBMIT, u.as_mut_ptr() as usize) {
                Ok(_) => f.left += 1,
                Err(e) if f.left == 0 => return Err(-e),
                Err(e) => { f.failed = -e; break }
            }
        }
        if f.failed != 0 { self.discard(&f) }
        all.insert(s.seq, f);
        Ok(())
    }
    fn cancel(&self, seq: u32) {
        // The kernel waits until the request has stopped; it comes back through `reap` like any other. Under the lock, because
        // the kernel knows a request by its address, which the next one could have by now.
        if let Some(f) = locked(&self.flights).get(&seq) { self.discard(f) }
    }
    fn reap(&self, out: &mut Vec<Done>) -> io::Result<()> {
        let mut p = libc::pollfd { fd: self.fd, events: libc::POLLOUT, revents: 0 };
        if unsafe { libc::poll(&mut p, 1, 500) } == 0 { return Ok(()) }
        self.collect(out)
    }
    fn configure(&self, value: u8) -> Result<(), i32> {
        self.unclaim();
        let r = self.number(SET_CONFIGURATION, if value == 0 { u32::MAX } else { value as u32 });
        if r.is_ok() { *locked(&self.configuration) = value; }
        self.claim().map_err(|e| -e)?;
        r
    }
    fn alternate(&self, interface: u8, setting: u8) -> Result<(), i32> {
        let s = Setting { interface: interface as u32, alternate: setting as u32 };
        self.ask(SET_INTERFACE, &s as *const _ as usize).map(|_| ()).map_err(|e| -e)
    }
    fn clear_halt(&self, address: u8) -> Result<(), i32> { self.number(CLEAR_HALT, address as u32) }
    fn reset(&self) -> Result<(), i32> {
        // A reset takes the interfaces away from whoever holds them.
        self.unclaim();
        let r = self.ask(RESET, 0).map(|_| ()).map_err(|e| -e);
        self.claim().map_err(|e| -e)?;
        r
    }
    fn release(&self) {
        for f in locked(&self.flights).values() { self.discard(f) }
        // The kernel writes into the buffers when a request is collected, so they stay until then.
        let (mut out, t) = (Vec::new(), Instant::now());
        while !locked(&self.flights).is_empty() && self.collect(&mut out).is_ok() && t.elapsed() < Duration::from_secs(1) { std::thread::sleep(Duration::from_millis(2)) }
        for i in self.unclaim() {
            let mut c = Inner { interface: i as i32, code: CONNECT as i32, data: std::ptr::null_mut() };
            let _ = self.ask(INNER, &mut c as *mut _ as usize);
        }
    }
}
