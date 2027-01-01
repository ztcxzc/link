// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Which video format two devices should use: only what one really makes and the other really unpacks, the quickest first.
//!
//! No device is known by name here. The PC tries its encoders, see `windows-host/src/stream/probe.rs`; the client asks its system for
//! its decoders and tries them. What was not measured counts as unknown, never as zero.

use crate::control::{Codec, Decoder};
use serde::{Deserialize, Serialize};

/// Times of encoders are measured at this size. AMD's for AV1 only takes heights that 16 divides.
pub const MEASURED: (u32, u32) = (1920, 1072);

/// An encoder in the PC's graphics chip that has delivered pictures when tried.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Maker {
    pub codec: Codec,
    pub name: String,
    /// Longest and shortest side of the largest picture it took.
    pub long: u16,
    pub short: u16,
    /// Half of all pictures of the size `MEASURED` took at most this long.
    pub encode_us: u32,
}
impl Maker {
    fn takes(&self, (w, h): (u32, u32)) -> bool { w.max(h) <= self.long as u32 && w.min(h) <= self.short as u32 }
    /// Chips take about as much longer as a picture has more dots.
    pub fn time(&self, (w, h): (u32, u32)) -> u32 { (self.encode_us as u64 * (w * h) as u64 / (MEASURED.0 * MEASURED.1) as u64) as u32 }
}

/// How much quicker a format has to be to go before HEVC. Less than half a millisecond is what varies from one day to the next.
/// H.264 needs 1.6 times the data for the same picture, which takes time on the way, and is lost more often.
fn lead(c: Codec) -> u32 { match c { Codec::Hevc => 0, Codec::Av1 => 500, Codec::H264 => 4000 } }

fn fits(d: &Decoder, size: (u32, u32), fps: u32) -> bool {
    d.max_width as u32 >= size.0 && d.max_height as u32 >= size.1 && d.max_fps as u32 * 100 >= fps * 95
}

/// The formats of `able` that suit both devices at this size and speed, best first. Empty `makers` are unknown ones.
pub fn order(decoders: &[Decoder], makers: &[Maker], able: &[Codec], size: (u32, u32), fps: u32) -> Vec<Codec> {
    let unpacks = |c: Codec| decoders.iter().filter(move |d| d.codec == c && fits(d, size, fps));
    let maker = |c: Codec| makers.iter().filter(|m| m.codec == c && m.takes(size)).min_by_key(|m| m.encode_us);
    let base: Vec<Codec> = [Codec::Hevc, Codec::Av1, Codec::H264].into_iter().filter(|c| able.contains(c) && unpacks(*c).next().is_some()).collect();
    let mut list: Vec<Codec> = base.iter().copied().filter(|c| maker(*c).is_some()).collect();
    let known = !list.is_empty();
    let time = |c: Codec| {
        let d = unpacks(c).map(|d| d.decode_us).filter(|t| *t > 0).min()?;
        Some(d + if known { maker(c)?.time(size) } else { 0 })
    };
    if !known { list = base.clone() }
    // Only a format measured on both devices can claim to be quicker.
    if let Some(first) = list.first().copied().filter(|c| *c == Codec::Hevc) {
        if let Some(t) = time(first) {
            let quicker = list.iter().copied().filter_map(|c| Some((c, time(c)? + lead(c)))).filter(|(c, x)| *c != first && *x < t).min_by_key(|(_, x)| *x);
            if let Some((c, _)) = quicker { list.retain(|x| *x != c); list.insert(0, c) }
        }
    }
    // An encoder that failed when it was tried may have been in use that day. It gets another chance, as the last one.
    for c in base { if !list.contains(&c) { list.push(c) } }
    list
}

/// Everyday formats for this client, best first; never one it has no decoder for. `wanted` is the client's own choice: H.264 is meant as said,
/// HEVC leaves the order to the two devices. Clients that name no decoders are older ones.
pub fn everyday(wanted: Codec, decoders: &[Decoder], makers: &[Maker], size: (u32, u32), fps: u32) -> Vec<Codec> {
    let both = [Codec::Hevc, Codec::H264];
    if decoders.is_empty() { return if wanted == Codec::H264 { vec![Codec::H264, Codec::Hevc] } else { both.to_vec() } }
    let mut list = order(decoders, makers, &both, size, fps);
    // Makers promise little. A decoder that takes the size comes before none at all.
    for c in both { if !list.contains(&c) && decoders.iter().any(|d| d.codec == c && fits(d, size, 0)) { list.push(c) } }
    // Android demands a decoder for H.264 of every device, if only a program.
    if list.is_empty() { list.push(Codec::H264) }
    if wanted == Codec::H264 && list.contains(&wanted) { list.retain(|c| *c != wanted); list.insert(0, wanted) }
    list
}

/// The largest picture this encoder finishes before the next one is due, in steps of three quarters. Below Full HD speed matters less than reading.
pub fn affordable(makers: &[Maker], codec: Codec, mut size: (u32, u32), fps: u32) -> (u32, u32) {
    let Some(m) = makers.iter().filter(|m| m.codec == codec).min_by_key(|m| m.encode_us) else { return size };
    // A tenth over is within what such a short measurement can be wrong by.
    while m.time(size) as u64 * fps as u64 > 1_100_000 && size.0 * 3 / 4 * (size.1 * 3 / 4) >= 1280 * 720 {
        size = (size.0 * 3 / 4 & !1, size.1 * 3 / 4 & !1);
    }
    size
}

