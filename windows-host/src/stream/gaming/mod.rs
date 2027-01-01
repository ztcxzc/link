// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Gaming Mode: a second way from the screen to the tablet, used only while a game is in front.
//!
//! Nothing here changes how the everyday stream works. That one stops when a game begins, and goes on where it was
//! when the game is over. See documentation/08-gaming-mode.md.

pub mod compute;
mod detect;
pub mod encoder;
pub mod flow;
mod play;
mod sender;

pub use sender::Post;

use crate::ipc::FromWorker;
use lanremote_proto::control::{Codec, Decoder, GamingWishes, When};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Whether the next pictures are those of a game.
#[derive(Default)]
pub struct Gaming {
    wishes: Option<GamingWishes>,
    /// The name of the game in front, found by a thread of its own.
    found: Arc<Mutex<Option<String>>>,
    watching: Arc<AtomicBool>,
    /// Counts on through all games of a session, so that a late datagram of one cannot end up in another.
    frame: u32,
    /// Formats that failed here. Not tried again before the wishes change.
    failed: Vec<Codec>,
    /// Nothing worked; the everyday stream does the game too.
    hopeless: bool,
}

impl Gaming {
    pub fn set(&mut self, w: GamingWishes) {
        if self.wishes.as_ref() != Some(&w) { (self.failed, self.hopeless) = (Vec::new(), false) }
        let watch = w.when == When::Automatic;
        if watch && !self.watching.swap(true, Relaxed) {
            let (found, on) = (self.found.clone(), self.watching.clone());
            let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
                let (mut eyes, mut w) = (detect::Eyes::default(), detect::Watch::default());
                while on.load(Relaxed) {
                    let name = w.see(eyes.look(), Instant::now(), detect::running).map(str::to_string);
                    *found.lock().unwrap() = name;
                    std::thread::sleep(Duration::from_millis(250));
                }
            });
        } else if !watch {
            self.watching.store(false, Relaxed);
        }
        self.wishes = Some(w);
    }
    /// `Some` while the gaming profile applies, with the name of the game if one was found.
    pub fn now(&self) -> Option<Option<String>> {
        let w = self.wishes.as_ref().filter(|_| !self.hopeless)?;
        match w.when {
            When::Never => None,
            When::Always => Some(None),
            When::Automatic => self.found.lock().unwrap().clone().map(Some),
        }
    }
}
impl Drop for Gaming {
    fn drop(&mut self) { self.watching.store(false, Relaxed) }
}

/// The formats worth trying, best first.
///
/// Measured on this project's PC, HEVC and AV1 look the same at the same rate and H.264 needs 1.6 times as much. So
/// what counts is how fast the tablet decodes: if it has tried both, the faster one comes first. Without that, HEVC,
/// which nearly every tablet decodes in hardware. H.264 is for those that do not.
pub fn formats(w: &GamingWishes, size: (u32, u32), fps: u32) -> Vec<Codec> {
    let fits = |d: &&Decoder| d.max_width as u32 >= size.0 && d.max_height as u32 >= size.1 && d.max_fps as u32 * 100 >= fps * 95;
    let time = |c: Codec| w.decoders.iter().filter(fits).filter(|d| d.codec == c).map(|d| d.decode_us).filter(|t| *t > 0).min();
    let has = |c: Codec| w.decoders.iter().filter(fits).any(|d| d.codec == c);
    let mut list: Vec<Codec> = [Codec::Hevc, Codec::Av1, Codec::H264].into_iter().filter(|c| has(*c)).collect();
    if let (Some(h), Some(a)) = (time(Codec::Hevc), time(Codec::Av1)) {
        // A difference smaller than what varies from one day to the next is none.
        if a + 500 < h { list.sort_by_key(|c| match c { Codec::Av1 => 0, Codec::Hevc => 1, Codec::H264 => 2 }) }
    }
    // A client that says nothing about its decoders has at least those of the everyday stream.
    if list.is_empty() { list = vec![Codec::Hevc, Codec::H264] }
    if let Some(c) = w.codec.filter(|c| *c != Codec::Av1 || has(*c)) { list.retain(|x| *x != c); list.insert(0, c) }
    list
}

pub(super) fn notice(out: &super::Out, t: String) { super::tell(out, FromWorker::Notice(t)) }

#[cfg(test)]
mod tests {
    use super::*;

    fn d(codec: Codec, fps: u16, decode_us: u32) -> Decoder { Decoder { codec, name: String::new(), max_width: 4096, max_height: 2304, max_fps: fps, low_latency: true, decode_us } }
    fn order(decoders: Vec<Decoder>, codec: Option<Codec>) -> Vec<Codec> { formats(&GamingWishes { decoders, codec, ..Default::default() }, (2560, 1600), 120) }

    #[test]
    fn the_format_follows_the_tablet() {
        use Codec::*;
        assert_eq!(order(vec![], None), [Hevc, H264]);
        assert_eq!(order(vec![d(H264, 240, 0), d(Av1, 240, 0), d(Hevc, 240, 0)], None), [Hevc, Av1, H264]);
        assert_eq!(order(vec![d(Av1, 240, 7000), d(Hevc, 240, 9000), d(H264, 240, 5000)], None), [Av1, Hevc, H264]);
        assert_eq!(order(vec![d(Av1, 240, 8800), d(Hevc, 240, 9000)], None), [Hevc, Av1], "no real difference");
        assert_eq!(order(vec![d(Av1, 60, 7000), d(Hevc, 120, 9000)], None), [Hevc], "too slow for the rate");
        assert_eq!(order(vec![d(Hevc, 240, 0), d(H264, 240, 0)], Some(H264)), [H264, Hevc]);
        assert_eq!(order(vec![d(Hevc, 240, 0)], Some(Av1)), [Hevc], "never what the tablet cannot decode");
    }

    #[test]
    fn nothing_changes_before_the_tablet_asks() {
        let mut g = Gaming::default();
        assert_eq!(g.now(), None);
        g.set(GamingWishes { when: When::Always, ..Default::default() });
        assert_eq!(g.now(), Some(None));
        g.hopeless = true;
        assert_eq!(g.now(), None);
        g.set(GamingWishes { when: When::Never, ..Default::default() });
        assert_eq!(g.now(), None);
    }
}
