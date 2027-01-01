// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! How much data a game may send. Asked many times per second, so that a queue on the way never gets long.
//!
//! What counts is delay, not loss: pictures that take longer than the fastest ones have waited somewhere. Loss alone
//! gets more repair data, because on radio it usually is interference, which sending less would not help.
//!
//! Single pictures say little: some networks deliver one in 1 ms and the next in 6. So averages are compared with
//! averages. And if sending less twice changes nothing, the cause is something else, and the rate goes back up.

use lanremote_proto::fast::Feedback;
use std::collections::VecDeque;

/// Milliseconds on any clock.
type Ms = u64;

/// Waiting this much longer than usual means that a queue has formed.
const QUEUE_US: f64 = 4000.0;
/// And this much needs no average.
const SURELY_US: f64 = 15_000.0;
const LEAST: f64 = 4e6;

#[derive(Clone, Copy)]
struct Tried { times: u32, rate: f64, queue: f64, loss: f64 }

pub struct Flow {
    most: f64,
    now: f64,
    adaptive: bool,
    /// How long a picture is on its way, averaged over about a tenth of a second.
    way: Option<f64>,
    /// The least of that, per second, for the last ten seconds.
    base: VecDeque<(Ms, f64)>,
    /// What the last cuts were meant to cure.
    tried: Option<Tried>,
    /// Loss does not depend on the rate: not until then.
    helpless: Ms,
    /// The rate before nothing was heard any more.
    before_silence: Option<f64>,
    /// What was sent: when, bits, datagrams.
    sent: VecDeque<(Ms, f64, f64)>,
    waiting: u32,
    backlog: u32,
    /// No change before this, so that the last one can show its effect.
    hold: Ms,
    /// The rate at which a queue formed last, and when.
    wall: Option<(f64, Ms)>,
    counts: Option<(u32, u32)>,
    /// Share of datagrams that did not arrive at first: averages over about a tenth of a second, one, and five.
    loss: [f64; 3],
    /// What arrived: when, and how many datagrams in all.
    arrived: VecDeque<(Ms, u32)>,
    /// No pictures before this, so that a queue can empty.
    pub pause: Ms,
    parity: f64,
    last: Ms,
}

impl Flow {
    pub fn new(max_mbps: u16, adaptive: bool) -> Self {
        let most = max_mbps.clamp(5, 500) as f64 * 1e6;
        // Not from the top at once: a full queue at the start of a game is the worst moment for one.
        Self { most, now: if adaptive { most * 0.6 } else { most }, adaptive, way: None, base: VecDeque::new(), tried: None, helpless: 0, before_silence: None, sent: VecDeque::new(), waiting: 0, backlog: 0, hold: 0, wall: None, counts: None, loss: [0.0; 3], arrived: VecDeque::new(), pause: 0, parity: 5.0, last: 0 }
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
        if self.adaptive && now >= self.hold {
            self.before_silence.get_or_insert(self.now);
            self.cut(0.5, now, 300)
        }
    }
    /// A picture went out, with its repair data.
    pub fn sent(&mut self, bytes: usize, now: Ms) {
        let more = 1.0 + self.parity / 100.0;
        self.sent.push_back((now, bytes as f64 * 8.0 * more, bytes.div_ceil(1400) as f64 * more));
        while self.sent.front().is_some_and(|s| now - s.0 > 250) { self.sent.pop_front(); }
    }
    /// Bits per second that were really sent lately, and bits per datagram. A still game needs far less than it may have.
    fn used(&self) -> (f64, f64) {
        let (bits, n) = self.sent.iter().fold((0.0, 0.0), |a, s| (a.0 + s.1, a.1 + s.2));
        (bits * 4.0, if n > 0.0 { bits / n } else { 11_200.0 })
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
            let (r, l) = (f.received.wrapping_sub(r) as f64, f.lost.wrapping_sub(l) as i32 as f64);
            if r + l > 0.0 && r < 1e6 && l.abs() < 1e6 {
                // Less than none: something thought lost was only late, and is taken back.
                let share = (l / (r + l.abs())).clamp(-1.0, 1.0);
                for (x, over) in self.loss.iter_mut().zip([100.0, 1000.0, 5000.0]) { *x = (*x + (share - *x) * (passed / over).min(1.0)).max(0.0) }
            }
        }
        // What was lost lately, and what usually is, with room for rows of losses. It goes up at once and down slowly.
        let want = (5.0 + self.loss[0].max(self.loss[2]) * 250.0).min(30.0);
        self.parity = if want > self.parity { want } else { self.parity + (want - self.parity) * (passed / 4000.0) };
        if !self.adaptive { return self.bps().abs_diff(before) as f64 > before as f64 * 0.02 }

