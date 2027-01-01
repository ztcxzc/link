// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Hardware decoding with MediaCodec, straight into the display surface.
//!
//! The compressed frame is copied once, into the codec's own buffer. Decoded pictures never pass
//! through memory this app can see.

use lanremote_client::{clock_us, Session};
use lanremote_proto::control::{Codec, Stream};
use lanremote_proto::video::Frame;
use ndk_sys::*;
use std::collections::VecDeque;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::JoinHandle;

/// A frame inside the codec: number, capture time, end of encoding, hand-over time.
type InFlight = (u32, u32, u32, u32);

#[derive(Default)]
struct Queues {
    free: VecDeque<i32>,
    waiting: VecDeque<Frame>,
    inside: VecDeque<InFlight>,
    /// Decoded pictures: buffer and frame number.
    ready: VecDeque<(i32, u32)>,
    /// How long this decoder takes when nothing is in its way, in microseconds; 0 until known.
    usual: u32,
    stop: bool,
}

/// Shared with the codec's callback thread and with the one that talks to the codec.
struct Shared {
    q: Mutex<Queues>,
    wake: Condvar,
    session: Mutex<Weak<Session>>,
    broken: AtomicBool,
    /// A game: only the newest picture counts.
    quick: AtomicBool,
    vsync: Arc<Vsync>,
}

/// The display's rhythm, from Choreographer: a frame queued before `deadline` appears at `present`.
#[derive(Default)]
pub struct Vsync {
    pub deadline: AtomicI64,
    pub present: AtomicI64,
    pub period: AtomicI64,
    /// Pictures handed to the display so far.
    pub frames: AtomicU32,
}
impl Vsync {
    /// The last deadline on `clock_us`, and the period in microseconds; zeros if not known.
    fn refresh(&self, now_ns: i64, now: u32) -> (u32, u32) {
        let (d, t) = (self.deadline.load(Relaxed), self.period.load(Relaxed));
        if t <= 0 || now_ns - d > 1_000_000_000 {
            return (0, 0);
        }
        (now.wrapping_sub(((now_ns - d) / 1000) as u32), (t / 1000) as u32)
    }
    /// Nanoseconds until a frame handed over now is on the screen.
    fn wait(&self, now: i64) -> Option<i64> {
        let (d, p, t) = (self.deadline.load(Relaxed), self.present.load(Relaxed), self.period.load(Relaxed));
        if t <= 0 || now - d > 1_000_000_000 {
            return None;
        }
        let late = (now - d).max(0);
        let steps = (late + t - 1) / t;
        Some((p + steps * t - now).max(0))
    }
}

pub fn monotonic_ns() -> i64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    // Both are 32 bits wide on 32-bit devices.
    t.tv_sec as i64 * 1_000_000_000 + t.tv_nsec as i64
}

struct Running {
    codec: *mut AMediaCodec,
    shared: Arc<Shared>,
    name: String,
    worker: Option<JoinHandle<()>>,
}
unsafe impl Send for Running {}
struct CodecPtr(*mut AMediaCodec);
unsafe impl Send for CodecPtr {}

pub struct Decoder {
    running: Mutex<Option<Running>>,
    window: Mutex<Option<Window>>,
    stream: Mutex<Option<Stream>>,
    session: Mutex<Weak<Session>>,
    pub vsync: Arc<Vsync>,
    pub restarts: AtomicU32,
    pub failed: AtomicBool,
}

/// Owned reference to the display surface.
pub struct Window(pub *mut ANativeWindow);
unsafe impl Send for Window {}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe { ANativeWindow_release(self.0) }
    }
}

// Callbacks only take notes. Android runs them on the thread that also answers calls to the codec,
// so a call from here, or one that waits for a lock held here, blocks for ever.
unsafe extern "C" fn on_input(_: *mut AMediaCodec, user: *mut c_void, index: i32) {
    let s = &*(user as *const Shared);
    s.q.lock().unwrap().free.push_back(index);
    s.wake.notify_one();
}
unsafe extern "C" fn on_output(_: *mut AMediaCodec, user: *mut c_void, index: i32, info: *mut AMediaCodecBufferInfo) {
    let s = &*(user as *const Shared);
    s.q.lock().unwrap().ready.push_back((index, (*info).presentationTimeUs as u32));
    s.wake.notify_one();
}
unsafe extern "C" fn on_format(_: *mut AMediaCodec, _: *mut c_void, _: *mut AMediaFormat) {}
unsafe extern "C" fn on_error(_: *mut AMediaCodec, user: *mut c_void, e: media_status_t, action: i32, detail: *const c_char) {
    crate::note(&format!("decoder error {} action {action}: {}", e.0, if detail.is_null() { "".into() } else { CStr::from_ptr(detail).to_string_lossy() }));
    (*(user as *const Shared)).broken.store(true, Relaxed);
}

