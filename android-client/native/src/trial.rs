// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Measures what a decoder of this device really does. Makers promise too much or too little, and only say how many
//! pictures per second it takes, not how long one of them does.
//!
//! The clips are eight pictures in fast motion, see tools/clips.py. They are decoded into a surface nobody looks at.

use crate::decoder::{format_for, monotonic_ns};
use ndk_sys::*;
use std::ffi::CString;

pub const SIZE: (i32, i32) = (1920, 1072);
/// As fast as a game's pictures come.
const PERIOD: i64 = 8_333_333;
const PACED: usize = 72;
const FLOOD: usize = 96;
/// The first ones run on a chip that is still waking up.
const SKIP: usize = 16;

pub struct Result {
    /// Nine out of ten pictures are finished within this time, in microseconds.
    pub us: u32,
    /// Pictures per second when they come as fast as they are taken.
    pub fps: u32,
}

struct Codec(*mut AMediaCodec, *mut AImageReader);
impl Drop for Codec {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_null() {
                AMediaCodec_stop(self.0);
                AMediaCodec_delete(self.0);
            }
            if !self.1.is_null() { AImageReader_delete(self.1) }
        }
    }
}

fn cut(mut clip: &[u8]) -> Vec<&[u8]> {
    let mut v = Vec::new();
    while let Some((n, rest)) = clip.split_first_chunk::<4>() {
        let n = u32::from_le_bytes(*n) as usize;
        if n == 0 || n > rest.len() { break }
        v.push(&rest[..n]);
        clip = &rest[n..];
    }
    v
}

/// Blocking, for about a second and a half. `None` if the decoder does not work.
pub fn run(codec: lanremote_proto::control::Codec, name: &str, clip: &[u8]) -> Option<Result> {
    let (pictures, cname) = (cut(clip), CString::new(name).ok()?);
    if pictures.is_empty() { return None }
    unsafe {
        let mut c = Codec(AMediaCodec_createCodecByName(cname.as_ptr()), std::ptr::null_mut());
        if c.0.is_null() || AImageReader_new(SIZE.0, SIZE.1, AIMAGE_FORMATS::AIMAGE_FORMAT_PRIVATE.0 as i32, 3, &mut c.1).0 != 0 { return None }
        let mut window = std::ptr::null_mut();
        if AImageReader_getWindow(c.1, &mut window).0 != 0 { return None }
        let f = format_for(codec, SIZE.0, SIZE.1, name, true);
        let ok = AMediaCodec_configure(c.0, f, window, std::ptr::null_mut(), 0).0 == 0 && AMediaCodec_start(c.0).0 == 0;
        AMediaFormat_delete(f);
        if !ok { return None }

        let (mut handed, mut times, mut done) = (vec![0i64; PACED + FLOOD], Vec::new(), 0usize);
        let (mut next, mut flood) = (0usize, 0i64);
        let began = monotonic_ns();
        let mut due = began;
        while done < PACED + FLOOD {
            let now = monotonic_ns();
            if now - began > 4_000_000_000 { break }
            // The second part begins when nothing of the first is left inside.
            let may = next < PACED || done >= PACED;
            if next < PACED + FLOOD && may && (next >= PACED || now >= due) {
                let i = AMediaCodec_dequeueInputBuffer(c.0, 0);
                if i >= 0 {
                    let (p, mut size) = (pictures[next % pictures.len()], 0);
                    let to = AMediaCodec_getInputBuffer(c.0, i as usize, &mut size);
                    if to.is_null() || size < p.len() { return None }
                    std::ptr::copy_nonoverlapping(p.as_ptr(), to, p.len());
                    handed[next] = monotonic_ns();
                    if next == PACED { flood = handed[next] }
                    if AMediaCodec_queueInputBuffer(c.0, i as usize, 0, p.len(), next as u64, 0).0 != 0 { return None }
                    next += 1;
                    due = (due + PERIOD).max(now - PERIOD);
                }
            }
            let mut info: AMediaCodecBufferInfo = std::mem::zeroed();
            let i = AMediaCodec_dequeueOutputBuffer(c.0, &mut info, 300);
            if i >= 0 {
                let t = monotonic_ns();
                AMediaCodec_releaseOutputBuffer(c.0, i as usize, false);
                let n = info.presentationTimeUs as usize;
                if (SKIP..PACED).contains(&n) { times.push(((t - handed[n]) / 1000) as u32) }
                done += 1;
            }
        }
        let took = monotonic_ns() - flood;
        times.sort_unstable();
        let enough = times.len() >= (PACED - SKIP) / 2;
        let r = enough.then(|| Result { us: times[times.len() * 9 / 10], fps: if done > PACED + 20 { ((done - PACED) as i64 * 1_000_000_000 / took.max(1)) as u32 } else { 0 } });
        crate::note(&format!("trial {name}: {done} pictures, {}", r.as_ref().map_or("failed".into(), |r| format!("half within {} us, 90 % within {} us, {} per second", times[times.len() / 2], r.us, r.fps))));
        r
    }
}
