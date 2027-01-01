// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Sends the pictures, on a thread of its own: what the tablet misses goes out again at once, even while the next
//! picture is being encoded.

use crate::stream::clock_us;
use crate::stream::road::Road;
use lanremote_proto::datagram::Sealer;
use lanremote_proto::fast::{Packetizer, Picture, WHOLE};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Mutex;

pub enum Post {
    Picture { frame: u32, captured_us: u32, encoded_after_us: u32, back: u16, input: u16, parity: u32, data: Vec<u8> },
    /// Picture, block, shard.
    Again(Vec<(u32, u8, u8)>),
}

/// Since it was last emptied.
#[derive(Default)]
pub struct Tally {
    pub bytes: u64,
    pub repeated: u32,
    pub took: Vec<u32>,
    /// Bytes per tenth of a second, and which tenth the last one is.
    tenths: Vec<u32>,
    tenth: u32,
}
impl Tally {
    fn sent(&mut self, n: usize) {
        self.bytes += n as u64;
        let t = clock_us() / 100_000;
        if self.tenths.is_empty() || t != self.tenth { (self.tenth, _) = (t, self.tenths.push(0)) }
        *self.tenths.last_mut().unwrap() += n as u32;
    }
    /// The busiest tenth of a second, in kilobits per second.
    pub fn peak_kbps(&self) -> u32 { self.tenths.iter().max().map_or(0, |b| (*b as u64 * 80 / 1000) as u32) }
}

/// Ends when nobody can post any more. Buffers go back through `spare`.
pub fn run(posts: Receiver<Post>, spare: Sender<Vec<u8>>, road: &Road, sealer: &mut Sealer, tally: &Mutex<Tally>) {
    let (mut packets, mut buf) = (Packetizer::default(), Vec::with_capacity(1500));
    // A crowded network must not get more to carry because it is crowded: at most a quarter on top.
    let mut credit = 100usize;
    while let Ok(p) = posts.recv() {
        let began = clock_us();
        let mut n = 0;
        let mut send = |d: &[u8]| {
            sealer.seal(&mut buf, |o| o.extend_from_slice(d));
            road.send(&buf);
            n += buf.len() + 28;
        };
        match p {
            Post::Picture { frame, captured_us, encoded_after_us, back, input, parity, data } => {
                let all = packets.split(&Picture { frame, captured_us, encoded_after_us, back, input, data: &data }, parity);
                all.iter().for_each(|d| send(d));
                credit = (credit + all.len() / 4).min(1000);
                let _ = spare.send(data);
                let mut t = tally.lock().unwrap();
                t.sent(n);
                t.took.push(clock_us().wrapping_sub(began));
            }
            Post::Again(list) => {
                let mut again = 0;
                for (frame, block, shard) in list {
                    let whole = if shard == WHOLE { packets.whole(frame) } else { &[] };
                    for d in whole.iter().chain(packets.again(frame, block, shard).filter(|_| shard != WHOLE)).take(credit) {
                        send(d);
                        again += 1;
                        credit -= 1;
                    }
                }
                let mut t = tally.lock().unwrap();
                t.sent(n);
                t.repeated += again;
            }
        }
    }
}