enum Work {
    Show(i32, u32),
    /// A newer picture is finished already.
    Skip(i32, u32),
    Decode(i32, Frame),
}

impl Shared {
    /// The only place that calls the running codec.
    unsafe fn work(&self, codec: *mut AMediaCodec) {
        libc::setpriority(libc::PRIO_PROCESS, 0, -8);
        loop {
            let work = {
                let mut q = self.q.lock().unwrap();
                loop {
                    if q.stop {
                        return;
                    }
                    if let Some((i, n)) = q.ready.pop_front() {
                        break if self.quick.load(Relaxed) && !q.ready.is_empty() { Work::Skip(i, n) } else { Work::Show(i, n) };
                    }
                    if !q.free.is_empty() {
                        if let Some(f) = q.waiting.pop_front() {
                            break Work::Decode(q.free.pop_front().unwrap(), f);
                        }
                    }
                    q = self.wake.wait(q).unwrap();
                }
            };
            match work {
                Work::Show(i, n) => self.show(codec, i, n, true),
                Work::Skip(i, n) => self.show(codec, i, n, false),
                Work::Decode(i, f) => {
                    if let Err(e) = self.decode(codec, i, &f) {
                        crate::note(&format!("frame {} with {} bytes not taken: {e}", f.header.frame, f.data.len()));
                        self.broken.store(true, Relaxed);
                        return;
                    }
                }
            }
        }
    }
    unsafe fn decode(&self, codec: *mut AMediaCodec, i: i32, f: &Frame) -> Result<(), String> {
        let mut size = 0;
        let p = AMediaCodec_getInputBuffer(codec, i as usize, &mut size);
        if p.is_null() || size < f.data.len() {
            return Err(format!("buffer of {size}"));
        }
        std::ptr::copy_nonoverlapping(f.data.as_ptr(), p, f.data.len());
        self.q.lock().unwrap().inside.push_back((f.header.frame, f.header.captured_us, f.header.captured_us.wrapping_add(f.header.encoded_after_us), clock_us()));
        let r = AMediaCodec_queueInputBuffer(codec, i as usize, 0, f.data.len(), f.header.frame as u64, 0);
        if r.0 == 0 { Ok(()) } else { Err(format!("error {}", r.0)) }
    }
    unsafe fn show(&self, codec: *mut AMediaCodec, i: i32, number: u32, seen: bool) {
        let (now_ns, now) = (monotonic_ns(), clock_us());
        // "Now" as the wanted time means: as soon as possible, and older pictures give way to newer ones.
        if seen { AMediaCodec_releaseOutputBufferAtTime(codec, i as usize, now_ns); } else { AMediaCodec_releaseOutputBuffer(codec, i as usize, false); }
        self.vsync.frames.fetch_add(1, Relaxed);
        let mut found = None;
        let mut q = self.q.lock().unwrap();
        while let Some(&(n, captured, sent, handed)) = q.inside.front() {
            if (n.wrapping_sub(number) as i32) > 0 {
                break;
            }
            q.inside.pop_front();
            if n == number {
                found = Some((captured, sent, handed));
                // The quickest one lately: a slow decoder that is never done must not count as usual.
                let took = now.wrapping_sub(handed).max(1);
                q.usual = if q.usual == 0 { took } else { took.min(q.usual + q.usual / 256 + 1) };
            }
        }
        drop(q);
        let session = self.session.lock().unwrap().upgrade();
        if let (Some((captured, sent, handed)), Some(session)) = (found, session) {
            let shown = self.vsync.wait(now_ns).filter(|_| seen).map(|w| now.wrapping_add((w / 1000) as u32));
            session.frame_done(captured, sent, handed, now, shown, self.vsync.refresh(now_ns, now));
        }
    }
}

