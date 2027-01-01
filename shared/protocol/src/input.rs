// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Input events, client to host, on their own socket.
//!
//! Every datagram repeats all events the host has not confirmed yet, so a lost datagram costs
//! nothing but the wait for the next one, and clicks and keys are applied exactly once, in order.

use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// Absolute position, 0..=65535 across the captured display.
    Move { x: u16, y: u16 },
    /// Relative movement in host pixels, for trackpad mode.
    MoveBy { dx: i16, dy: i16 },
    /// 0 left, 1 right, 2 middle, 3 back, 4 forward.
    Button { button: u8, down: bool },
    /// 120 units per wheel notch; smaller values scroll smoothly.
    Wheel { dx: i16, dy: i16 },
    /// Windows virtual key code.
    Key { vk: u8, down: bool },
    /// Text that has no key of its own, one Unicode scalar value.
    Char(char),
    /// Lets go of everything, for example when the client loses focus.
    ReleaseAll,
    /// A game controller, 0..=3, was connected or taken away. Older hosts ignore this one and the next two.
    Pad { pad: u8, on: bool },
    /// Everything on it that is pressed: buttons as XInput numbers them, triggers 0..=255.
    PadButtons { pad: u8, buttons: u16, left: u8, right: u8 },
    /// One of its sticks, the left one if `second` is false. Up and right are positive.
    PadStick { pad: u8, second: bool, x: i16, y: i16 },
}

const SIZE: usize = 5;
/// Most events one datagram can carry.
pub const MAX_EVENTS: usize = 200;

impl Event {
    fn write(&self, o: &mut Vec<u8>) {
        let two = |t: u8, a: [u8; 2], b: [u8; 2]| [t, a[0], a[1], b[0], b[1]];
        o.extend_from_slice(&match *self {
            Event::Move { x, y } => two(0, x.to_le_bytes(), y.to_le_bytes()),
            Event::MoveBy { dx, dy } => two(1, dx.to_le_bytes(), dy.to_le_bytes()),
            Event::Button { button, down } => [2, button, down as u8, 0, 0],
            Event::Wheel { dx, dy } => two(3, dx.to_le_bytes(), dy.to_le_bytes()),
            Event::Key { vk, down } => [4, vk, down as u8, 0, 0],
            Event::Char(c) => { let b = (c as u32).to_le_bytes(); [5, b[0], b[1], b[2], b[3]] }
            Event::ReleaseAll => [6, 0, 0, 0, 0],
            Event::Pad { pad, on } => [7, pad, on as u8, 0, 0],
            Event::PadButtons { pad, buttons, left, right } => two(8 + (pad & 3), buttons.to_le_bytes(), [left, right]),
            Event::PadStick { pad, second, x, y } => two(12 + (pad & 3) * 2 + second as u8, x.to_le_bytes(), y.to_le_bytes()),
        });
    }
    fn read(b: &[u8]) -> Option<Self> {
        let (p, q) = ([b[1], b[2]], [b[3], b[4]]);
        Some(match b[0] {
            0 => Event::Move { x: u16::from_le_bytes(p), y: u16::from_le_bytes(q) },
            1 => Event::MoveBy { dx: i16::from_le_bytes(p), dy: i16::from_le_bytes(q) },
            2 if b[1] < 5 => Event::Button { button: b[1], down: b[2] != 0 },
            3 => Event::Wheel { dx: i16::from_le_bytes(p), dy: i16::from_le_bytes(q) },
            4 => Event::Key { vk: b[1], down: b[2] != 0 },
            5 => Event::Char(char::from_u32(u32::from_le_bytes([b[1], b[2], b[3], b[4]]))?),
            6 => Event::ReleaseAll,
            7 if b[1] < 4 => Event::Pad { pad: b[1], on: b[2] != 0 },
            n @ 8..=11 => Event::PadButtons { pad: n - 8, buttons: u16::from_le_bytes(p), left: b[3], right: b[4] },
            n @ 12..=19 => Event::PadStick { pad: (n - 12) / 2, second: n % 2 == 1, x: i16::from_le_bytes(p), y: i16::from_le_bytes(q) },
            _ => return None,
        })
    }
}

/// Client to host: `[client clock us][acked cursor shape][first id][count][events]`.
#[derive(Default)]
pub struct Sender {
    first: u32,
    waiting: VecDeque<Event>,
}

impl Sender {
    pub fn push(&mut self, e: Event) {
        // An unsent position is worthless once there is a newer one, but ids must stay contiguous,
        // so only the backlog that forms during an outage is thinned out.
        if self.waiting.len() >= MAX_EVENTS {
            let newer = match (self.waiting.back(), &e) {
                (Some(Event::Move { .. }), Event::Move { .. }) => true,
                (Some(Event::PadStick { pad: p, second: s, .. }), Event::PadStick { pad, second, .. }) => (p, s) == (pad, second),
                _ => false,
            };
            if newer {
                *self.waiting.back_mut().unwrap() = e;
                return;
            }
        }
        self.waiting.push_back(e);
    }
    /// The number of the latest event.
    pub fn last(&self) -> u32 { self.first.wrapping_add(self.waiting.len() as u32).wrapping_sub(1) }
    pub fn pending(&self) -> usize {
        self.waiting.len()
    }
    pub fn write(&self, clock_us: u32, o: &mut Vec<u8>) {
        let n = self.waiting.len().min(MAX_EVENTS);
        o.extend_from_slice(&clock_us.to_le_bytes());
        o.extend_from_slice(&self.first.to_le_bytes());
        o.push(n as u8);
        self.waiting.iter().take(n).for_each(|e| e.write(o));
    }
    /// `next` is the first id the host has not applied yet.
    pub fn acked(&mut self, next: u32) {
        let n = next.wrapping_sub(self.first) as usize;
        if n <= self.waiting.len() {
            self.waiting.drain(..n);
            self.first = next;
        }
    }
}

