// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Decides bitrate, repair data and speed from what the client reports.
//!
//! Wi-Fi delays and loses datagrams for two reasons that call for opposite answers: too much data of
//! ours, or something else on the air. So each cut is an experiment. If things get better, it was us,
//! and the rate stays just below what went through. If not, sending less only costs quality, and the
//! cut is taken back.

use lanremote_proto::control::{ClientStats, StreamSettings};
use lanremote_proto::video::SHARD;
use std::time::{Duration, Instant};

const FLOOR: i64 = 1_500_000;
/// Any usable Wi-Fi carries at least this much. A big picture may take the time that needs.
const CARRY_BPS: f64 = 100e6;
/// How much longer than usual a picture may travel, or be decoded, before something is queueing.
/// A real queue passes both within a few pictures, normal variation stays below them.
const QUEUE_US: f64 = 8_000.0;
const DECODE_US: f64 = 25_000.0;
/// Percent of lost datagrams above the usual that may be our own doing.
const LOSS: f32 = 2.0;

pub struct Rate {
    max: i64,
    now: i64,
    adaptive: bool,
    /// Smallest recent network delay: what this Wi-Fi needs when nothing queues.
    base_us: Option<f64>,
    /// The same for this tablet's decoder. It works on several pictures at once, so a decode time
    /// longer than a frame is normal; only one that grows means it cannot keep up.
    decode_us: Option<f64>,
    /// Loss in percent that sending less did not change.
    usual_loss: f32,
    /// Reports in a row that something was wrong.
    strikes: u32,
    cut: Option<Cut>,
    /// What this network carried when it was full, when that was, and how often it proved right.
    full: Option<(i64, Instant, u32)>,
    hold: Instant,
    parity: f32,
    /// Pictures per second, as a divisor of the wanted ones.
    slower: u8,
    failures: Vec<Instant>,
    /// The client says nothing at the moment, so nothing it reports is about the network.
    silent: bool,
    /// Reports in a row without trouble, and the bitrate that went well for many of them.
    clean: u32,
    steady: i64,
    /// The bitrate at the last report without trouble.
    well: i64,
}

struct Cut {
    from: i64,
    excess: f64,
    loss: f32,
    carried: i64,
}

