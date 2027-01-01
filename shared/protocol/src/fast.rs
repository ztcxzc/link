// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Pictures of a running game: split into datagrams, and put together again, with nothing but delay in mind.
//!
//! Everyday streaming shows every picture, in order, and waits for what is missing. Here a picture that cannot
//! be in time any more is worth nothing. What is missing is asked for at once. If it does not come quickly, the PC
//! builds the next picture on one that surely arrived, and everything in between is forgotten.

use crate::video::{before, Codecs, Frame, Header as Plain};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Most payload in a datagram. With all headers it stays below 1472 bytes.
const MOST: usize = 1400;
const HEADER: usize = 24;
/// Marks these datagrams; everyday ones never have this bit in the same place.
const MARK: u8 = 0x80;
const KEY: u8 = 1;
/// This datagram has been sent before.
const REPEAT: u8 = 2;
const MAX_DATA: usize = 100;
const MAX_FRAME: usize = 8 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Header {
    pub frame: u32,
    /// Host clock when Windows had the picture, and microseconds from then until it was encoded.
    pub captured_us: u32,
    pub encoded_after_us: u32,
    pub len: u32,
    /// The picture this one builds on is this many back; 0 if it stands alone.
    pub back: u16,
    /// The lower half of the first input not yet applied when the picture was taken.
    pub input: u16,
    pub block: u8,
    pub shard: u8,
    pub parity: u8,
}
impl Header {
    fn write(&self, o: &mut Vec<u8>) {
        for v in [self.frame, self.captured_us, self.encoded_after_us, self.len] { o.extend_from_slice(&v.to_le_bytes()) }
        o.extend_from_slice(&[MARK | if self.back == 0 { KEY } else { 0 }, self.block, self.shard, self.parity]);
        o.extend_from_slice(&self.back.to_le_bytes());
        o.extend_from_slice(&self.input.to_le_bytes());
    }
    fn read(d: &[u8]) -> Option<(Self, &[u8])> {
        let (h, payload) = d.split_at_checked(HEADER)?;
        let u = |i: usize| u32::from_le_bytes(h[i..i + 4].try_into().unwrap());
        let s = |i: usize| u16::from_le_bytes(h[i..i + 2].try_into().unwrap());
        let x = Self { frame: u(0), captured_us: u(4), encoded_after_us: u(8), len: u(12), back: s(20), input: s(22), block: h[17], shard: h[18], parity: h[19] };
        let shape = Shape::of(x.len as usize)?;
        let k = (x.block as usize) < shape.blocks && h[16] & MARK != 0 && (h[16] & KEY != 0) == (x.back == 0);
        let data = if k { shape.data(x.block as usize) } else { return None };
        ((x.shard as usize) < data + x.parity as usize && payload.len() == shape.length(x.block as usize, x.shard as usize)).then_some((x, payload))
    }
}

/// Whether a datagram belongs here, and the number of its picture.
pub fn is_fast(d: &[u8]) -> Option<u32> {
    (d.len() > HEADER && d[16] & MARK != 0).then(|| u32::from_le_bytes(d[..4].try_into().unwrap()))
}

/// How a picture is cut. All pieces are equally long, so none has to be filled up; only the very last is a little shorter.
#[derive(Clone, Copy)]
struct Shape { len: usize, total: usize, blocks: usize, size: usize }
impl Shape {
    fn of(len: usize) -> Option<Self> {
        if len == 0 || len > MAX_FRAME { return None }
        let total = len.div_ceil(MOST);
        Some(Self { len, total, blocks: total.div_ceil(MAX_DATA), size: len.div_ceil(total) })
    }
    fn data(&self, block: usize) -> usize { self.total / self.blocks + (block < self.total % self.blocks) as usize }
    fn first(&self, block: usize) -> usize { block * (self.total / self.blocks) + block.min(self.total % self.blocks) }
    fn length(&self, block: usize, shard: usize) -> usize {
        if shard >= self.data(block) { return self.size }
        self.len.saturating_sub((self.first(block) + shard) * self.size).min(self.size)
    }
}

/// What the PC keeps to send again.
#[derive(Default)]
pub struct Packetizer {
    codecs: Codecs,
    history: VecDeque<(u32, Vec<Vec<u8>>)>,
    spare: Vec<Vec<u8>>,
}
pub struct Picture<'a> {
    pub frame: u32,
    pub captured_us: u32,
    pub encoded_after_us: u32,
    pub back: u16,
    pub input: u16,
    pub data: &'a [u8],
}
impl Packetizer {
    /// Later ones would not be in time anyway.
    const HISTORY: usize = 6;

