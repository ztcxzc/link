// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! How much data a game may send. Asked many times per second, so that a queue on the way never gets long.
//!
//! What counts is delay, not loss: pictures that take longer than the fastest ones have waited somewhere. Loss alone
//! gets more repair data, because on radio it usually is interference, which sending less would not help.

use lanremote_proto::fast::Feedback;
use std::collections::VecDeque;

/// Milliseconds on any clock.
type Ms = u64;

/// Waiting this much longer than usual means that a queue has formed.
const QUEUE_US: u32 = 4000;
const LEAST: f64 = 4e6;

pub struct Flow {
    most: f64,
    now: f64,
    adaptive: bool,
    /// The fastest way of a picture, per second, for the last ten seconds.
    base: VecDeque<(Ms, u32)>,
    waiting: u32,
    backlog: u32,
    /// No change before this, so that the last one can show its effect.
    hold: Ms,
    /// The rate at which a queue formed last, and when.
    wall: Option<(f64, Ms)>,
    counts: Option<(u32, u32)>,
    /// Share of datagrams that did not arrive at first: a quick and a slow average.
    loss: (f64, f64),
    parity: f64,
    last: Ms,
}

impl Flow {
    pub fn new(max_mbps: u16, adaptive: bool) -> Self {
        let most = max_mbps.clamp(5, 500) as f64 * 1e6;
        // Not from the top at once: a full queue at the start of a game is the worst moment for one.
        Self { most, now: if adaptive { most * 0.6 } else { most }, adaptive, base: VecDeque::new(), waiting: 0, backlog: 0, hold: 0, wall: None, counts: None, loss: (0.0, 0.0), parity: 5.0, last: 0 }
    }
    pub fn limit(&mut self, max_mbps: u16, adaptive: bool) {
        (self.most, self.adaptive) = (max_mbps.clamp(5, 500) as f64 * 1e6, adaptive);
        self.now = if adaptive { self.now.min(self.most) } else { self.most };
        self.wall = None;
    }
    /// Bits per second for the encoder: repair data is part of what the network has to carry.
    pub fn bps(&self) -> i64 { (self.now / (1.0 + self.parity / 100.0)) as i64 }
    pub fn parity_percent(&self) -> u32 { self.parity.round() as u32 }

    /// Nothing was heard for a while although pictures were sent.
    pub fn silence(&mut self, now: Ms) {
        if self.adaptive && now >= self.hold { self.cut(0.5, now, 300) }
    }
    fn cut(&mut self, by: f64, now: Ms, hold: Ms) {
        self.now = (self.now * by).max(LEAST.min(self.most));
        self.hold = now + hold;
        (self.waiting, self.backlog) = (0, 0);
    }