#[cfg(test)]
mod tests {
    use super::*;
    use Codec::*;

    fn d(codec: Codec, w: u16, h: u16, fps: u16, us: u32) -> Decoder { Decoder { codec, name: String::new(), max_width: w, max_height: h, max_fps: fps, low_latency: true, decode_us: us } }
    fn m(codec: Codec, us: u32) -> Maker { Maker { codec, name: String::new(), long: 4096, short: 2304, encode_us: us } }
    const ALL: [Codec; 3] = [Hevc, H264, Av1];
    const FULL: (u32, u32) = (1920, 1080);

    #[test]
    fn only_what_both_devices_can_do() {
        let (phone, pc) = ([d(Hevc, 4096, 4096, 120, 0), d(H264, 4096, 4096, 120, 0)], [m(Hevc, 3000), m(H264, 3000), m(Av1, 2000)]);
        assert_eq!(order(&phone, &pc, &ALL, FULL, 60), [Hevc, H264], "no decoder for AV1");
        assert_eq!(order(&phone, &pc[1..2], &ALL, FULL, 60), [H264, Hevc], "an old graphics chip without HEVC");
        assert_eq!(order(&phone, &[], &ALL, FULL, 60), [Hevc, H264], "a PC that has not measured yet");
        assert_eq!(order(&phone[..1], &pc[1..2], &ALL, FULL, 60), [Hevc], "nothing in common: better tried than believed");
        assert_eq!(order(&phone, &pc, &ALL, (2400, 1080), 144), [] as [Codec; 0], "too fast for the decoders");
    }
    #[test]
    fn both_times_count() {
        let pc = [m(Hevc, 9000), m(H264, 3000), m(Av1, 9000)];
        let phone = |h, a, v| [d(Hevc, 4096, 4096, 120, h), d(H264, 4096, 4096, 120, v), d(Av1, 4096, 4096, 120, a)];
        assert_eq!(order(&phone(8000, 7000, 8000), &pc, &ALL, FULL, 60)[0], H264, "6 ms quicker, all in all");
        assert_eq!(order(&phone(8000, 7000, 12000), &pc, &ALL, FULL, 60)[0], Av1, "H.264 loses what it gained");
        assert_eq!(order(&phone(8000, 7700, 11000), &pc, &ALL, FULL, 60)[0], Hevc, "no difference worth a change");
        assert_eq!(order(&phone(8000, 0, 0), &pc, &ALL, FULL, 60)[0], Hevc, "not measured is not quick");
        assert_eq!(order(&phone(0, 100, 100), &pc, &ALL, FULL, 60)[0], Hevc);
    }
    #[test]
    fn everyday_never_sends_what_cannot_be_shown() {
        let old = [d(H264, 1920, 1920, 60, 0)];
        assert_eq!(everyday(H264, &old, &[m(Hevc, 1)], FULL, 60), [H264]);
        assert_eq!(everyday(Hevc, &old, &[], FULL, 60), [H264]);
        assert_eq!(everyday(Hevc, &old, &[], (2560, 1600), 60), [H264], "every device has one for H.264");
        let both = [d(Hevc, 4096, 4096, 30, 0), d(H264, 4096, 4096, 120, 0)];
        assert_eq!(everyday(Hevc, &both, &[], FULL, 60), [H264, Hevc], "the slower one is better than none");
        assert_eq!(everyday(H264, &[d(Hevc, 4096, 4096, 120, 0), both[1].clone()], &[], FULL, 60), [H264, Hevc], "the owner chose");
        assert_eq!(everyday(H264, &[], &[], FULL, 60), [H264, Hevc], "older apps, as before");
    }
    #[test]
    fn upright_desktops_and_large_ones() {
        let all = [d(Hevc, 4096, 4096, 120, 0)];
        let small = Maker { long: 2560, short: 1600, ..m(Hevc, 3000) };
        let other = m(H264, 3000);
        assert!(small.takes((1600, 2560)) && !small.takes((2960, 1848)));
        let two = [all[0].clone(), d(H264, 4096, 4096, 120, 0)];
        assert_eq!(order(&two, &[small.clone(), other.clone()], &ALL, (2960, 1848), 60)[0], H264, "too large for this HEVC encoder");
        assert_eq!(order(&all, &[small.clone(), other.clone()], &ALL, (1600, 2560), 60)[0], Hevc);
    }
    #[test]
    fn a_slow_encoder_gets_a_smaller_picture() {
        assert_eq!(affordable(&[m(Hevc, 3000)], Hevc, (2560, 1600), 120), (2560, 1600));
        assert_eq!(affordable(&[m(Hevc, 6000)], Hevc, (2560, 1600), 120), (1920, 1200));
        assert_eq!(affordable(&[m(Hevc, 6000)], Hevc, (2560, 1600), 60), (2560, 1600));
        assert_eq!(affordable(&[m(Hevc, 90000)], Hevc, (2560, 1600), 120), (1440, 900), "still readable");
        assert_eq!(affordable(&[], Hevc, (2560, 1600), 120), (2560, 1600));
    }
}
