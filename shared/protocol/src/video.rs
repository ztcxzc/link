// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Splitting encoded frames into datagrams and putting them back together.
//!
//! Loss is repaired in three steps, cheapest first: parity shards sent with the frame, one
//! selective resend of what is still missing, and finally a request for a fresh keyframe. A frame
//! that has stopped arriving is never waited for longer than `GIVE_UP`, so the picture cannot fall
//! further and further behind. One that still arrives, over a slow network, gets until `TOO_LATE`.

use reed_solomon_erasure::galois_8::ReedSolomon;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// Payload bytes per shard. With all headers a datagram stays below 1472 bytes.
pub const SHARD: usize = 1360;
const HEADER: usize = 20;
/// Plaintext size of the largest video datagram.
pub const MAX_PLAIN: usize = HEADER + SHARD;
const MAX_DATA: usize = 100;
const MAX_FRAME: usize = 8 << 20;

const RESEND_AFTER: Duration = Duration::from_millis(3);
const GIVE_UP: Duration = Duration::from_millis(40);
const TOO_LATE: Duration = Duration::from_millis(1000);
/// What was sent again can be lost too. Time between two rounds, and how many there are.
const NEXT_ROUND: Duration = Duration::from_millis(10);
const ROUNDS: u8 = 3;
/// Time between two requests for a keyframe; it doubles up to eight times this.
const ASK_AGAIN: Duration = Duration::from_millis(60);
const MAX_WAITING: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Header {
    pub frame: u32,
    /// Host clock in microseconds when the frame was presented on the PC; 0 for a sharper copy of
    /// the previous picture, which says nothing about delay.
    pub captured_us: u32,
    /// Microseconds from `captured_us` until the encoder finished.
    pub encoded_after_us: u32,
    pub len: u32,
    pub keyframe: bool,
    pub block: u8,
    pub shard: u8,
    pub parity: u8,
}

impl Header {
    fn write(&self, o: &mut Vec<u8>) {
        o.extend_from_slice(&self.frame.to_le_bytes());
        o.extend_from_slice(&self.captured_us.to_le_bytes());
        o.extend_from_slice(&self.encoded_after_us.to_le_bytes());
        o.extend_from_slice(&self.len.to_le_bytes());
        o.extend_from_slice(&[self.keyframe as u8, self.block, self.shard, self.parity]);
    }
    fn read(d: &[u8]) -> Option<(Self, &[u8])> {
        // The highest bit marks the pictures of a game, see `fast`.
        if d.len() != HEADER + SHARD || d[16] & 0x80 != 0 {
            return None;
        }
        let u = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap());
        let h = Header {
            frame: u(0),
            captured_us: u(4),
            encoded_after_us: u(8),
            len: u(12),
            keyframe: d[16] & 1 != 0,
            block: d[17],
            shard: d[18],
            parity: d[19],
        };
        let ok = h.len > 0
            && h.len as usize <= MAX_FRAME
            && (h.block as usize) < blocks(h.len as usize)
            && (h.shard as usize) < data_in_block(h.len as usize, h.block as usize) + h.parity as usize;
        ok.then_some((h, &d[HEADER..]))
    }
}

fn total_shards(len: usize) -> usize {
    len.div_ceil(SHARD)
}
fn blocks(len: usize) -> usize {
    total_shards(len).div_ceil(MAX_DATA)
}
/// Shards are spread over the blocks as evenly as possible.
fn data_in_block(len: usize, block: usize) -> usize {
    let (t, b) = (total_shards(len), blocks(len));
    t / b + (block < t % b) as usize
}

/// Reed-Solomon tables are reused, since the same few sizes come up again and again.
#[derive(Default)]
pub(crate) struct Codecs(HashMap<(usize, usize), ReedSolomon>);
impl Codecs {
    pub(crate) fn get(&mut self, data: usize, parity: usize) -> &ReedSolomon {
        if self.0.len() > 64 {
            self.0.clear();
        }
        self.0.entry((data, parity)).or_insert_with(|| ReedSolomon::new(data, parity).expect("valid shard counts"))
    }
}

/// Host side: turns a frame into plaintext datagrams, and keeps the last few frames for resends.
#[derive(Default)]
pub struct Packetizer {
    codecs: Codecs,
    history: VecDeque<(u32, Vec<Vec<u8>>)>,
    spare: Vec<Vec<u8>>,
}