        self.arrived.push_back((now, f.received));
        while self.arrived.len() > 2 && self.arrived.front().is_some_and(|(t, _)| now - t > 150) { self.arrived.pop_front(); }
        // It was only a break. Should there be a queue now, its delay shows at once.
        if let Some(r) = self.before_silence.take() { (self.now, self.hold) = (self.now.max(r * 0.8), now) }
        let mut queue = 0.0;
        if f.fastest_us > 0 {
            let x = f.fastest_us as f64;
            let way = self.way.map_or(x, |w| w + (x - w) * (passed / 100.0).min(0.35));
            self.way = Some(way);
            if self.base.back().is_none_or(|(t, _)| now - t >= 1000) { self.base.push_back((now, way)) }
            let b = self.base.back_mut().unwrap();
            b.1 = b.1.min(way);
            while self.base.front().is_some_and(|(t, _)| now - t > 10_000) { self.base.pop_front(); }
            let usual = self.base.iter().map(|b| b.1).fold(f64::MAX, f64::min);
            // Even the fastest of these waited, so it is a queue and not a single late picture.
            queue = if x - usual > SURELY_US { x - usual } else { way - usual };
            if queue > QUEUE_US { self.waiting += 1 } else { self.waiting = 0 }
        }
        // In test builds: what it heard and made of it, into the file named here.
        #[cfg(feature = "trace")]
        if let Some(Ok(mut o)) = std::env::var_os("LANREMOTE_FLOW").map(|p| std::fs::OpenOptions::new().append(true).create(true).open(p)) {
            use std::io::Write;
            let _ = o.write_all(format!("{now} now={:.1} used={:.1} fast={} way={:.0} queue={queue:.0} waiting={} tried={} loss={:.3?} parity={:.0} got={} lost={} backlog={}\n", self.now / 1e6, self.used().0 / 1e6,
                f.fastest_us, self.way.unwrap_or(0.0), self.waiting, self.tried.map_or(0, |t| t.times), self.loss, self.parity, f.received, f.lost, f.backlog).as_bytes());
        }
        if f.backlog >= 2 { self.backlog += 1 } else { self.backlog = 0 }
        if now >= self.hold {
            let (used, piece) = self.used();
            let (waits, loses) = (self.waiting >= 2, self.loss[1] > 0.25 && now >= self.helpless && used > self.now * 0.5);
            if waits || loses {
                let t = self.tried.unwrap_or(Tried { times: 0, rate: self.now, queue, loss: self.loss[1] });
                let same = if waits { self.loss[1] < 0.05 && queue > t.queue * 0.6 && queue < t.queue * 1.3 + 1000.0 } else { self.loss[1] > t.loss * 0.7 };
                if t.times >= 2 && same {
                    // Not our doing: the way itself has become longer, or something disturbs it.
                    if waits { self.base.clear() } else { self.helpless = now + 10_000 }
                    (self.now, self.tried, self.wall, self.waiting) = ((t.rate * 0.9).max(self.now), None, None, 0);
                } else {
                    // While there is a queue, what arrives is all that the network carries. A bit less than that.
                    let (from, to) = (self.arrived[0], self.arrived[self.arrived.len() - 1]);
                    let carried = to.1.wrapping_sub(from.1) as f64 * piece / (to.0 - from.0).max(1) as f64 * 1000.0;
                    let by = if to.0 - from.0 >= 60 && waits { (carried * 0.85 / self.now).clamp(0.3, 0.85) } else { 0.75 };
                    self.wall = Some((self.now * by / 0.85, now));
                    self.cut(by, now, 250);
                    self.tried = Some(Tried { times: t.times + 1, ..t });
                    // What waits already is older than it should be. New pictures would only join the end of the queue.
                    if queue > 25_000.0 { self.pause = now + (queue as Ms / 1000 - 10).min(300) }
                }
            } else if self.backlog >= 6 {
                // The tablet cannot decode this much this fast.
                self.wall = Some((self.now, now));
                self.cut(0.9, now, 400);
            } else if self.waiting == 0 {
                self.tried = None;
                // Quickly back to just below where it went wrong, then carefully beyond.
                let near = self.wall.is_some_and(|(w, t)| self.now > w * 0.9 && now - t < 10_000);
                self.now = (self.now * (1.0 + passed / if near { 25_000.0 } else { 2000.0 })).min(self.most);
            }
        }
        self.bps().abs_diff(before) as f64 > before as f64 * 0.01
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A way that carries `mbps` with a queue before it, and pictures 120 times per second.
    struct Way { f: Flow, t: f64, queue: f64, got: u32, lost: u32, longest: f64, owed: f64, room: f64, jitter: f64, more: f64, seed: u32 }
    impl Way {
        fn new(max: u16) -> Self { Self { f: Flow::new(max, true), t: 0.0, queue: 0.0, got: 0, lost: 0, longest: 0.0, owed: 0.0, room: 0.0, jitter: 0.0, more: 0.0, seed: 7 } }
        fn run(&mut self, seconds: f64, mbps: f64, loss: f64) {
            self.longest = 0.0;
            let end = self.t + seconds * 1000.0;
            let mut n = 0;
            let mut fast = f64::MAX;
            while self.t < end {
                self.t += 1000.0 / 120.0;
                n += 1;
                let bits = if (self.t as Ms) < self.f.pause { 1.0 } else { self.f.now / 120.0 };
                self.queue = (self.queue + bits / (mbps * 1000.0) - 1000.0 / 120.0).max(0.0);
                self.longest = self.longest.max(self.queue);
                self.f.sent((bits / 8.0 / (1.0 + self.f.parity / 100.0)) as usize, self.t as Ms);
                let k = (bits / 11_200.0) as u32;
                let l = (k as f64 * loss).round() as u32;
                // No more arrives than the way carries.
                self.room = (self.room + mbps * 1e6 / 120.0 / 11_500.0).min(k as f64 * 2.0);
                self.owed += k as f64;
                let here = self.owed.min(self.room);
                (self.owed, self.room) = (self.owed - here, self.room - here);
                (self.got, self.lost) = (self.got + (here * (1.0 - loss)) as u32, self.lost + l);
                self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let mixed = self.more + self.jitter * (self.seed >> 8) as f64 / (1 << 24) as f64;
                fast = fast.min(2000.0 + bits / mbps + (self.queue + mixed) * 1000.0);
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
        assert!(w.longest < 200.0, "at the drop: {}", w.longest);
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
        assert!(w.mbps() < 60.0, "but hopeless loss means too much: {}", w.mbps());
        w.run(4.0, 600.0, 0.5);
        assert!(w.mbps() > 85.0, "unless sending less does not help: {}", w.mbps());
    }
    #[test]
    fn jitter_is_not_a_queue() {
        let mut w = Way::new(100);
        w.run(3.0, 600.0, 0.0);
        w.jitter = 6.0;
        w.run(20.0, 600.0, 0.0);
        assert!(w.mbps() > 85.0, "{}", w.mbps());
    }
    #[test]
    fn a_longer_way_is_not_a_queue_for_long() {
        let mut w = Way::new(100);
        w.run(3.0, 600.0, 0.0);
        w.more = 8.0;
        w.run(2.0, 600.0, 0.0);
        assert!(w.mbps() > 85.0, "{}", w.mbps());
    }
    #[test]
    fn a_short_break_is_forgotten() {
        let mut w = Way::new(100);
        w.run(3.0, 600.0, 0.0);
        for i in 0..3 { w.f.silence(w.t as Ms + i * 300) }
        assert!(w.mbps() < 13.0);
        w.t += 900.0;
        w.run(0.5, 600.0, 0.0);
        assert!(w.mbps() > 80.0, "{}", w.mbps());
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
