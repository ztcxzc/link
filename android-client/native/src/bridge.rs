// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! JNI functions of `dev.lanremote.client.Native`.
//!
//! Kotlin only ever holds numbers. They are looked up here, so a stale one is harmless.

use crate::decoder::{kind, Decoder, Window};
use jni::objects::{GlobalRef, JByteArray, JClass, JIntArray, JObject, JString, JValue};
use jni::sys::{jboolean, jint, jintArray, jlong, jobject, jstring};
use jni::{JNIEnv, JavaVM};
use lanremote_client::usb::{lend, Lent, News};
use lanremote_client::{connect, Connection, Error, Session, Sink};
use lanremote_proto::beacon::Beacon;
use lanremote_proto::control::*;
use lanremote_proto::files::{State, Transfers};
use lanremote_proto::input::{Event, HostState};
use lanremote_proto::secure::{fingerprint, Identity};
use lanremote_proto::video::Frame;
use lanremote_proto::PROTOCOL_VERSION;
use std::collections::HashMap;
use std::net::{Shutdown, ToSocketAddrs};
use std::os::fd::FromRawFd;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

struct Live {
    session: Arc<Session>,
    /// The PC knows the gaming profile.
    gaming: bool,
    adapts: bool,
    view: Arc<View>,
}
struct Table<T> {
    next: i64,
    map: HashMap<i64, T>,
}
impl<T> Default for Table<T> {
    fn default() -> Self {
        Self { next: 1, map: HashMap::new() }
    }
}
impl<T> Table<T> {
    fn put(&mut self, t: T) -> i64 {
        let n = self.next;
        self.next += 1;
        self.map.insert(n, t);
        n
    }
}
static CONNECTIONS: LazyLock<Mutex<Table<Connection>>> = LazyLock::new(Default::default);
static SESSIONS: LazyLock<Mutex<Table<Live>>> = LazyLock::new(Default::default);
static FILES: LazyLock<Mutex<Table<Arc<Transfers>>>> = LazyLock::new(Default::default);

static USB: LazyLock<Mutex<Table<Arc<Lent>>>> = LazyLock::new(Default::default);

static STOP_TEST: AtomicBool = AtomicBool::new(false);

/// The Kotlin object that receives events, callable from any thread.
struct Callback {
    vm: JavaVM,
    obj: GlobalRef,
}
impl Callback {
    fn new(env: &JNIEnv, o: &JObject) -> Option<Self> {
        Some(Self { vm: env.get_java_vm().ok()?, obj: env.new_global_ref(o).ok()? })
    }
    fn call(&self, name: &str, sig: &str, f: impl FnOnce(&mut JNIEnv, &mut dyn FnMut(&mut JNIEnv, &[JValue]))) {
        let Ok(mut env) = self.vm.attach_current_thread_permanently() else { return };
        // Threads that never return to Java would otherwise collect local references forever.
        let _ = env.with_local_frame(8, |env| -> jni::errors::Result<()> {
            f(env, &mut |env, a| {
                let _ = env.call_method(&self.obj, name, sig, a);
                if env.exception_check().unwrap_or(false) {
                    let _ = env.exception_describe();
                    let _ = env.exception_clear();
                }
            });
            Ok(())
        });
    }
    fn simple(&self, name: &str) {
        self.call(name, "()V", |e, go| go(e, &[]));
    }
}