impl Packetizer {
    const HISTORY: usize = 8;

    /// `parity_percent` is relative to the data shards; at least one parity shard is sent per block.
    pub fn split(&mut self, frame: u32, captured_us: u32, encoded_after_us: u32, keyframe: bool, data: &[u8], parity_percent: u32) -> &[Vec<u8>] {
        if self.history.len() >= Self::HISTORY {
            let (_, old) = self.history.pop_front().unwrap();
            self.spare.extend(old);
            self.spare.truncate(256);
        }
        let mut out = Vec::new();
        let mut rest = data;
        for block in 0..blocks(data.len()) {
            let k = data_in_block(data.len(), block);
            let m = (k * parity_percent as usize).div_ceil(100).clamp(1, 200 - k.min(100));
            let first = out.len();
            for shard in 0..k + m {
                let mut p = self.spare.pop().unwrap_or_else(|| Vec::with_capacity(MAX_PLAIN));
                p.clear();
                Header { frame, captured_us, encoded_after_us, len: data.len() as u32, keyframe, block: block as u8, shard: shard as u8, parity: m as u8 }.write(&mut p);
                if shard < k {
                    let n = rest.len().min(SHARD);
                    p.extend_from_slice(&rest[..n]);
                    rest = &rest[n..];
                }
                p.resize(MAX_PLAIN, 0);
                out.push(p);
            }
            let mut views: Vec<&mut [u8]> = out[first..].iter_mut().map(|p| &mut p[HEADER..]).collect();
            self.codecs.get(k, m).encode(&mut views).expect("equal shard sizes");
        }
        self.history.push_back((frame, out));
        &self.history.back().unwrap().1
    }

    /// Datagrams to send again. Unknown frames or shards are ignored.
    pub fn resend<'a>(&'a self, r: &'a Resend) -> impl Iterator<Item = &'a Vec<u8>> + 'a {
        self.history.iter().filter(|(f, _)| *f == r.frame).flat_map(move |(_, p)| {
            p.iter().filter(move |p| r.missing.is_empty() || r.missing.contains(&(p[17], p[18])))
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Resend {
    pub frame: u32,
    /// (block, shard). Empty when nothing of the frame arrived, so all of it is wanted.
    pub missing: Vec<(u8, u8)>,
}

#[derive(Debug)]
pub struct Frame {
    pub header: Header,
    pub data: Vec<u8>,
    pub first_packet: Instant,
    pub complete: Instant,
}

/// What the client should tell the host.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Resend(Resend),
    Keyframe,
}

struct Block {
    shards: Vec<Option<Vec<u8>>>,
    have: usize,
    data: usize,
}
struct Partial {
    header: Header,
    blocks: Vec<Block>,
    first: Instant,
    last: Instant,
    /// How often missing datagrams were asked for, and when that was the last time.
    rounds: u8,
    asked: Instant,
    done: Option<Instant>,
}

/// Counters since the last call to `take_stats`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub received: u32,
    pub repaired: u32,
    /// Datagrams that were sent again and really were lost, not just late.
    pub resends: u32,
    pub lost_frames: u32,
}

/// Client side: collects datagrams and releases frames strictly in order.
pub struct Assembler {
    codecs: Codecs,
    partial: VecDeque<Partial>,
    next: Option<u32>,
    need_key: bool,
    key_asked: Option<Instant>,
    /// Requests for a keyframe since the last one that arrived.
    asks: u32,
    stats: Stats,
    /// Frames that something was sent again for, and how many of those datagrams then came twice.
    asked: VecDeque<u32>,
    /// The latest frames that were asked for as a whole.
    whole: Option<(u32, u32)>,
    twice: u32,
}

impl Default for Assembler {
    fn default() -> Self {
        Self { codecs: Codecs::default(), partial: VecDeque::new(), next: None, need_key: true, key_asked: None, asks: 0, stats: Stats::default(), asked: VecDeque::new(), whole: None, twice: 0 }
    }
}

pub(crate) fn before(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}

impl Assembler {
    pub fn push(&mut self, plain: &[u8], now: Instant) {
        let Some((h, payload)) = Header::read(plain) else { return };
        self.stats.received += 1;
        if !self.keep(&h, payload, now) && (h.shard as usize) < data_in_block(h.len as usize, h.block as usize) && self.asked.contains(&h.frame) {
            self.twice += 1;
        }
    }
    /// False if this datagram was no longer needed.
    fn keep(&mut self, h: &Header, payload: &[u8], now: Instant) -> bool {
        let h = *h;
        if self.next.is_some_and(|n| before(h.frame, n)) {
            return false;
        }
        let at = self.partial.partition_point(|p| before(p.header.frame, h.frame));
        if self.partial.get(at).is_none_or(|p| p.header.frame != h.frame) {
            let blocks = (0..blocks(h.len as usize))
                .map(|b| Block { shards: Vec::new(), have: 0, data: data_in_block(h.len as usize, b) })
                .collect();
            self.partial.insert(at, Partial { header: h, blocks, first: now, last: now, rounds: 0, asked: now, done: None });
        }
        let p = &mut self.partial[at];
        if p.done.is_some() || p.header.len != h.len {
            return false;
        }
        p.last = now;
        let b = &mut p.blocks[h.block as usize];
        if b.have >= b.data {
            return false;
        }
        if b.shards.is_empty() {
            b.shards.resize(b.data + h.parity as usize, None);
        }
        match b.shards.get_mut(h.shard as usize) {
            Some(s @ None) => *s = Some(payload.to_vec()),
            _ => return false,
        }
        b.have += 1;
        if (h.shard as usize) < b.data && self.whole.is_some_and(|(a, z)| !before(h.frame, a) && before(h.frame, z)) {
            self.stats.resends += 1;
        }
        if b.have == b.data && b.shards[..b.data].iter().any(|s| s.is_none()) {
            let (data, parity) = (b.data, b.shards.len() - b.data);
            self.stats.repaired += b.shards[..data].iter().filter(|s| s.is_none()).count() as u32;
            self.codecs.get(data, parity).reconstruct_data(&mut b.shards).expect("enough shards");
        }
        if p.blocks.iter().all(|b| b.have >= b.data) {
            p.done = Some(now);
        }
        true
    }

