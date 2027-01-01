// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The way of a datagram between this PC and the client.
//!
//! In test builds the way can be made as bad as the file named in LANREMOTE_NET says, while a
//! session runs. It holds words such as `loss=5 burst=3 delay=4 jitter=20 dup=1 mbps=20 queue=100 cut=1`.
//! With `lasts=8` a row of losses takes that many milliseconds, no matter how much is sent.

use std::net::UdpSocket;

pub struct Road {
    socket: UdpSocket,
    #[cfg(feature = "trace")]
    bad: Option<std::sync::Arc<bad::Bad>>,
}

impl Road {
    pub fn new(socket: UdpSocket) -> Self {
        Self {
            #[cfg(feature = "trace")]
            bad: std::env::var_os("LANREMOTE_NET").map(|f| bad::Bad::start(f.into(), socket.try_clone().unwrap())),
            socket,
        }
    }
    /// A datagram that cannot be sent is a lost datagram, and those are dealt with already.
    pub fn send(&self, d: &[u8]) {
        #[cfg(feature = "trace")]
        if let Some(b) = &self.bad { return b.send(d) }
        let _ = self.socket.send(d);
    }
    pub fn recv(&self, buf: &mut [u8]) -> Option<usize> {
        let n = self.socket.recv(buf).ok()?;
        #[cfg(feature = "trace")]
        if self.bad.as_ref().is_some_and(|b| b.swallows()) { return None }
        Some(n)
    }
}

#[cfg(feature = "trace")]
mod bad {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    use std::net::UdpSocket;
    use std::path::PathBuf;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

    #[derive(Default, Clone, Copy)]
    struct Rules { loss: f64, burst: f64, delay: f64, jitter: f64, dup: f64, mbps: f64, queue: f64, cut: f64, lasts: f64 }

    #[derive(Default)]
    struct State {
        rules: Rules,
        /// Due time, order, datagram.
        waiting: BinaryHeap<Reverse<(Instant, u64, Vec<u8>)>>,
        busy: Option<Instant>,
        losing: bool,
        /// When a row of losses begins or ends.
        turns: Option<Instant>,
        count: u64,
        seed: u64,
    }
    impl State {
        fn random(&mut self) -> f64 {
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 7;
            self.seed ^= self.seed << 17;
            (self.seed >> 11) as f64 / (1u64 << 53) as f64
        }
        /// Radio loses several datagrams in a row more often than single ones.
        fn lost(&mut self) -> bool {
            let r = self.rules;
            if r.cut > 0.0 { return true }
            let (loss, burst) = (r.loss / 100.0, r.burst.max(1.0));
            if r.lasts > 0.0 && loss > 0.0 {
                let now = Instant::now();
                while self.turns.is_none_or(|t| t <= now) {
                    self.losing = self.turns.is_some() && !self.losing;
                    let usual = if self.losing { r.lasts } else { r.lasts * (1.0 - loss) / loss };
                    let ms = -(1.0 - self.random()).ln() * usual;
                    self.turns = Some(self.turns.unwrap_or(now).max(now - Duration::from_millis(500)) + Duration::from_secs_f64(ms / 1000.0));
                }
                return self.losing
            }
            let turn = if self.losing { 1.0 / burst } else { loss / (burst * (1.0 - loss).max(0.01)) };
            if self.random() < turn { self.losing = !self.losing }
            self.losing && loss > 0.0
        }
    }
    pub struct Bad { state: Mutex<State>, news: Condvar }

    impl Bad {
        pub fn start(file: PathBuf, socket: UdpSocket) -> Arc<Self> {
            let me = Arc::new(Self { state: Mutex::new(State { seed: 0x9E37_79B9_7F4A_7C15, ..Default::default() }), news: Condvar::new() });
            let b = Arc::downgrade(&me);
            std::thread::spawn(move || {
                unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST); }
                let mut read = None::<Instant>;
                while let Some(b) = b.upgrade() {
                    let now = Instant::now();
                    let mut s = b.state.lock().unwrap();
                    if read.is_none_or(|t| now - t > Duration::from_millis(100)) {
                        read = Some(now);
                        s.rules = rules(&std::fs::read_to_string(&file).unwrap_or_default());
                    }
                    let mut ready = Vec::new();
                    while s.waiting.peek().is_some_and(|d| d.0 .0 <= now) { ready.push(s.waiting.pop().unwrap().0 .2) }
                    if ready.is_empty() {
                        // Windows may sleep a whole tick of 16 ms instead of one millisecond, which would look like a network
                        // that stops now and then. So the last bit is not slept.
                        let wait = s.waiting.peek().map_or(Duration::from_millis(50), |d| (d.0 .0 - now).min(Duration::from_millis(50)));
                        if wait > Duration::from_millis(18) { drop(b.news.wait_timeout(s, wait - Duration::from_millis(17))) } else { drop(s); std::thread::yield_now() }
                        continue;
                    }
                    drop(s);
                    for d in ready { let _ = socket.send(&d); }
                }
            });
            me
        }
        pub fn swallows(&self) -> bool {
            // A row of losses is a matter of time, and far fewer datagrams travel this way: each one on its own.
            let mut s = self.state.lock().unwrap();
            s.rules.cut > 0.0 || s.random() * 100.0 < s.rules.loss
        }
        pub fn send(&self, d: &[u8]) {
            let now = Instant::now();
            let mut s = self.state.lock().unwrap();
            let r = s.rules;
            if s.lost() { return }
            let mut at = now;
            if r.mbps > 0.0 {
                let free = s.busy.map_or(now, |b| b.max(now));
                if (free - now).as_secs_f64() * 1000.0 > if r.queue > 0.0 { r.queue } else { 100.0 } { return }
                at = free + Duration::from_secs_f64((d.len() + 60) as f64 * 8.0 / (r.mbps * 1e6));
                s.busy = Some(at);
            }
            for _ in 0..1 + (s.random() * 100.0 < r.dup) as u32 {
                let late = r.delay + s.random() * r.jitter;
                s.count += 1;
                let n = s.count;
                s.waiting.push(Reverse((at + Duration::from_secs_f64(late / 1000.0), n, d.to_vec())));
            }
            self.news.notify_one();
        }
    }
    fn rules(text: &str) -> Rules {
        let mut r = Rules::default();
        for (k, v) in text.split_whitespace().filter_map(|w| w.split_once('=')) {
            let v = v.parse().unwrap_or(0.0);
            match k { "loss" => r.loss = v, "burst" => r.burst = v, "delay" => r.delay = v, "jitter" => r.jitter = v, "dup" => r.dup = v, "mbps" => r.mbps = v, "queue" => r.queue = v, "cut" => r.cut = v, "lasts" => r.lasts = v, _ => {} }
        }
        r
    }
}