/// Connects a session to the decoder and to Kotlin.
struct View {
    decoder: Decoder,
    cb: Callback,
    host: Mutex<HostStats>,
    timing: Mutex<HostTiming>,
}
impl View {
    fn stream(&self, s: Stream) {
        self.decoder.set_stream(s);
        self.cb.call("onStream", "(IIIIIIZZ)V", |e, go| {
            go(e, &[JValue::Int(kind(s.codec).0 as i32), JValue::Int(s.width as i32), JValue::Int(s.height as i32), JValue::Int(s.screen_width as i32), JValue::Int(s.screen_height as i32), JValue::Int(s.fps as i32), JValue::Bool(s.attention as u8), JValue::Bool(s.gaming as u8)])
        });
    }
}
impl Sink for View {
    fn frame(&self, f: Frame) {
        self.decoder.frame(f);
    }
    fn late(&self) -> u32 {
        self.decoder.late()
    }
    fn pointer(&self, s: &HostState) {
        self.cb.call("onPointer", "(IIZIZ)V", |e, go| go(e, &[JValue::Int(s.cursor_x), JValue::Int(s.cursor_y), JValue::Bool(s.cursor_visible as u8), JValue::Int(s.cursor_shape as i32), JValue::Bool(s.cursor_held as u8)]));
    }
    fn message(&self, m: ToClient) {
        match m {
            ToClient::Changed(s) => self.stream(s),
            ToClient::Stats(h) => *self.host.lock().unwrap() = h,
            ToClient::CursorShape { id, width, height, hot_x, hot_y, rgba } if rgba.len() == width as usize * height as usize * 4 => {
                self.cb.call("onCursorShape", "(IIIII[B)V", |e, go| {
                    if let Ok(b) = e.byte_array_from_slice(&rgba) {
                        go(e, &[JValue::Int(id as i32), JValue::Int(width as i32), JValue::Int(height as i32), JValue::Int(hot_x as i32), JValue::Int(hot_y as i32), JValue::Object(&b)]);
                    }
                });
            }
            ToClient::Clipboard(t) => self.cb.call("onClipboard", "(Ljava/lang/String;)V", |e, go| {
                if let Ok(s) = e.new_string(t) {
                    go(e, &[JValue::Object(&s)]);
                }
            }),
            ToClient::RunTest => self.cb.simple("onRunTest"),
            ToClient::Timing(t) => *self.timing.lock().unwrap() = t,
            ToClient::Playing(p) => self.cb.call("onPlaying", "(Ljava/lang/String;)V", |e, go| {
                let name = p.and_then(|p| e.new_string(p).ok()).unwrap_or_default();
                go(e, &[JValue::Object(&name)]);
            }),
            _ => {}
        }
    }
    fn closed(&self, r: Option<EndReason>) {
        let n = match r {
            None => 0,
            Some(EndReason::ByHost) => 1,
            Some(EndReason::HostClosing) => 2,
            Some(EndReason::CaptureFailed) => 3,
            Some(EndReason::EncoderFailed) => 4,
            Some(EndReason::Timeout) => 5,
        };
        self.cb.call("onClosed", "(I)V", |e, go| go(e, &[JValue::Int(n)]));
    }
    fn thread_started(&self, _video: bool) {
        // Same priority Android gives to its own display threads; refused silently if not allowed.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, -8) };
    }
}