    /// Next frame the decoder may have, if it is complete.
    pub fn pop(&mut self) -> Option<Frame> {
        loop {
            // After a loss, everything before the next keyframe is useless to the decoder.
            if self.need_key {
                let i = self.partial.iter().position(|p| p.header.keyframe && p.done.is_some())?;
                self.partial.drain(..i);
                self.need_key = false;
                self.key_asked = None;
                self.asks = 0;
                self.next = Some(self.partial[0].header.frame);
            }
            let p = self.partial.front()?;
            if Some(p.header.frame) != self.next {
                // A later keyframe makes the gap irrelevant.
                let i = self.partial.iter().position(|p| p.header.keyframe && p.done.is_some())?;
                self.next = Some(self.partial[i].header.frame);
                self.partial.drain(..i);
                continue;
            }
            let complete = p.done?;
            let p = self.partial.pop_front().unwrap();
            self.next = Some(p.header.frame.wrapping_add(1));
            let len = p.header.len as usize;
            let mut data = Vec::with_capacity(total_shards(len) * SHARD);
            for b in &p.blocks {
                for s in &b.shards[..b.data] {
                    data.extend_from_slice(s.as_ref().unwrap());
                }
            }
            data.truncate(len);
            return Some(Frame { header: p.header, data, first_packet: p.first, complete });
        }
    }