/// Decoder names for HEVC, H.264 and AV1, best first. Kotlin can ask Android about them, this side cannot.
static NAMES: Mutex<[Vec<CString>; 3]> = Mutex::new([Vec::new(), Vec::new(), Vec::new()]);
pub fn prefer(hevc: &str, h264: &str, av1: &str) {
    let list = |s: &str| s.split(',').filter(|n| !n.is_empty()).filter_map(|n| CString::new(n).ok()).collect();
    *NAMES.lock().unwrap() = [list(hevc), list(h264), list(av1)];
}
/// Place in `NAMES`, which is also the number Kotlin uses, and Android's word for it.
pub fn kind(c: Codec) -> (usize, &'static CStr) {
    match c { Codec::Hevc => (0, c"video/hevc"), Codec::H264 => (1, c"video/avc"), Codec::Av1 => (2, c"video/av01") }
}

unsafe fn create(codec: Codec, skip: usize) -> Option<(*mut AMediaCodec, String)> {
    let (i, mime) = kind(codec);
    for n in NAMES.lock().unwrap()[i].iter().skip(skip) {
        let c = AMediaCodec_createCodecByName(n.as_ptr());
        if !c.is_null() {
            return Some((c, n.to_string_lossy().into_owned()));
        }
    }
    let c = AMediaCodec_createDecoderByType(mime.as_ptr());
    (!c.is_null()).then(|| (c, mime.to_string_lossy().into_owned()))
}

/// Makers had their own words for "hand out every picture at once" before Android had one.
fn own_words(name: &str) -> &'static [(&'static CStr, i32)] {
    let n = name.to_ascii_lowercase();
    if n.contains("qti") || n.contains("qcom") {
        &[(c"vendor.qti-ext-dec-low-latency.enable", 1), (c"vendor.qti-ext-dec-picture-order.enable", 1)]
    } else if n.contains("exynos") {
        &[(c"vendor.rtc-ext-dec-low-latency.enable", 1)]
    } else if n.contains("hisi") {
        &[(c"vendor.hisi-ext-low-latency-video-dec.video-scene-for-low-latency-req", 1), (c"vendor.hisi-ext-low-latency-video-dec.video-scene-for-low-latency-rdy", -1)]
    } else if n.contains("mtk") {
        &[(c"vdec-lowlatency", 1)]
    } else if n.contains("amlogic") {
        &[(c"vendor.low-latency.enable", 1)]
    } else {
        &[]
    }
}

/// What a decoder is asked to do. To be deleted by the caller.
pub unsafe fn format_for(codec: Codec, width: i32, height: i32, name: &str, wishes: bool) -> *mut AMediaFormat {
    let f = AMediaFormat_new();
    AMediaFormat_setString(f, c"mime".as_ptr(), kind(codec).1.as_ptr());
    let must = [(c"width", width), (c"height", height), (c"max-input-size", 4 << 20)];
    let wish = [
        (c"low-latency", 1),
        (c"priority", 0),
        // Asking only for the real rate lets the decoder clock down, which costs 6 ms per picture.
        (c"operating-rate", 240),
        (c"color-standard", 1),
        (c"color-range", 2),
        (c"color-transfer", 3),
    ];
    for (k, v) in must.iter().chain(wish.iter().chain(own_words(name)).filter(|_| wishes)) {
        AMediaFormat_setInt32(f, k.as_ptr(), *v);
    }
    f
}