    /// The datagrams in the order to send them: the blocks take turns, so that a row of losses is shared among them.
    pub fn split(&mut self, p: &Picture, parity_percent: u32) -> &[Vec<u8>] {
        if self.history.len() >= Self::HISTORY {
            self.spare.extend(self.history.pop_front().unwrap().1);
            self.spare.truncate(512);
        }
        let s = Shape::of(p.data.len()).expect("a picture of a sensible size");
        let mut blocks: Vec<Vec<Vec<u8>>> = Vec::with_capacity(s.blocks);
        for block in 0..s.blocks {
            let k = s.data(block);
            let m = (k * parity_percent as usize).div_ceil(100).min(100);
            let mut out: Vec<Vec<u8>> = Vec::with_capacity(k + m);
            for shard in 0..k + m {
                let mut d = self.spare.pop().unwrap_or_else(|| Vec::with_capacity(HEADER + MOST));
                d.clear();
                Header { frame: p.frame, captured_us: p.captured_us, encoded_after_us: p.encoded_after_us, len: p.data.len() as u32, back: p.back, input: p.input, block: block as u8, shard: shard as u8, parity: m as u8 }.write(&mut d);
                if shard < k {
                    let at = (s.first(block) + shard) * s.size;
                    d.extend_from_slice(&p.data[at.min(s.len)..(at + s.size).min(s.len)]);
                }
                d.resize(HEADER + s.size, 0);
                out.push(d);
            }
            if m > 0 {
                let mut views: Vec<&mut [u8]> = out.iter_mut().map(|d| &mut d[HEADER..]).collect();
                self.codecs.get(k, m).encode(&mut views).expect("equal shard sizes");
            }
            for (shard, d) in out.iter_mut().enumerate() { d.truncate(HEADER + s.length(block, shard)) }
            blocks.push(out);
        }
        let most = blocks.iter().map(Vec::len).max().unwrap();
        let mut out = Vec::with_capacity(most * s.blocks);
        for shard in 0..most {
            for b in &mut blocks { if let Some(d) = b.get_mut(shard) { out.push(std::mem::take(d)) } }
        }
        self.history.push_back((p.frame, out));
        &self.history.back().unwrap().1
    }
    /// The pieces to send once more, marked as such: one, or with `WHOLE` all of the picture.
    pub fn again(&mut self, frame: u32, block: u8, shard: u8) -> impl Iterator<Item = &Vec<u8>> {
        let all = self.history.iter_mut().find(|(f, _)| *f == frame).map_or(&mut [][..], |h| &mut h.1);
        all.iter_mut().filter(move |d| shard == WHOLE || d[17] == block && d[18] == shard).map(|d| { d[16] |= REPEAT; &*d })
    }
}

/// Which pictures the encoder keeps as references, so that there is always one the tablet surely has.
#[derive(Default)]
pub struct Kept { slots: [Option<u32>; 2], good: Option<u32>, last: Option<u32> }
impl Kept {
    /// Pictures between two that are kept. The tablet confirms at least as often.
    pub const EVERY: u32 = 4;

    /// A picture that stands alone ends everything before it.
    pub fn start(&mut self, frame: u32) { *self = Self { slots: [Some(frame), None], good: None, last: Some(frame) } }
    pub fn confirm(&mut self, good: u32) {
        if self.slots.iter().flatten().any(|s| !before(good, *s)) && self.good.is_none_or(|g| before(g, good)) { self.good = Some(good) }
    }
    fn sure(&self, slot: usize) -> Option<u32> { self.slots[slot].filter(|f| self.good.is_some_and(|g| !before(g, *f))) }
    /// The newest one the tablet has: its slot and the picture.
    fn best(&self) -> Option<(usize, u32)> {
        (0..2).filter_map(|i| Some((i, self.sure(i)?))).reduce(|a, b| if before(a.1, b.1) { b } else { a })
    }
    /// The slot to keep this picture in, if it is time for one. Never the one that holds the best reference.
    pub fn keep(&mut self, frame: u32) -> Option<usize> {
        if self.last.is_some_and(|l| frame.wrapping_sub(l) < Self::EVERY) { return None }
        let slot = match self.best() { Some((i, _)) => 1 - i, None => self.slots.iter().position(Option::is_none).unwrap_or(1) };
        (self.slots[slot], self.last) = (Some(frame), Some(frame));
        Some(slot)
    }
    /// What to build the next picture on when the tablet misses something. Newer references may be missing too and are forgotten.
    pub fn bridge(&mut self) -> Option<(usize, u32)> {
        let (i, f) = self.best()?;
        if self.slots[1 - i].is_some_and(|o| before(f, o)) { self.slots[1 - i] = None }
        self.good = Some(f);
        Some((i, f))
    }
}

/// What the tablet needs next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Want {
    #[default]
    Nothing,
    /// A picture that builds on `Feedback::good` or an older one.
    Bridge,
    /// A picture that stands alone: the decoder has lost everything.
    Fresh,
}
/// The tablet's word on how things are going, many times per second, attached to an input datagram.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Feedback {
    /// The newest picture the decoder got.
    pub good: u32,
    pub want: Want,
    /// Pieces to send again: picture, block, shard (or `WHOLE`).
    pub missing: Vec<(u32, u8, u8)>,
    /// Datagrams since the start: arrived, and those that did not at first.
    pub received: u32,
    pub lost: u32,
    /// Since the last feedback: the longest and the shortest way of a picture, from encoded to complete, 0 if there was none.
    pub slowest_us: u32,
    pub fastest_us: u32,
    /// Pictures that the decoder has not finished.
    pub backlog: u8,
    /// See `ClientStats`.
    pub refresh_us: u32,
    pub period_us: u32,
    pub lead_us: u32,
}
impl Feedback {
    pub fn write(&self, o: &mut Vec<u8>) { o.extend_from_slice(&postcard::to_allocvec(self).expect("in-memory serialisation")) }
    pub fn read(d: &[u8]) -> Option<Self> { if d.is_empty() { None } else { postcard::from_bytes(d).ok() } }
}
/// Instead of a shard: the whole picture.
pub const WHOLE: u8 = 255;
/// Most pieces asked for in one feedback, which has to fit into a datagram beside the input.
const MOST_MISSING: usize = 64;