    /// Call every few milliseconds, and after each `pop` that returned nothing.
    pub fn poll(&mut self, now: Instant) -> Vec<Request> {
        let mut out = Vec::new();
        if !self.need_key {
            if let Some(n) = self.next {
                let newest = self.partial.back().map(|p| p.header.frame);
                // Frames of which not a single datagram arrived.
                if let (Some(front), Some(_)) = (self.partial.front(), newest) {
                    let (gap, waited) = (front.header.frame, now.duration_since(front.first));
                    if gap != n && waited > RESEND_AFTER {
                        if waited > GIVE_UP || gap.wrapping_sub(n) > MAX_WAITING as u32 {
                            self.lose();
                        } else if self.whole.is_none_or(|(_, z)| before(z, gap)) {
                            // Small pictures, as when typing, fit in one or two datagrams, so this is common.
                            let from = self.whole.map_or(n, |(_, z)| if before(n, z) { z } else { n });
                            for frame in (0..gap.wrapping_sub(from)).map(|i| from.wrapping_add(i)) {
                                out.push(Request::Resend(Resend { frame, missing: Vec::new() }));
                                self.asked.push_back(frame);
                            }
                            while self.asked.len() > 16 {
                                self.asked.pop_front();
                            }
                            self.whole = Some((n, gap));
                        }
                    }
                }
            }
        }
        let mut key_coming = false;
        {
            let count = self.partial.len();
            let mut give_up = count > MAX_WAITING;
            for (i, p) in self.partial.iter_mut().enumerate() {
                // While waiting for a keyframe, nothing else is worth repairing.
                if p.done.is_some() || (self.need_key && !p.header.keyframe) {
                    continue;
                }
                if now.duration_since(p.last) > GIVE_UP || now.duration_since(p.first) > TOO_LATE {
                    give_up = true;
                    break;
                }
                key_coming |= p.header.keyframe;
                // Newer traffic or silence both mean the missing datagrams are not just in flight.
                let overdue = now.duration_since(p.last) > RESEND_AFTER || i + 2 < count;
                let due = if p.rounds == 0 { overdue } else { p.rounds < ROUNDS && now.duration_since(p.asked.max(p.last)) > NEXT_ROUND };
                if due {
                    (p.rounds, p.asked) = (p.rounds + 1, now);
                    let mut missing = Vec::new();
                    for (bi, b) in p.blocks.iter().enumerate() {
                        let mut need = b.data - b.have.min(b.data);
                        for s in 0..b.data {
                            if need > 0 && b.shards.get(s).is_none_or(|x| x.is_none()) {
                                missing.push((bi as u8, s as u8));
                                need -= 1;
                            }
                        }
                    }
                    if p.rounds == 1 {
                        self.stats.resends += missing.len() as u32;
                        self.asked.push_back(p.header.frame);
                        if self.asked.len() > 16 {
                            self.asked.pop_front();
                        }
                    }
                    out.push(Request::Resend(Resend { frame: p.header.frame, missing }));
                }
            }
            if give_up {
                self.lose();
                key_coming = false;
            }
        }
        if self.need_key && !key_coming && self.key_asked.is_none_or(|t| now.duration_since(t) > ASK_AGAIN * (1 << self.asks.saturating_sub(1).min(3))) {
            self.key_asked = Some(now);
            self.asks += 1;
            out.push(Request::Keyframe);
        }
        out
    }

