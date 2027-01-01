// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Compares ways to deal with lost datagrams on a SIMULATED network, in simulated time.
//!
//! The packet code is the real one of both profiles; network, encoder and picture sizes are models. The
//! numbers say which way is better and why, not how long anything takes on a real device.
//!
//!     cargo run --release -p lanremote-proto --example road_lab [seconds] > result.jsonl

use lanremote_proto::{fast, video};
use std::cmp::Reverse;
use std::collections::{BinaryHeap};
use std::time::{Duration, Instant};

struct Random(u64);
impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// What the air does. Times in milliseconds.
#[derive(Clone, Copy)]
struct Air { name: &'static str, loss: f64, burst: f64, stall_every: f64, stall: f64, mbps: f64 }
const AIRS: [Air; 7] = [
    Air { name: "clean", loss: 0.0, burst: 1.0, stall_every: 0.0, stall: 0.0, mbps: 600.0 },
    Air { name: "single losses 0.5 %", loss: 0.005, burst: 1.0, stall_every: 0.0, stall: 0.0, mbps: 600.0 },
    Air { name: "rows of 8 lost, 0.5 %", loss: 0.005, burst: 8.0, stall_every: 0.0, stall: 0.0, mbps: 600.0 },
    Air { name: "rows of 40 lost, 1 %", loss: 0.01, burst: 40.0, stall_every: 0.0, stall: 0.0, mbps: 600.0 },
    Air { name: "rows of 200 lost, 1 %", loss: 0.01, burst: 200.0, stall_every: 0.0, stall: 0.0, mbps: 600.0 },
    Air { name: "stalls of 15 ms", loss: 0.0, burst: 1.0, stall_every: 500.0, stall: 15.0, mbps: 600.0 },
    Air { name: "stalls of 15 ms and rows of 8", loss: 0.005, burst: 8.0, stall_every: 500.0, stall: 15.0, mbps: 300.0 },
];

#[derive(Clone, Copy)]
struct Way { name: &'static str, fast: bool, parity: u32, rounds: u8, patience: f64, until_sure: bool }
const fn fast(name: &'static str, parity: u32, rounds: u8, patience: f64, until_sure: bool) -> Way { Way { name, fast: true, parity, rounds, patience, until_sure } }
const WAYS: [Way; 9] = [
    Way { name: "everyday, 3 % repair data", fast: false, parity: 3, rounds: 3, patience: 0.0, until_sure: false },
    Way { name: "everyday, 10 % repair data", fast: false, parity: 10, rounds: 3, patience: 0.0, until_sure: false },
    fast("bridge only, 5 %", 5, 0, 1.5, false),
    fast("repeat, later bridge, 5 %", 5, 3, 6.5, false),
    fast("repeat and bridge, 5 %", 5, 3, 1.5, false),
    fast("repeat and bridge until sure, 0 %", 0, 3, 1.5, true),
    fast("repeat and bridge until sure, 5 %", 5, 3, 1.5, true),
    fast("repeat and bridge until sure, 10 %", 10, 3, 1.5, true),
    fast("repeat and bridge until sure, 20 %", 20, 3, 1.5, true),
];
const RTT: f64 = 3.0;
const ENCODE: f64 = 4.0;
/// Requests of the everyday profile go through the background program on a reliable connection.
const EVERYDAY_DETOUR: f64 = 1.0;

enum What { Data(Vec<u8>), Resend(video::Resend), Key, Feedback(fast::Feedback) }
struct Event { at: f64, n: u64, what: What }
impl PartialEq for Event { fn eq(&self, o: &Self) -> bool { self.n == o.n } }
impl Eq for Event {}
impl PartialOrd for Event { fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(o)) } }
impl Ord for Event { fn cmp(&self, o: &Self) -> std::cmp::Ordering { self.at.total_cmp(&o.at).then(self.n.cmp(&o.n)) } }

struct Link { air: Air, r: Random, busy: f64, losing: bool, n: u64, sent: u64, events: BinaryHeap<Reverse<Event>> }
impl Link {
    fn stalled_until(&self, t: f64) -> f64 {
        if self.air.stall_every > 0.0 && t % self.air.stall_every < self.air.stall && t > self.air.stall_every { t - t % self.air.stall_every + self.air.stall } else { t }
    }
    fn lost(&mut self) -> bool {
        let a = self.air;
        let turn = if self.losing { 1.0 / a.burst } else { a.loss / (a.burst * (1.0 - a.loss)) };
        if self.r.next() < turn { self.losing = !self.losing }
        self.losing
    }
    fn post(&mut self, at: f64, what: What) { self.n += 1; self.events.push(Reverse(Event { at, n: self.n, what })) }
    fn send(&mut self, now: f64, d: &[u8]) {
        self.sent += d.len() as u64 + 52;
        self.busy = self.stalled_until(self.busy.max(now)) + (d.len() as f64 + 52.0) * 8.0 / (self.air.mbps * 1000.0);
        let at = self.busy + RTT / 2.0 + self.r.next() * 0.3;
        if !self.lost() { self.post(at, What::Data(d.to_vec())) }
    }
    /// The way back shares the air, and its datagrams are lost as often as others, one by one.
    fn back(&mut self, now: f64, reliable: bool, what: What) {
        let lost = self.r.next() < self.air.loss;
        let at = self.stalled_until(now) + RTT / 2.0 + if reliable { EVERYDAY_DETOUR + if lost { 200.0 } else { 0.0 } } else { 0.0 };
        if reliable || !lost { self.post(at, what) }
    }
}

fn run(air: Air, way: Way, mbps: f64, fps: f64, seconds: f64, seed: u64) -> String {
    let t0 = Instant::now();
    let inst = |t: f64| t0 + Duration::from_secs_f64(t / 1000.0);
    let mut l = Link { air, r: Random(seed), busy: 0.0, losing: false, n: 0, sent: 0, events: BinaryHeap::new() };
    let (mut old_p, mut old_a) = (video::Packetizer::default(), video::Assembler::default());
    let (mut new_p, mut new_a) = (fast::Packetizer::default(), fast::Collector::default());
    new_a.round_trip(Duration::from_secs_f64(RTT / 1000.0));
    new_a.rounds = way.rounds;
    new_a.patience = Duration::from_secs_f64(way.patience / 1000.0);
    let usual = mbps * 1e6 / 8.0 / fps;
    let period = 1000.0 / fps;
    let (mut frame, mut t) = (0u32, 0.0);
    let (mut key, mut want) = (true, fast::Want::Nothing);
    let mut kept = fast::Kept::default();
    let mut captured: Vec<f64> = Vec::new();
    let (mut shown, mut delays): (Vec<(u32, f64)>, Vec<f64>) = Default::default();
    let (mut keys, mut bridges, mut wrong) = (0u32, 0u32, 0u32);
    let picture = |f: u32, n: usize| { let mut r = Random(f as u64 * 77 + 5); let x = (r.next() * 256.0) as u8; let mut v = vec![x; n]; v[n / 2] = f as u8; v };
    while t < seconds * 1000.0 {
        // PC
        if t >= frame as f64 * period + ENCODE {
            let (f, at) = (frame, frame as f64 * period);
            captured.push(at);
            let noise = 0.8 + 0.4 * l.r.next();
            let back = if !way.fast { if key { 0 } else { 1 } } else {
                match want {
                    fast::Want::Fresh => 0,
                    _ if key => 0,
                    fast::Want::Nothing => 1,
                    fast::Want::Bridge => kept.bridge().map_or(0, |(_, r)| { bridges += 1; f - r }),
                }
            };
            if back == 0 { keys += 1; kept.start(f) } else { kept.keep(f); }
            // Sizes as the lab measured them: a new start about 4 times as large, a bridge 12 % larger.
            let size = (usual * noise * match back { 0 => 4.0, 1 => 1.0, _ => 1.12 }) as usize;
            let data = picture(f, size);
            key = false;
            if !way.until_sure || back == 0 { want = fast::Want::Nothing }
            let sent: Vec<Vec<u8>> = if way.fast {
                new_p.split(&fast::Picture { frame: f, captured_us: f, encoded_after_us: 0, back: back as u16, input: 0, data: &data }, way.parity).to_vec()
            } else { old_p.split(f, f, 0, back == 0, &data, way.parity * if back == 0 { 2 } else { 1 }).to_vec() };
            for d in &sent { l.send(t, d) }
            frame += 1;
        }
        // Whatever arrives by now, on either side.
        while l.events.peek().is_some_and(|e| e.0.at <= t) {
            match l.events.pop().unwrap().0.what {
                What::Data(d) => if way.fast { new_a.push(&d, inst(t)) } else { old_a.push(&d, inst(t)) },
                What::Resend(r) => { let v: Vec<_> = old_p.resend(&r).cloned().collect(); for d in v { l.send(t, &d) } }
                What::Key => key = true,
                What::Feedback(f) => {
                    kept.confirm(f.good);
                    if f.want != fast::Want::Nothing || way.until_sure { want = f.want }
                    for (fr, b, s) in f.missing {
                        let v: Vec<_> = if s == fast::WHOLE { new_p.whole(fr).to_vec() } else { new_p.again(fr, b, s).cloned().into_iter().collect() };
                        for d in v { l.send(t, &d) }
                    }
                }
            }
        }
        // Tablet
        let mut show = |f: u32, data: &[u8], given: f64| {
            if data[data.len() / 2] != f as u8 { wrong += 1 }
            delays.push(given - captured[f as usize] - ENCODE);
            shown.push((f, given));
        };
        if way.fast {
            while let Some((h, f)) = new_a.pop() { show(h.frame, &f.data, t) }
            if new_a.check(inst(t)) || new_a.news() { let f = new_a.feedback(inst(t)); l.back(t, false, What::Feedback(f)) }
        } else {
            while let Some(f) = old_a.pop() { show(f.header.frame, &f.data, t) }
            for r in old_a.poll(inst(t)) { l.back(t, true, match r { video::Request::Resend(r) => What::Resend(r), video::Request::Keyframe => What::Key }) }
        }
        t += 0.1;
    }
    delays.sort_by(f64::total_cmp);
    let p = |q: f64| delays[((delays.len() - 1) as f64 * q) as usize];
    let gaps: Vec<f64> = shown.windows(2).map(|w| w[1].1 - w[0].1).collect();
    let longest = gaps.iter().copied().fold(0.0, f64::max);
    let frozen: f64 = gaps.iter().filter(|g| **g > 2.5 * period).sum();
    format!(
        "{{\"simulated\": true, \"air\": \"{}\", \"way\": \"{}\", \"mbps\": {mbps}, \"fps\": {fps}, \"pictures\": {frame}, \"not_shown\": {}, \"p50_ms\": {:.1}, \"p95_ms\": {:.1}, \"p99_ms\": {:.1}, \"max_ms\": {:.1}, \"longest_gap_ms\": {longest:.1}, \"frozen_percent\": {:.2}, \"new_starts\": {keys}, \"bridges\": {bridges}, \"sent_mbps\": {:.1}, \"wrong\": {wrong}}}",
        air.name, way.name, frame as usize - shown.len(), p(0.5), p(0.95), p(0.99), p(1.0), frozen / (seconds * 10.0), l.sent as f64 * 8.0 / seconds / 1e6)
}

fn main() {
    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(60.0);
    let jobs: Vec<(Air, Way)> = AIRS.iter().flat_map(|a| WAYS.iter().map(move |w| (*a, *w))).collect();
    for part in jobs.chunks(4) {
        let out: Vec<String> = std::thread::scope(|s| {
            let h: Vec<_> = part.iter().map(|(a, w)| s.spawn(move || run(*a, *w, 100.0, 120.0, seconds, 0x9E37_79B9_7F4A_7C15))).collect();
            h.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for o in out { println!("{o}") }
    }
}