struct Block { shards: Vec<Option<Vec<u8>>>, have: usize, data: usize }
struct Partial {
    header: Header,
    blocks: Vec<Block>,
    first: Instant,
    last: Instant,
    /// How often missing pieces were asked for, and when that was the last time.
    rounds: u8,
    asked: Instant,
    done: Option<Instant>,
}
impl Partial {
    fn missing(&self) -> Vec<(u32, u8, u8)> {
        let mut m = Vec::new();
        for (i, b) in self.blocks.iter().enumerate() {
            let need = b.data.saturating_sub(b.have);
            m.extend((0..b.data).filter(|s| b.shards.get(*s).is_none_or(|x| x.is_none())).take(need).map(|s| (self.header.frame, i as u8, s as u8)));
        }
        m
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub received: u32,
    /// Datagrams rebuilt from parity, and those asked for again.
    pub repaired: u32,
    pub resends: u32,
    /// Of those, the ones that came twice after all.
    pub late: u32,
    /// Times the chain of pictures broke, and pictures never given out.
    pub breaks: u32,
    pub dropped: u32,
}

/// The tablet's side: gives out pictures as soon as the decoder can use them.
pub struct Collector {
    codecs: Codecs,
    partial: VecDeque<Partial>,
    /// The latest pictures given out, which later ones may build on.
    given: VecDeque<u32>,
    newest: Option<u32>,
    want: Want,
    /// When it was last asked for, and when that began.
    wanted: Option<(Instant, Instant)>,
    /// The last picture the PC was told about.
    told: Option<(u32, Want)>,
    /// Pictures before this one were asked for as a whole: how often, and when that was the last time.
    whole: Option<(u32, u8, Instant)>,
    /// How long to wait for something missing before the PC should build around it.
    pub patience: Duration,
    /// How often missing pieces are asked for, and the time between two rounds.
    pub rounds: u8,
    pub again: Duration,
    stats: Stats,
    lost: u32,
    arrived: u32,
    /// Pieces that were counted as lost, and whether they were asked for. One that comes although it is no longer needed
    /// was late and not lost.
    missed: VecDeque<(u32, u8, u8, bool)>,
    /// The picture given out last had to be sent again in part: its time says nothing about the network.
    pub resent: bool,
    /// How long to wait for what may only be late, and when that was last changed.
    mixed: Duration,
    calm: Option<Instant>,
    /// When something came last, and when something came after a pause.
    heard: Option<Instant>,
    bunch: Option<Instant>,
}
impl Default for Collector {
    fn default() -> Self {
        Self { codecs: Codecs::default(), partial: VecDeque::new(), given: VecDeque::new(), newest: None, want: Want::Fresh, wanted: None, told: None, whole: None, patience: MIXED_UP, rounds: 3, again: Duration::from_millis(6), stats: Stats::default(), lost: 0, arrived: 0, missed: VecDeque::new(), resent: false, mixed: MIXED_UP, calm: None, heard: None, bunch: None }
    }
}

/// Datagrams may overtake each other by this much, until a network shows that it mixes them up more.
const MIXED_UP: Duration = Duration::from_micros(1500);
const MOST_MIXED_UP: Duration = Duration::from_millis(8);
/// Radio and busy devices hand over what came during a pause like this in one bunch, and the first of it says nothing
/// about the rest: whatever seems to be missing may be right behind it.
const PAUSE: Duration = Duration::from_millis(3);

impl Collector {
    /// Repeating takes a round trip, which at home is shorter than the time between two pictures, so it usually wins.
    /// The PC is asked to build around the gap at the same moment: in case the repeat is lost too, that saves a second round.
    pub fn round_trip(&mut self, rtt: Duration) {
        self.again = (rtt + Duration::from_millis(2)).clamp(Duration::from_millis(3), Duration::from_millis(20));
        self.patience = MIXED_UP;
    }
    pub fn push(&mut self, plain: &[u8], now: Instant) {
        let Some((h, payload)) = Header::read(plain) else { return };
        self.stats.received += 1;
        self.arrived = self.arrived.wrapping_add(1);
        if self.heard.replace(now).is_some_and(|t| now.saturating_duration_since(t) > PAUSE) { self.bunch = Some(now) }
        self.keep(h, payload, now);
        // A repeat says nothing about the first one. It often comes after the picture that was built around the gap.
        let missed = if plain[16] & REPEAT != 0 { None } else { self.missed.iter().position(|m| (m.0, m.1, m.2) == (h.frame, h.block, h.shard)) };
        if let Some((.., asked)) = missed.and_then(|i| self.missed.remove(i)) {
            self.lost = self.lost.wrapping_sub(1);
            self.stats.late += 1;
            if asked { (self.mixed, self.calm) = ((self.mixed + Duration::from_micros(150)).min(MOST_MIXED_UP), Some(now)) }
        } else if self.mixed > MIXED_UP && self.calm.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(1)) {
            (self.mixed, self.calm) = ((self.mixed * 9 / 10).max(MIXED_UP), Some(now));
        }
    }
    /// False if this one was no longer needed.
    fn keep(&mut self, h: Header, payload: &[u8], now: Instant) -> bool {
        if self.given.back().is_some_and(|g| !before(*g, h.frame)) { return false }
        if self.newest.is_none_or(|n| before(n, h.frame)) { self.newest = Some(h.frame) }
        let shape = Shape::of(h.len as usize).unwrap();
        let at = self.partial.partition_point(|p| before(p.header.frame, h.frame));
        if self.partial.get(at).is_none_or(|p| p.header.frame != h.frame) {
            let blocks = (0..shape.blocks).map(|b| Block { shards: Vec::new(), have: 0, data: shape.data(b) }).collect();
            self.partial.insert(at, Partial { header: h, blocks, first: now, last: now, rounds: 0, asked: now, done: None });
        }
        let p = &mut self.partial[at];
        if p.done.is_some() || (p.header.len, p.header.back) != (h.len, h.back) { return false }
        p.last = now;
        let b = &mut p.blocks[h.block as usize];
        if b.have >= b.data { return false }
        if b.shards.is_empty() { b.shards.resize(b.data + h.parity as usize, None) }
        match b.shards.get_mut(h.shard as usize) {
            Some(s @ None) => {
                let mut v = Vec::with_capacity(shape.size);
                v.extend_from_slice(payload);
                v.resize(shape.size, 0);
                *s = Some(v);
            }
            _ => return false,
        }
        b.have += 1;
        if b.have == b.data && b.shards[..b.data].iter().any(Option::is_none) {
            let (data, parity) = (b.data, b.shards.len() - b.data);
            let n = b.shards[..data].iter().filter(|s| s.is_none()).count() as u32;
            self.stats.repaired += n;
            if p.rounds == 0 {
                self.lost = self.lost.wrapping_add(n);
                self.missed.extend(b.shards[..data].iter().enumerate().filter(|(_, s)| s.is_none()).map(|(i, _)| (h.frame, h.block, i as u8, false)));
                while self.missed.len() > 256 { self.missed.pop_front(); }
            }
            self.codecs.get(data, parity).reconstruct_data(&mut b.shards).expect("enough shards");
        }
        if p.blocks.iter().all(|b| b.have >= b.data) { p.done = Some(now) }
        true
    }