#[derive(Default)]
pub struct Receiver {
    next: u32,
}

impl Receiver {
    /// Returns the sender's clock and calls `apply` for each event not seen before.
    pub fn read(&mut self, d: &[u8], apply: impl FnMut(Event)) -> Option<u32> {
        self.read_all(d, apply).filter(|r| r.1.is_empty()).map(|r| r.0)
    }
    /// The same, and whatever follows the events: during a game, the client's word on the pictures.
    pub fn read_all<'a>(&mut self, d: &'a [u8], mut apply: impl FnMut(Event)) -> Option<(u32, &'a [u8])> {
        let (head, events) = d.split_at_checked(9)?;
        let clock = u32::from_le_bytes(head[..4].try_into().unwrap());
        let first = u32::from_le_bytes(head[4..8].try_into().unwrap());
        let (events, rest) = events.split_at_checked(head[8] as usize * SIZE)?;
        let skip = self.next.wrapping_sub(first) as i32;
        if skip < 0 {
            return None; // cannot happen with an honest sender: it never skips unconfirmed events
        }
        for e in events.chunks_exact(SIZE).skip(skip as usize) {
            self.next = self.next.wrapping_add(1);
            if let Some(e) = Event::read(e) {
                apply(e);
            }
        }
        Some((clock, rest))
    }
    pub fn next(&self) -> u32 {
        self.next
    }
}

/// Host to client, sent after every input datagram and whenever the pointer moves.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct HostState {
    /// Echo of the client's clock, 0 if this was not a reply; the client derives the round trip.
    pub echo_us: u32,
    pub host_clock_us: u32,
    pub next_input: u32,
    pub cursor_visible: bool,
    /// Pointer position in pixels of the captured display.
    pub cursor_x: i32,
    pub cursor_y: i32,
    /// Id of the shape sent on the control channel.
    pub cursor_shape: u32,
    /// A game holds the pointer: only movement counts, not where the finger is. Only said while a game is streamed.
    pub cursor_held: bool,
}

impl HostState {
    pub fn write(&self, o: &mut Vec<u8>) {
        for v in [self.echo_us, self.host_clock_us, self.next_input, self.cursor_x as u32, self.cursor_y as u32, self.cursor_shape] {
            o.extend_from_slice(&v.to_le_bytes());
        }
        o.push(self.cursor_visible as u8 | (self.cursor_held as u8) << 1);
    }
    pub fn read(d: &[u8]) -> Option<Self> {
        if d.len() != 25 {
            return None;
        }
        let u = |i: usize| u32::from_le_bytes(d[i * 4..i * 4 + 4].try_into().unwrap());
        Some(Self { echo_us: u(0), host_clock_us: u(1), next_input: u(2), cursor_x: u(3) as i32, cursor_y: u(4) as i32, cursor_shape: u(5), cursor_visible: d[24] & 1 != 0, cursor_held: d[24] & 2 != 0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_survive_heavy_loss_exactly_once() {
        let all: Vec<Event> = (0..3000u32)
            .map(|i| match i % 11 {
                0 => Event::Move { x: i as u16, y: 65535 },
                1 => Event::Button { button: (i % 5) as u8, down: i % 2 == 0 },
                2 => Event::Wheel { dx: -120, dy: i as i16 },
                3 => Event::Key { vk: i as u8, down: true },
                4 => Event::Char('ع'),
                5 => Event::Char('😀'),
                6 => Event::MoveBy { dx: -5, dy: 9 },
                7 => Event::Pad { pad: (i % 4) as u8, on: i % 2 == 0 },
                8 => Event::PadButtons { pad: (i % 4) as u8, buttons: i as u16 | 0x8000, left: 1, right: 255 },
                9 => Event::PadStick { pad: (i % 4) as u8, second: i % 3 == 0, x: i16::MIN, y: i as i16 },
                _ => Event::ReleaseAll,
            })
            .collect();
        let (mut s, mut r, mut got, mut x) = (Sender::default(), Receiver::default(), Vec::new(), 7u32);
        let mut lost = || { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x % 2 == 0 };
        let mut it = all.iter();
        loop {
            if let Some(e) = it.next() {
                s.push(*e);
            } else if s.pending() == 0 {
                break;
            }
            let mut d = Vec::new();
            s.write(42, &mut d);
            if !lost() {
                assert_eq!(r.read(&d, |e| got.push(e)), Some(42));
                if !lost() {
                    s.acked(r.next());
                }
            }
        }
        assert!(got == all);
    }

    #[test]
    fn garbage_and_stale_acks() {
        let (mut s, mut r) = (Sender::default(), Receiver::default());
        s.push(Event::ReleaseAll);
        s.acked(5);
        assert_eq!(s.pending(), 1);
        for n in 0..64 {
            r.read(&vec![255; n], |_| panic!());
            HostState::read(&vec![9; n]);
        }
        let h = HostState { echo_us: 1, host_clock_us: 2, next_input: 3, cursor_visible: true, cursor_x: -4, cursor_y: 5, cursor_shape: 6, cursor_held: true };
        let mut o = Vec::new();
        h.write(&mut o);
        assert_eq!(HostState::read(&o), Some(h));
    }
}