    /// The decoder failed or was restarted and needs a keyframe.
    pub fn restart(&mut self) {
        self.need_key = true;
        self.key_asked = None;
    }
    fn lose(&mut self) {
        self.stats.lost_frames += 1;
        self.restart();
        // If a keyframe was on its way, the host does hear us.
        if self.partial.iter().any(|p| p.header.keyframe) { self.asks = 0 }
        // Nothing before the coming keyframe can be shown. Late datagrams of these frames are
        // refused by `next`, which only moves forward.
        if let Some(p) = self.partial.back() {
            self.next = Some(p.header.frame.wrapping_add(1));
        }
        self.partial.clear();
    }
    pub fn take_stats(&mut self) -> Stats {
        let mut s = std::mem::take(&mut self.stats);
        let late = self.twice.min(s.resends);
        s.resends -= late;
        // A second copy can arrive just after the numbers were taken; it counts next time.
        self.twice = (self.twice - late).min(64);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(n: usize, seed: u32) -> Vec<u8> {
        let mut x = seed | 1;
        (0..n).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect()
    }
    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_picture_that_still_arrives_is_waited_for() {
        let (mut p, mut a, t) = (Packetizer::default(), Assembler::default(), Instant::now());
        let d = bytes(200_000, 3);
        let mut asked = Vec::new();
        for (i, x) in p.split(0, 1, 1, true, &d, 1).iter().enumerate() {
            a.push(x, t + ms(4 * i as u64)); // 3 Mbps
            if let Some(f) = a.pop() { assert_eq!((f.data == d, i), (true, 148)) }
            asked.extend(a.poll(t + ms(4 * i as u64 + 2)));
        }
        assert_eq!(a.next, Some(1));
        assert!(asked.is_empty(), "{asked:?}");
        // One that stopped is not, and nobody is flooded with requests for the next.
        a.push(&p.split(1, 1, 1, false, &d, 1)[0].clone(), t + ms(1000));
        let keys = |a: &mut Assembler, from, to| (from..to).flat_map(|i| a.poll(t + ms(i))).filter(|r| *r == Request::Keyframe).count();
        assert_eq!((keys(&mut a, 1000, 1040), keys(&mut a, 1040, 1050), a.take_stats().lost_frames), (0, 1, 1));
        assert!((3..=6).contains(&keys(&mut a, 1050, 2050)));
    }

    #[test]
    fn all_sizes_round_trip_out_of_order() {
        let (mut p, mut a, t) = (Packetizer::default(), Assembler::default(), Instant::now());
        for (i, n) in [1, 1359, 1360, 1361, 60_000, 136_000, 136_001, 900_000].into_iter().enumerate() {
            let d = bytes(n, i as u32 + 1);
            let pk = p.split(i as u32, 5, 6, i == 0, &d, 5).to_vec();
            assert!(pk.iter().all(|x| x.len() == MAX_PLAIN));
            for x in pk.iter().rev() {
                a.push(x, t);
            }
            let f = a.pop().expect("complete");
            assert_eq!((f.header.frame, f.header.captured_us, f.header.keyframe), (i as u32, 5, i == 0));
            assert!(f.data == d, "size {n}");
        }
        assert!(a.pop().is_none());
    }

    #[test]
    fn parity_repairs_without_asking() {
        let (mut p, mut a, t) = (Packetizer::default(), Assembler::default(), Instant::now());
        let d = bytes(130_000, 3);
        for (i, x) in p.split(0, 0, 0, true, &d, 10).iter().enumerate() {
            if i % 11 != 4 || i > 90 {
                a.push(x, t);
            }
        }
        assert!(a.pop().unwrap().data == d);
        assert!(a.take_stats().repaired > 0);
        assert!(a.poll(t + ms(10)).is_empty());
    }

    #[test]
    fn late_is_not_lost() {
        let (mut p, mut a, t) = (Packetizer::default(), Assembler::default(), Instant::now());
        let pk = p.split(0, 0, 0, true, &bytes(50_000, 1), 1).to_vec();
        pk[..20].iter().for_each(|x| a.push(x, t));
        let r = a.poll(t + ms(5));
        let [Request::Resend(r)] = &r[..] else { panic!("{r:?}") };
        let again: Vec<_> = p.resend(r).cloned().collect();
        pk[20..].iter().chain(&again).for_each(|x| a.push(x, t + ms(6)));
        assert!(a.pop().is_some());
        assert_eq!(a.take_stats().resends, 0);
    }

    #[test]
    fn a_picture_that_vanished_completely_is_sent_again() {
        let (mut p, mut a, t) = (Packetizer::default(), Assembler::default(), Instant::now());
        let all: Vec<Vec<Vec<u8>>> = (0..5).map(|f| p.split(f, 0, 0, f == 0, &bytes(900, f + 1), 3).to_vec()).collect();
        for f in [0, 3, 4] {
            all[f].iter().for_each(|x| a.push(x, t));
        }
        assert_eq!(a.pop().unwrap().header.frame, 0);
        assert!(a.pop().is_none());
        let r = a.poll(t + ms(5));
        assert_eq!(r, [1, 2].map(|frame| Request::Resend(Resend { frame, missing: vec![] })));
        assert!(a.poll(t + ms(8)).is_empty(), "asked once");
        for q in &r {
            let Request::Resend(q) = q else { unreachable!() };
            let again: Vec<_> = p.resend(q).cloned().collect();
            again.iter().for_each(|x| a.push(x, t + ms(12)));
        }
        assert_eq!(std::iter::from_fn(|| a.pop()).map(|f| f.header.frame).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(a.take_stats(), Stats { received: 10, repaired: 0, resends: 2, lost_frames: 0 });
    }

    #[test]
    fn resend_fills_the_gap_and_keeps_order() {
        let (mut p, mut a, t) = (Packetizer::default(), Assembler::default(), Instant::now());
        let (d0, d1) = (bytes(50_000, 1), bytes(50_000, 2));
        for (i, x) in p.split(0, 0, 0, true, &d0, 1).iter().enumerate() {
            if !(3..9).contains(&i) {
                a.push(x, t);
            }
        }
        p.split(1, 0, 0, false, &d1, 1).to_vec().iter().for_each(|x| a.push(x, t + ms(1)));
        assert!(a.pop().is_none(), "frame 1 must wait for frame 0");
        let r = a.poll(t + ms(5));
        let [Request::Resend(r)] = &r[..] else { panic!("{r:?}") };
        assert_eq!(r.missing.len(), 5, "one of six is covered by parity");
        let again: Vec<_> = p.resend(r).cloned().collect();
        assert_eq!(again.len(), 5);
        again.iter().for_each(|x| a.push(x, t + ms(9)));
        assert!(a.pop().unwrap().data == d0);
        assert!(a.pop().unwrap().data == d1);
    }

    #[test]
    fn hopeless_loss_asks_for_a_keyframe_and_recovers() {
        let (mut p, mut a, t) = (Packetizer::default(), Assembler::default(), Instant::now());
        p.split(0, 0, 0, true, &bytes(9000, 1), 1).to_vec().iter().for_each(|x| a.push(x, t));
        assert!(a.pop().is_some());
        // Frame 1 vanishes completely, frame 2 arrives.
        p.split(1, 0, 0, false, &bytes(9000, 2), 1);
        p.split(2, 0, 0, false, &bytes(9000, 3), 1).to_vec().iter().for_each(|x| a.push(x, t));
        assert!(a.pop().is_none());
        assert!(matches!(&a.poll(t + ms(10))[..], [Request::Resend(_)]), "the cheap way first");
        assert_eq!(a.poll(t + ms(50)), [Request::Keyframe]);
        assert!(a.poll(t + ms(51)).is_empty(), "do not flood the host");
        assert_eq!(a.poll(t + ms(120)), [Request::Keyframe], "but do repeat a lost request");
        let d = bytes(9000, 4);
        p.split(3, 0, 0, true, &d, 1).to_vec().iter().for_each(|x| a.push(x, t + ms(121)));
        assert!(a.pop().unwrap().data == d);
        assert_eq!(a.take_stats().lost_frames, 1);
    }

    #[test]
    fn random_loss_never_corrupts_or_stalls() {
        let mut x = 99u32;
        let mut rnd = move || { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x };
        let (mut p, mut a, mut t) = (Packetizer::default(), Assembler::default(), Instant::now());
        let (mut key, mut shown, mut last) = (true, 0, None);
        for f in 0..2000u32 {
            let d = bytes(5000 + (rnd() % 60_000) as usize, f + 1);
            let pk = p.split(f, 0, 0, key, &d, 5).to_vec();
            key = false;
            pk.iter().for_each(|x| if rnd() % 100 >= 3 { a.push(x, t) });
            for step in 0..4 {
                t += ms(4);
                for r in a.poll(t) {
                    match r {
                        Request::Keyframe => key = true,
                        Request::Resend(r) => {
                            let again: Vec<_> = p.resend(&r).cloned().collect();
                            again.iter().for_each(|x| if rnd() % 100 >= 3 { a.push(x, t + ms(2)) });
                        }
                    }
                }
                while let Some(fr) = a.pop() {
                    assert!(fr.data == bytes(fr.data.len(), fr.header.frame + 1), "frame {} step {step}", fr.header.frame);
                    assert!(last.is_none_or(|l| fr.header.frame > l));
                    last = Some(fr.header.frame);
                    shown += 1;
                }
            }
        }
        assert!(shown > 1900, "only {shown} of 2000 frames shown at 3 % loss");
        assert!(a.partial.len() < 8);
    }

    #[test]
    fn garbage_is_ignored() {
        let mut a = Assembler::default();
        for i in 0..20_000u32 {
            let n = if i % 3 == 0 { MAX_PLAIN } else { i as usize % 1500 };
            a.push(&bytes(n, i), Instant::now());
            a.pop();
        }
    }
}