    fn usable(&self, h: &Header) -> bool {
        h.back == 0 || self.want != Want::Fresh && self.given.contains(&h.frame.wrapping_sub(h.back as u32))
    }
    /// The next picture for the decoder, if there is one.
    pub fn pop(&mut self) -> Option<(Header, Frame)> {
        // One that does not need its predecessor makes everything before it superfluous.
        let jump = self.partial.iter().rposition(|p| p.done.is_some() && p.header.back != 1 && self.usable(&p.header));
        let at = jump.or_else(|| self.partial.iter().position(|p| p.done.is_some() && self.usable(&p.header)))?;
        self.stats.dropped += at as u32;
        let p = self.partial.drain(..=at).next_back().unwrap();
        (self.want, self.wanted) = (Want::Nothing, None);
        if p.header.back == 0 { self.given.clear() }
        self.given.push_back(p.header.frame);
        if self.given.len() > 128 { self.given.pop_front(); }
        let mut data = Vec::with_capacity(p.header.len as usize + MOST);
        for b in &p.blocks { for s in &b.shards[..b.data] { data.extend_from_slice(s.as_ref().unwrap()) } }
        data.truncate(p.header.len as usize);
        let h = p.header;
        self.resent = p.rounds > 0 || self.whole.is_some_and(|(until, ..)| before(h.frame, until));
        let plain = Plain { frame: h.frame, captured_us: h.captured_us, encoded_after_us: h.encoded_after_us, len: h.len, keyframe: h.back == 0, block: 0, shard: 0, parity: 0 };
        Some((h, Frame { header: plain, data, first_packet: p.first, complete: p.done.unwrap() }))
    }

    /// Pictures after the last one given out of which nothing arrived: the first, how many, and since when that is odd.
    fn gap(&self) -> Option<(u32, u32, Instant)> {
        let (next, front) = (self.given.back()?.wrapping_add(1), self.partial.front()?);
        let n = front.header.frame.wrapping_sub(next);
        (n > 0).then_some((next, n, front.first))
    }

    /// Whether something has been awaited for this long, and whatever came in one bunch has had time to be read.
    fn long(&self, now: Instant, since: Instant, d: Duration) -> bool {
        let past = |t: Instant| now.saturating_duration_since(t);
        past(since) >= d && self.bunch.is_none_or(|b| past(b) >= MIXED_UP)
    }