impl Running {
    /// Tries each decoder with every wish, then with the bare minimum: some refuse wishes they do not know.
    unsafe fn start(s: &Stream, window: &Window, session: Weak<Session>, vsync: Arc<Vsync>) -> Option<Self> {
        let known = NAMES.lock().unwrap()[kind(s.codec).0].len();
        (0..=known.min(3)).flat_map(|skip| [(skip, true), (skip, false)]).find_map(|(skip, wishes)| Self::start_one(s, window, session.clone(), vsync.clone(), skip, wishes))
    }
    unsafe fn start_one(s: &Stream, window: &Window, session: Weak<Session>, vsync: Arc<Vsync>, skip: usize, wishes: bool) -> Option<Self> {
        let (codec, name) = create(s.codec, skip)?;
        let shared = Arc::new(Shared { q: Mutex::default(), wake: Condvar::new(), session: Mutex::new(session), broken: AtomicBool::new(false), quick: AtomicBool::new(s.gaming), vsync });
        let mut r = Running { codec, shared, name, worker: None };
        let f = format_for(s.codec, s.width as i32, s.height as i32, &r.name, wishes);
        let cb = AMediaCodecOnAsyncNotifyCallback { onAsyncInputAvailable: Some(on_input), onAsyncOutputAvailable: Some(on_output), onAsyncFormatChanged: Some(on_format), onAsyncError: Some(on_error) };
        let mut done = [AMediaCodec_setAsyncNotifyCallback(codec, cb, Arc::as_ptr(&r.shared) as *mut c_void).0, 0, 0];
        if done[0] == 0 { done[1] = AMediaCodec_configure(codec, f, window.0, std::ptr::null_mut(), 0).0; }
        if done[..2] == [0; 2] { done[2] = AMediaCodec_start(codec).0; }
        AMediaFormat_delete(f);
        let ok = done == [0; 3];
        crate::note(&format!("decoder {} {}x{} at {}{}: {}", r.name, s.width, s.height, s.fps, if wishes { "" } else { ", plain" }, if ok { "started".into() } else { format!("failed {done:?}") }));
        if !ok {
            return None;
        }
        let (c, shared) = (CodecPtr(codec), r.shared.clone());
        r.worker = std::thread::Builder::new().name("lr-codec".into()).spawn(move || {
            let c = c;
            unsafe { shared.work(c.0) }
        }).ok();
        r.worker.is_some().then_some(r)
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        self.shared.q.lock().unwrap().stop = true;
        self.shared.wake.notify_one();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        // Deleting waits for running callbacks, so `shared` outlives its last use.
        unsafe {
            AMediaCodec_stop(self.codec);
            AMediaCodec_delete(self.codec);
        }
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self { running: Mutex::default(), window: Mutex::default(), stream: Mutex::default(), session: Mutex::new(Weak::new()), vsync: Arc::default(), restarts: AtomicU32::new(0), failed: AtomicBool::new(false) }
    }
    pub fn attach(&self, s: &Arc<Session>) {
        *self.session.lock().unwrap() = Arc::downgrade(s);
        if let Some(r) = &*self.running.lock().unwrap() {
            *r.shared.session.lock().unwrap() = Arc::downgrade(s);
        }
    }
    pub fn name(&self) -> String {
        self.running.lock().unwrap().as_ref().map(|r| r.name.clone()).unwrap_or_default()
    }
    pub fn set_window(&self, w: Option<Window>) {
        let mut r = self.running.lock().unwrap();
        *r = None; // the codec must let go of the old surface first
        *self.window.lock().unwrap() = w;
        self.open(&mut r);
    }
    pub fn set_stream(&self, s: Stream) {
        let mut r = self.running.lock().unwrap();
        let old = self.stream.lock().unwrap().replace(s);
        // A game that changes neither format nor size goes on in the same decoder: a new one would cost a break.
        let same = |o: Stream| (o.codec, o.width, o.height) == (s.codec, s.width, s.height) && (o.fps == s.fps || o.gaming || s.gaming);
        if let (Some(r), true) = (&*r, old.is_some_and(same)) {
            r.shared.quick.store(s.gaming, Relaxed);
            return;
        }
        *r = None;
        self.open(&mut r);
    }
    fn open(&self, r: &mut Option<Running>) {
        let (w, s) = (self.window.lock().unwrap(), *self.stream.lock().unwrap());
        if let (Some(w), Some(s)) = (&*w, s) {
            let session = self.session.lock().unwrap().clone();
            *r = unsafe { Running::start(&s, w, session.clone(), self.vsync.clone()) };
            self.failed.store(r.is_none(), Relaxed);
            if let Some(s) = session.upgrade() {
                s.decoder_restarted();
            }
        }
    }
    /// How much longer than usual the oldest unfinished picture has been waiting, in microseconds.
    pub fn late(&self) -> u32 {
        let r = self.running.lock().unwrap();
        let Some(run) = &*r else { return 0 };
        let q = run.shared.q.lock().unwrap();
        let Some(oldest) = q.inside.front().filter(|_| q.usual > 0) else { return 0 };
        (clock_us().wrapping_sub(oldest.3) as i32).saturating_sub(q.usual as i32).max(0) as u32
    }
    /// Called on the network thread for every complete frame.
    pub fn frame(&self, f: Frame) {
        let mut r = self.running.lock().unwrap();
        let Some(run) = &*r else { return };
        let stuck = {
            let mut q = run.shared.q.lock().unwrap();
            q.waiting.push_back(f);
            q.waiting.len() > 12
        };
        run.shared.wake.notify_one();
        if stuck || run.shared.broken.load(Relaxed) {
            self.restarts.fetch_add(1, Relaxed);
            *r = None;
            self.open(&mut r);
        }
    }
}
