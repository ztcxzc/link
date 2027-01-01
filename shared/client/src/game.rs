// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The client's side of the gaming profile: what to tell the PC, many times per second, and how long everything took.

use lanremote_proto::control::{spread, ClientTiming};
use lanremote_proto::fast::{Collector, Feedback, Header};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Values of one second, or of a little more if nobody asks.
#[derive(Default)]
struct Samples(Vec<u32>);
impl Samples {
    fn add(&mut self, us: u32) { if self.0.len() < 4096 { self.0.push(us) } }
    fn take(&mut self) -> [u32; 5] { let s = spread(&mut self.0); self.0.clear(); s }
}

/// What is usual for a decoder, so that it can be told when it falls behind. Times in microseconds on any clock.
///
/// Time alone does not tell: many decoders keep a few pictures back until the next ones come. If those counted as late,
/// nothing new would be handed over, and they would never come out.
pub struct Usual {
    time: u32,
    /// Pictures it keeps back.
    kept: usize,
    /// When something last went in or came out.
    moved: u32,
}
impl Default for Usual { fn default() -> Self { Self { time: 0, kept: usize::MAX, moved: 0 } } }
impl Usual {
    /// Nothing in and nothing out for this long means that whatever is inside stays there.
    const STILL: u32 = 100_000;
    pub fn handed(&mut self, now: u32) { self.moved = now }
    /// One came out after `took`, and `left` are still inside.
    pub fn done(&mut self, now: u32, took: u32, left: usize) {
        let took = took.max(1);
        // The quickest one lately: a slow decoder that is never done must not count as usual.
        self.time = if self.time == 0 { took } else { took.min(self.time + self.time / 256 + 1) };
        (self.kept, self.moved) = (self.kept.min(left), now);
    }
    /// How much longer than usual the oldest of `inside` pictures, handed over at `oldest`, has been waiting.
    pub fn late(&mut self, now: u32, oldest: u32, inside: usize) -> u32 {
        if now.wrapping_sub(self.moved) as i32 > Self::STILL as i32 { self.kept = self.kept.max(inside) }
        if self.time == 0 || inside <= self.kept { return 0 }
        (now.wrapping_sub(oldest) as i32).saturating_sub(self.time as i32).max(0) as u32
    }
}

#[derive(Default)]
pub struct Game {
    pub collector: Collector,
    /// Since the last feedback: the shortest and the longest way of a picture.
    way: Option<(u32, u32)>,
    /// Pictures on their way through the decoder: number, when Windows had it, first input it does not show.
    inside: VecDeque<(u32, u32, u16)>,
    /// Inputs that no visible picture shows yet: number and when they were sent.
    inputs: VecDeque<(u32, u32)>,
    backlog: u8,
    last_decoded: Option<u32>,
    pictures: u32,
    packets: (u32, u32),
    network: Samples,
    decode: Samples,
    display: Samples,
    total: Samples,
    round_trip: Samples,
    response: Samples,
    interval: Samples,
    told: Option<Instant>,
}