    /// Whether the PC should be told that all is well, so that it knows which references are safe.
    pub fn news(&self) -> bool {
        self.given.back().is_some_and(|g| self.told.is_none_or(|(t, w)| g.wrapping_sub(t) >= Kept::EVERY || before(*g, t) || self.want == Want::Nothing && w != self.want))
    }
    /// Looks for gaps. True if the PC should hear about it at once; `feedback` then says what to tell.
    pub fn check(&mut self, now: Instant) -> bool {
        if self.given.is_empty() { self.want = Want::Fresh }
        if self.want == Want::Nothing {
            let Some(front) = self.partial.front() else { return false };
            // Since when it has been clear that something is missing: newer traffic has overtaken it, or silence fell.
            let since = match self.gap() {
                Some((_, _, t)) => t,
                None if front.done.is_some() => return false,
                None => self.partial.get(1).map_or(front.last + self.mixed, |n| n.first),
            };
            if !self.long(now, since, self.patience.max(self.mixed)) && self.partial.len() <= 8 { return !self.pieces(now).is_empty() }
            self.stats.breaks += 1;
            self.want = Want::Bridge;
        }
        // A new start that is on its way is not asked for again.
        let coming = self.partial.iter().any(|p| p.header.back == 0 && now.saturating_duration_since(p.last) < self.again * 3);
        if self.want == Want::Fresh && coming { return !self.pieces(now).is_empty() }
        let (last, first) = self.wanted.unwrap_or((now, now));
        if self.wanted.is_some() && now.saturating_duration_since(last) < self.again + Duration::from_millis(12) { return !self.pieces(now).is_empty() }
        // No bridge has held for so long that the two sides must have a different idea of what arrived.
        if now.saturating_duration_since(first) > Duration::from_millis(400) { self.want = Want::Fresh }
        self.wanted = Some((now, first));
        true
    }

    /// What is worth asking for now: picture, block, shard. That goes on while a bridge is awaited; whichever comes first is shown.
    fn pieces(&self, now: Instant) -> Vec<(u32, u8, u8)> {
        let mut out = Vec::new();
        let long = |t: Instant, d| self.long(now, t, d);
        if let Some((first, n, since)) = self.gap() {
            if n <= 3 && long(since, self.mixed) {
                let due = |f: &u32| match self.whole {
                    Some((until, rounds, at)) if before(*f, until) => rounds < self.rounds && long(at, self.again),
                    _ => self.rounds > 0,
                };
                out.extend((0..n).map(|i| first.wrapping_add(i)).filter(due).map(|f| (f, 0, WHOLE)));
            }
        }
        for (i, p) in self.partial.iter().enumerate() {
            let clear = self.partial.get(i + 1).map_or(p.last, |n| n.first);
            let due = if p.rounds == 0 { self.rounds > 0 && long(clear, self.mixed) } else { p.rounds < self.rounds && long(p.asked.max(p.last), self.again) };
            // After a complete loss only a picture that stands alone is worth repairing.
            if p.done.is_some() || !due || self.want == Want::Fresh && p.header.back != 0 { continue }
            let m = p.missing();
            if out.len() + m.len() > MOST_MISSING { break }
            out.extend(m);
        }
        out
    }

    /// Fills in what this side knows, and remembers what has been asked for.
    pub fn feedback(&mut self, now: Instant) -> Feedback {
        let missing = self.pieces(now);
        let wholes = missing.iter().filter(|m| m.2 == WHOLE).count() as u32;
        if let (true, Some((first, n, _))) = (wholes > 0, self.gap()) {
            let rounds = match self.whole { Some((until, rounds, _)) if before(first, until) => rounds, _ => 0 };
            self.whole = Some((first.wrapping_add(n), rounds + 1, now));
            if rounds == 0 {
                // How many datagrams these had is not known; the next picture is a fair guess.
                let guess = wholes * (self.partial[0].header.len as usize).div_ceil(MOST) as u32;
                self.stats.resends += guess;
                self.lost = self.lost.wrapping_add(guess);
            }
        }
        for p in self.partial.iter_mut() {
            let n = missing.iter().filter(|m| m.0 == p.header.frame).count() as u32;
            if n == 0 { continue }
            if p.rounds == 0 {
                self.stats.resends += n;
                self.lost = self.lost.wrapping_add(n);
                self.missed.extend(missing.iter().filter(|m| m.0 == p.header.frame).map(|m| (m.0, m.1, m.2, true)));
            }
            (p.rounds, p.asked) = (p.rounds + 1, now);
        }
        while self.missed.len() > 256 { self.missed.pop_front(); }
        self.told = self.given.back().map(|g| (*g, self.want));
        Feedback { good: self.given.back().copied().unwrap_or(0), want: self.want, missing, received: self.arrived, lost: self.lost, ..Default::default() }
    }

