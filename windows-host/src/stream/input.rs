// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Applies the client's input to Windows, and reports the pointer back.

use lanremote_proto::datagram::{Opener, Sealer};
use lanremote_proto::input::{Event, HostState, Receiver};
use lanremote_proto::control::MediaKeys;
use super::gaming::Post;
use super::pad::Pads;
use super::road::Road;
use lanremote_proto::fast::Feedback;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Link {
    road: Road,
    sealer: Mutex<(Sealer, Vec<u8>)>,
    next_input: AtomicU32,
    pub shape: AtomicU32,
    /// left, top, right, bottom of the captured display
    rect: [AtomicI32; 4],
    pub stop: AtomicBool,
    pub silent: AtomicBool,
    allowed: bool,
    /// A game is streamed: the tablet says more, and the game may want movement instead of positions.
    pub gaming: AtomicBool,
    pub ear: Mutex<Option<Ear>>,
    /// When the tablet was last heard.
    pub heard_us: AtomicU32,
    /// Microseconds from each datagram's arrival until Windows had its input, during a game.
    pub took: Mutex<Vec<u32>>,
}

/// Where the tablet's word on a game's pictures goes: what it misses straight to the sender, the rest to the loop.
pub struct Ear {
    pub feedback: Sender<Feedback>,
    pub repeat: Sender<Post>,
}

/// Whether the program in front has taken the pointer for itself, as games do in which the mouse turns the view.
fn held_by_game(rect: &RECT) -> bool {
    let (mut ci, mut clip) = (CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() }, RECT::default());
    let hidden = unsafe { GetCursorInfo(&mut ci) }.is_ok() && ci.flags.0 & CURSOR_SHOWING.0 == 0;
    // Some leave it visible and hold it in one spot.
    let caught = unsafe { GetClipCursor(&mut clip) }.is_ok() && (clip.right - clip.left) * 4 < rect.right - rect.left && (clip.bottom - clip.top) * 4 < rect.bottom - rect.top;
    hidden || caught
}

impl Link {
    pub fn new(socket: UdpSocket, keys: &MediaKeys, allowed: bool) -> Self {
        let _ = socket.set_read_timeout(Some(Duration::from_millis(100)));
        Self {
            road: Road::new(socket),
            sealer: Mutex::new((Sealer::new(&keys.input_down), Vec::with_capacity(128))),
            next_input: AtomicU32::new(0),
            shape: AtomicU32::new(0),
            rect: Default::default(),
            stop: AtomicBool::new(false),
            silent: AtomicBool::new(false),
            allowed,
            gaming: AtomicBool::new(false),
            ear: Mutex::default(),
            heard_us: AtomicU32::new(0),
            took: Mutex::default(),
        }
    }
    /// The lower half of the first input that Windows has not been told.
    pub fn next_input(&self) -> u16 {
        self.next_input.load(Relaxed) as u16
    }
    pub fn set_rect(&self, r: &RECT) {
        for (a, v) in self.rect.iter().zip([r.left, r.top, r.right, r.bottom]) {
            a.store(v, Relaxed);
        }
    }
    fn get_rect(&self) -> RECT {
        let v = |i: usize| self.rect[i].load(Relaxed);
        RECT { left: v(0), top: v(1), right: v(2), bottom: v(3) }
    }
    /// Sends the current pointer. `echo_us` is non-zero when answering an input datagram.
    pub fn report(&self, echo_us: u32) {
        let mut ci = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        let ok = unsafe { GetCursorInfo(&mut ci).is_ok() } || (super::follow() && unsafe { GetCursorInfo(&mut ci).is_ok() });
        let r = self.get_rect();
        let POINT { x, y } = ci.ptScreenPos;
        let state = HostState {
            echo_us,
            host_clock_us: super::clock_us(),
            next_input: self.next_input.load(Relaxed),
            cursor_visible: ok && ci.flags.0 & CURSOR_SHOWING.0 != 0 && x >= r.left && x < r.right && y >= r.top && y < r.bottom,
            cursor_x: x - r.left,
            cursor_y: y - r.top,
            cursor_shape: self.shape.load(Relaxed),
            cursor_held: self.gaming.load(Relaxed) && held_by_game(&r),
        };
        let mut g = self.sealer.lock().unwrap();
        let (s, buf) = &mut *g;
        s.seal(buf, |o| state.write(o));
        self.road.send(buf);
    }