impl Game {
    /// A game starts or ends. What came before means nothing to the new decoder and encoder.
    pub fn switch(&mut self) {
        *self = Self::default();
    }
    /// The next picture, unless the decoder has too many already: then that one and all after it are dropped, and the
    /// PC builds on the last one that was decoded.
    ///
    /// `late`: how much longer than usual the oldest picture has been in the decoder, in microseconds.
    pub fn pop(&mut self, late: u32, most: u32, offset: Option<i32>, at: impl Fn(Instant) -> u32) -> Option<(Header, lanremote_proto::video::Frame)> {
        self.backlog = (late / 8000).min(255) as u8;
        let (h, f) = self.collector.pop()?;
        if let Some(o) = offset {
            let way = at(f.complete).wrapping_add(o as u32).wrapping_sub(h.captured_us.wrapping_add(h.encoded_after_us)) as i32;
            let way = way.clamp(0, 5_000_000) as u32;
            self.network.add(way);
            if !self.collector.resent {
                let (a, b) = self.way.unwrap_or((way, way));
                self.way = Some((a.min(way), b.max(way)));
            }
        }
        if late > most {
            self.collector.behind(h.frame.wrapping_sub(1));
            return None;
        }
        self.pictures += 1;
        self.inside.push_back((h.frame, h.captured_us, h.input));
        if self.inside.len() > 64 { self.inside.pop_front(); }
        Some((h, f))
    }
    pub fn round_trip(&mut self, us: u32, usual: u32) {
        self.round_trip.add(us);
        self.collector.round_trip(Duration::from_micros(usual as u64));
    }
    pub fn sent_input(&mut self, last: u32, now: u32) {
        if self.inputs.len() < 256 { self.inputs.push_back((last, now)) }
    }
    /// Times on our clock, except `captured` on the PC's.
    pub fn done(&mut self, captured: u32, handed: u32, decoded: u32, shown: Option<u32>, offset: Option<i32>) {
        self.decode.add(decoded.wrapping_sub(handed));
        if let Some(l) = self.last_decoded.replace(decoded) { self.interval.add(decoded.wrapping_sub(l)) }
        let Some(i) = self.inside.iter().position(|p| p.1 == captured) else { return };
        let (_, _, input) = self.inside.drain(..=i).next_back().unwrap();
        let (Some(s), Some(o)) = (shown, offset) else { return };
        self.display.add(s.wrapping_sub(decoded));
        let total = s.wrapping_add(o as u32).wrapping_sub(captured);
        if captured != 0 && total < 5_000_000 { self.total.add(total) }
        // Inputs before this number had reached Windows when the picture was taken.
        while self.inputs.front().is_some_and(|(n, _)| (*n as u16).wrapping_sub(input) as i16 >= 0) == false {
            let Some((_, t)) = self.inputs.pop_front() else { break };
            let took = s.wrapping_sub(t);
            if took < 2_000_000 { self.response.add(took) }
        }
    }
    /// Something to tell the PC now? `display` is the next deadline of the display, its period, and the time most
    /// pictures take from encoded to decoded, all in microseconds on the PC's clock.
    pub fn speak(&mut self, now: Instant, display: (u32, u32, u32)) -> Option<Feedback> {
        let urgent = self.collector.check(now);
        // Every few pictures, and as a sign of life when there are none.
        let pause = Duration::from_millis(if self.way.is_some() { 25 } else { 50 });
        let idle = self.told.is_none_or(|t| now.saturating_duration_since(t) > pause);
        if !(urgent || self.collector.news() || idle) { return None }
        self.told = Some(now);
        let mut f = self.collector.feedback(now);
        self.packets = (f.received, f.lost);
        if let Some((a, b)) = self.way.take() { (f.fastest_us, f.slowest_us) = (a.max(1), b.max(1)) }
        f.backlog = self.backlog;
        (f.refresh_us, f.period_us, f.lead_us) = display;
        Some(f)
    }

    pub fn timing(&mut self) -> ClientTiming {
        let c = self.collector.take_stats();
        ClientTiming {
            pictures: std::mem::take(&mut self.pictures), dropped: c.dropped, breaks: c.breaks, packets: c.received, lost: (c.repaired + c.resends).saturating_sub(c.late), repaired: c.repaired,
            network: self.network.take(), decode: self.decode.take(), display: self.display.take(), total: self.total.take(),
            round_trip: self.round_trip.take(), response: self.response.take(), interval: self.interval.take(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A decoder that takes 3 ms and keeps `keeps` pictures back gets one every 8 ms, except while `gap` lasts. While `stall`
    /// lasts it does nothing. Returns how many came out in the last second, and the most that were inside.
    fn run(keeps: usize, gap: std::ops::Range<u32>, stall: std::ops::Range<u32>) -> (u32, usize) {
        let (mut usual, mut inside, mut out, mut most) = (Usual::default(), VecDeque::new(), 0, 0);
        for ms in 0..3000u32 {
            let now = ms * 1000;
            while !stall.contains(&ms) && inside.len() > keeps && inside.back().is_some_and(|t| now - t >= 3000) {
                let t: u32 = inside.pop_front().unwrap();
                usual.done(now, now - t, inside.len());
                out += (ms >= 2000) as u32;
            }
            if ms % 8 == 0 && !gap.contains(&ms) && inside.front().is_none_or(|t| usual.late(now, *t, inside.len()) <= 16_000) {
                inside.push_back(now);
                usual.handed(now);
            }
            most = most.max(inside.len());
        }
        (out, most)
    }
    #[test]
    fn a_decoder_that_keeps_pictures_back_goes_on_after_a_gap() {
        for keeps in 0..4 { assert_eq!(run(keeps, 500..700, 0..0).0, 125, "keeps {keeps}") }
    }
    #[test]
    fn a_decoder_that_stands_still_does_not_fill_up() {
        for keeps in 0..4 {
            let (out, most) = run(keeps, 0..0, 500..900);
            assert!(out == 125 && most <= keeps + 9, "keeps {keeps}: {out}, {most}");
        }
    }
}