    /// The decoder fell behind and threw away everything after `last`: go on from there.
    pub fn behind(&mut self, last: u32) {
        while self.given.back().is_some_and(|g| before(last, *g)) { self.given.pop_back(); self.stats.dropped += 1 }
        self.stats.breaks += 1;
        (self.want, self.wanted) = (if self.given.is_empty() { Want::Fresh } else { Want::Bridge }, None);
    }
    /// The decoder was started anew and knows nothing.
    pub fn restart(&mut self) {
        self.given.clear();
        (self.want, self.wanted) = (Want::Fresh, None);
    }
    pub fn take_stats(&mut self) -> Stats { std::mem::take(&mut self.stats) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(n: usize, seed: u32) -> Vec<u8> {
        let mut x = seed | 1;
        (0..n).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect()
    }
    fn us(n: u64) -> Duration { Duration::from_micros(n) }
    fn cut(p: &mut Packetizer, frame: u32, back: u16, data: &[u8], parity: u32) -> Vec<Vec<u8>> {
        p.split(&Picture { frame, captured_us: 7, encoded_after_us: 8, back, input: 9, data }, parity).to_vec()
    }
    /// A collector that has shown pictures 0 to `n` - 1.
    fn running(p: &mut Packetizer, n: u32, t: Instant) -> Collector {
        let mut c = Collector::default();
        c.round_trip(Duration::from_millis(3));
        for f in 0..n {
            for d in cut(p, f, (f > 0) as u16, &bytes(5000, f + 1), 0) { c.push(&d, t) }
            assert_eq!(c.pop().unwrap().0.frame, f);
        }
        c
    }

    #[test]
    fn all_sizes_come_back_in_any_order() {
        let (mut p, t) = (Packetizer::default(), Instant::now());
        for (i, n) in [1, 2, 1399, 1400, 1401, 2801, 60_000, 140_000, 140_001, 900_000, 3_000_000].into_iter().enumerate() {
            for parity in [0, 5, 100] {
                let (mut c, d) = (Collector::default(), bytes(n, i as u32 + 1));
                let all = cut(&mut p, 1, 0, &d, parity);
                assert!(all.iter().all(|x| x.len() <= HEADER + MOST && is_fast(x) == Some(1)));
                for x in all.iter().rev() { c.push(x, t); }
                let (h, f) = c.pop().expect("complete");
                assert_eq!((h.captured_us, h.encoded_after_us, h.input, f.header.keyframe), (7, 8, 9, true));
                assert!(f.data == d, "size {n}, parity {parity}");
                assert!(c.pop().is_none());
            }
        }
    }

    #[test]
    fn parity_repairs_a_row_of_losses() {
        let (mut p, mut c, t) = (Packetizer::default(), Collector::default(), Instant::now());
        let d = bytes(400_000, 3);
        let all = cut(&mut p, 0, 0, &d, 10);
        // Three blocks take turns, so 27 in a row are nine of each.
        for (i, x) in all.iter().enumerate() { if !(30..57).contains(&i) { c.push(x, t) } }
        assert!(c.pop().unwrap().1.data == d);
        assert_eq!(c.take_stats().repaired, 27);
    }

    #[test]
    fn missing_pieces_are_asked_for_once_per_round_and_in_time() {
        let (mut p, t) = (Packetizer::default(), Instant::now());
        let mut c = running(&mut p, 1, t);
        let d = bytes(50_000, 5);
        let all = cut(&mut p, 1, 1, &d, 0);
        for (i, x) in all.iter().enumerate() { if i != 4 && i != 9 { c.push(x, t) } }
        assert!(!c.check(t + us(1000)), "it may still be on its way");
        assert!(c.check(t + us(2000)));
        let f = c.feedback(t + us(2000));
        assert_eq!((f.missing, f.want, f.good, f.lost), (vec![(1, 0, 4), (1, 0, 9)], Want::Nothing, 0, 2));
        assert!(!c.check(t + us(2900)), "asked already");
        assert!(c.check(t + us(3100)), "in case the repeat gets lost");
        let f = c.feedback(t + us(3100));
        assert_eq!((f.missing, f.want), (vec![], Want::Bridge));
        c.push(p.again(1, 0, 4).next().unwrap(), t + us(5000));
        // The other repeat was lost as well, and the bridge has not come.
        assert!(c.check(t + us(11_000)));
        let f = c.feedback(t + us(11_000));
        assert_eq!((f.missing, f.want, f.lost), (vec![(1, 0, 9)], Want::Bridge, 2));
        c.push(p.again(1, 0, 9).next().unwrap(), t + us(12_000));
        assert!(c.pop().unwrap().1.data == d, "whichever comes first");
        assert_eq!(c.feedback(t + us(12_000)).want, Want::Nothing);
    }

    #[test]
    fn a_picture_of_which_nothing_came_is_asked_for() {
        let (mut p, t) = (Packetizer::default(), Instant::now());
        let mut c = running(&mut p, 2, t);
        cut(&mut p, 2, 1, &bytes(900, 1), 0);
        for x in cut(&mut p, 3, 1, &bytes(900, 2), 0) { c.push(&x, t) }
        assert!(c.pop().is_none() && c.check(t + us(1600)));
        assert_eq!(c.feedback(t + us(1600)).missing, [(2, 0, WHOLE)]);
        assert!(!c.check(t + us(1700)));
        for x in p.again(2, 0, WHOLE) { c.push(x, t + us(4000)) }
        assert_eq!([c.pop().unwrap().0.frame, c.pop().unwrap().0.frame], [2, 3]);
        // The same must work the next time.
        cut(&mut p, 4, 1, &bytes(900, 1), 0);
        for x in cut(&mut p, 5, 1, &bytes(900, 2), 0) { c.push(&x, t + us(9000)) }
        assert!(c.check(t + us(10_600)));
        assert_eq!(c.feedback(t + us(10_600)).missing, [(4, 0, WHOLE)]);
    }

    #[test]
    fn a_bridge_skips_everything_before_it() {
        let (mut p, t) = (Packetizer::default(), Instant::now());
        let mut c = running(&mut p, 5, t);
        for f in 5..8 { for x in cut(&mut p, f, 1, &bytes(9000, f), 0).iter().skip(1) { c.push(x, t) } }
        // One built on a picture the tablet does not have is of no use.
        for x in cut(&mut p, 8, 2, &bytes(9000, 8), 0) { c.push(&x, t) }
        assert!(c.pop().is_none());
        for x in cut(&mut p, 9, 5, &bytes(9000, 9), 0) { c.push(&x, t) }
        assert_eq!(c.pop().unwrap().0.frame, 9);
        assert_eq!(c.take_stats().dropped, 4);
        for x in p.again(7, 0, WHOLE) { c.push(x, t) }
        assert!(c.pop().is_none(), "too late");
        for x in cut(&mut p, 10, 1, &bytes(9000, 9), 0) { c.push(&x, t) }
        assert_eq!(c.pop().unwrap().0.frame, 10);
    }

    #[test]
    fn nothing_helps_for_long_means_a_new_start() {
        let (mut p, t) = (Packetizer::default(), Instant::now());
        let mut c = running(&mut p, 3, t);
        for x in cut(&mut p, 3, 1, &bytes(9000, 3), 0).iter().skip(1) { c.push(x, t) }
        let mut wants = Vec::new();
        for i in 0..6000 {
            let now = t + us(i * 100);
            if c.check(now) { wants.push((i / 10, c.feedback(now).want)) }
        }
        assert!(wants.len() < 50, "{} in 600 ms", wants.len());
        let fresh = wants.iter().find(|w| w.1 == Want::Fresh).unwrap().0;
        assert!((400..450).contains(&fresh), "{fresh}");
        for x in cut(&mut p, 50, 0, &bytes(9000, 3), 0) { c.push(&x, t + us(600_000)) }
        assert_eq!(c.pop().unwrap().0.frame, 50);
        assert!(!c.check(t + us(610_000)));
    }

    #[test]
    fn a_decoder_that_fell_behind_goes_on_from_its_last_picture() {
        let (mut p, t) = (Packetizer::default(), Instant::now());
        let mut c = running(&mut p, 10, t);
        c.behind(6);
        assert!(c.check(t));
        let f = c.feedback(t);
        assert_eq!((f.good, f.want), (6, Want::Bridge));
        for x in cut(&mut p, 10, 1, &bytes(900, 2), 0) { c.push(&x, t) }
        assert!(c.pop().is_none(), "its reference was thrown away");
        for x in cut(&mut p, 11, 7, &bytes(900, 2), 0) { c.push(&x, t) }
        assert_eq!(c.pop().unwrap().0.frame, 11);
        c.restart();
        assert!(c.check(t) && c.feedback(t).want == Want::Fresh);
    }

    #[test]
    fn a_reference_the_tablet_has_is_never_given_up() {
        let mut k = Kept::default();
        k.start(100);
        assert_eq!(k.bridge(), None, "not confirmed yet");
        assert_eq!((k.keep(101), k.keep(104)), (None, Some(1)));
        k.confirm(103);
        assert_eq!((k.keep(108), k.keep(112)), (Some(1), Some(1)), "100 is the only sure one");
        assert_eq!(k.bridge(), Some((0, 100)));
        // 112 was forgotten, so confirming something later must not bring it back.
        k.confirm(115);
        assert_eq!(k.bridge(), Some((0, 100)));
        assert_eq!(k.keep(116), Some(1));
        k.confirm(118);
        assert_eq!((k.keep(120), k.bridge()), (Some(0), Some((1, 116))));
        k.confirm(90);
        assert_eq!(k.bridge(), Some((1, 116)), "old news");
    }

    #[test]
    fn late_is_not_lost() {
        let (mut p, t) = (Packetizer::default(), Instant::now());
        let mut c = running(&mut p, 1, t);
        for f in 1..200u32 {
            let now = t + us(f as u64 * 8000);
            let all = cut(&mut p, f, 1, &bytes(40_000, f), 0);
            // The last three take 4 ms longer.
            for x in &all[..all.len() - 3] { c.push(x, now) }
            let mut again = Vec::new();
            for i in 1..40 { if c.check(now + us(i * 100)) { again.extend(c.feedback(now + us(i * 100)).missing) } }
            for x in &all[all.len() - 3..] { c.push(x, now + us(4000)) }
            for (f, b, s) in again { c.push(p.again(f, b, s).next().unwrap(), now + us(5000)) }
            assert_eq!(c.pop().unwrap().0.frame, f);
        }
        assert_eq!(c.feedback(t + us(2_000_000)).lost, 0);
        assert!(c.take_stats().resends < 90, "it learns to wait: {:?}", c.take_stats());
    }

    #[test]
    fn repeats_that_come_too_late_do_not_teach_patience() {
        let (mut p, t) = (Packetizer::default(), Instant::now());
        let mut c = running(&mut p, 1, t);
        for f in (1..60u32).step_by(2) {
            let now = t + us(f as u64 * 8000);
            for x in &cut(&mut p, f, 1, &bytes(40_000, f), 0)[8..] { c.push(x, now) }
            let mut again = Vec::new();
            for i in 1..35 { if c.check(now + us(i * 100)) { again.extend(c.feedback(now + us(i * 100)).missing) } }
            assert_eq!((again.len(), c.want), (8, Want::Bridge));
            // The picture built around the gap is quicker.
            for x in cut(&mut p, f + 1, 2, &bytes(900, f), 0) { c.push(&x, now + us(4000)) }
            assert_eq!(c.pop().unwrap().0.frame, f + 1);
            for (f, b, s) in again { c.push(p.again(f, b, s).next().unwrap(), now + us(5000)) }
        }
        assert_eq!((c.mixed, c.take_stats().late, c.feedback(t + us(600_000)).lost), (MIXED_UP, 0, 30 * 8));
    }

    #[test]
    fn what_was_rebuilt_too_early_is_not_lost() {
        let (mut p, t) = (Packetizer::default(), Instant::now());
        let mut c = running(&mut p, 1, t);
        for f in 1..50u32 {
            let now = t + us(f as u64 * 8000);
            // One piece and its parity, and the parity is first. Every tenth piece never comes.
            let all = cut(&mut p, f, 1, &bytes(900, f), 100);
            c.push(&all[1], now);
            assert_eq!(c.pop().unwrap().0.frame, f);
            if f % 10 != 0 { c.push(&all[0], now + us(3000)) }
        }
        let s = c.take_stats();
        assert_eq!((c.feedback(t).lost, s.repaired, s.late), (4, 49, 45));
        assert_eq!(c.mixed, MIXED_UP, "nothing had to be asked for");
    }

    #[test]
    fn the_first_after_a_pause_does_not_condemn_the_rest() {
        let (mut p, t) = (Packetizer::default(), Instant::now());
        let mut c = running(&mut p, 1, t);
        let (a, b) = (cut(&mut p, 1, 1, &bytes(50_000, 5), 0), cut(&mut p, 2, 1, &bytes(50_000, 6), 0));
        for x in &a[..20] { c.push(x, t) }
        // Nothing for a while, then everything that had been waiting.
        let later = t + us(17_000);
        for x in a[20..].iter().chain(&b) {
            c.push(x, later);
            assert!(!c.check(later) && c.feedback(later).missing.is_empty(), "the rest is right behind it");
        }
        assert_eq!([c.pop().unwrap().0.frame, c.pop().unwrap().0.frame], [1, 2]);
        assert_eq!(c.take_stats().breaks, 0);
        // A picture that never comes is noticed although there is a pause before each of the next ones.
        cut(&mut p, 3, 1, &bytes(900, 7), 0);
        for (f, at) in [(4, 24_000), (5, 32_000)] { for x in cut(&mut p, f, 1, &bytes(900, 7), 0) { c.push(&x, t + us(at)) } }
        assert!(!c.check(t + us(32_000)) && c.check(t + us(33_600)));
        assert_eq!(c.feedback(t + us(33_600)).missing, [(3, 0, WHOLE)]);
    }
    #[test]
    fn a_hole_is_noticed_in_time() {
        let (mut p, later) = (Packetizer::default(), Instant::now());
        let mut c = running(&mut p, 3, later);
        for x in &cut(&mut p, 3, 1, &bytes(50_000, 7), 0)[1..] { c.push(x, later + us(8000)) }
        assert!(!c.check(later + us(9000)) && c.check(later + us(9600)));
        assert_eq!(c.feedback(later + us(9600)).missing, [(3, 0, 0)]);
    }

    #[test]
    fn nonsense_is_ignored() {
        let (mut c, t) = (Collector::default(), Instant::now());
        for i in 0..200_000u32 {
            let mut d = bytes((i % 60) as usize, i.wrapping_mul(2_654_435_761));
            if let Some(m) = d.get_mut(16) { *m |= MARK }
            if d.len() > 15 { (d[14], d[15]) = (0, 0) }
            c.push(&d, t);
            if i % 50 == 0 { c.pop(); c.check(t + us(i as u64)); c.feedback(t + us(i as u64)); }
            Feedback::read(&d);
        }
    }

    #[test]
    fn everyday_and_gaming_pictures_are_told_apart() {
        let (mut old, mut new, t) = (crate::video::Packetizer::default(), Packetizer::default(), Instant::now());
        for x in old.split(1, 2, 3, true, &bytes(9000, 3), 5) { assert_eq!(is_fast(x), None) }
        let mut a = crate::video::Assembler::default();
        for x in cut(&mut new, 1, 0, &bytes(1356, 3), 0) { a.push(&x, t) }
        assert_eq!(a.take_stats().received, 0);
    }

    #[test]
    fn numbers_may_run_over() {
        let (mut p, mut c, t) = (Packetizer::default(), Collector::default(), Instant::now());
        for i in 0..8u32 {
            let f = (u32::MAX - 3).wrapping_add(i);
            for x in cut(&mut p, f, (i > 0) as u16, &bytes(3000, i), 5) { c.push(&x, t) }
            assert_eq!(c.pop().unwrap().0.frame, f);
        }
    }
}