    /// True if the rate has changed enough to tell the encoder.
    pub fn hear(&mut self, f: &Feedback, now: Ms) -> bool {
        let before = self.bps();
        let passed = now.saturating_sub(self.last).clamp(1, 200) as f64;
        self.last = now;
        if let Some((r, l)) = self.counts.replace((f.received, f.lost)) {
            let (r, l) = (f.received.wrapping_sub(r) as f64, f.lost.wrapping_sub(l) as f64);
            if r + l > 0.0 && r < 1e6 && l < 1e6 {
                let (share, part) = ((l / (r + l)).min(1.0), (passed / 100.0).min(1.0));
                self.loss.0 += (share - self.loss.0) * part;
                self.loss.1 += (share - self.loss.1) * part / 50.0;
            }
        }
        // What was lost lately, and what usually is, with room for rows of losses. It goes up at once and down slowly.
        let want = (5.0 + self.loss.0.max(self.loss.1) * 250.0).min(30.0);
        self.parity = if want > self.parity { want } else { self.parity + (want - self.parity) * (passed / 4000.0) };
        if !self.adaptive { return self.bps().abs_diff(before) as f64 > before as f64 * 0.02 }

        if f.fastest_us > 0 {
            if self.base.back().is_none_or(|(t, _)| now - t >= 1000) { self.base.push_back((now, f.fastest_us)) }
            let b = self.base.back_mut().unwrap();
            b.1 = b.1.min(f.fastest_us);
            while self.base.front().is_some_and(|(t, _)| now - t > 10_000) { self.base.pop_front(); }
            let usual = self.base.iter().map(|b| b.1).min().unwrap();
            // Even the fastest of these waited, so it is a queue and not a single late picture.
            if f.fastest_us > usual + QUEUE_US { self.waiting += 1 } else { self.waiting = 0 }
        }
        if f.backlog >= 2 { self.backlog += 1 } else { self.backlog = 0 }
        if now >= self.hold {
            if self.waiting >= 2 || self.loss.0 > 0.2 {
                self.wall = Some((self.now, now));
                self.cut(0.75, now, 250);
            } else if self.backlog >= 6 {
                // The tablet cannot decode this much this fast.
                self.wall = Some((self.now, now));
                self.cut(0.9, now, 400);
            } else if self.waiting == 0 {
                // Quickly back to just below where it went wrong, then carefully beyond.
                let near = self.wall.is_some_and(|(w, t)| self.now > w * 0.9 && now - t < 30_000);
                self.now = (self.now * (1.0 + passed / if near { 60_000.0 } else { 2500.0 })).min(self.most);
            }
        }
        self.bps().abs_diff(before) as f64 > before as f64 * 0.01
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A way that carries `mbps` with a queue before it, and pictures 120 times per second.
    struct Way { f: Flow, t: f64, queue: f64, got: u32, lost: u32, longest: f64 }
    impl Way {
        fn new(max: u16) -> Self { Self { f: Flow::new(max, true), t: 0.0, queue: 0.0, got: 0, lost: 0, longest: 0.0 } }
        fn run(&mut self, seconds: f64, mbps: f64, loss: f64) {
            self.longest = 0.0;
            let end = self.t + seconds * 1000.0;
            let mut n = 0;
            let mut fast = f64::MAX;
            while self.t < end {
                self.t += 1000.0 / 120.0;
                n += 1;
                let bits = self.f.now / 120.0;
                self.queue = (self.queue + bits / (mbps * 1000.0) - 1000.0 / 120.0).max(0.0);
                self.longest = self.longest.max(self.queue);
                let k = (bits / 11_200.0) as u32;
                let l = (k as f64 * loss).round() as u32;
                (self.got, self.lost) = (self.got + k - l, self.lost + l);
                fast = fast.min(2000.0 + bits / mbps + self.queue * 1000.0);
                if n % 4 == 0 {
                    self.f.hear(&Feedback { received: self.got, lost: self.lost, fastest_us: fast as u32, slowest_us: fast as u32, ..Default::default() }, self.t as Ms);
                    fast = f64::MAX;
                }
            }
        }
        fn mbps(&self) -> f64 { self.f.now / 1e6 }
    }

    #[test]
    fn climbs_to_the_limit_and_stays() {
        let mut w = Way::new(150);
        assert!((85.0..95.0).contains(&w.mbps()));
        w.run(3.0, 600.0, 0.0);
        assert_eq!(w.mbps(), 150.0);
        w.run(20.0, 600.0, 0.0);
        assert!(w.mbps() == 150.0 && w.longest < 1.0);
    }
    #[test]
    fn a_narrow_way_never_builds_a_long_queue() {
        let mut w = Way::new(150);
        w.run(3.0, 600.0, 0.0);
        w.run(3.0, 60.0, 0.0);
        assert!(w.longest < 350.0, "at the drop: {}", w.longest);
        w.run(20.0, 60.0, 0.0);
        assert!(w.mbps() > 35.0 && w.longest < 40.0, "{} Mbps, {} ms", w.mbps(), w.longest);
        w.run(40.0, 600.0, 0.0);
        assert!(w.mbps() > 120.0, "and comes back: {}", w.mbps());
    }
    #[test]
    fn loss_gets_repair_data_and_not_less_picture() {
        let mut w = Way::new(100);
        w.run(3.0, 600.0, 0.0);
        assert_eq!(w.f.parity_percent(), 5);
        w.run(3.0, 600.0, 0.03);
        assert!(w.mbps() == 100.0 && (10..=14).contains(&w.f.parity_percent()), "{} {}", w.mbps(), w.f.parity_percent());
        assert!(w.f.bps() < 91_000_000, "repair data counts");
        w.run(60.0, 600.0, 0.0);
        assert!(w.f.parity_percent() <= 7, "{}", w.f.parity_percent());
        w.run(1.0, 600.0, 0.5);
        assert!(w.mbps() < 50.0, "but hopeless loss means too much: {}", w.mbps());
    }
    #[test]
    fn silence_and_fixed_rates() {
        let mut f = Flow::new(100, true);
        f.silence(1000);
        f.silence(1100);
        assert!((29e6..31e6).contains(&f.now), "once per 300 ms");
        let mut f = Flow::new(100, false);
        for i in 0..100 { f.hear(&Feedback { received: i * 50, fastest_us: 1 + i * 1000, ..Default::default() }, i as u64 * 30); }
        f.silence(9000);
        assert_eq!(f.now, 100e6);
    }
}