impl Rate {
    pub fn new(s: &StreamSettings) -> Self {
        let max = Self::max(s);
        Self { max, now: max, adaptive: s.adaptive, base_us: None, decode_us: None, usual_loss: 0.0, strikes: 0, cut: None, full: None, hold: Instant::now(), parity: 3.0, slower: 1, failures: Vec::new(), silent: false, clean: 0, steady: 0, well: max }
    }
    fn max(s: &StreamSettings) -> i64 {
        (s.max_bitrate_mbps as i64 * 1_000_000).clamp(FLOOR, 300_000_000)
    }
    pub fn settings(&mut self, s: &StreamSettings) {
        let old = std::mem::replace(&mut self.max, Self::max(s));
        // Held back by the settings and not by the network, as while the desktop is hidden: use the new room at once.
        let free = self.max > old && self.now >= old;
        if free { self.now = self.full.map_or(self.max, |f| f.0.max(self.now)) }
        self.now = if s.adaptive { self.now.min(self.max) } else { self.max };
        self.adaptive = s.adaptive;
    }
    /// The client has gone quiet, or is back. Its first report after that still counts what was lost meanwhile.
    pub fn silent(&mut self, on: bool) {
        self.silent = on;
        // What was cut in the last moments was cut because of the silence.
        if on && self.adaptive { (self.now, self.full) = (self.well.max(self.now).min(self.max), None) }
        if !on { (self.hold, self.strikes, self.cut) = (Instant::now() + Duration::from_millis(1500), 0, None) }
    }
    pub fn target_bps(&self) -> i64 {
        self.now
    }
    pub fn parity_percent(&self) -> u32 {
        self.parity as u32
    }
    /// Few bits are better spent on fewer, clearer pictures. Returns by what to divide the wanted
    /// number per second; what is above 30 may be halved, or halved twice.
    pub fn slower(&mut self, pixels: u32, fps: u8) -> u8 {
        let size = (pixels as f64 / (2560.0 * 1600.0)).max(0.2);
        let mbps = self.now as f64 / 1e6 / size;
        // More is needed for the way back, so that it does not swing.
        let fits = |rate: u8| mbps >= match rate { 91.. => 10.0, 46.. => 4.0, _ => 0.0 } * if fps / self.slower < rate { 1.5 } else { 1.0 };
        self.slower = [1, 2, 4].into_iter().find(|d| fits(fps / d) || fps / d <= 30).unwrap_or(4);
        self.slower
    }
    /// `sent` is the number of datagrams that left since the last report. True if the bitrate changed.
    pub fn update(&mut self, c: &ClientStats, sent: u32) -> bool {
        self.update_at(c, sent, Instant::now())
    }
    fn update_at(&mut self, c: &ClientStats, sent: u32, now: Instant) -> bool {
        if self.silent { return false }
        if c.packets < 20 && (sent < 100 || c.packets == 0 && c.rtt_us == 0) {
            return false; // a still desktop says nothing about the network, and neither does an outage
        }
        let gone = (c.repaired + c.resends) as f32 * 100.0 / (c.packets + c.resends).max(1) as f32;
        let want = (3.0 + gone * 4.0).min(30.0);
        self.parity = if want > self.parity { want } else { self.parity * 0.95 + want * 0.05 };

        let net = c.network_us as f64;
        let lowest = |known: Option<f64>, v: f64| known.map_or(v, |b| if v < b { v } else { b + (v - b) * 0.01 });
        let base = lowest(self.base_us, net);
        self.base_us = Some(base);
        let decode = c.decode_us as f64;
        let usual = lowest(self.decode_us, decode);
        self.decode_us = Some(usual);
        if gone < self.usual_loss { self.usual_loss = self.usual_loss * 0.9 + gone * 0.1 }
        // `base` comes from small pictures too, so what the size of these explains does not count.
        let picture = c.packets as f64 * SHARD as f64 * 8.0 / c.frames.max(1) as f64;
        let carry = self.full.map_or(CARRY_BPS, |f| CARRY_BPS.min(f.0 as f64));
        let excess = (net - base - picture / carry * 1e6 - QUEUE_US).max(0.0);
        let slow_tablet = decode > usual + DECODE_US || c.thermal >= 3;
        // Bits per second for pictures that arrived, and that were sent.
        let bits = |packets: u32| (packets as f64 * SHARD as f64 * 8.0 / (1.0 + self.parity as f64 / 100.0)) as i64;
        let (carried, used) = (bits(c.packets), bits(sent.max(c.packets)));
        let severe = excess > 40_000.0 || c.packets < sent / 5 * 4;
        let bad = c.lost_frames > 0 || gone > self.usual_loss + LOSS || excess > 0.0 || severe;

        let before = self.now;
        self.strikes = if bad || slow_tablet { self.strikes + 1 } else { 0 };
        self.clean = if bad || slow_tablet { 0 } else { self.clean + 1 };
        if self.clean >= 10 { self.steady = self.now }
        if !self.adaptive {
            self.now = self.max;
        } else if now < self.hold {
        } else if bad {
            let judged = self.cut.take();
            if let Some(cut) = judged.as_ref().filter(|x| excess >= x.excess * 0.75 && gone >= x.loss * 0.75 && !severe) {
                // It is not us. This is how the network is at the moment.
                self.now = cut.from;
                self.base_us = Some(net.max(base));
                self.usual_loss = self.usual_loss.max(gone);
                self.full = None;
                self.hold = now + Duration::from_secs(3);
            } else if severe || self.strikes >= 2 {
                // One bad second alone is nothing to act on.
                let keep = if excess > 50_000.0 { 70 } else { 85 };
                // What got through is only believed at once when it says so twice.
                let least = if severe && self.strikes >= 2 { self.now / 10 } else { self.now * 2 / 5 };
                if severe || judged.is_some() {
                    let times = self.full.filter(|f| (carried - f.0).abs() < f.0 / 4).map_or(0, |f| f.2 + 1);
                    // Nothing at all getting through is an outage, not what the network carries.
                    self.full = (carried > FLOOR).then_some((carried, now, times.min(3)));
                }
                self.cut = Some(Cut { from: judged.map_or(self.now, |j| j.from.min(self.now * 2)), excess, loss: gone, carried });
                self.now = (carried.min(used).min(self.now) * keep / 100).max(least).max(FLOOR);
                self.hold = now + Duration::from_secs(if severe { 1 } else { 2 });
            }
        } else if slow_tablet && self.strikes >= 2 {
            self.now = (self.now * 85 / 100).max(FLOOR);
            self.hold = now + Duration::from_secs(2);
        } else if !slow_tablet {
            if let Some(c) = self.cut.take() {
                // It helped. Without a measured limit, the way back may go on until it hurts again.
                self.full = self.full.or((c.carried > FLOOR).then_some((c.carried, now, 0)));
            }
            if self.now < self.max {
                let step = match self.full {
                    // Quickly to just below what is known to fit, then a careful try from time to time.
                    Some((f, ..)) if self.now < f * 17 / 20 => ((f * 9 / 10 - self.now) / 2).max(FLOOR / 10),
                    Some((_, at, n)) if now - at < Duration::from_secs(5 << n) => 0,
                    Some((f, ..)) if self.now > f * 5 / 4 => { self.full = None; self.now / 4 }
                    Some((f, ..)) => f / 12,
                    // What went well for long before is reached again quickly.
                    None if self.now < self.steady / 2 => self.now,
                    None => self.now / 4,
                };
                self.now = (self.now + step).min(self.max);
            }
        }
        if self.clean > 0 { self.well = self.now }
        before != self.now
    }
    /// True once restarting has clearly stopped helping.
    pub fn encoder_failed(&mut self) -> bool {
        self.failures.retain(|t| t.elapsed() < Duration::from_secs(10));
        self.failures.push(Instant::now());
        self.failures.len() > 5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> ClientStats {
        ClientStats { packets: 1000, frames: 60, network_us: 4500, decode_us: 11_000, rtt_us: 3000, ..Default::default() }
    }

    /// A network in one-second steps: what it carries, how much waits in line before it loses, what
    /// it loses for other reasons, and how late it is for other reasons.
    #[derive(Clone, Copy)]
    struct Net { mbps: f64, line_ms: f64, loss: f64, late_ms: f64 }
    const FREE: Net = Net { mbps: 500.0, line_ms: 100.0, loss: 0.0, late_ms: 2.0 };
    struct World { r: Rate, t: Instant, line: f64, fps: f64 }
    impl World {
        fn new(fps: u8, max: u16) -> Self {
            let s = StreamSettings { fps, max_bitrate_mbps: max, ..Default::default() };
            Self { r: Rate::new(&s), t: Instant::now(), line: 0.0, fps: fps as f64 }
        }
        /// Returns the bitrate in Mbps and the delay in ms after each second.
        fn run(&mut self, n: Net, seconds: u32) -> Vec<(f64, f64)> {
            (0..seconds).map(|i| {
                let share = 1.0 + self.r.parity as f64 / 100.0;
                let sent = self.r.now as f64 / 1e6 * share;
                let mut line = self.line + sent - n.mbps;
                let over = (line - n.mbps * n.line_ms / 1000.0).max(0.0);
                line = (line - over).max(0.0);
                let ms = n.late_ms * [1.0, 0.9, 1.1, 1.0, 0.95][i as usize % 5] + (self.line + line) / 2.0 / n.mbps * 1000.0 + sent / self.fps / n.mbps * 1000.0;
                self.line = line;
                let gone = (over / sent + n.loss / 100.0).min(0.9);
                let packets = |mb: f64| (mb * 1e6 / 8.0 / SHARD as f64) as u32;
                let missing = packets(sent / share * gone);
                let c = ClientStats { packets: packets(sent * (1.0 - gone)), frames: self.fps as u32, network_us: (ms * 1000.0) as u32, resends: missing / 2, repaired: missing / 2, lost_frames: (gone > 0.12) as u32, decode_us: 11_000, rtt_us: 3000, ..Default::default() };
                self.t += Duration::from_secs(1);
                self.r.update_at(&c, packets(sent), self.t);
                (self.r.now as f64 / 1e6, ms)
            }).collect()
        }
    }

    #[test]
    fn coming_back_from_the_settings_is_sharp_at_once() {
        let set = |r: &mut Rate, mbps| r.settings(&StreamSettings { max_bitrate_mbps: mbps, adaptive: true, ..Default::default() });
        let mut w = World::new(80, 60);
        w.run(FREE, 5);
        set(&mut w.r, 5);
        w.run(FREE, 5);
        assert_eq!(w.r.target_bps(), 5_000_000);
        set(&mut w.r, 80);
        assert_eq!(w.r.target_bps(), 80_000_000);
        // A network known to be narrow is not flooded for it.
        w.run(Net { mbps: 20.0, line_ms: 50.0, ..FREE }, 40);
        set(&mut w.r, 5);
        set(&mut w.r, 80);
        assert!((10_000_000..25_000_000).contains(&w.r.target_bps()), "{}", w.r.target_bps());
    }

    #[test]
    fn a_narrow_network_is_filled_but_not_flooded() {
        for mbps in [4.0, 8.0, 20.0, 40.0] {
            for line_ms in [50.0, 300.0] {
                let mut w = World::new(60, 60);
                w.run(FREE, 5);
                let v = w.run(Net { mbps, line_ms, ..FREE }, 60);
                let (used, late) = (v[15..].iter().map(|x| x.0).sum::<f64>() / 45.0, v[15..].iter().filter(|x| x.1 > 40.0).count());
                assert!(used > mbps * 0.55 && used < mbps, "{mbps} Mbps, {line_ms} ms: uses {used:.1}, {v:.1?}");
                assert!(late <= 9, "{mbps} Mbps, {line_ms} ms: late in {late} of 45 seconds, {v:.1?}");
                let v = w.run(FREE, 60);
                assert!(v[59].0 > 59.0, "{mbps} Mbps: back to {:.1}", v[59].0);
            }
        }
    }

    #[test]
    fn what_sending_less_does_not_cure_costs_no_quality() {
        for n in [Net { loss: 5.0, ..FREE }, Net { loss: 10.0, ..FREE }, Net { late_ms: 20.0, ..FREE }, Net { late_ms: 25.0, loss: 4.0, ..FREE }] {
            let mut w = World::new(60, 60);
            w.run(FREE, 5);
            let v = w.run(n, 40);
            let used = v[10..].iter().map(|x| x.0).sum::<f64>() / 30.0;
            assert!(used > 54.0, "{} % lost, {} ms late: {used:.1} Mbps, {v:.1?}", n.loss, n.late_ms);
        }
    }

    #[test]
    fn an_outage_is_forgotten_quickly() {
        let mut w = World::new(120, 80);
        w.run(FREE, 20);
        for _ in 0..5 {
            w.t += Duration::from_secs(1);
            w.r.update_at(&ClientStats { packets: 30, rtt_us: 3000, ..good() }, 5000, w.t);
        }
        assert!(w.r.target_bps() < 5_000_000);
        let v = w.run(FREE, 12);
        assert!(v[8].0 > 70.0, "{v:.1?}");
    }

    #[test]
    fn a_client_that_is_away_costs_no_quality() {
        let mut w = World::new(120, 80);
        w.run(FREE, 20);
        w.r.update(&ClientStats { packets: 30, rtt_us: 3000, ..good() }, 5000);
        assert!(w.r.target_bps() < 80_000_000);
        w.r.silent(true);
        for _ in 0..5 { w.r.update(&ClientStats { packets: 30, rtt_us: 3000, ..good() }, 5000); }
        w.r.silent(false);
        w.r.update(&ClientStats { packets: 30, rtt_us: 3000, ..good() }, 5000);
        assert_eq!(w.r.target_bps(), 80_000_000);
    }

    #[test]
    fn one_bad_second_is_forgiven() {
        let mut w = World::new(60, 60);
        w.run(FREE, 5);
        w.run(Net { loss: 8.0, ..FREE }, 1);
        assert_eq!(w.run(FREE, 1)[0].0, 60.0);
        assert!(w.r.parity_percent() > 15, "but repair data stays for a while");
        w.run(FREE, 120);
        assert_eq!(w.r.parity_percent(), 3);
    }

    #[test]
    fn few_bits_make_fewer_pictures() {
        let mut r = Rate::new(&StreamSettings { fps: 120, ..Default::default() });
        let full = 2560 * 1600;
        for (mbps, want) in [(60, 1), (9, 2), (12, 2), (16, 1), (3, 4), (5, 4), (7, 2), (20, 1)] {
            r.now = mbps * 1_000_000;
            assert_eq!(r.slower(full, 120), want, "{mbps} Mbps");
        }
        r.now = 9_000_000;
        assert_eq!((r.slower(1280 * 720, 120), r.slower(full, 60), r.slower(full, 30)), (1, 1, 1));
        r.now = 2_000_000;
        assert_eq!((r.slower(full, 60), r.slower(full, 30)), (2, 1));
    }

    #[test]
    fn motion_after_a_still_desktop_keeps_its_quality() {
        let s = StreamSettings { fps: 120, max_bitrate_mbps: 50, ..Default::default() };
        let (mut r, mut t) = (Rate::new(&s), Instant::now());
        // Measured on the tablet: tiny pictures, then full-screen motion at 50 Mbps.
        let still = ClientStats { packets: 80, frames: 26, network_us: 200, decode_us: 12_500, ..Default::default() };
        let motion = ClientStats { packets: 4700, frames: 120, network_us: 9_100, decode_us: 23_700, ..Default::default() };
        for c in [still, motion] {
            for _ in 0..30 { t += Duration::from_secs(1); r.update_at(&c, c.packets, t); }
        }
        assert_eq!(r.target_bps(), 50_000_000);
    }

    #[test]
    fn a_decoder_that_works_on_several_pictures_is_not_overloaded() {
        let s = StreamSettings { fps: 120, ..Default::default() };
        let (mut r, mut t) = (Rate::new(&s), Instant::now());
        let usual = ClientStats { decode_us: 13_500, ..good() };
        for _ in 0..60 { t += Duration::from_secs(1); r.update_at(&usual, 1000, t); }
        assert_eq!(r.target_bps(), 60_000_000);
        for _ in 0..2 { t += Duration::from_secs(1); r.update_at(&ClientStats { decode_us: 45_000, ..good() }, 1000, t); }
        assert!(r.target_bps() < 60_000_000, "one that falls behind is");
    }

    #[test]
    fn fixed_rate_is_respected() {
        let mut r = Rate::new(&StreamSettings { adaptive: false, ..Default::default() });
        for _ in 0..5 { assert!(!r.update(&ClientStats { lost_frames: 9, ..good() }, 5000)); }
        assert_eq!(r.target_bps(), 60_000_000);
    }
}