/// One decoder per line: format, name, width, height, pictures per second, low latency, measured microseconds; separated by tabs.
fn decoders_of(list: &str) -> Vec<lanremote_proto::control::Decoder> {
    list.lines().filter_map(|l| {
        let p: Vec<&str> = l.split('\t').collect();
        let n = |i: usize| p.get(i).and_then(|x| x.parse::<u32>().ok());
        Some(lanremote_proto::control::Decoder {
            codec: codec_of(n(0)? as i32)?, name: p.get(1)?.to_string(), max_width: n(2)?.min(65535) as u16, max_height: n(3)?.min(65535) as u16,
            max_fps: n(4)?.min(65535) as u16, low_latency: n(5)? != 0, decode_us: n(6)?,
        })
    }).collect()
}
fn code(e: &Error) -> i64 {
    // The number says what to tell the user; the log keeps the cause.
    crate::note(&match e { Error::Unreachable(e) => format!("unreachable: {e}"), Error::Broken(e) => format!("broken: {e}"), Error::KeyChanged => "key changed".into(), Error::Refused(r) => format!("refused: {r:?}") });
    match e {
        Error::Unreachable(_) => -1,
        Error::KeyChanged => -2,
        Error::Broken(_) => -3,
        Error::Refused(r) => match r {
            Refusal::Version => -10,
            Refusal::NotPaired => -11,
            Refusal::Declined => -12,
            Refusal::NoAnswer => -13,
            Refusal::Busy => -14,
            Refusal::PairingOff => -15,
            Refusal::CodeExpired => -16,
            Refusal::Failed => -17,
            Refusal::WrongCode { attempts_left } => -20 - *attempts_left as i64,
        },
    }
}
fn text(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}
fn key(env: &JNIEnv, b: &JByteArray) -> Option<[u8; 32]> {
    if b.is_null() { None } else { env.convert_byte_array(b).ok()?.try_into().ok() }
}
fn jstr(env: &JNIEnv, s: &str) -> jstring {
    env.new_string(s).map_or(std::ptr::null_mut(), |s| s.into_raw())
}
fn session(h: jlong) -> Option<(Arc<Session>, Arc<View>)> {
    SESSIONS.lock().unwrap().map.get(&h).map(|l| (l.session.clone(), l.view.clone()))
}
fn files(h: jlong) -> Option<Arc<Transfers>> {
    FILES.lock().unwrap().map.get(&h).cloned()
}
fn settings(v: &[i32]) -> StreamSettings {
    StreamSettings { codec: if v[0] == 1 { Codec::H264 } else { Codec::Hevc }, max_width: v[1] as u16, max_height: v[2] as u16, fps: v[3] as u8, max_bitrate_mbps: v[4] as u16, adaptive: v[5] != 0, preset: v[6].clamp(0, 2) as u8 }
}
fn codec_of(n: i32) -> Option<Codec> {
    match n { 0 => Some(Codec::Hevc), 1 => Some(Codec::H264), 2 => Some(Codec::Av1), _ => None }
}
fn array(env: &JNIEnv, v: &[u32]) -> jintArray {
    let v: Vec<jint> = v.iter().map(|x| *x as jint).collect();
    match env.new_int_array(v.len() as i32) {
        Ok(o) => { let _ = env.set_int_array_region(&o, 0, &v); o.into_raw() }
        Err(_) => std::ptr::null_mut(),
    }
}
fn ints(env: &JNIEnv, a: &JIntArray, max: usize) -> Vec<i32> {
    let n = env.get_array_length(a).unwrap_or(0) as usize;
    let mut v = vec![0; n.min(max)];
    let _ = env.get_int_array_region(a, 0, &mut v);
    v
}