    /// Runs until `stop`. Everything still held down is released at the end.
    pub fn run(&self, keys: &MediaKeys) {
        let (mut opener, mut rx, mut held, mut buf) = (Opener::new(&keys.input_up), Receiver::default(), Held::default(), [0u8; 2048]);
        let (mut last, mut last_report, mut newest) = (None::<Instant>, Instant::now(), 0u32);
        self.report(0); // opens the way through the firewall for the client's first datagram
        while !self.stop.load(Relaxed) {
            // A reset only means the client's socket is not open yet.
            if let Some(n) = self.road.recv(&mut buf) {
                let arrived = super::clock_us();
                if let Some(plain) = opener.open(&mut buf[..n]) {
                    let (rect, gaming, before) = (self.get_rect(), self.gaming.load(Relaxed), rx.next());
                    let grabbed = gaming && held_by_game(&rect);
                    let apply = |e| match e {
                        _ if !self.allowed => {}
                        // The game adds these up itself; Windows' pointer, and its acceleration, play no part.
                        Event::MoveBy { dx, dy } if grabbed => send(&[mouse(MOUSEEVENTF_MOVE, dx as i32, dy as i32, 0)]),
                        e => held.apply(e, &rect),
                    };
                    let read = rx.read_all(plain, apply);
                    held.pads.tell();
                    if let Some((clock, rest)) = read {
                        self.next_input.store(rx.next(), Relaxed);
                        self.heard_us.store(arrived, Relaxed);
                        if gaming {
                            if rx.next() != before { let mut t = self.took.lock().unwrap(); if t.len() < 4096 { t.push(super::clock_us().wrapping_sub(arrived)) } }
                            // Of two that overtook each other, the older one knows less.
                            if let Some(mut f) = Feedback::read(rest).filter(|_| clock.wrapping_sub(newest) as i32 > 0) {
                                newest = clock;
                                if let Some(ear) = &*self.ear.lock().unwrap() {
                                    let missing = std::mem::take(&mut f.missing);
                                    if !missing.is_empty() { let _ = ear.repeat.send(Post::Again(missing)); }
                                    let _ = ear.feedback.send(f);
                                }
                            }
                        }
                        self.report(clock.max(1));
                        last = Some(Instant::now());
                        last_report = Instant::now();
                        self.silent.store(false, Relaxed);
                    }
                }
            }
            // Also without news from the client: a controller plugged in just now only takes its state a moment later.
            held.pads.tell();
            let quiet = last.map_or(Duration::MAX, |t| t.elapsed());
            if last.is_some() && quiet > Duration::from_millis(1500) && !self.silent.swap(true, Relaxed) {
                // A key must not stay pressed because the Wi-Fi dropped.
                held.apply(Event::ReleaseAll, &self.get_rect());
            }
            if last_report.elapsed() > if last.is_none() { Duration::from_millis(100) } else { Duration::from_millis(500) } {
                self.report(0);
                last_report = Instant::now();
            }
        }
        held.apply(Event::ReleaseAll, &self.get_rect());
    }
}

/// Remembers what is held down, so that it can always be let go again.
struct Held {
    keys: [bool; 256],
    buttons: [bool; 5],
    pads: Pads,
}
impl Default for Held {
    fn default() -> Self {
        Self { keys: [false; 256], buttons: [false; 5], pads: Pads::default() }
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}
fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}
fn send(i: &[INPUT]) {
    let go = || unsafe { SendInput(i, size_of::<INPUT>() as i32) } != 0;
    // Refused when the lock screen or a permission prompt has just come up.
    if !go() && super::follow() {
        go();
    }
}

/// Keys whose scan code carries the E0 prefix.
fn extended(vk: u8) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2C..=0x2E | 0x5B..=0x5D | 0x6F | 0x90 | 0xA3 | 0xA5 | 0xA6..=0xB7)
}

/// A client position mapped to the 0..=65535 scale SendInput uses across all displays.
pub fn absolute(x: u16, y: u16, r: &RECT, virt: (i32, i32, i32, i32)) -> (i32, i32) {
    let px = |v: u16, a: i32, b: i32| a as i64 + ((v as i64 * (b - a) as i64) >> 16).clamp(0, (b - a - 1).max(0) as i64);
    // Half a pixel is added so that Windows' own rounding lands on the intended pixel.
    let norm = |p: i64, o: i32, n: i32| (((p - o as i64) * 65536 + 32768) / n.max(1) as i64) as i32;
    (norm(px(x, r.left, r.right), virt.0, virt.2), norm(px(y, r.top, r.bottom), virt.1, virt.3))
}

