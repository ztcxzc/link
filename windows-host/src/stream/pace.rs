// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! When to send the next picture.
//!
//! A picture that is decoded just after the tablet's display refreshed waits a whole refresh before
//! anyone sees it. So pictures leave at the last moment that still makes the next refresh, and show
//! the newest desktop there is.

use lanremote_proto::control::ClientStats;

/// Spare time for what varies from one picture to the next.
const MARGIN_US: u32 = 1000;

#[derive(Default)]
pub struct Pace {
    interval: u32,
    /// A refresh deadline on our clock, the period, and the time from encoding to decoded.
    display: Option<(u32, u32, u32)>,
    encode: f32,
}

impl Pace {
    pub fn new(fps: u8) -> Self {
        Self { interval: 1_000_000 / fps.clamp(1, 240) as u32, ..Self::default() }
    }
    pub fn set_fps(&mut self, fps: u8) {
        self.interval = Self::new(fps).interval;
    }
    pub fn interval_us(&self) -> u32 {
        self.interval
    }
    pub fn encoded(&mut self, us: u32) {
        self.encode = if self.encode == 0.0 { us as f32 } else { self.encode * 0.95 + us as f32 * 0.05 };
    }
    pub fn client(&mut self, c: &ClientStats) {
        // Only rates that fit the display can keep step with it.
        let n = (self.interval as f32 / c.period_us.max(1) as f32).round();
        let fits = c.period_us > 0 && n >= 1.0 && (n * c.period_us as f32 / self.interval as f32 - 1.0).abs() < 0.03;
        if fits {
            self.display = Some((c.refresh_us, c.period_us, c.lead_us));
        } else if c.period_us > 0 {
            self.display = None;
        }
    }
    /// When to start on the picture after the one that started at `last`.
    pub fn after(&self, last: u32) -> u32 {
        let due = last.wrapping_add(self.interval);
        let Some((refresh, period, lead)) = self.display else { return due };
        let start = refresh.wrapping_sub(lead + self.encode as u32 + MARGIN_US);
        // The slot nearest to the regular moment.
        let from = due.wrapping_sub(period / 2);
        let past = from.wrapping_sub(start) as i32 as i64;
        from.wrapping_add((-past).rem_euclid(period as i64) as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(fps: u8, refresh_us: u32, period_us: u32, lead_us: u32) -> Pace {
        let mut p = Pace::new(fps);
        p.encoded(4000);
        p.client(&ClientStats { refresh_us, period_us, lead_us, ..Default::default() });
        p
    }

    #[test]
    fn pictures_finish_just_before_a_refresh() {
        for refresh in [5_000_000u32, 1000, u32::MAX - 20] {
            let p = at(60, refresh, 16_667, 17_000);
            let mut t = refresh.wrapping_add(123_456);
            for i in 0..100 {
                let next = p.after(t);
                let step = next.wrapping_sub(t);
                if i == 0 { assert!((8_333..=25_001).contains(&step), "{step}") } else { assert_eq!(step, 16_667) }
                let ready = next.wrapping_add(4000 + 17_000 + MARGIN_US);
                assert_eq!(ready.wrapping_sub(refresh) % 16_667, 0);
                t = next;
            }
        }
    }
    #[test]
    fn half_the_display_rate_uses_every_second_refresh() {
        let p = at(60, 0, 8_333, 9_000);
        let a = p.after(1_000_000);
        assert_eq!(p.after(a).wrapping_sub(a), 16_666);
    }
    #[test]
    fn other_rates_and_unknown_displays_keep_their_own_time() {
        assert_eq!(at(50, 0, 16_667, 9_000).after(100), 20_100);
        assert_eq!(at(120, 0, 16_667, 9_000).after(100), 8_433);
        assert_eq!(Pace::new(60).after(u32::MAX), 16_665);
    }
}
