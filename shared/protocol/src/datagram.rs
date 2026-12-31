// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Encrypted datagrams for the video and input sockets.
//!
//! Layout: `[counter: u64 LE][ciphertext][16 byte tag]`. The counter is the AES-GCM nonce and is
//! authenticated by it. Each direction of each socket has its own random key, sent over the
//! encrypted control channel, so a (key, nonce) pair is never reused.

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_128_GCM};

pub const OVERHEAD: usize = 8 + 16;
pub type Key = [u8; 16];

fn key(k: &Key) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&AES_128_GCM, k).expect("16 byte key"))
}
fn nonce(n: u64) -> Nonce {
    let mut b = [0u8; 12];
    b[4..].copy_from_slice(&n.to_be_bytes());
    Nonce::assume_unique_for_key(b)
}

pub struct Sealer {
    key: LessSafeKey,
    next: u64,
}

impl Sealer {
    pub fn new(k: &Key) -> Self {
        Self { key: key(k), next: 1 }
    }
    /// Encrypts whatever `fill` appends, leaving a complete datagram in `out`.
    pub fn seal(&mut self, out: &mut Vec<u8>, fill: impl FnOnce(&mut Vec<u8>)) {
        out.clear();
        let n = self.next;
        self.next += 1;
        out.extend_from_slice(&n.to_le_bytes());
        fill(out);
        let tag = self
            .key
            .seal_in_place_separate_tag(nonce(n), Aad::empty(), &mut out[8..])
            .expect("datagram within AEAD limits");
        out.extend_from_slice(tag.as_ref());
    }
}

/// Decrypts and rejects forged, replayed or very old datagrams.
pub struct Opener {
    key: LessSafeKey,
    highest: u64,
    window: [u64; Opener::WORDS],
}

impl Opener {
    const WORDS: usize = 32;
    const SPAN: u64 = (Self::WORDS as u64 - 1) * 64;

    pub fn new(k: &Key) -> Self {
        Self { key: key(k), highest: 0, window: [0; Self::WORDS] }
    }
    pub fn open<'a>(&mut self, d: &'a mut [u8]) -> Option<&'a mut [u8]> {
        if d.len() < OVERHEAD {
            return None;
        }
        let n = u64::from_le_bytes(d[..8].try_into().unwrap());
        if n == 0 || n.saturating_add(Self::SPAN) <= self.highest || (n <= self.highest && self.seen(n)) {
            return None;
        }
        // Only an authentic datagram may move the window.
        let len = self.key.open_in_place(nonce(n), Aad::empty(), &mut d[8..]).ok()?.len();
        self.mark(n);
        Some(&mut d[8..8 + len])
    }
    fn slot(n: u64) -> (usize, u64) {
        ((n / 64) as usize % Self::WORDS, 1 << (n % 64))
    }
    fn seen(&self, n: u64) -> bool {
        let (w, b) = Self::slot(n);
        self.window[w] & b != 0
    }
    fn mark(&mut self, n: u64) {
        if n > self.highest {
            let (from, to) = (self.highest / 64, n / 64);
            for w in (from + 1..=to).take(Self::WORDS) {
                self.window[w as usize % Self::WORDS] = 0;
            }
            if to - from >= Self::WORDS as u64 {
                self.window = [0; Self::WORDS];
            }
            self.highest = n;
        }
        let (w, b) = Self::slot(n);
        self.window[w] |= b;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sealed(s: &mut Sealer, m: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        s.seal(&mut v, |o| o.extend_from_slice(m));
        v
    }

    #[test]
    fn round_trip_replay_reorder_and_tamper() {
        let (mut s, mut o) = (Sealer::new(&[7; 16]), Opener::new(&[7; 16]));
        let all: Vec<_> = (0..5000u32).map(|i| sealed(&mut s, &i.to_le_bytes())).collect();
        assert_eq!(o.open(&mut all[1].clone()).unwrap(), 1u32.to_le_bytes());
        assert_eq!(o.open(&mut all[0].clone()).unwrap(), 0u32.to_le_bytes()); // reordered is fine
        assert!(o.open(&mut all[1].clone()).is_none()); // replayed is not
        let mut bad = all[2].clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(o.open(&mut bad).is_none());
        assert!(o.open(&mut all[2].clone()).is_some()); // the forgery did not burn its number
        assert!(o.open(&mut all[4999].clone()).is_some());
        assert!(o.open(&mut all[3].clone()).is_none()); // far too old
        assert!(o.open(&mut all[4900].clone()).is_some());
        assert!(o.open(&mut all[4900].clone()).is_none());
        assert!(Opener::new(&[8; 16]).open(&mut all[9].clone()).is_none()); // wrong key
        for n in 0..OVERHEAD {
            assert!(o.open(&mut vec![0; n]).is_none());
        }
        assert!(o.open(&mut vec![0xff; 100]).is_none()); // the highest number there is
    }

    #[test]
    fn every_number_accepted_exactly_once() {
        let (mut s, mut o) = (Sealer::new(&[1; 16]), Opener::new(&[1; 16]));
        let mut all: Vec<_> = (0..3000u32).map(|i| sealed(&mut s, &i.to_le_bytes())).collect();
        for c in all.chunks_mut(97) {
            c.reverse();
        }
        for d in &all {
            assert!(o.open(&mut d.clone()).is_some());
        }
        for d in &all {
            assert!(o.open(&mut d.clone()).is_none());
        }
    }
}