impl Held {
    fn apply(&mut self, e: Event, rect: &RECT) {
        match e {
            Event::Move { x, y } => {
                let m = |i| unsafe { GetSystemMetrics(i) };
                let (dx, dy) = absolute(x, y, rect, (m(SM_XVIRTUALSCREEN), m(SM_YVIRTUALSCREEN), m(SM_CXVIRTUALSCREEN), m(SM_CYVIRTUALSCREEN)));
                send(&[mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, dx, dy, 0)]);
            }
            Event::MoveBy { dx, dy } => {
                // Positioned exactly, so that Windows' pointer acceleration is not applied on top of ours.
                let mut p = POINT::default();
                if unsafe { GetCursorPos(&mut p) }.is_ok() || (super::follow() && unsafe { GetCursorPos(&mut p) }.is_ok()) {
                    let x = (p.x + dx as i32).clamp(rect.left, rect.right - 1) - rect.left;
                    let y = (p.y + dy as i32).clamp(rect.top, rect.bottom - 1) - rect.top;
                    let scale = |v: i32, n: i32| (((v as i64) << 16) / n.max(1) as i64 + 32).min(65535) as u16;
                    self.apply(Event::Move { x: scale(x, rect.right - rect.left), y: scale(y, rect.bottom - rect.top) }, rect);
                }
            }
            Event::Button { button, down } => {
                let b = button as usize;
                if b >= 5 || (!down && !self.buttons[b]) {
                    return;
                }
                self.buttons[b] = down;
                let (f, data) = match (button, down) {
                    (0, true) => (MOUSEEVENTF_LEFTDOWN, 0),
                    (0, false) => (MOUSEEVENTF_LEFTUP, 0),
                    (1, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
                    (1, false) => (MOUSEEVENTF_RIGHTUP, 0),
                    (2, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
                    (2, false) => (MOUSEEVENTF_MIDDLEUP, 0),
                    (n, true) => (MOUSEEVENTF_XDOWN, n as i32 - 2),
                    (n, false) => (MOUSEEVENTF_XUP, n as i32 - 2),
                };
                send(&[mouse(f, 0, 0, data)]);
            }
            Event::Wheel { dx, dy } => {
                if dy != 0 {
                    send(&[mouse(MOUSEEVENTF_WHEEL, 0, 0, dy as i32)]);
                }
                if dx != 0 {
                    send(&[mouse(MOUSEEVENTF_HWHEEL, 0, 0, dx as i32)]);
                }
            }
            Event::Key { vk, down } => {
                if vk == 0 || (!down && !self.keys[vk as usize]) {
                    return;
                }
                self.keys[vk as usize] = down;
                let mut f = if extended(vk) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
                if !down {
                    f |= KEYEVENTF_KEYUP;
                }
                // The scan code is included because games read that instead of the key code.
                let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
                send(&[key(vk as u16, scan, f)]);
            }
            Event::Char(c) => {
                let mut u = [0; 2];
                let mut all = Vec::with_capacity(4);
                for f in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
                    all.extend(c.encode_utf16(&mut u).iter().map(|&s| key(0, s, f)));
                }
                send(&all);
            }
            Event::ReleaseAll => {
                for vk in 0..=255u8 {
                    if self.keys[vk as usize] {
                        self.apply(Event::Key { vk, down: false }, rect);
                    }
                }
                for button in 0..5 {
                    self.apply(Event::Button { button, down: false }, rect);
                }
                self.pads.let_go();
            }
            Event::Pad { pad, on } => self.pads.plug(pad as usize, on),
            Event::PadButtons { pad, buttons, left, right } => self.pads.change(pad as usize, |s| (s.buttons, s.left, s.right) = (buttons, left, right)),
            Event::PadStick { pad, second, x, y } => self.pads.change(pad as usize, |s| if second { (s.rx, s.ry) = (x, y) } else { (s.lx, s.ly) = (x, y) }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Windows does with a normalised absolute coordinate.
    fn windows_pixel(n: i32, origin: i32, size: i32) -> i32 {
        ((n as i64 * size as i64) >> 16) as i32 + origin
    }

    #[test]
    fn every_pixel_is_reachable_and_exact() {
        let one = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
        let left = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
        for (r, virt) in [(one, (0, 0, 2560, 1440)), (left, (-1920, 0, 4480, 1440)), (one, (-1920, 0, 4480, 1440))] {
            for p in 0..(r.right - r.left) {
                let v = (((p as i64) << 16) / (r.right - r.left) as i64 + 1).min(65535) as u16;
                let (x, _) = absolute(v, 0, &r, virt);
                let want = r.left + ((v as i64 * (r.right - r.left) as i64) >> 16) as i32;
                assert_eq!(windows_pixel(x, virt.0, virt.2), want);
            }
            let (x, y) = absolute(65535, 65535, &r, virt);
            assert_eq!((windows_pixel(x, virt.0, virt.2), windows_pixel(y, virt.1, virt.3)), (r.right - 1, r.bottom - 1));
        }
    }
}