macro_rules! export {
    ($($(#[$m:meta])* fn $name:ident($env:ident $(, $arg:ident: $t:ty)*) $(-> $r:ty)? $body:block)*) => {$(
        $(#[$m])*
        #[no_mangle]
        pub extern "system" fn $name<'a>(#[allow(unused_mut)] mut $env: JNIEnv<'a>, _: JClass<'a> $(, $arg: $t)*) $(-> $r)? $body
    )*};
}

export! {
    fn Java_dev_lanremote_client_Native_newIdentity(env) -> jobject {
        let i = Identity::generate();
        env.byte_array_from_slice(&[i.public, i.private].concat()).map_or(std::ptr::null_mut(), |b| b.into_raw())
    }
    fn Java_dev_lanremote_client_Native_decoders(env, hevc: JString<'a>, h264: JString<'a>, av1: JString<'a>) {
        crate::decoder::prefer(&text(&mut env, &hevc), &text(&mut env, &h264), &text(&mut env, &av1));
    }
    /// Blocking, for a second or two: microseconds per picture and pictures per second, or null if it does not work.
    fn Java_dev_lanremote_client_Native_trial(env, codec: jint, name: JString<'a>, clip: JByteArray<'a>) -> jintArray {
        let (name, clip) = (text(&mut env, &name), env.convert_byte_array(&clip).unwrap_or_default());
        let Some(r) = codec_of(codec).and_then(|c| crate::trial::run(c, &name, &clip)) else { return std::ptr::null_mut() };
        array(&env, &[r.us, r.fps])
    }
    fn Java_dev_lanremote_client_Native_fingerprint(env, k: JByteArray<'a>) -> jstring {
        let f = key(&env, &k).map(|k| fingerprint(&k)).unwrap_or_default();
        jstr(&env, &f)
    }
    /// "id|name|port|busy" of a host's broadcast, or null.
    fn Java_dev_lanremote_client_Native_beacon(env, b: JByteArray<'a>, len: jint) -> jstring {
        let v = env.convert_byte_array(&b).unwrap_or_default();
        match Beacon::decode(&v[..(len.max(0) as usize).min(v.len())]) {
            Some(b) => jstr(&env, &format!("{}|{}|{}|{}", b.id.map(|x| format!("{x:02x}")).concat(), b.port, b.busy as u8, b.name)),
            None => std::ptr::null_mut(),
        }
    }
    fn Java_dev_lanremote_client_Native_beaconId(env, k: JByteArray<'a>) -> jstring {
        let f = key(&env, &k).map(|k| Beacon::id_of(&k).map(|x| format!("{x:02x}")).concat()).unwrap_or_default();
        jstr(&env, &f)
    }

    /// Blocking. A positive number is a connection, a negative one an error.
    fn Java_dev_lanremote_client_Native_connect(env, host: JString<'a>, port: jint, identity: JByteArray<'a>, name: JString<'a>, model: JString<'a>, known: JByteArray<'a>, purpose: jint, cb: JObject<'a>) -> jlong {
        let (host, name, model) = (text(&mut env, &host), text(&mut env, &name), text(&mut env, &model));
        let Some(id) = env.convert_byte_array(&identity).ok().filter(|v| v.len() == 64) else { return -3 };
        let me = Identity { public: id[..32].try_into().unwrap(), private: id[32..].try_into().unwrap() };
        let known = key(&env, &known);
        let Some(addr) = (host.as_str(), port as u16).to_socket_addrs().ok().and_then(|mut a| a.next()) else { return -1 };
        let cb = Callback::new(&env, &cb);
        let hello = Hello { version: PROTOCOL_VERSION, name, model };
        let asking = || if let Some(c) = &cb { c.simple("onAsking") };
        match connect(addr, &me, &hello, known.as_ref(), match purpose { 0 => Purpose::Session, 1 => Purpose::Files, 3 => Purpose::Usb, _ => Purpose::Test }, asking) {
            Ok(c) => CONNECTIONS.lock().unwrap().put(c),
            Err(e) => code(&e),
        }
    }
    fn Java_dev_lanremote_client_Native_hostKey(env, h: jlong) -> jobject {
        match CONNECTIONS.lock().unwrap().map.get(&h) {
            Some(c) => env.byte_array_from_slice(&c.host_key).map_or(std::ptr::null_mut(), |b| b.into_raw()),
            None => std::ptr::null_mut(),
        }
    }
    fn Java_dev_lanremote_client_Native_hostName(env, h: jlong) -> jstring {
        let n = CONNECTIONS.lock().unwrap().map.get(&h).map(|c| c.host.name.clone()).unwrap_or_default();
        jstr(&env, &n)
    }
    /// "wireless|link Mbps|controllers|USB devices|folder on the PC".
    fn Java_dev_lanremote_client_Native_hostInfo(env, h: jlong) -> jstring {
        let i = CONNECTIONS.lock().unwrap().map.get(&h).map(|c| c.info.clone()).unwrap_or_default();
        jstr(&env, &format!("{}|{}|{}|{}|{}", i.wireless as u8, i.link_mbps, i.pads, i.usb, i.folder))
    }
    /// Blocking. Uses up the connection. Calls onSample(number, microseconds) for each answer and
    /// returns sent, lost, average, min, max, jitter, Mbps, interruptions; null if it failed.
    fn Java_dev_lanremote_client_Native_test(env, h: jlong, seconds: jint, every_ms: jint, cb: JObject<'a>) -> jintArray {
        let Some(c) = CONNECTIONS.lock().unwrap().map.remove(&h) else { return std::ptr::null_mut() };
        let Some(cb) = Callback::new(&env, &cb) else { return std::ptr::null_mut() };
        STOP_TEST.store(false, Relaxed);
        let r = c.test(Duration::from_secs(seconds.clamp(1, 120) as u64), Duration::from_millis(every_ms.clamp(5, 5000) as u64), &STOP_TEST, |n, us| {
            cb.call("onSample", "(II)V", |e, go| go(e, &[JValue::Int(n as i32), JValue::Int(us as i32)]));
        });
        let Ok(r) = r else { return std::ptr::null_mut() };
        let a = [r.sent, r.lost, r.average_us, r.min_us, r.max_us, r.jitter_us, r.mbps, r.interruptions].map(|x| x as jint);
        match env.new_int_array(a.len() as i32) {
            Ok(o) => { let _ = env.set_int_array_region(&o, 0, &a); o.into_raw() }
            Err(_) => std::ptr::null_mut(),
        }
    }
    fn Java_dev_lanremote_client_Native_stopTest(_env) {
        STOP_TEST.store(true, Relaxed);
    }
    fn Java_dev_lanremote_client_Native_paired(_env, h: jlong) -> jboolean {
        CONNECTIONS.lock().unwrap().map.get(&h).is_some_and(|c| c.paired) as jboolean
    }
    /// Blocking. 0 on success, otherwise an error; the connection stays usable for another code.
    fn Java_dev_lanremote_client_Native_pair(env, h: jlong, digits: JString<'a>) -> jint {
        let d = text(&mut env, &digits);
        let Some(mut c) = CONNECTIONS.lock().unwrap().map.remove(&h) else { return -3 };
        let r = c.pair(&d);
        if !matches!(r, Err(Error::Broken(_))) {
            CONNECTIONS.lock().unwrap().map.insert(h, c);
        }
        r.map_or_else(|e| code(&e) as jint, |_| 0)
    }
    fn Java_dev_lanremote_client_Native_discard(_env, h: jlong) {
        CONNECTIONS.lock().unwrap().map.remove(&h);
    }

    /// Blocking. Turns a connection into a running session.
    fn Java_dev_lanremote_client_Native_start(env, h: jlong, set: JIntArray<'a>, decoders: JString<'a>, cb: JObject<'a>) -> jlong {
        let Some(c) = CONNECTIONS.lock().unwrap().map.remove(&h) else { return -3 };
        let (v, decoders) = (ints(&env, &set, 10), decoders_of(&text(&mut env, &decoders)));
        let Some(cb) = Callback::new(&env, &cb).filter(|_| v.len() == 10) else { return -3 };
        let view = Arc::new(View { decoder: Decoder::new(), cb, host: Mutex::default(), timing: Mutex::default() });
        let (gaming, adapts) = (c.info.gaming, c.info.adapts);
        match c.start(settings(&v), Screen { width: v[7] as u16, height: v[8] as u16, hz: v[9].clamp(1, 240) as u8 }, decoders, view.clone()) {
            Ok((session, stream)) => {
                view.decoder.attach(&session);
                view.stream(stream);
                SESSIONS.lock().unwrap().put(Live { session, gaming, adapts, view })
            }
            Err(e) => code(&e),
        }
    }
    fn Java_dev_lanremote_client_Native_setSurface(env, h: jlong, surface: JObject<'a>) {
        let Some((_, v)) = session(h) else { return };
        let w = if surface.is_null() { std::ptr::null_mut() } else { unsafe { ndk_sys::ANativeWindow_fromSurface(env.get_raw(), surface.as_raw()) } };
        v.decoder.set_window((!w.is_null()).then(|| Window(w)));
    }
    /// Three numbers per event: kind, a, b. See Input.kt.
    fn Java_dev_lanremote_client_Native_input(env, h: jlong, events: JIntArray<'a>, count: jint) {
        let Some((s, _)) = session(h) else { return };
        let v = ints(&env, &events, count.clamp(0, 300) as usize);
        let small = |x: i32| x.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        let list: Vec<Event> = v.chunks_exact(3).filter_map(|e| Some(match e[0] {
            0 => Event::Move { x: e[1].clamp(0, 65535) as u16, y: e[2].clamp(0, 65535) as u16 },
            1 => Event::MoveBy { dx: small(e[1]), dy: small(e[2]) },
            2 => Event::Button { button: e[1] as u8, down: e[2] != 0 },
            3 => Event::Wheel { dx: small(e[1]), dy: small(e[2]) },
            4 => Event::Key { vk: e[1] as u8, down: e[2] != 0 },
            5 => Event::Char(char::from_u32(e[1] as u32)?),
            6 => Event::ReleaseAll,
            // `a` is the controller and what of it, `b` the two or three values.
            7 => { let (pad, b) = (e[1] as u8 & 3, e[2].to_le_bytes()); match e[1] >> 8 {
                0 => Event::Pad { pad, on: e[2] != 0 },
                1 => Event::PadButtons { pad, buttons: u16::from_le_bytes([b[0], b[1]]), left: b[2], right: b[3] },
                n @ 2..=3 => Event::PadStick { pad, second: n == 3, x: i16::from_le_bytes([b[0], b[1]]), y: i16::from_le_bytes([b[2], b[3]]) },
                _ => return None,
            } }
            _ => return None,
        })).collect();
        s.input(&list);
    }
    fn Java_dev_lanremote_client_Native_change(env, h: jlong, set: JIntArray<'a>) {
        let v = ints(&env, &set, 7);
        if let (Some((s, _)), 7) = (session(h), v.len()) {
            s.send(&ToHost::Change(settings(&v)));
        }
    }
    /// The screen as in start, and the decoders. Older PCs are not told; they keep what they know from the start.
    fn Java_dev_lanremote_client_Native_device(env, h: jlong, screen: JIntArray<'a>, decoders: JString<'a>) {
        let (v, decoders) = (ints(&env, &screen, 3), decoders_of(&text(&mut env, &decoders)));
        let Some(s) = SESSIONS.lock().unwrap().map.get(&h).filter(|l| l.adapts && v.len() == 3).map(|l| l.session.clone()) else { return };
        s.send(&ToHost::Device { screen: Screen { width: v[0] as u16, height: v[1] as u16, hz: v[2].clamp(1, 240) as u8 }, decoders });
    }
    /// When (0 automatic, 1 always, 2 never), format (-1 for the best), width, height, pictures per second, Mbps, adaptive,
    /// preset, and how many microseconds a picture may wait. One decoder per line: format, name, width, height, pictures
    /// per second, low latency, measured microseconds; separated by tabs. False if the PC is too old for it.
    fn Java_dev_lanremote_client_Native_gaming(env, h: jlong, set: JIntArray<'a>, decoders: JString<'a>) -> jboolean {
        let (v, list) = (ints(&env, &set, 9), text(&mut env, &decoders));
        let Some(s) = SESSIONS.lock().unwrap().map.get(&h).filter(|l| l.gaming).map(|l| l.session.clone()).filter(|_| v.len() == 9) else { return 0 };
        let decoders = decoders_of(&list);
        s.set_most_late(v[8].max(0) as u32);
        s.send(&ToHost::Gaming(GamingWishes {
            when: match v[0] { 1 => When::Always, 2 => When::Never, _ => When::Automatic }, codec: codec_of(v[1]), max_width: v[2] as u16, max_height: v[3] as u16,
            fps: v[4].clamp(15, 240) as u8, max_bitrate_mbps: v[5].clamp(5, 500) as u16, adaptive: v[6] != 0, preset: v[7].clamp(0, 2) as u8, decoders,
        })) as jboolean
    }
    /// The last second of a game, see Timing in Native.kt for the order. Null if none is streamed.
    fn Java_dev_lanremote_client_Native_timing(env, h: jlong) -> jintArray {
        let Some((s, v)) = session(h).filter(|(s, _)| s.is_playing()) else { return std::ptr::null_mut() };
        let (c, p) = (s.timing(), *v.timing.lock().unwrap());
        let mut a = vec![c.pictures, c.dropped, c.breaks, c.packets, c.lost, c.repaired, p.pictures, p.skipped, p.bitrate_kbps, p.peak_kbps, p.target_kbps, p.repair_percent as u32, p.repeated, p.bridges, p.starts];
        for x in [p.capture, p.colour, p.encode, p.send, c.network, c.decode, c.display, c.total, c.round_trip, c.response, c.interval, p.input] { a.extend(x) }
        array(&env, &a)
    }
    fn Java_dev_lanremote_client_Native_vsync(_env, h: jlong, deadline: jlong, present: jlong, period: jlong) {
        if let Some((_, v)) = session(h) {
            let d = &v.decoder.vsync;
            d.present.store(present, Relaxed);
            d.period.store(period, Relaxed);
            d.deadline.store(deadline, Relaxed);
        }
    }
    fn Java_dev_lanremote_client_Native_thermal(_env, h: jlong, status: jint) {
        if let Some((s, _)) = session(h) { s.set_thermal(status.clamp(0, 6) as u8) }
    }
    fn Java_dev_lanremote_client_Native_sendClipboard(env, h: jlong, t: JString<'a>) {
        let t = text(&mut env, &t);
        if let (Some((s, _)), true) = (session(h), t.len() <= MAX_CLIPBOARD) {
            s.send(&ToHost::Clipboard(t));
        }
    }
    fn Java_dev_lanremote_client_Native_secureAttention(_env, h: jlong) {
        if let Some((s, _)) = session(h) { s.send(&ToHost::SecureAttention); }
    }
    /// See Stats in Native.kt for the order.
    fn Java_dev_lanremote_client_Native_stats(env, h: jlong) -> jintArray {
        let Some((s, v)) = session(h) else { return std::ptr::null_mut() };
        let (c, h) = (s.stats(), *v.host.lock().unwrap());
        let d = &v.decoder;
        let a = [c.rtt_us, c.jitter_us, c.packets, c.repaired, c.resends, c.lost_frames, c.frames, c.network_us, c.decode_us, c.display_us, c.total_us,
            (h.fps * 100.0) as u32, h.capture_us, h.encode_us, h.bitrate_kbps, h.target_kbps, d.restarts.load(Relaxed), d.failed.load(Relaxed) as u32];
        array(&env, &a)
    }
    fn Java_dev_lanremote_client_Native_frames(_env, h: jlong) -> jint {
        session(h).map_or(0, |(_, v)| v.decoder.vsync.frames.load(Relaxed) as jint)
    }
    fn Java_dev_lanremote_client_Native_decoderName(env, h: jlong) -> jstring {
        let n = session(h).map(|(_, v)| v.decoder.name()).unwrap_or_default();
        jstr(&env, &n)
    }
    fn Java_dev_lanremote_client_Native_close(_env, h: jlong) {
        let l = SESSIONS.lock().unwrap().map.remove(&h);
        if let Some(l) = l {
            l.session.close();
            l.view.decoder.set_window(None);
        }
    }

    fn Java_dev_lanremote_client_Native_usbNew(_env) -> jlong { USB.lock().unwrap().put(Arc::default()) }
    /// Blocking: lends the device behind `fd` over this connection until one side ends it. The file stays the caller's.
    /// Returns why it ended, as the place in `Why`, or 10 if the tablet cannot get hold of the device.
    fn Java_dev_lanremote_client_Native_usbLend(env, h: jlong, connection: jlong, fd: jint, maker: JString<'a>, name: JString<'a>, serial: JString<'a>, cb: JObject<'a>) -> jint {
        let (maker, name, serial) = (text(&mut env, &maker), text(&mut env, &name), text(&mut env, &serial));
        let c = CONNECTIONS.lock().unwrap().map.remove(&connection);
        let l = USB.lock().unwrap().map.get(&h).cloned();
        let (Some(c), Some(l), Some(cb)) = (c, l, Callback::new(&env, &cb)) else { return 7 };
        let (dev, descriptors, configuration, speed) = match crate::usbfs::Usbfs::open(fd) {
            Ok(x) => x,
            Err(e) => { crate::note(&format!("usb: {e}")); return 10 }
        };
        let (rx, tx, s) = c.into_channel();
        let offer = lanremote_proto::usb::Offer { maker, name, serial, speed, descriptors };
        let why = lend(rx, tx, &dev, offer, configuration, &l.meter, &l.stop, &|| { let _ = s.shutdown(Shutdown::Both); }, &mut |n| {
            cb.call("onUsb", "(I)V", |e, go| go(e, &[JValue::Int(match n { News::Asking => 1, News::Attached => 2 })]));
        });
        crate::note(&format!("usb: ended, {why:?}"));
        why as jint
    }
    fn Java_dev_lanremote_client_Native_usbStop(_env, h: jlong) {
        if let Some(l) = USB.lock().unwrap().map.get(&h) { l.stop.store(true, Relaxed) }
    }
    fn Java_dev_lanremote_client_Native_usbFree(_env, h: jlong) { USB.lock().unwrap().map.remove(&h); }
    /// Requests, failed, cancelled, open, bytes to the device, bytes from it, microseconds per answer.
    fn Java_dev_lanremote_client_Native_usbStats(env, h: jlong) -> jobject {
        let l = USB.lock().unwrap().map.get(&h).cloned().unwrap_or_default();
        let m = &l.meter;
        let v = [m.requests.load(Relaxed), m.failed.load(Relaxed), m.cancelled.load(Relaxed), m.open.load(Relaxed) as u64, m.to_device.load(Relaxed), m.from_device.load(Relaxed), m.answer_us.load(Relaxed) as u64].map(|x| x as jlong);
        match env.new_long_array(v.len() as i32) {
            Ok(a) => { let _ = env.set_long_array_region(&a, 0, &v); a.into_raw() }
            Err(_) => std::ptr::null_mut(),
        }
    }

    fn Java_dev_lanremote_client_Native_filesNew(env, folder: JString<'a>, cb: JObject<'a>) -> jlong {
        let folder = text(&mut env, &folder);
        let Some(cb) = Callback::new(&env, &cb) else { return -3 };
        FILES.lock().unwrap().put(Arc::new(Transfers::new(folder.into(), Box::new(move || cb.simple("onFiles")))))
    }
    /// Blocking: serves a connection opened for files until it closes.
    fn Java_dev_lanremote_client_Native_filesRun(_env, h: jlong, connection: jlong) {
        let c = CONNECTIONS.lock().unwrap().map.remove(&connection);
        if let (Some(t), Some(c)) = (files(h), c) {
            let (rx, tx, s) = c.into_channel();
            let _ = t.run(rx, tx, || { let _ = s.shutdown(Shutdown::Both); });
        }
    }
    fn Java_dev_lanremote_client_Native_filesSend(env, h: jlong, name: JString<'a>, size: jlong, fd: jint) {
        let name = text(&mut env, &name);
        // The descriptor was detached in Kotlin, so this side owns it.
        let f = unsafe { std::fs::File::from_raw_fd(fd) };
        if let Some(t) = files(h) {
            t.send(name, size.max(0) as u64, Box::new(move || f.try_clone()));
        }
    }
    fn Java_dev_lanremote_client_Native_filesSendPath(env, h: jlong, path: JString<'a>) -> jboolean {
        let p = text(&mut env, &path);
        files(h).is_some_and(|t| t.send_path(p.as_ref()).is_ok()) as jboolean
    }
    fn Java_dev_lanremote_client_Native_filesPending(_env, h: jlong) -> jboolean {
        files(h).is_some_and(|t| t.pending()) as jboolean
    }
    /// 0 pause, 1 resume, 2 cancel, 3 forget finished ones.
    fn Java_dev_lanremote_client_Native_filesControl(_env, h: jlong, id: jlong, what: jint) {
        if let Some(t) = files(h) {
            match what { 0 => t.pause(id as u64), 1 => t.resume(id as u64), 2 => t.cancel(id as u64), _ => t.clear_finished() }
        }
    }
    /// One line per file: id, direction, state, size, done, speed, name, problem; separated by tabs.
    fn Java_dev_lanremote_client_Native_filesList(env, h: jlong) -> jstring {
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let list: String = files(h).map(|t| t.items()).unwrap_or_default().iter().map(|i| {
            let (n, why) = match &i.state {
                State::Waiting => (0, String::new()), State::Active => (1, String::new()), State::Paused => (2, String::new()), State::Checking => (3, String::new()),
                State::Verified => (4, String::new()), State::Failed(w) => (5, clean(w)), State::Cancelled => (6, String::new()),
            };
            format!("{}\t{}\t{n}\t{}\t{}\t{}\t{}\t{why}\n", i.id as i64, i.outgoing as u8, i.size, i.done, i.bytes_per_second, clean(&i.name))
        }).collect();
        jstr(&env, &list)
    }
}
