// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The pages, as specified in documentation/design/spec-windows.md. Every value shown is measured or stored;
//! what is not known is a dash.

use super::canvas::*;
use super::facts::{self, Display, Profile};
use super::licenses::Shown;
use super::ui::{cell, Kind, Ui};
use super::wizard::Wizard;
use super::{pick, save_text, say, News, Post, TITLE};
use crate::agent::host::{Answer, Entry, Level};
use crate::agent::store::Settings;
use crate::agent::usb::{DriverState, Question, Stage};
use crate::{helper, ipc, setup};
use crate::stream::selftest::Finding;
use crate::view::*;
use lanremote_proto::control::{ClientTiming, Codec, HostTiming, Spread, StreamSettings};
use lanremote_proto::files::State as Progress;
use lanremote_proto::secure::{fingerprint, PublicKey};
use lanremote_proto::{CONTROL_PORT, INPUT_PORT, VIDEO_PORT};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::{FILETIME, HWND, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::WindowsAndMessaging::*;

const PAGES: [(Page, &str); 12] = [
    (Page::Dashboard, "Dashboard"), (Page::Connection, "Connection"), (Page::Network, "Network"), (Page::Streaming, "Streaming"), (Page::Encoder, "Encoder"), (Page::Performance, "Performance"),
    (Page::Devices, "Devices"), (Page::Usb, "USB devices"), (Page::Security, "Security"), (Page::Files, "File transfer"), (Page::Diagnostics, "Diagnostics"), (Page::Settings, "Settings"),
];
const NAV: f32 = 209.0;
const HEAD: f32 = 61.0;
/// More of it on the dashboard while Gaming Mode has a line of its own there.
const HEAD_PLAYING: f32 = 81.0;
const DASH: &str = "\u{2013}";
const PROFILES: [&str; 6] = ["Set by the device", "Low latency", "Balanced", "High quality", "Maximum performance", "Custom"];

#[derive(Clone, PartialEq)]
struct Draft { profile: u8, stream: StreamSettings, display: String }

pub struct App {
    post: Post,
    pub page: Page,
    shown: Page,
    /// Tells the background thread what to look up.
    watch: Arc<AtomicU8>,
    state: Option<State>,
    samples: VecDeque<Sample>,
    log: VecDeque<Entry>,
    loads: VecDeque<(u64, f32, f32)>,
    /// Done with the window's handle once nothing is borrowed: dialogs, moving, closing.
    pub later: Option<Box<dyn FnOnce(HWND)>>,
    scroll: f32,
    height: f32,
    draft: Option<Draft>,
    device: Option<PublicKey>,
    /// The chosen USB device.
    stick: Option<u32>,
    removing: Option<PublicKey>,
    findings: Vec<Finding>,
    testing: bool,
    tested_ms: u64,
    displays: Vec<Display>,
    gpu: String,
    network: Option<(Option<Profile>, bool)>,
    ping: Option<f32>,
    autostart: bool,
    /// Lock screen access is on.
    locks: bool,
    minutes: usize,
    level: usize,
    pub wiz: Wizard,
    pub(super) license: Shown,
}

// ------------------------------------------------------------------------ text

fn now_ms() -> u64 { crate::agent::host::now_ms() }
fn local(ms: u64) -> SYSTEMTIME {
    let t = (ms + 11_644_473_600_000) * 10_000;
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut u);
        let _ = SystemTimeToTzSpecificLocalTime(None, &u, &mut l);
    }
    l
}
fn clock(ms: u64) -> String { let t = local(ms); format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond) }
fn date(ms: u64) -> String { let t = local(ms); format!("{}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute) }
/// The time alone for today, the date as well for older things.
fn when(ms: u64) -> String { if date(ms)[..10] == date(now_ms())[..10] { clock(ms) } else { date(ms) } }
fn span(s: u32) -> String { format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
fn ago(unix: u64) -> String {
    let s = (now_ms() / 1000).saturating_sub(unix);
    let p = |n: u64, u: &str| format!("{n} {u}{} ago", if n == 1 { "" } else { "s" });
    match s { _ if unix == 0 => "Never".into(), 0..60 => "Just now".into(), 60..3600 => format!("{} min ago", s / 60), 3600..86400 => p(s / 3600, "hour"), _ => p(s / 86400, "day") }
}
fn ms(us: u32) -> String { if us == 0 { DASH.into() } else { format!("{:.1} ms", us as f32 / 1000.0) } }
fn bytes(n: u64) -> String {
    let f = n as f64;
    match n { 0..1000 => format!("{n} B"), 1000..1_000_000 => format!("{:.0} KB", f / 1e3), 1_000_000..1_000_000_000 => format!("{:.1} MB", f / 1e6), _ => format!("{:.2} GB", f / 1e9) }
}
fn link(mbps: u32) -> String { if mbps >= 1000 { format!("{} Gbps", mbps as f32 / 1000.0) } else { format!("{mbps} Mbps") } }
fn codec(c: Codec) -> &'static str { match c { Codec::Hevc => "HEVC", Codec::H264 => "H.264", Codec::Av1 => "AV1" } }
/// The size of the picture for a display, as the host will compute it.
fn fit(w: u32, h: u32, bw: u32, bh: u32) -> (u32, u32) {
    let k = (bw as f32 / w as f32).min(bh as f32 / h as f32).min(1.0);
    ((w as f32 * k) as u32 & !1, (h as f32 * k) as u32 & !1)
}
fn profile(i: u8, custom: StreamSettings) -> StreamSettings {
    let p = |w, h, fps, mbps, preset| StreamSettings { codec: Codec::Hevc, max_width: w, max_height: h, fps, max_bitrate_mbps: mbps, adaptive: true, preset };
    match i { 1 => p(2560, 1600, 120, 50, 0), 2 => p(2560, 1600, 120, 80, 1), 3 => p(2560, 1600, 120, 120, 2), 4 => p(1920, 1200, 120, 50, 0), _ => custom }
}
fn stages(s: &Sample) -> [(&'static str, u32, Color); 5] {
    [("Capture", s.host.capture_us, col::TEXT), ("Encode", s.host.encode_us, col::MUTED), ("Network", s.client.network_us, col::ACCENT), ("Decode", s.client.decode_us, col::OFF), ("Display", s.client.display_us, col::RAISED)]
}
fn playing(what: &str, game: &str) -> String { if game.is_empty() { what.into() } else { format!("{what}, {game}") } }
fn game_stages(l: &LiveView) -> [(&'static str, Spread); 9] {
    let (h, c) = l.timing.unwrap_or_default();
    [("Capture", h.capture), ("Colours", h.colour), ("Encode", h.encode), ("Send", h.send), ("Network", c.network), ("Decode", c.decode), ("Display", c.display), ("Altogether", c.total), ("Input to picture", c.response)]
}
fn game_facts(l: &LiveView) -> [(&'static str, String); 12] {
    let t = l.timing;
    let v = |f: &dyn Fn(&HostTiming, &ClientTiming) -> String| t.as_ref().map_or(DASH.into(), |(h, c)| f(h, c));
    [
        ("Format", l.stream.map_or(DASH.into(), |s| codec(s.codec).into())),
        // "HEVC, AMD AMF": the format has a row of its own.
        ("Encoder", l.encoder.split_once(", ").map_or(l.encoder.as_str(), |e| e.1).into()),
        ("Decoder", l.decoder.clone().unwrap_or(DASH.into())),
        ("Picture", l.stream.map_or(DASH.into(), |s| format!("{} x {}", s.width, s.height))),
        ("Frame rate", v(&|h, _| format!("{} fps", h.pictures))),
        ("Data now", v(&|h, _| format!("{:.0} Mbps of {:.0} Mbps", h.bitrate_kbps as f32 / 1000.0, h.target_kbps as f32 / 1000.0))),
        ("Repair data", v(&|h, _| format!("{} %", h.repair_percent))),
        ("Lost", v(&|_, c| format!("{:.1} %", 100.0 * c.lost as f32 / (c.packets + c.lost).max(1) as f32))),
        ("Sent again", v(&|h, _| h.repeated.to_string())),
        ("Dropped", v(&|_, c| c.dropped.to_string())),
        ("Built around a loss", v(&|h, _| h.bridges.to_string())),
        ("New starts", v(&|h, _| h.starts.to_string())),
    ]
}
fn total(s: &Sample) -> u32 { if s.client.total_us > 0 { s.client.total_us } else { 0 } }
fn dropped(s: &Sample) -> String {
    let n = s.client.frames + s.client.lost_frames;
    if n == 0 { DASH.into() } else { format!("{:.1} %", 100.0 * s.client.lost_frames as f32 / n as f32) }
}
fn nice(top: f32) -> f32 { [4.0, 8.0, 16.0, 24.0, 40.0, 80.0, 120.0, 160.0, 240.0, 400.0, 800.0, 1600.0].into_iter().find(|n| *n >= top).unwrap_or(4000.0) }
fn grid(top: f32, n: usize) -> Vec<(f32, String)> { (0..=n).map(|i| { let v = top * i as f32 / n as f32; (v, format!("{v:.0}")) }).collect() }

impl App {
    pub fn new(post: Post) -> Self {
        let watch = Arc::new(AtomicU8::new(0));
        let (w, p) = (watch.clone(), post.clone());
        std::thread::spawn(move || {
            unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
            let exe = std::env::current_exe().unwrap_or_default();
            let (mut load, mut n) = (None, 0u32);
            loop {
                let page = w.load(Relaxed);
                if page == Page::Performance as u8 {
                    if let Some((c, g)) = load.get_or_insert_with(facts::Load::new).read() { p.send(News::Load(c, g)) }
                } else { load = None }
                if page == Page::Connection as u8 {
                    if let Some(g) = crate::agent::discovery::adapters().first().and_then(|a| a.gateway) { p.send(News::Ping(facts::ping(g))) }
                }
                if n % 5 == 0 && (page == Page::Network as u8 || page == Page::Diagnostics as u8) {
                    let now = facts::network_profile();
                    p.send(News::Network(now, facts::firewall_open(&exe, now.unwrap_or(Profile::Public))));
                }
                n += 1;
                // A page change is noticed quickly without polling hard.
                for _ in 0..10 {
                    std::thread::sleep(Duration::from_millis(100));
                    if w.load(Relaxed) != page { n = 0; break }
                }
            }
        });
        Self {
            post, page: Page::Dashboard, shown: Page::Dashboard, watch, state: None, samples: VecDeque::new(), log: VecDeque::new(), loads: VecDeque::new(), later: None, scroll: 0.0, height: 0.0,
            draft: None, device: None, stick: None, removing: None, findings: Vec::new(), testing: false, tested_ms: 0, displays: facts::displays(), gpu: facts::gpu_name(), network: None, ping: None,
            autostart: facts::autostart(), locks: false, minutes: 1, level: 0, wiz: Wizard::new(), license: Shown::default(),
        }
    }
    pub fn ready(&self) -> bool { self.state.is_some() || self.page == Page::Install }
    pub fn post(&self) -> Post { self.post.clone() }
    pub fn follows_mouse(&self) -> bool { self.page == Page::Performance }
    pub fn scroll(&mut self, by: f32) { self.scroll += by }

    /// Returns true if the owner should look now.
    pub fn news(&mut self, n: News) -> bool {
        match n {
            News::Agent(ToWindow::State(s)) => {
                let urgent = s.approval.is_some() && self.state.as_ref().is_none_or(|o| o.approval.is_none()) || s.usb.question.is_some() && self.state.as_ref().is_none_or(|o| o.usb.question.is_none());
                // A question from a paired device needs a normal window behind it.
                if urgent && self.page.is_step() && !self.wiz.busy { (self.page, self.wiz.fixed) = (Page::Dashboard, false) }
                self.state = Some(*s);
                return urgent;
            }
            News::Agent(ToWindow::Samples(v)) => {
                self.samples.extend(v);
                while self.samples.len() > 1800 { self.samples.pop_front(); }
            }
            News::Agent(ToWindow::Log(v)) => {
                self.log.extend(v);
                while self.log.len() > 500 { self.log.pop_front(); }
            }
            News::Test(f) => self.findings.push(f),
            News::TestsDone => { self.testing = false; self.tested_ms = now_ms() }
            News::Ping(p) => self.ping = p,
            News::Load(c, g) => {
                self.loads.push_back((now_ms(), c, g));
                if self.loads.len() > 1800 { self.loads.pop_front(); }
            }
            News::Locks(on) => self.locks = on,
            News::Network(p, f) => self.network = Some((p, f)),
            n => self.wizard_news(n),
        }
        false
    }
    pub fn dropped(&mut self, paths: Vec<PathBuf>) {
        self.page = Page::Files;
        if self.state.as_ref().is_some_and(|s| s.files_connected) && !paths.is_empty() { say(Command::Send(paths)) }
    }
    pub(super) fn go(&mut self, p: Page) { self.page = p }
    pub(super) fn to_top(&mut self) { self.scroll = 0.0 }
    #[cfg(test)]
    fn told(&mut self) -> &mut State { self.state.as_mut().unwrap() }
    #[cfg(test)]
    fn size_of(&self, p: Page) -> Option<(f32, f32)> { (p.is_step() && self.wiz.fixed).then_some(if p == Page::Update { (480.0, 300.0) } else { (920.0, 640.0) }) }
    pub fn later(&mut self, f: impl FnOnce(HWND) + 'static) { self.later = Some(Box::new(f)) }
    /// Windows asks for permission first; the switch shows what is true afterwards.
    fn lock_access(&mut self, on: bool) {
        let post = self.post.clone();
        std::thread::spawn(move || {
            let _ = setup::elevated(0, None, if on { "lock-on" } else { "lock-off" }, || {});
            post.send(News::Locks(helper::enabled()));
        });
    }
    fn test(&mut self) {
        if self.testing { return }
        self.testing = true;
        self.findings.clear();
        let (post, display) = (self.post.clone(), self.state.as_ref().map(|s| s.settings.display.clone()).unwrap_or_default());
        std::thread::spawn(move || {
            use std::os::windows::process::CommandExt;
            use std::process::*;
            let c = Command::new(std::env::current_exe().unwrap_or_default()).args(["--selftest", "120", &display]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn();
            if let Ok(mut c) = c {
                let mut o = c.stdout.take().unwrap();
                while let Ok(f) = ipc::recv::<Finding>(&mut o) { post.send(News::Test(f)) }
                let _ = c.wait();
            }
            post.send(News::TestsDone);
        });
    }

    /// Draws everything. Returns true if it must be drawn again because something changed.
    pub fn frame(&mut self, ui: &mut Ui) -> bool {
        let (w, h) = (ui.c.size.0 as f32 / ui.c.scale, ui.c.size.1 as f32 / ui.c.scale);
        if self.page.is_step() {
            let had_click = ui.click.is_some() || ui.key;
            let (s, page) = (self.state.take(), self.page);
            (self.shown, self.scroll) = (page, 0.0);
            self.watch.store(page as u8, Relaxed);
            ui.begin();
            self.step(ui, s.as_ref(), w, h);
            if !self.wiz.fixed { self.title_bar(ui, w) }
            let again = ui.end();
            self.state = s;
            return again || had_click || self.page != page;
        }
        let Some(s) = self.state.take() else { return false };
        if self.page != self.shown {
            self.shown = self.page;
            self.scroll = 0.0;
            self.removing = None;
            self.draft = None;
            ui.popup = None;
            ui.focus = None;
            match self.page { Page::Streaming => self.displays = facts::displays(), Page::Settings => self.autostart = facts::autostart(), Page::Security => self.locks = helper::enabled(), Page::Licenses => self.license = Shown::default(), _ => {} }
        }
        self.watch.store(self.page as u8, Relaxed);
        let had_click = ui.click.is_some() || ui.key;
        ui.begin();
        ui.blocked = s.approval.is_some() || s.usb.question.is_some() || self.wiz.offer;
        let body = rect(NAV, TITLE + 1.0, w - NAV, h - TITLE - 1.0 - 29.0);
        let head = if self.page == Page::Dashboard && s.live.as_ref().is_some_and(|l| l.playing.is_some()) { HEAD_PLAYING } else { HEAD };
        let room = body.h - head;
        self.scroll = self.scroll.clamp(0.0, (self.height - room).max(0.0));
        ui.c.fill(body, col::BG);
        let top = body.y + head;
        let y = top - self.scroll;
        ui.clip = Some(rect(body.x, top, body.w, room));
        let area = rect(body.x, y, body.w, room);
        let end = match self.page {
            Page::Dashboard => self.dashboard(ui, &s, area),
            Page::Connection => self.connection(ui, &s, area),
            Page::Network => self.network(ui, &s, area),
            Page::Streaming => self.streaming(ui, &s, area),
            Page::Encoder => self.encoder(ui, &s, area),
            Page::Performance => self.performance(ui, &s, area),
            Page::Devices => self.devices(ui, &s, area),
            Page::Usb => self.usb(ui, &s, area),
            Page::Security => self.security(ui, &s, area),
            Page::Files => self.files(ui, &s, area),
            Page::Diagnostics => self.diagnostics(ui, &s, area),
            Page::Licenses => self.licenses(ui, area),
            _ => self.settings(ui, &s, area),
        };
        if self.page.is_step() {
            // A button has opened a step, which is drawn differently.
            ui.clip = None;
            ui.end();
            self.state = Some(s);
            return true;
        }
        self.height = end - y;
        if self.height > room {
            let (bar, k) = ((room * room / self.height).max(24.0), room / self.height);
            ui.c.fill(rect(w - 5.0, (top + self.scroll * k).min(top + room - bar), 3.0, bar), col::LINE);
        }
        ui.clip = None;
        self.head(ui, &s, rect(body.x, body.y, body.w, head));
        self.chrome(ui, &s, w, h);
        if let Some(a) = &s.approval {
            ui.c.shade(70);
            ui.blocked = false;
            self.approval(ui, a, w, h);
        } else if let Some(q) = &s.usb.question {
            ui.c.shade(70);
            ui.blocked = false;
            usb_question(ui, q, w, h);
        } else if self.wiz.offer {
            ui.c.shade(70);
            ui.blocked = false;
            self.offer(ui, Some(&s), rect(0.0, 0.0, w, h));
        }
        let again = ui.end();
        self.state = Some(s);
        // A click may change what was drawn before it was noticed.
        again || had_click
    }

    // -------------------------------------------------------------------- frame

    fn title_bar(&mut self, ui: &mut Ui, w: f32) {
        ui.c.fill(rect(0.0, 0.0, w, TITLE), col::SURFACE);
        ui.c.hline(0.0, TITLE, w, col::LINE);
        ui.text(17.0, 8.0, st::MEDIUM, col::TEXT, "LAN Remote Host");
        let blocked = std::mem::replace(&mut ui.blocked, false);
        for i in 0..3 {
            let r = rect(w - 48.0 * (3 - i) as f32, 0.0, 48.0, TITLE);
            let (used, over, _) = ui.control(r);
            if over { ui.c.fill(r, if i == 2 { col::FAULT } else { col::RAISED }) }
            let (x, y, c) = (r.x + 23.0, 19.0, if over { col::TEXT } else { col::MUTED });
            match i {
                0 => ui.c.line((x - 4.5, y), (x + 4.5, y), 1.5, c),
                1 => ui.c.path(&[(x - 4.0, y - 4.0), (x + 4.0, y - 4.0), (x + 4.0, y + 4.0), (x - 4.0, y + 4.0), (x - 4.0, y - 4.0)], 1.5, c),
                _ => { ui.c.line((x - 4.0, y - 4.0), (x + 4.0, y + 4.0), 1.5, c); ui.c.line((x - 4.0, y + 4.0), (x + 4.0, y - 4.0), 1.5, c) }
            }
            if used {
                self.later(move |h| unsafe {
                    match i { 0 => { let _ = ShowWindow(h, SW_MINIMIZE); } 1 => { let _ = ShowWindow(h, if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }); } _ => { let _ = DestroyWindow(h); } }
                });
            }
        }
        ui.blocked = blocked;
    }
    fn chrome(&mut self, ui: &mut Ui, s: &State, w: f32, h: f32) {
        self.title_bar(ui, w);
        // Pages on the left.
        ui.c.fill(rect(0.0, TITLE + 1.0, NAV - 1.0, h - TITLE - 1.0), col::SURFACE);
        ui.c.vline(NAV - 1.0, TITLE + 1.0, h, col::LINE);
        for (i, (p, name)) in PAGES.into_iter().enumerate() {
            let r = rect(0.0, 45.0 + i as f32 * 36.0, NAV - 1.0, 36.0);
            let (used, over, _) = ui.control(r);
            let on = p == self.page || (p == Page::Settings && self.page == Page::Licenses);
            if on || over { ui.c.fill(r, col::RAISED) }
            ui.c.text(name, rect(17.0, r.y, r.w - 24.0, r.h), if on { st::MEDIUM } else { st::BODY }, if on { col::ACCENT } else { col::MUTED }, Align::Left);
            if used { self.go(p) }
        }
        // Status along the bottom.
        let y = h - 28.0;
        ui.c.fill(rect(0.0, y - 1.0, w, 29.0), col::SURFACE);
        ui.c.hline(0.0, y - 1.0, w, col::LINE);
        let (c, t, who) = status(s);
        ui.dot(17.0, y + 10.0, c);
        let mut x = ui.text(29.0, y + 6.0, st::CAPTION_M, if c == col::OK { col::TEXT } else { c }, t);
        for (t, st, c) in [(who.as_str(), st::CAPTION, col::MUTED), (&address(s), st::MONO_S, col::TEXT)] {
            if t.is_empty() { continue }
            ui.c.vline(x + 23.0, y + 8.0, 12.0, col::LINE);
            x = ui.text(x + 48.0, y + 6.0, st, c, t);
        }
        if s.live.is_some() {
            if ui.button(rect(w - 98.0, y + 5.0, 81.0, 18.0), "End session", Kind::Fault) { say(Command::EndSession) }
        } else {
            ui.right(w - 17.0, y + 6.0, st::MONO_S, col::MUTED, &s.pc);
        }
    }

    fn head(&mut self, ui: &mut Ui, s: &State, r: Rect) {
        ui.c.fill(r, col::BG);
        ui.c.hline(r.x, r.bottom() - 1.0, r.w, col::LINE);
        if self.page == Page::Licenses { return self.licenses_head(ui, r) }
        let name = PAGES.iter().find(|p| p.0 == self.page).unwrap().1;
        let (y, right) = (r.y + 20.0, r.right() - 25.0);
        let by = r.y + 15.0;
        let x = ui.text(r.x + 24.0, r.y + 16.0, st::PAGE, col::TEXT, name) + 25.0;
        ui.c.vline(x, r.y + 20.0, 20.0, col::LINE);
        let x = x + 24.0;
        let sub = |ui: &mut Ui, t: &str| { ui.text(x, y, st::BODY, col::MUTED, t); };
        let note = |ui: &mut Ui, t: &str| { ui.right(right, y + 2.0, st::MONO_S, col::MUTED, t); };
        match self.page {
            Page::Dashboard => {
                let (c, t, _) = status(s);
                ui.dot(x, y + 6.0, c);
                let ink = if c == col::OK { col::TEXT } else { c };
                match (&s.live, &s.missing) {
                    (Some(l), _) => {
                        let x = ui.text(x + 16.0, y, st::MEDIUM, ink, if l.silent.is_some() { "Not answering" } else { &l.name }) + 24.0;
                        let x = ui.text(x, y + 2.0, st::CAPTION, col::MUTED, if l.silent.is_some() { &l.name } else { "Session time" }) + 8.0;
                        ui.text(x, y, st::MONO, col::TEXT, &span(l.silent.unwrap_or(l.seconds)));
                        if let Some(g) = &l.playing {
                            let x = ui.text(r.x + 24.0, r.y + 49.0, st::CAPTION, col::MUTED, "Profile") + 9.0;
                            ui.c.text(&playing("Gaming Mode", g), rect(x, r.y + 49.0, right - 130.0 - x, 16.0), st::CAPTION_M, col::ACCENT, Align::Left);
                        }
                        if ui.button_right(right, by + if l.playing.is_some() { 10.0 } else { 0.0 }, "End session", Kind::Fault, true).0 { say(Command::EndSession) }
                    }
                    (_, Some((n, t))) => {
                        let x = ui.text(x + 16.0, y, st::MEDIUM, ink, "Waiting for the device") + 24.0;
                        let x = ui.text(x, y, st::BODY, col::TEXT, n) + 24.0;
                        ui.text(x, y + 2.0, st::MONO_S, col::MUTED, &format!("Elapsed {:02}:{:02}", t / 60, t % 60));
                    }
                    _ => {
                        let x = ui.text(x + 16.0, y, st::MEDIUM, ink, t) + 24.0;
                        ui.text(x, y, st::BODY, col::MUTED, "No active client");
                        if s.paused {
                            if ui.button_right(right, by, "Accept connections", Kind::Primary, true).0 { say(Command::Pause(false)) }
                        } else if s.blocked.is_none() {
                            note(ui, &format!("Listening on {}:{}", address(s), s.port));
                        }
                    }
                }
            }
            Page::Connection => {
                sub(ui, "Active link path and transport channels");
                if let Some(l) = &s.live { note(ui, &format!("RTT {}", ms(l.client.rtt_us))) }
            }
            Page::Network => {
                sub(ui, "Adapter details and local link benchmark");
                if let Some(a) = s.adapters.first() { note(ui, &format!("{}/{}", a.address, a.prefix)) }
            }
            Page::Streaming => { sub(ui, "Profiles and capture parameters"); note(ui, &format!("Active: {}", PROFILES[s.settings.profile.min(5) as usize])) }
            Page::Encoder => {
                sub(ui, &format!("{} hardware pipeline", self.gpu));
                let t = if self.testing { "Running" } else { "Run encoder benchmark" };
                let kind = if s.live.as_ref().is_some_and(|l| l.fallback.is_some()) { Kind::Plain } else { Kind::Primary };
                if ui.button_right(right, by, t, kind, !self.testing).0 { self.state = Some(s.clone()); self.test(); self.state = None }
            }
            Page::Performance => {
                sub(ui, "Measurements of the running session");
                let (used, x) = ui.button_right(right, by, "Export trace", Kind::Primary, !self.samples.is_empty());
                if used {
                    let t = self.trace();
                    self.later(move |h| save_text(h, "lan-remote-trace.csv", &t));
                }
                if let Some(i) = ui.segments(x - 8.0, by + 2.0, &["1 min", "5 min", "30 min"], [1, 5, 30].iter().position(|m| *m == self.minutes).unwrap_or(0)).0 { self.minutes = [1, 5, 30][i] }
            }
            Page::Devices => { sub(ui, "Paired clients and per-device permissions"); note(ui, &format!("{} paired device{}", s.devices.len(), if s.devices.len() == 1 { "" } else { "s" })) }
            Page::Usb => { sub(ui, "Plugged into an Android device, in use on this PC"); let n = s.usb.devices.iter().filter(|d| d.stage == Stage::Attached).count(); note(ui, &format!("{n} connected")) }
            Page::Security => { sub(ui, "Pairing, host identity, and access policy"); ui.right(right, y + 2.0, st::MONO_S, col::OK, "Noise XX \u{b7} Mutual X25519"); }
            Page::Files => { sub(ui, "Direct encrypted channel, separate from video and input"); note(ui, &format!("{} item{} in queue", s.transfers.len(), if s.transfers.len() == 1 { "" } else { "s" })) }
            Page::Diagnostics => {
                sub(ui, "Self-tests and runtime log");
                let (used, x) = ui.button_right(right, by, "Export diagnostics", Kind::Primary, true);
                if used {
                    let t = self.report(s);
                    self.later(move |h| save_text(h, "lan-remote-diagnostics.txt", &t));
                }
                if ui.button_right(x, by, if self.testing { "Running" } else { "Run all checks" }, Kind::Plain, !self.testing).0 { self.state = Some(s.clone()); self.test(); self.state = None }
            }
            _ => { sub(ui, "Host startup, storage, and application build"); note(ui, concat!("v", env!("CARGO_PKG_VERSION"))) }
        }
    }

    // -------------------------------------------------------------------- pages

    fn dashboard(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let last = self.samples.back().copied().filter(|_| s.live.is_some() || s.missing.is_some());
        let stream = s.live.as_ref().and_then(|l| l.stream);
        let now = s.live.as_ref().map(|l| Sample { time_ms: 0, host: l.host, client: l.client }).or(last);
        let v = |f: &dyn Fn(&Sample) -> String| now.as_ref().map_or(DASH.into(), f);
        let tiles = [
            ("Resolution", stream.map_or(DASH.into(), |t| format!("{} x {}", t.width, t.height))),
            ("Frame rate", v(&|n| format!("{:.0} fps", n.host.fps))),
            ("Encoder", stream.map_or(DASH.into(), |t| codec(t.codec).into())),
            ("Round trip", v(&|n| ms(n.client.rtt_us))),
            ("Bitrate", v(&|n| if n.host.bitrate_kbps < 1000 { format!("{} kbps", n.host.bitrate_kbps) } else { format!("{:.0} Mbps", n.host.bitrate_kbps as f32 / 1000.0) })),
            ("Dropped frames", v(&dropped)),
        ];
        let live = s.live.as_ref().is_some_and(|l| l.silent.is_none());
        tiles_row(ui, rect(a.x, a.y, a.w, 77.0), &tiles, if live { col::TEXT } else { col::MUTED }, false);
        let mut y = a.y + 78.0;
        let (lx, lw, rx, rw, mid) = halves(a);
        let gone = s.live.as_ref().and_then(|l| l.silent.map(|t| (l.name.clone(), l.address.clone(), t))).or_else(|| s.missing.as_ref().map(|(n, t)| (n.clone(), String::new(), *t)));
        if let Some(b) = &s.blocked {
            y = card(ui, lx, y + 24.0, (a.w - 48.0).min(768.0), col::FAULT, "Devices cannot reach this PC", &format!("{b}. Close that program and start LAN Remote again."), None).0 + 24.0;
        } else if let Some((n, ip, t)) = gone {
            let at = if ip.is_empty() { String::new() } else { format!(" ({ip})") };
            let text = format!("Nothing has arrived from {n}{at} for {t} s. The device may be asleep, showing another app, or out of Wi-Fi range. The session continues by itself when it comes back.");
            let (b, used) = card(ui, lx, y + 24.0, (a.w - 48.0).min(768.0), col::FAULT, "Session interrupted", &text, Some("Open network"));
            if used { self.go(Page::Network) }
            y = b + 24.0;
        } else if let (Some(l), Some(n)) = (&s.live, &now) {
            // Where the time goes.
            ui.text(lx, y + 27.0, st::SECTION, col::TEXT, "Pipeline latency");
            let t = total(n);
            let x = ui.right(lx + lw, y + 23.0, st::READOUT_M, col::TEXT, &ms(t));
            ui.right(x - 8.0, y + 29.0, st::CAPTION, col::MUTED, "Estimated end to end");
            let parts = stages(n);
            let sum = parts.iter().map(|p| p.1).sum::<u32>().max(1) as f32;
            let mut px = lx;
            ui.c.fill(rect(lx, y + 63.0, lw, 20.0), col::SURFACE);
            for (i, p) in parts.iter().enumerate() {
                let pw = p.1 as f32 / sum * lw;
                ui.c.fill(rect(px, y + 63.0, pw, 20.0), p.2);
                if i > 0 { ui.c.vline(px, y + 63.0, 20.0, col::BG) }
                px += pw;
            }
            outline(ui, rect(lx, y + 63.0, lw, 20.0), col::LINE);
            ui.text(lx, y + 88.0, st::TINY, col::MUTED, "0 ms");
            ui.right(lx + lw, y + 88.0, st::TINY, col::MUTED, &format!("{:.1} ms", sum / 1000.0));
            let rows: Vec<Vec<_>> = parts.iter().map(|p| vec![cell(format!("    {}", p.0), st::CAPTION_M, col::TEXT), cell(ms(p.1).replace(" ms", ""), st::MONO_S, col::TEXT), cell(format!("{:.1} %", p.1 as f32 / sum * 100.0), st::MONO_S, col::MUTED)]).collect();
            ui.table(lx, y + 119.0, lw, &[("Stage", 0.45, Align::Left), ("Time (ms)", 0.25, Align::Right), ("Share", 0.3, Align::Right)], 25.0, 25.0, &rows, None, false);
            for (i, p) in parts.iter().enumerate() {
                let q = rect(lx + 9.0, y + 119.0 + 25.0 * (i + 1) as f32 + 9.0, 8.0, 8.0);
                ui.c.fill(q, p.2);
                if p.2 == col::RAISED { outline(ui, q, col::LINE) }
            }
            // The picture is only sent when something moves, so the rate says more than the time per frame.
            ui.text(rx, y + 25.0, st::SECTION, col::TEXT, "Frame rate (60 s)");
            let fps = l.stream.map_or(60, |s| s.fps) as f32;
            ui.right(rx + rw, y + 27.0, st::MONO_S, col::MUTED, &format!("Up to {fps:.0} fps, lower while nothing moves"));
            let pts = self.line(60_000, |n| n.host.fps);
            ui.chart(rect(rx, y + 60.0, rw, 224.0), true, 52.0, &[(col::ACCENT, pts)], &grid(nice(fps * 1.05), 4), Some(fps), &times(1, 4), true);
            ui.c.vline(mid, y, 308.0, col::LINE);
            y += 308.0;
        } else {
            ui.text(lx, y + 25.0, st::SECTION, col::TEXT, "Host identity");
            let ad = s.adapters.first();
            let (c, t, _) = status(s);
            ui.facts(lx, y + 60.0, lw, &[
                ("Host name", cell(s.pc.as_str(), st::MONO, col::TEXT)),
                ("Address", cell(address(s), st::MONO, col::TEXT)),
                ("Interface", cell(ad.map_or(DASH.into(), |a| format!("{} {}", if a.wireless { "Wi-Fi" } else { "Ethernet" }, link(a.mbps))), st::BODY, col::TEXT)),
                ("Host state", cell(if c == col::OK { "Available" } else { t }, st::MEDIUM, c)),
            ]);
            ui.text(rx, y + 25.0, st::SECTION, col::TEXT, "Active streaming profile");
            let p = s.settings.profile;
            let q = s.settings.stream;
            let own = |t: String| if p == 0 { "Device's choice".to_string() } else { t };
            let d = self.display(&s.settings.display);
            let size = d.map(|d| fit(d.width, d.height, q.max_width as u32, q.max_height as u32)).unwrap_or((q.max_width as u32, q.max_height as u32));
            let f = |t: String| cell(own(t), if p == 0 { st::BODY } else { st::MONO }, col::TEXT);
            ui.facts(rx, y + 60.0, rw, &[
                ("Profile", cell(PROFILES[p.min(5) as usize], st::MEDIUM, col::TEXT)), ("Target resolution", f(format!("{} x {}", size.0, size.1))),
                ("Target frame rate", f(format!("{} fps", q.fps))), ("Codec & cap", f(format!("{} \u{b7} {} Mbps", codec(q.codec), q.max_bitrate_mbps))),
            ]);
            ui.c.vline(mid, y, 233.0, col::LINE);
            y += 233.0;
        }
        ui.c.hline(a.x, y, a.w, col::LINE);
        let w = a.w - 49.0;
        if s.live.is_none() && s.missing.is_none() {
            ui.text(lx, y + 25.0, st::SECTION, col::TEXT, "Paired devices");
            if s.devices.is_empty() {
                let (b, used) = card(ui, lx, y + 53.0, 576.0, col::LINE, "No paired devices yet", "Pair an Android device using a six-digit pairing code to allow remote desktop and file transfer access.", Some("Pair a device"));
                if used { self.open_pairing() }
                return b + 24.0;
            }
            let rows: Vec<Vec<_>> = s.devices.iter().map(|d| vec![cell(d.name.as_str(), st::MEDIUM, col::TEXT), cell(d.address.as_str(), st::MONO, col::TEXT), cell(fingerprint(&d.key), st::MONO_S, col::MUTED), cell(ago(d.last_seen), st::MONO_S, col::MUTED)]).collect();
            return ui.table(lx, y + 53.0, w, &[("Device", 0.2, Align::Left), ("Address", 0.26, Align::Left), ("Key fingerprint", 0.36, Align::Left), ("Last seen", 0.18, Align::Right)], 33.0, 37.0, &rows, None, false).1 + 24.0;
        }
        ui.text(lx, y + 25.0, st::SECTION, col::TEXT, "Recent events");
        let rows: Vec<Vec<_>> = self.log.iter().rev().take(6).map(|e| vec![cell(clock(e.time_ms), st::MONO_S, col::MUTED), cell(e.event.as_str(), st::MEDIUM, col::TEXT), cell(e.detail.as_str(), st::BODY, col::MUTED)]).collect();
        ui.table(lx, y + 53.0, w, &[("Time", 0.13, Align::Left), ("Event", 0.2, Align::Left), ("Detail", 0.67, Align::Left)], 25.0, 29.0, &rows, None, false).1 + 24.0
    }

    fn connection(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let (x, w) = (a.x + 24.0, a.w - 49.0);
        ui.text(x, a.y + 25.0, st::SECTION, col::TEXT, "Network path");
        let p = rect(x, a.y + 60.0, w, 213.0);
        ui.c.panel(p, col::SURFACE, col::LINE);
        let ad = s.adapters.first();
        let (cw, y) = ((w - 50.0 - 160.0) / 3.0, p.y + 25.0);
        let far = s.live.as_ref().map(|l| (l.name.clone(), l.address.clone(), l.client.rtt_us)).filter(|l| l.2 > 0);
        let boxes = [
            (s.pc.clone(), address(s)),
            ("Router".into(), ad.and_then(|a| a.gateway).map_or(DASH.into(), |g| g.to_string())),
            s.live.as_ref().map_or(("No device".into(), DASH.into()), |l| (l.name.clone(), l.address.clone())),
        ];
        for (i, (n, t)) in boxes.iter().enumerate() {
            let r = rect(x + 25.0 + i as f32 * (cw + 80.0), y, cw, 70.0);
            ui.c.panel(r, col::BG, col::LINE);
            icon(ui, i, r.x + 27.0, r.y + 35.0);
            ui.c.text(n, rect(r.x + 53.0, r.y + 17.0, cw - 60.0, 20.0), st::MEDIUM, col::TEXT, Align::Left);
            ui.c.text(t, rect(r.x + 53.0, r.y + 37.0, cw - 60.0, 16.0), st::MONO_S, col::MUTED, Align::Left);
            if i < 2 {
                let (l, on) = (r.right(), i == 0 || s.live.is_some());
                ui.c.fill(rect(l, y + 34.0, 80.0, 2.0), if on { col::MUTED } else { col::LINE });
                let t = if i == 0 { self.ping.map_or(DASH.into(), |p| format!("{p:.1} ms")) } else { DASH.into() };
                if i == 0 { ui.c.text(&t, rect(l, y + 14.0, 80.0, 16.0), st::MONO_S, col::MUTED, Align::Center) }
                let under = if i == 0 { ad.map_or(String::new(), |a| link(a.mbps)) } else { String::new() };
                ui.c.text(&under, rect(l, y + 41.0, 80.0, 16.0), st::CAPTION, col::MUTED, Align::Center);
            }
        }
        ui.c.hline(x + 25.0, y + 86.0, w - 50.0, col::LINE);
        let third = (w - 50.0) / 3.0;
        let notes = [
            ad.map_or(["No network".into(), String::new(), String::new()], |a| [format!("{} {}", if a.wireless { "Wi-Fi" } else { "Ethernet" }, link(a.mbps)), format!("{}/{}", a.address, a.prefix), a.description.clone()]),
            ["Local router".into(), self.ping.map_or("No answer to ping".into(), |p| format!("Answers in {p:.1} ms")), "Passes packets on within the local network".into()],
            far.map_or(["Not connected".into(), String::new(), "The path is measured while a device is connected".into()], |f| ["Whole path".into(), format!("{} round trip", ms(f.2)), "Measured on the input channel".into()]),
        ];
        for (i, n) in notes.iter().enumerate() {
            let nx = x + 25.0 + i as f32 * third;
            for (t, dy, st, c) in [(&n[0], 102.0, st::MEDIUM, col::TEXT), (&n[1], 126.0, st::MONO_S, col::MUTED), (&n[2], 147.0, st::CAPTION, col::MUTED)] {
                ui.c.text(t, rect(nx, y + dy, third - 16.0, st.1 as f32), st, c, Align::Left);
            }
        }
        let y = p.bottom() + 24.0;
        ui.c.hline(a.x, y, a.w, col::LINE);
        ui.text(x, y + 25.0, st::SECTION, col::TEXT, "Channels");
        let l = s.live.as_ref().filter(|l| l.stream.is_some());
        let state = |on: bool, yes: &'static str| if on { cell(yes, st::BODY, col::OK) } else { cell("Idle", st::BODY, col::MUTED) };
        let active = l.is_some_and(|l| l.silent.is_none());
        let busy = s.transfers.iter().any(|t| t.state == Progress::Active);
        let lost = l.map_or(DASH.into(), |l| { let n = l.client.packets + l.client.repaired; if n == 0 { DASH.into() } else { format!("{:.2} %", 100.0 * l.client.repaired as f32 / n as f32) } });
        let m = |t: String| cell(t, st::MONO, col::MUTED);
        let rows = vec![
            vec![cell("Video", st::MEDIUM, col::TEXT), m(format!("UDP {VIDEO_PORT}")), state(active, "Active"), m("Pictures, only while something moves".into()), m(lost)],
            vec![cell("Input", st::MEDIUM, col::TEXT), m(format!("UDP {INPUT_PORT}")), state(active, "Active"), m("Mouse, keys and touch".into()), m("Repeated until received".into())],
            vec![cell("Control", st::MEDIUM, col::TEXT), m(format!("TCP {CONTROL_PORT}")), state(s.live.is_some(), "Connected"), m("Settings, clipboard".into()), m("Reliable".into())],
            vec![cell("File transfer", st::MEDIUM, col::TEXT), m(format!("TCP {CONTROL_PORT}")), if busy { state(true, "Active") } else { state(s.files_connected, "Connected") }, m("Files, own connection".into()), m("Reliable".into())],
        ];
        ui.table(x, y + 53.0, w, &[("Channel", 0.15, Align::Left), ("Transport", 0.15, Align::Left), ("State", 0.13, Align::Left), ("Carries", 0.34, Align::Left), ("Loss", 0.23, Align::Right)], 33.0, 37.0, &rows, None, false).1 + 24.0
    }

    fn network(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let (lx, lw, rx, rw, mid) = halves(a);
        let y = a.y;
        ui.text(lx, y + 25.0, st::SECTION, col::TEXT, "Adapter and address");
        let ad = s.adapters.first();
        let g = |f: &dyn Fn(&crate::agent::discovery::Adapter) -> String| ad.map_or(DASH.into(), f);
        let subnet = g(&|a| { let m = u32::MAX.checked_shl(32 - a.prefix as u32).unwrap_or(0); format!("{}/{}", std::net::Ipv4Addr::from(u32::from(a.address) & m), a.prefix) });
        let (pt, pc) = match self.network { Some((Some(Profile::Public), _)) => ("Public", col::CAUTION), Some((Some(Profile::Private), _)) => ("Private", col::TEXT), Some((Some(Profile::Domain), _)) => ("Domain", col::TEXT), _ => (DASH, col::MUTED) };
        let r = |n: &'static str, v: String, st: Style, c: Color| vec![cell(n, st::CAPTION, col::MUTED), cell(v, st, c)];
        let rows = vec![
            r("Adapter", g(&|a| a.description.clone()), st::MEDIUM, col::TEXT), r("Link", g(&|a| link(a.mbps)), st::MONO, col::TEXT), r("Address", address(s), st::MONO, col::TEXT), r("Subnet", subnet, st::MONO, col::TEXT),
            r("Gateway", g(&|a| a.gateway.map_or(DASH.into(), |g| g.to_string())), st::MONO, col::TEXT), r("Network profile", pt.into(), st::MEDIUM, pc),
        ];
        ui.table(lx, y + 60.0, lw, &[("Property", 0.35, Align::Left), ("Value", 0.65, Align::Left)], 33.0, 37.0, &rows, None, false);
        // The test runs on the tablet, over the same path as a session.
        let t = s.tested.as_ref();
        let (used, x) = ui.button_right(rx + rw, y + 31.0, "Run test", Kind::Primary, s.live.is_some());
        if used { say(Command::RunTest) }
        let (used, x) = ui.button_right(x, y + 31.0, "Export report", Kind::Plain, t.is_some());
        if used {
            let t = self.network_report(s);
            self.later(move |h| save_text(h, "lan-remote-network.txt", &t));
        }
        ui.c.text(&t.map_or("LAN test".into(), |t| format!("Last LAN test to {}", t.device)), rect(rx, y + 25.0, x - rx - 8.0, 20.0), st::SECTION, col::TEXT, Align::Left);
        let sub = match t { Some(t) => format!("{} \u{b7} {} packets", when(t.time * 1000), t.result.sent), None if s.live.is_some() => "Not run yet".into(), None => "Connect a device to run it".to_string() };
        ui.c.text(&sub, rect(rx, y + 51.0, x - rx - 8.0, 16.0), st::MONO_S, col::MUTED, Align::Left);
        let q = t.map(|t| t.result);
        let v = |f: &dyn Fn(&lanremote_proto::control::TestResult) -> String| q.as_ref().map_or(DASH.into(), f);
        let tiles = [("Avg RTT", v(&|r| ms(r.average_us))), ("Min RTT", v(&|r| ms(r.min_us))), ("Max RTT", v(&|r| ms(r.max_us))), ("Jitter", v(&|r| ms(r.jitter_us))), ("Loss", v(&|r| format!("{:.2} %", 100.0 * r.lost as f32 / r.sent.max(1) as f32))), ("Throughput", v(&|r| format!("{} Mbps", r.mbps)))];
        tiles_row(ui, rect(rx, y + 84.0, rw, 58.0), &tiles, col::TEXT, true);
        let c = rect(rx, y + 158.0, rw, 184.0);
        if let Some(t) = t {
            let n = t.points.len().max(2) as f32 - 1.0;
            let pts: Vec<_> = t.points.iter().enumerate().filter(|p| *p.1 != u32::MAX).map(|(i, p)| (i as f32 / n, *p as f32 / 1000.0)).collect();
            ui.chart(c, true, 48.0, &[(col::ACCENT, pts)], &grid(nice(t.result.max_us as f32 / 1000.0), 4), Some(t.result.average_us as f32 / 1000.0), &[(0.0, "First".into()), (1.0, "Last packet".into())], false);
        } else {
            ui.c.panel(c, col::SURFACE, col::LINE);
            ui.c.text("Round trips are drawn here after a test.", c, st::BODY, col::MUTED, Align::Center);
        }
        ui.c.vline(mid, y, 366.0, col::LINE);
        let y = y + 366.0;
        ui.c.hline(a.x, y, a.w, col::LINE);
        ui.text(lx, y + 25.0, st::SECTION, col::TEXT, "Findings");
        let mut f: Vec<(Color, String, String)> = Vec::new();
        match self.network {
            Some((_, false)) => f.push((col::FAULT, "Windows Firewall blocks devices".into(), "No rule lets LAN Remote accept connections on this network. Diagnostics has a button that adds it.".into())),
            Some((Some(Profile::Public), true)) => f.push((col::CAUTION, "Windows treats this network as public".into(), "LAN Remote is allowed through the firewall here, so it works. If this is your home network, you can set it to Private in the Windows network settings.".into())),
            _ => {}
        }
        if let Some(a) = ad {
            let enough = a.mbps >= 200;
            f.push((if enough { col::OK } else { col::CAUTION }, format!("Host adapter linked at {}", link(a.mbps)), if enough { "No action needed. The link is far faster than the video stream.".into() } else { "This is slow for a local link. A faster cable, port or Wi-Fi band leaves more room for the video stream.".into() }));
        } else { f.push((col::FAULT, "No network connection".into(), "Connect this PC to the same network as the device.".into())) }
        if let Some(t) = t {
            let loss = 100.0 * t.result.lost as f32 / t.result.sent.max(1) as f32;
            f.push(if t.result.lost == 0 { (col::OK, format!("No packet loss to {}", t.device), "No action needed.".into()) } else { (if loss > 1.0 { col::FAULT } else { col::CAUTION }, format!("{loss:.2} % packet loss to {}", t.device), "Lost video packets are repaired, which costs bandwidth. Moving the device closer to the router usually helps.".into()) });
            if t.result.mbps < 100 { f.push((col::CAUTION, format!("Throughput of {} Mbps", t.result.mbps), "High quality streaming needs up to 80 Mbps. Use the 5 GHz band if the device is on 2.4 GHz.".into())) }
        }
        let (mut fy, w) = (y + 53.0, a.w - 49.0);
        for (c, t, d) in f {
            // Measured first, so that the box behind it has the right height.
            let tw = w * 0.66 - 16.0;
            let lines = (ui.c.width(&d, st::LONG) / (tw - 20.0)).ceil().max(1.0);
            let h = 17.0 + lines * 22.0;
            ui.c.panel(rect(lx, fy, w, h + 1.0), col::SURFACE, col::LINE);
            ui.dot(lx + 16.0, fy + 15.0, c);
            ui.c.text(&t, rect(lx + 52.0, fy + 9.0, w * 0.34 - 60.0, 20.0), st::MEDIUM, col::TEXT, Align::Left);
            ui.c.wrapped(&d, lx + w * 0.34, fy + 9.0, tw, st::LONG, col::MUTED);
            fy += h;
        }
        fy + 25.0
    }

    fn streaming(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let saved = Draft { profile: s.settings.profile.min(5), stream: s.settings.stream, display: s.settings.display.clone() };
        let mut d = self.draft.clone().unwrap_or_else(|| saved.clone());
        let disp = self.display(&d.display).cloned();
        let (dw, dh) = disp.as_ref().map_or((2560, 1440), |d| (d.width, d.height));
        let screen = s.live.as_ref().map(|l| (l.name.clone(), l.screen)).or_else(|| s.devices.iter().max_by_key(|d| d.last_seen).map(|d| (d.name.clone(), d.screen))).filter(|x| x.1.hz > 0);
        let hz = screen.as_ref().map_or(120, |x| x.1.hz);
        let (px, pw) = (a.x, 239.0);
        ui.c.fill(rect(px, a.y, pw, 5000.0), col::SURFACE);
        ui.c.vline(px + pw, a.y, 5000.0, col::LINE);
        ui.text(px + 16.0, a.y + 9.0, st::SECTION, col::TEXT, "Profiles");
        let mut y = a.y + 37.0;
        for (i, name) in PROFILES.iter().enumerate() {
            let r = rect(px, y, pw, 73.0);
            let on = d.profile == i as u8;
            let (used, over, _) = ui.control(r);
            if on || over { ui.c.fill(r, col::RAISED) }
            ui.c.hline(px, y, pw, col::LINE);
            ui.text(px + 16.0, y + 16.0, st::MEDIUM, if on { col::ACCENT } else { col::TEXT }, name);
            let q = profile(i as u8, d.stream);
            let f = fit(dw, dh, q.max_width as u32, q.max_height as u32);
            let t = match i { 0 => "Chosen in the app's settings".to_string(), 5 => "Your own values".into(), _ => format!("{}x{} \u{b7} {} fps \u{b7} {} Mbps", f.0, f.1, q.fps.min(hz), q.max_bitrate_mbps) };
            ui.c.text(&t, rect(px + 16.0, y + 38.0, pw - 24.0, 16.0), if i % 5 == 0 { st::CAPTION } else { st::MONO_S }, col::MUTED, Align::Left);
            if used { d.profile = i as u8; if i > 0 { d.stream = q } }
            y += 73.0;
        }
        ui.c.hline(px, y, pw, col::LINE);
        let (x, w) = (px + pw + 25.0, a.w - pw - 50.0);
        ui.text(x, a.y + 25.0, st::SECTION, col::TEXT, &if d.profile == 0 { "Settings from the device".into() } else { format!("{} settings", PROFILES[d.profile as usize]) });
        ui.right(x + w, a.y + 27.0, st::CAPTION, col::MUTED, &format!("{} + {}", self.gpu, screen.as_ref().map_or("device", |s| &s.0)));
        ui.c.hline(x, a.y + 53.0, w, col::LINE);
        let heights = [47.0, 63.0, 63.0, 47.0, 63.0, 47.0, 47.0];
        let mut y = a.y + 70.0;
        ui.c.panel(rect(x, y, w, heights.iter().sum()), col::SURFACE, col::LINE);
        // While the tablet decides, its current choice is shown and only the display can be changed.
        let fixed = d.profile == 0;
        let q = if fixed { s.live.as_ref().map_or(s.settings.stream, |l| l.settings) } else { d.stream };
        let (cx, hint) = (x + 233.0, |ui: &mut Ui, y: f32, t: &str| { ui.text(x + 233.0, y, st::CAPTION, col::MUTED, t); });
        let mut n = q;
        for (i, (name, h)) in ["Display", "Resolution", "Frame rate", "Bitrate", "Codec", "Adaptive bitrate", "Pointer"].into_iter().zip(heights).enumerate() {
            if i > 0 { ui.c.hline(x + 1.0, y, w - 2.0, col::LINE) }
            ui.text(x + 16.0, y + 13.0, st::MEDIUM, col::TEXT, name);
            match i {
                0 => {
                    let list: Vec<String> = std::iter::once("Main display".to_string()).chain(self.displays.iter().enumerate().map(|(i, d)| format!("Display {}, {} ({} x {}, {} Hz)", i + 1, d.name, d.width, d.height, d.hz))).collect();
                    let now = self.displays.iter().position(|x| x.device == d.display).map_or(0, |i| i + 1);
                    if let Some(i) = ui.select(rect(cx, y + 9.0, (w - 249.0).min(448.0), 30.0), &list, now) { d.display = if i == 0 { String::new() } else { self.displays[i - 1].device.clone() } }
                }
                1 => {
                    let boxes = [(1280, 800), (1920, 1200), (2560, 1600), (3840, 2400)];
                    let limit = dw.min(screen.as_ref().map_or(4096, |s| s.1.width as u32));
                    let names: Vec<String> = boxes.iter().map(|b| { let f = fit(3840.max(dw), 3840.max(dw) * dh / dw, b.0, b.1); format!("{} x {}", f.0, f.1) }).collect();
                    let now = boxes.iter().rposition(|b| b.0 <= q.max_width as u32);
                    if let Some(i) = ui.choice(cx, y + 9.0, &names.iter().map(|s| s.as_str()).collect::<Vec<_>>(), now, &|i| fixed || boxes[i].0 > limit) { (n.max_width, n.max_height) = (boxes[i].0 as u16, boxes[i].1 as u16) }
                    let why = if (screen.as_ref().map_or(4096, |s| s.1.width as u32)) < dw { format!("Larger sizes are off: the device's screen is {} x {}", screen.as_ref().unwrap().1.width, screen.as_ref().unwrap().1.height) } else { format!("Larger sizes are off: this display is {dw} x {dh}") };
                    hint(ui, y + 40.0, &why);
                }
                2 => {
                    let r = [30u8, 60, 90, 120];
                    let now = r.iter().rposition(|f| *f <= q.fps.min(hz));
                    if let Some(i) = ui.choice(cx, y + 9.0, &["30 fps", "60 fps", "90 fps", "120 fps"], now, &|i| fixed || r[i] > hz) { n.fps = r[i] }
                    hint(ui, y + 40.0, &match &screen { Some(s) => format!("{}'s screen shows {} pictures per second", s.0, s.1.hz), None => "Limited to what the device's screen can show".into() });
                }
                3 => {
                    let sw = (w - 249.0 - 115.0).min(332.0);
                    let v = (q.max_bitrate_mbps as f32 - 5.0) / 145.0;
                    if fixed { ui.c.panel(rect(cx, y + 21.0, sw, 4.0), col::RAISED, col::LINE) } else if let Some(v) = ui.slider(rect(cx, y + 9.0, sw, 28.0), v.clamp(0.0, 1.0)) { n.max_bitrate_mbps = 5 + (v * 29.0).round() as u16 * 5 }
                    let b = rect(cx + sw + 16.0, y + 9.0, 99.0, 30.0);
                    ui.c.panel(b, col::BG, col::LINE);
                    ui.c.text(&q.max_bitrate_mbps.to_string(), rect(b.x, b.y, 42.0, 30.0), st::MONO, if fixed { col::MUTED } else { col::TEXT }, Align::Right);
                    ui.c.text("Mbps", rect(b.x, b.y, 90.0, 30.0), st::MONO_S, col::MUTED, Align::Right);
                }
                4 => {
                    let now = Some(if q.codec == Codec::H264 { 0 } else { 1 });
                    if let Some(i) = ui.choice(cx, y + 9.0, &["H.264", "HEVC"], now, &|_| fixed) { n.codec = if i == 0 { Codec::H264 } else { Codec::Hevc } }
                    hint(ui, y + 40.0, "HEVC looks better at the same speed. H.264 works on nearly every device");
                }
                5 => {
                    if fixed { ui.text(cx, y + 13.0, st::BODY, col::MUTED, if q.adaptive { "On" } else { "Off" }); } else if ui.toggle(cx, y + 13.0, q.adaptive) { n.adaptive = !q.adaptive }
                    ui.text(cx + 56.0, y + 15.0, st::CAPTION, col::MUTED, "Lowers the bitrate while packets are lost or queue up, then raises it again");
                }
                _ => { ui.text(cx, y + 15.0, st::CAPTION, col::MUTED, "Sent apart from the picture and drawn by the device, so it moves without the video's delay"); }
            }
            y += h;
        }
        if n != q && !fixed { d.stream = n; d.profile = 5 }
        y += 24.0;
        let changed = d != saved;
        let (used, bx) = ui.button_right(x + w, y, "Apply", Kind::Primary, changed);
        if ui.button_right(bx, y, "Revert", Kind::Plain, changed).0 { d = saved.clone() }
        if used {
            let mut set = s.settings.clone();
            (set.profile, set.stream, set.display) = (d.profile, d.stream, d.display.clone());
            say(Command::Settings(Box::new(set)));
        }
        self.draft = (d != saved).then_some(d);
        (y + 54.0).max(a.y + 37.0 + 73.0 * 6.0)
    }

    fn encoder(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let (x, w, mut y) = (a.x + 24.0, a.w - 49.0, a.y);
        let live = s.live.as_ref();
        let used_now = live.and_then(|l| l.stream).map(|t| t.codec);
        if let Some(why) = live.and_then(|l| l.fallback.as_ref()) {
            let (b, used) = card(ui, x, y + 24.0, w, col::CAUTION, &format!("Switched to {}", used_now.map_or("the other encoder", codec)), &format!("{why}. The session continues."), Some("Try again"));
            if used { say(Command::Settings(Box::new(s.settings.clone()))) }
            y = b + 16.0;
            ui.c.hline(a.x, y, a.w, col::LINE);
        }
        ui.text(x, y + 25.0, st::SECTION, col::TEXT, "Benchmark comparison");
        let timing = |c: Codec| self.findings.iter().find_map(|f| match f { Finding::Encoder(k, r) if *k == c => Some(r.clone()), _ => None });
        let size = [Codec::Hevc, Codec::H264].into_iter().find_map(|c| timing(c).and_then(|t| t.ok()));
        let last = if self.testing { "Measuring 120 pictures with each encoder".into() } else { size.map_or("Not run yet".into(), |t| format!("Last run: {} \u{b7} {} x {} @ 60 fps", when(self.tested_ms), t.width, t.height)) };
        ui.right(x + w, y + 27.0, st::MONO_S, col::MUTED, &last);
        let pick = used_now.unwrap_or(s.settings.stream.codec);
        let rows: Vec<Vec<_>> = [Codec::Hevc, Codec::H264].into_iter().map(|c| {
            let t = timing(c);
            let (state, ink) = match &t { None => ("Not tested", col::MUTED), Some(Ok(_)) => ("Available", col::OK), Some(Err(_)) => ("Failed", col::FAULT) };
            let v = |f: &dyn Fn(&crate::stream::selftest::Timing) -> u32| t.as_ref().and_then(|t| t.as_ref().ok()).map_or(DASH.into(), |t| format!("{:.2}", f(t) as f32 / 1000.0));
            let on = c == pick;
            vec![cell(codec(c), st::MONO, if on { col::ACCENT } else { col::TEXT }), cell(state, st::BODY, ink), cell(v(&|t| t.median_us), st::MONO, col::TEXT), cell(v(&|t| t.p99_us), st::MONO, col::TEXT), cell(t.as_ref().and_then(|t| t.as_ref().ok()).map_or(DASH.into(), |t| t.name.split_once(", ").map_or(t.name.clone(), |n| n.1.into())), st::BODY, col::MUTED),
                cell(if on { if used_now.is_some() { "In use" } else { "First choice" } } else { DASH }, st::MEDIUM, if on { col::ACCENT } else { col::MUTED })]
        }).collect();
        let sel = if pick == Codec::Hevc { 0 } else { 1 };
        y = ui.table(x, y + 53.0, w, &[("Encoder", 0.16, Align::Left), ("Status", 0.13, Align::Left), ("Median encode (ms)", 0.16, Align::Right), ("99th percentile (ms)", 0.2, Align::Right), ("    Made by", 0.22, Align::Left), ("Selected", 0.13, Align::Right)], 33.0, 37.0, &rows.into_iter().map(|mut r| { r[4].0 = format!("    {}", r[4].0).into(); r }).collect::<Vec<_>>(), Some(sel), false).1;
        for f in &self.findings {
            if let Finding::Encoder(c, Err(e)) = f { y += 8.0 + ui.c.wrapped(&format!("{}: {e}", codec(*c)), x, y + 8.0, w, st::CAPTION, col::FAULT) }
        }
        y += 24.0;
        ui.c.hline(a.x, y, a.w, col::LINE);
        ui.text(x, y + 25.0, st::SECTION, col::TEXT, "Encoder settings");
        y += 60.0;
        ui.c.panel(rect(x, y, w, 171.0), col::SURFACE, col::LINE);
        let cx = x + 252.0;
        for (i, name) in ["Quality preset", "Rate control", "Keyframes", "Fallback order"].iter().enumerate() {
            let ry = y + [0.0, 43.0, 86.0, 124.0][i];
            if i > 0 { ui.c.hline(x + 1.0, ry, w - 2.0, col::LINE) }
            ui.text(x + 16.0, ry + 11.0, st::MEDIUM, col::TEXT, name);
            match i {
                0 => {
                    if let Some(i) = ui.choice(cx, ry + 9.0, &["As in the profile", "Speed", "Balanced", "Quality"], Some(if s.settings.preset > 2 { 0 } else { s.settings.preset as usize + 1 }), &|_| false) {
                        say(Command::Settings(Box::new(Settings { preset: if i == 0 { 3 } else { i as u8 - 1 }, ..s.settings.clone() })));
                    }
                }
                1 => { let nx = ui_text(ui, cx, ry + 13.0, st::MONO_S, "CBR") + 16.0; ui.text(nx, ry + 13.0, st::CAPTION, col::MUTED, "Constant bitrate keeps Wi-Fi queues short"); }
                2 => { let nx = ui_text(ui, cx, ry + 11.0, st::MONO_S, "On demand") + 16.0; ui.text(nx, ry + 11.0, st::CAPTION, col::MUTED, "Sent at once when the device lost a picture that could not be repaired"); }
                _ => {
                    for (i, t) in ["1. HEVC", "2. H.264"].iter().enumerate() {
                        let r = rect(cx + i as f32 * 134.0, ry + 9.0, if i == 0 { 110.0 } else { 119.0 }, 30.0);
                        let on = used_now == Some([Codec::Hevc, Codec::H264][i]);
                        ui.c.panel(r, col::BG, if on { col::ACCENT } else { col::LINE });
                        ui.c.text(t, r, st::MONO, if on { col::ACCENT } else { col::TEXT }, Align::Center);
                        if i == 0 { let (ax, ay) = (r.right() + 7.0, r.y + 15.0); ui.c.line((ax, ay), (ax + 9.0, ay), 1.2, col::MUTED); ui.c.path(&[(ax + 6.0, ay - 3.0), (ax + 9.0, ay), (ax + 6.0, ay + 3.0)], 1.2, col::MUTED) }
                    }
                }
            }
        }
        y + 195.0
    }

    /// One measurement over the last `window` milliseconds; x runs from 0 to 1.
    fn line(&self, window: u64, f: impl Fn(&Sample) -> f32) -> Vec<(f32, f32)> {
        let from = now_ms().saturating_sub(window);
        self.samples.iter().filter(|s| s.time_ms >= from).map(|s| ((s.time_ms - from) as f32 / window as f32, f(s))).filter(|p| p.1 > 0.0).collect()
    }
    fn performance(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let window = self.minutes as u64 * 60_000;
        let (x, w) = (a.x + 16.0, a.w - 261.0 - 33.0);
        let side = a.right() - 261.0;
        ui.c.fill(rect(side, a.y, 261.0, 5000.0), col::SURFACE);
        ui.c.vline(side, a.y, 5000.0, col::LINE);
        let h = ((a.h - 32.0 - 3.0 * 16.0) / 4.0).clamp(120.0, 200.0);
        let k = |v: u32| v as f32 / 1000.0;
        let fps = s.live.as_ref().and_then(|l| l.stream).map_or(60, |s| s.fps) as f32;
        let from = now_ms().saturating_sub(window);
        let load = |g: bool| self.loads.iter().filter(|l| l.0 >= from).map(|l| ((l.0 - from) as f32 / window as f32, if g { l.2 } else { l.1 })).collect::<Vec<_>>();
        let cap = s.live.as_ref().map_or(0, |l| l.settings.max_bitrate_mbps) as f32;
        let charts = [
            ("Frame rate (fps)", vec![(format!("Up to {fps:.0} fps"), col::MUTED)], vec![(col::ACCENT, self.line(window, |s| s.host.fps))], Some(fps), fps * 1.05),
            ("Latency by stage (ms)", vec![("Network".into(), col::OFF), ("Encode".into(), col::MUTED), ("Total".into(), col::ACCENT)],
                vec![(col::OFF, self.line(window, |s| k(s.client.network_us))), (col::MUTED, self.line(window, |s| k(s.host.encode_us))), (col::ACCENT, self.line(window, |s| k(total(s))))], None, 0.0),
            ("Bitrate (Mbps)", vec![(if cap > 0.0 { format!("Cap {cap:.0} Mbps") } else { String::new() }, col::MUTED)], vec![(col::ACCENT, self.line(window, |s| k(s.host.bitrate_kbps)))], None, cap),
            ("CPU and GPU of the PC (%)", vec![("CPU".into(), col::MUTED), ("GPU".into(), col::ACCENT)], vec![(col::MUTED, load(false)), (col::ACCENT, load(true))], None, 100.0),
        ];
        let (mut y, mut plot) = (a.y + 16.0, Rect::default());
        for (i, (name, legend, lines, target, top)) in charts.iter().enumerate() {
            let r = rect(x, y, w, h);
            ui.c.panel(r, col::SURFACE, col::LINE);
            ui.text(x + 16.0, y + 9.0, st::SECTION, col::TEXT, name);
            let mut lx = r.right() - 16.0;
            for (t, c) in legend { lx = ui.right(lx, y + 12.0, st::CAPTION, *c, t) - 16.0 }
            let high = lines.iter().flat_map(|l| l.1.iter()).map(|p| p.1).fold(*top, f32::max);
            let top = if i == 3 { 100.0 } else { nice(high) };
            let t = if i == 3 { times(self.minutes, 4) } else { vec![] };
            plot = ui.chart(rect(x, y + 26.0, w - 24.0, h - 28.0), false, 74.0, lines, &grid(top, 2), *target, &t, false);
            if lines.iter().all(|l| l.1.is_empty()) { ui.c.text("No measurements in this period", plot, st::CAPTION, col::MUTED, Align::Center) }
            y += h + 16.0;
        }
        // The sample under the pointer, or the newest one.
        let m = ui.mouse;
        let over = m.0 >= plot.x && m.0 <= plot.right() && m.1 > a.y + self.scroll && m.1 < y - self.scroll.min(0.0);
        let at = if over { from + ((m.0 - plot.x) / plot.w * window as f32) as u64 } else { u64::MAX };
        let near = |t: u64| t.abs_diff(at);
        let q = if over { self.samples.iter().filter(|s| s.time_ms >= from).min_by_key(|s| near(s.time_ms)) } else { self.samples.back().filter(|s| s.time_ms >= from) };
        let l = if over { self.loads.iter().filter(|s| s.0 >= from).min_by_key(|s| near(s.0)) } else { self.loads.back() };
        if over {
            for i in 0..4 { ui.c.vline(m.0, a.y + 16.0 + i as f32 * (h + 16.0) + 36.0, h - 46.0, col::TEXT) }
        }
        let (sx, sw) = (side + 16.0, 228.0);
        ui.text(sx, a.y + 18.0, st::SECTION, col::TEXT, if over { "Cursor readout" } else { "Latest values" });
        let t = q.map_or(DASH.into(), |s| if over { format!("-{:.1} s \u{b7} {}", now_ms().saturating_sub(s.time_ms) as f32 / 1000.0, clock(s.time_ms)) } else { clock(s.time_ms) });
        ui.text(sx, a.y + 41.0, st::MONO_S, col::ACCENT, &t);
        ui.c.hline(sx, a.y + 65.0, sw, col::LINE);
        let v = |f: &dyn Fn(&Sample) -> String| q.map_or(DASH.into(), f);
        let rows: [(&str, String, bool, bool); 11] = [
            ("Frame rate", v(&|s| format!("{:.1} fps", s.host.fps)), true, true), ("Total latency", v(&|s| ms(total(s))), true, true), ("Capture", v(&|s| ms(s.host.capture_us)), false, false), ("Encode", v(&|s| ms(s.host.encode_us)), false, false),
            ("Network", v(&|s| ms(s.client.network_us)), false, false), ("Decode", v(&|s| ms(s.client.decode_us)), false, false), ("Display", v(&|s| ms(s.client.display_us)), false, false), ("Bitrate", v(&|s| format!("{:.1} Mbps", k(s.host.bitrate_kbps))), true, true),
            ("Dropped frames", v(&dropped), true, false), ("GPU", l.map_or(DASH.into(), |l| format!("{:.0} %", l.2)), true, true), ("CPU", l.map_or(DASH.into(), |l| format!("{:.0} %", l.1)), true, false),
        ];
        let mut ry = a.y + 82.0;
        ui.c.panel(rect(sx, ry, sw, 11.0 * 24.0 + 4.0 * 12.0), col::BG, col::LINE);
        for (i, (n, t, big, first)) in rows.iter().enumerate() {
            if *first { if i > 0 { ry += 6.0; ui.c.hline(sx + 1.0, ry, sw - 2.0, col::LINE) } ry += 6.0 }
            ui.c.text(n, rect(sx + 9.0, ry, sw, 24.0), st::CAPTION, col::MUTED, Align::Left);
            ui.c.text(t, rect(sx, ry, sw - 9.0, 24.0), if *big { st::MONO } else { st::MONO_S }, if *big { col::TEXT } else { col::MUTED }, Align::Right);
            ry += 24.0;
        }
        y
    }
    fn trace(&self) -> String {
        let mut o = String::from("time,fps,bitrate_mbps,capture_ms,encode_ms,network_ms,decode_ms,display_ms,total_ms,rtt_ms,jitter_ms,packets,repaired,lost_frames,thermal\r\n");
        let k = |v: u32| v as f32 / 1000.0;
        for s in &self.samples {
            let (h, c) = (&s.host, &s.client);
            o += &format!("{},{:.1},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{},{},{},{}\r\n", clock(s.time_ms), h.fps, k(h.bitrate_kbps), k(h.capture_us), k(h.encode_us), k(c.network_us), k(c.decode_us), k(c.display_us), k(c.total_us), k(c.rtt_us), k(c.jitter_us), c.packets, c.repaired, c.lost_frames, c.thermal);
        }
        o
    }

    fn devices(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let (x, w, y) = (a.x + 24.0, a.w - 49.0, a.y);
        if s.devices.is_empty() {
            let (b, used) = card(ui, x, y + 24.0, 576.0, col::LINE, "No paired devices yet", "Pair an Android device using a six-digit pairing code in Security to allow remote desktop and file transfer access.", Some("Pair a device"));
            if used { self.open_pairing() }
            return b + 24.0;
        }
        ui.text(x, y + 25.0, st::SECTION, col::TEXT, "Paired devices");
        let live = s.live.as_ref();
        let sel = self.device.and_then(|k| s.devices.iter().position(|d| d.key == k)).or_else(|| live.and_then(|l| s.devices.iter().position(|d| d.key == l.key))).unwrap_or(0);
        let rows: Vec<Vec<_>> = s.devices.iter().enumerate().map(|(i, d)| {
            let l = live.filter(|l| l.key == d.key);
            let c = if l.is_some() || i == sel { col::TEXT } else { col::MUTED };
            let p: Vec<&str> = [("View", d.permissions.view), ("Control", d.permissions.control), ("Clipboard", d.permissions.clipboard), ("Files", d.permissions.files)].iter().filter(|p| p.1).map(|p| p.0).collect();
            vec![cell(d.name.as_str(), st::MEDIUM, if i == sel { col::ACCENT } else { col::TEXT }), cell(d.model.as_str(), st::BODY, c), cell(d.address.as_str(), st::MONO, c), cell(l.map_or_else(|| ago(d.last_seen), |l| format!("Active ({})", span(l.seconds))), st::MONO_S, c),
                cell(if p.is_empty() { "None".into() } else { p.join(", ") }, st::CAPTION, c), if l.is_some() { cell("Connected", st::MEDIUM, col::OK) } else { cell("Offline", st::BODY, col::MUTED) }]
        }).collect();
        let (hit, b) = ui.table(x, y + 53.0, w, &[("Name", 0.16, Align::Left), ("Model", 0.13, Align::Left), ("Address", 0.17, Align::Left), ("Last session", 0.19, Align::Left), ("Permissions", 0.24, Align::Left), ("State", 0.11, Align::Right)], 33.0, 37.0, &rows, Some(sel), true);
        if let Some(i) = hit { self.device = Some(s.devices[i].key); self.removing = None }
        let d = &s.devices[sel];
        let y = b + 24.0;
        ui.c.hline(a.x, y, a.w, col::LINE);
        let nx = ui.text(x, y + 32.0, st::SECTION, col::TEXT, &d.name) + 16.0;
        ui.text(nx, y + 34.0, st::MONO_S, col::MUTED, &fingerprint(&d.key));
        let sure = self.removing == Some(d.key);
        let (used, bx) = ui.button_right(x + w, y + 25.0, if sure { "Remove for good" } else { "Remove device" }, Kind::Fault, true);
        if used { if sure { say(Command::Forget(d.key)); self.removing = None; self.device = None } else { self.removing = Some(d.key) } }
        if sure && ui.button_right(bx, y + 25.0, "Keep", Kind::Plain, true).0 { self.removing = None }
        ui.c.hline(x, y + 63.0, w, col::LINE);
        ui.text(x, y + 80.0, st::CAPTION_M, col::MUTED, "Permissions");
        let py = y + 104.0;
        ui.c.panel(rect(x, py, 320.0, 148.0), col::SURFACE, col::LINE);
        let mut p = d.permissions;
        for (i, (n, v)) in [("View", &mut p.view), ("Control", &mut p.control), ("Clipboard", &mut p.clipboard), ("Files", &mut p.files)].into_iter().enumerate() {
            let ry = py + i as f32 * 37.0;
            if i > 0 { ui.c.hline(x + 1.0, ry, 318.0, col::LINE) }
            ui.text(x + 16.0, ry + 8.0, st::MEDIUM, col::TEXT, n);
            if ui.toggle(x + 263.0, ry + 8.0, *v) { *v = !*v }
        }
        if p != d.permissions { say(Command::Permissions(d.key, p)) }
        ui.c.wrapped("Changing these restarts a running session.", x, py + 156.0, 320.0, st::CAPTION, col::MUTED);
        let hx = x + 344.0;
        ui.text(hx, y + 80.0, st::CAPTION_M, col::MUTED, "Session history");
        let m = |t: String| cell(t, st::MONO_S, col::MUTED);
        let rows: Vec<Vec<_>> = d.history.iter().take(20).map(|h| vec![cell(date(h.started * 1000), st::MONO_S, col::TEXT), m(span(h.seconds)), m(ms(h.rtt_us)), m(bytes(h.bytes))]).collect();
        let b = if rows.is_empty() {
            let r = rect(hx, py, w - 344.0, 37.0);
            ui.c.panel(r, col::SURFACE, col::LINE);
            ui.c.text("No finished sessions yet.", rect(hx + 16.0, py, r.w, 37.0), st::BODY, col::MUTED, Align::Left);
            r.bottom()
        } else {
            ui.table(hx, py, w - 344.0, &[("Started", 0.34, Align::Left), ("Duration", 0.24, Align::Right), ("Avg RTT", 0.2, Align::Right), ("Data sent", 0.22, Align::Right)], 25.0, 25.0, &rows, None, false).1
        };
        b.max(py + 172.0) + 24.0
    }

    fn usb(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let (x, w, mut y) = (a.x + 24.0, a.w - 49.0, a.y + 24.0);
        let u = &s.usb;
        if u.driver != DriverState::Ready {
            let (title, text) = if u.driver == DriverState::Old {
                ("The USB driver is too old", format!("Version {} of usbip-win2 can crash Windows. Version 0.9.8 or newer is needed. Close what uses your USB devices, then install the new version.", u.version))
            } else {
                ("One driver is missing", "Windows needs a driver to plug in devices that are somewhere else. usbip-win2 is free, open source and signed by Microsoft. Take the newest file ending in x64.exe, install it, and restart the PC.".into())
            };
            let (b, used) = card(ui, x, y, w.min(720.0), col::CAUTION, title, &text, Some("Open the download page"));
            if used { facts::browse("https://github.com/vadimgrn/usbip-win2/releases/latest") }
            y = b + 24.0;
        }
        ui.text(x, y + 1.0, st::SECTION, col::TEXT, "Connected now");
        y += 29.0;
        if u.devices.is_empty() {
            y = nothing(ui, x, y, w, if s.devices.is_empty() { "Pair an Android device first." } else { "Plug a USB device into your Android device, open USB in the app and choose Use on the PC." });
        } else {
            let sel = self.stick.and_then(|k| u.devices.iter().position(|d| d.id == k)).unwrap_or(0);
            let rows: Vec<Vec<_>> = u.devices.iter().enumerate().map(|(i, d)| {
                let (t, c) = match d.stage { Stage::Asking => ("Waiting for you", col::CAUTION), Stage::Attaching => ("Plugging in", col::CAUTION), Stage::Attached => ("In use", col::OK) };
                vec![cell(d.name.as_str(), st::MEDIUM, if i == sel { col::ACCENT } else { col::TEXT }), cell(d.category.as_str(), st::BODY, col::TEXT), cell(d.from.as_str(), st::BODY, col::MUTED), cell(format!("{:04X}:{:04X}", d.vendor, d.product), st::MONO, col::MUTED), cell(bytes(d.received + d.sent), st::MONO_S, col::MUTED), cell(t, st::MEDIUM, c)]
            }).collect();
            let (hit, b) = ui.table(x, y, w, &[("Name", 0.28, Align::Left), ("Kind", 0.22, Align::Left), ("Plugged into", 0.17, Align::Left), ("Numbers", 0.12, Align::Left), ("Data", 0.09, Align::Left), ("State", 0.12, Align::Right)], 33.0, 37.0, &rows, Some(sel), true);
            if let Some(i) = hit { self.stick = Some(u.devices[i].id) }
            let d = &u.devices[sel];
            y = b + 24.0;
            ui.text(x, y + 6.0, st::SECTION, col::TEXT, &d.name);
            let (used, bx) = ui.button_right(x + w, y, "Disconnect", Kind::Plain, true);
            if used { say(Command::EndUsb(d.id)) }
            if let Some(k) = u.allowed.iter().find(|k| d.remembered && (k.vendor, k.product, &k.serial) == (d.vendor, d.product, &d.serial)) {
                if ui.button_right(bx, y, "Revoke permission", Kind::Fault, true).0 { say(Command::RevokeUsb(Box::new(k.clone()))) }
            }
            y += 46.0;
            let half = ((w - 24.0) / 2.0).floor();
            let m = |t: String| cell(t, st::MONO_S, col::TEXT);
            let speed = match d.speed { 1 => "Low, 1.5 Mbps", 2 => "Full, 12 Mbps", 3 => "High, 480 Mbps", 5 => "Super, 5 Gbps", 6 => "Super+, 10 Gbps", _ => DASH };
            let left = ui.facts(x, y, half, &[
                ("Maker", cell(if d.maker.is_empty() { DASH } else { d.maker.as_str() }, st::BODY, col::TEXT)), ("Serial number", m(if d.serial.is_empty() { DASH.into() } else { d.serial.clone() })), ("USB version", m(format!("{:x}.{:x}", d.usb >> 8, d.usb >> 4 & 15))),
                ("Speed at the Android device", m(speed.into())), ("Permission", cell(if d.remembered { "Always" } else { "This time" }, st::BODY, col::TEXT)),
            ]);
            let right = ui.facts(x + half + 24.0, y, half, &[
                ("Connected for", m(span(d.seconds))), ("From the device", m(bytes(d.received))), ("To the device", m(bytes(d.sent))), ("Requests, open now", m(format!("{}, {}", d.requests, d.open))), ("Refused or failed", m(d.failed.to_string())),
            ]);
            y = left.max(right) + 24.0;
            let rows: Vec<Vec<_>> = d.interfaces.iter().map(|(n, c, e)| vec![cell(n.to_string(), st::MONO_S, col::TEXT), cell(c.as_str(), st::BODY, col::TEXT), cell(e.as_str(), st::MONO_S, col::MUTED)]).collect();
            if !rows.is_empty() { y = ui.table(x, y, w, &[("Interface", 0.1, Align::Left), ("Kind", 0.25, Align::Left), ("Endpoints", 0.65, Align::Left)], 25.0, 25.0, &rows, None, false).1 + 24.0 }
        }
        if !u.allowed.is_empty() {
            ui.text(x, y + 1.0, st::SECTION, col::TEXT, "May connect without asking");
            y += 29.0;
            for k in &u.allowed {
                let r = rect(x, y, w, 46.0);
                ui.c.panel(r, col::SURFACE, col::LINE);
                let from = s.devices.iter().find(|d| d.key == k.from).map_or(DASH, |d| d.name.as_str());
                let nx = ui.text(x + 16.0, y + 13.0, st::MEDIUM, col::TEXT, &k.name) + 16.0;
                ui.text(nx, y + 15.0, st::CAPTION, col::MUTED, &format!("{:04X}:{:04X} at {from}, since {}", k.vendor, k.product, &date(k.since * 1000)[..10]));
                if ui.button_right(x + w - 8.0, y + 8.0, "Revoke", Kind::Fault, true).0 { say(Command::RevokeUsb(Box::new(k.clone()))) }
                y += 54.0;
            }
        }
        y + 16.0
    }

    fn security(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let (lx, lw, rx, rw, mid) = halves(a);
        let y = a.y;
        ui.text(lx, y + 25.0, st::SECTION, col::TEXT, "Pair a new device");
        let p = rect(lx, y + 60.0, lw, 86.0);
        ui.c.panel(p, col::SURFACE, col::LINE);
        ui.text(lx + 16.0, p.y + 18.0, st::CAPTION, col::MUTED, "Six-digit pairing code");
        if let Some((c, t)) = &s.code {
            ui.right(lx + lw, y + 27.0, st::MONO_S, col::CAUTION, &format!("Expires in {:02}:{:02}", t / 60, t % 60));
            ui.text(lx + 16.0, p.y + 37.0, st::READOUT, col::TEXT, &format!("{} {}", &c[..3], &c[3..]));
        } else {
            ui.text(lx + 16.0, p.y + 39.0, st::BODY, col::MUTED, if s.paused { "Connections are paused." } else { "None. Pairing is closed." });
        }
        let (used, bx) = ui.button_right(lx + lw - 16.0, p.y + 28.0, "New code", if s.code.is_none() { Kind::Primary } else { Kind::Plain }, !s.paused && s.blocked.is_none());
        if used { say(Command::NewCode) }
        if s.code.is_some() && ui.button_right(bx, p.y + 28.0, "Cancel", Kind::Plain, true).0 { say(Command::CancelCode) }
        for (i, t) in ["1. Open LAN Remote on the device, on this local network.", "2. Choose this PC and enter the code. It works once, for three tries.", "3. From then on, the device connects by itself on this network."].iter().enumerate() {
            ui.text(lx, y + 163.0 + i as f32 * 25.0, st::BODY, col::MUTED, t);
        }
        let f = rect(lx, y + 251.0, lw, 54.0);
        ui.c.panel(f, col::SURFACE, col::LINE);
        ui.text(lx + 16.0, f.y + 10.0, st::CAPTION, col::MUTED, "Host key fingerprint");
        ui.text(lx + 16.0, f.y + 29.0, st::MONO_S, col::TEXT, &s.fingerprint);
        // What an authenticated tablet may do without asking.
        ui.text(rx, y + 25.0, st::SECTION, col::TEXT, "Access policy");
        let q = rect(rx, y + 60.0, rw, 248.0);
        ui.c.panel(q, col::SURFACE, col::LINE);
        let mut n = s.settings.clone();
        two(ui, rx + 16.0, q.y + 9.0, "Always ask before connecting", "Show the approval dialog even for paired devices");
        if ui.toggle(rx + rw - 57.0, q.y + 17.0, n.ask_always) { n.ask_always = !n.ask_always }
        ui.c.hline(rx + 1.0, q.y + 53.0, rw - 2.0, col::LINE);
        ui.text(rx + 16.0, q.y + 65.0, st::MEDIUM, col::TEXT, "Session expiry");
        let hours = [0u8, 1, 4, 8, 24];
        let names: Vec<String> = hours.iter().map(|h| match h { 0 => "Never".into(), 1 => "1 hour".into(), h => format!("{h} hours") }).collect();
        if let Some(i) = ui.select(rect(rx + rw - 117.0, q.y + 62.0, 100.0, 26.0), &names, hours.iter().position(|h| *h == n.expiry_hours).unwrap_or(0)) { n.expiry_hours = hours[i] }
        ui.c.hline(rx + 1.0, q.y + 97.0, rw - 2.0, col::LINE);
        two(ui, rx + 16.0, q.y + 106.0, "Local network only", "Connections from outside the private address ranges are refused");
        ui.right(rx + rw - 17.0, q.y + 115.0, st::MEDIUM, col::OK, "Always on");
        ui.c.hline(rx + 1.0, q.y + 150.0, rw - 2.0, col::LINE);
        ui.text(rx + 16.0, q.y + 162.0, st::MEDIUM, col::TEXT, "Allowed interface");
        let list: Vec<String> = std::iter::once("All local ones".to_string()).chain(s.adapters.iter().map(|a| format!("{} ({})", a.name, a.address))).collect();
        let now = s.adapters.iter().position(|a| a.address.to_string() == n.interface).map_or(0, |i| i + 1);
        let sw = (rw - 170.0).min(266.0);
        if let Some(i) = ui.select(rect(rx + rw - 17.0 - sw, q.y + 159.0, sw, 26.0), &list, now) { n.interface = if i == 0 { String::new() } else { s.adapters[i - 1].address.to_string() } }
        if n != s.settings { say(Command::Settings(Box::new(n))) }
        ui.c.hline(rx + 1.0, q.y + 194.0, rw - 2.0, col::LINE);
        let can = setup::installed();
        two(ui, rx + 16.0, q.y + 203.0, "Lock screen access", if can { "Permission prompts, sign-in and Ctrl+Alt+Del. Adds a helper with system rights" } else { "Available after LAN Remote has been installed on this PC" });
        if can && ui.toggle(rx + rw - 57.0, q.y + 211.0, self.locks) { self.lock_access(!self.locks) }
        let deep = 333.0;
        ui.c.vline(mid, y, deep, col::LINE);
        let y = y + deep;
        ui.c.hline(a.x, y, a.w, col::LINE);
        ui.text(lx, y + 25.0, st::SECTION, col::TEXT, "Security log");
        let rows: Vec<Vec<_>> = self.log.iter().rev().filter(|e| e.security).take(30).map(|e| vec![cell(when(e.time_ms), st::MONO_S, col::MUTED), cell(e.event.as_str(), st::MEDIUM, if e.level == Level::Info { col::TEXT } else { col::CAUTION }), cell(e.detail.as_str(), st::BODY, col::MUTED)]).collect();
        if rows.is_empty() { return nothing(ui, lx, y + 53.0, a.w - 49.0, "Nothing yet since the host was started.") }
        ui.table(lx, y + 53.0, a.w - 49.0, &[("Time", 0.16, Align::Left), ("Event", 0.24, Align::Left), ("Detail", 0.6, Align::Left)], 25.0, 29.0, &rows, None, false).1 + 24.0
    }

    fn files(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let (lx, lw, rx, rw, mid) = halves(a);
        let y = a.y;
        let p = rect(lx, y + 24.0, lw, 136.0);
        ui.c.fill(p, col::SURFACE);
        dashed(ui, p);
        let name = s.live.as_ref().map(|l| l.name.as_str()).or(s.devices.first().filter(|_| s.devices.len() == 1).map(|d| d.name.as_str())).unwrap_or("the device");
        let line = |dy: f32, st: Style| rect(p.x + 8.0, p.y + dy, p.w - 16.0, st.1 as f32);
        ui.c.text(&if s.files_connected { format!("Drop files or folders here to send to {name}") } else { "No device is connected for files".into() }, line(25.0, st::MEDIUM), st::MEDIUM, col::TEXT, Align::Center);
        ui.c.text(if s.files_connected { "Transfers are verified with SHA-256 on completion" } else { "Open LAN Remote on the device and connect to this PC" }, line(54.0, st::CAPTION), st::CAPTION, col::MUTED, Align::Center);
        let (w1, w2) = (ui.button_width("Select files"), ui.button_width("Select folder"));
        let bx = p.x + (p.w - w1 - w2 - 8.0) / 2.0;
        for (i, (t, bx, w)) in [("Select files", bx, w1), ("Select folder", bx + w1 + 8.0, w2)].into_iter().enumerate() {
            if ui.button_if(rect(bx, p.y + 81.0, w, 30.0), t, if i == 0 { Kind::Primary } else { Kind::Plain }, s.files_connected) {
                self.later(move |h| { let f = pick(h, i == 1, true); if !f.is_empty() { say(Command::Send(f)) } });
            }
        }
        let q = rect(rx, y + 24.0, rw, 118.0);
        ui.c.panel(q, col::SURFACE, col::LINE);
        ui.text(rx + 16.0, q.y + 10.0, st::CAPTION, col::MUTED, "Receive folder");
        ui.c.text(&s.settings.receive_dir.display().to_string(), rect(rx + 16.0, q.y + 29.0, rw - 130.0, 16.0), st::MONO_S, col::TEXT, Align::Left);
        if ui.button_right(rx + rw - 16.0, q.y + 12.0, "Change", Kind::Plain, true).0 { self.folder(s) }
        ui.c.hline(rx + 1.0, q.y + 53.0, rw - 2.0, col::LINE);
        ui.text(rx + 16.0, q.y + 66.0, st::MEDIUM, col::TEXT, "Bandwidth limit while streaming");
        ui.text(rx + 16.0, q.y + 94.0, st::CAPTION, col::MUTED, "Without a session, files use the full speed.");
        let l = [40u16, 80, 120, 200, 0];
        let names: Vec<String> = l.iter().map(|l| if *l == 0 { "No limit".into() } else { format!("{l} Mbps") }).collect();
        if let Some(i) = ui.select(rect(rx + rw - 123.0, q.y + 63.0, 107.0, 26.0), &names, l.iter().position(|l| *l == s.settings.file_limit).unwrap_or(2)) { say(Command::Settings(Box::new(Settings { file_limit: l[i], ..s.settings.clone() }))) }
        ui.c.vline(mid, y, 184.0, col::LINE);
        let (y, w) = (y + 184.0, a.w - 49.0);
        ui.c.hline(a.x, y, a.w, col::LINE);
        ui.text(lx, y + 25.0, st::SECTION, col::TEXT, "Transfer queue");
        if s.transfers.is_empty() { return nothing(ui, lx, y + 53.0, w, "No transfers yet.") }
        let done = |p: &Progress| matches!(p, Progress::Verified | Progress::Failed(_) | Progress::Cancelled);
        if s.transfers.iter().any(|t| done(&t.state)) && ui.button(rect(lx + w - 110.0, y + 22.0, 110.0, 23.0), "Clear finished", Kind::Plain) { say(Command::ClearFiles) }
        let cols = [("Name", 0.24, Align::Left), ("Direction", 0.09, Align::Left), ("Size", 0.08, Align::Right), ("    Progress", 0.19, Align::Left), ("Speed", 0.09, Align::Right), ("    Integrity", 0.17, Align::Left), ("Actions", 0.14, Align::Right)];
        let rows: Vec<Vec<_>> = s.transfers.iter().map(|t| {
            let c = if t.state == Progress::Active { col::TEXT } else { col::MUTED };
            let (i, ic) = match &t.state { Progress::Verified => ("SHA-256 OK".into(), col::OK), Progress::Checking => ("Checking".into(), col::MUTED), Progress::Failed(e) => (e.clone(), col::FAULT), Progress::Cancelled => ("Cancelled".into(), col::MUTED), _ => ("Pending".into(), col::MUTED) };
            let sp = match t.state { Progress::Active => format!("{}/s", bytes(t.bytes_per_second)), Progress::Paused => "Paused".into(), Progress::Waiting => "Waiting".into(), _ => DASH.into() };
            vec![cell(t.name.as_str(), st::MONO_S, c), cell(if t.outgoing { "Send" } else { "Receive" }, st::BODY, c), cell(bytes(t.size), st::MONO_S, c), cell("", st::MONO_S, c), cell(sp, st::MONO_S, c), cell(format!("   {i}"), st::CAPTION, ic), cell(if done(&t.state) { DASH } else { "" }, st::MONO_S, col::MUTED)]
        }).collect();
        let b = ui.table(lx, y + 53.0, w, &cols, 33.0, 39.0, &rows, None, false).1;
        for (i, t) in s.transfers.iter().enumerate() {
            let ry = y + 53.0 + 33.0 + i as f32 * 39.0;
            let k = if t.size == 0 { if done(&t.state) { 1.0 } else { 0.0 } } else { t.done as f32 / t.size as f32 };
            let px = lx + 16.0 + 0.41 * (w - 32.0) + 24.0;
            ui.c.panel(rect(px, ry + 16.0, 91.0, 7.0), col::BG, col::LINE);
            ui.c.fill(rect(px + 1.0, ry + 17.0, 89.0 * k, 5.0), match t.state { Progress::Verified => col::OK, Progress::Active | Progress::Checking => col::ACCENT, Progress::Failed(_) => col::FAULT, _ => col::MUTED });
            ui.text(px + 99.0, ry + 11.0, st::MONO_S, col::MUTED, &format!("{:.0} %", k * 100.0));
            if !done(&t.state) {
                if ui.button(rect(lx + w - 69.0, ry + 10.0, 53.0, 19.0), "Cancel", Kind::Plain) { say(Command::CancelFile(t.id)) }
                let paused = t.state == Progress::Paused;
                if t.state != Progress::Checking && ui.button(rect(lx + w - 134.0, ry + 10.0, 61.0, 19.0), if paused { "Resume" } else { "Pause" }, Kind::Plain) { say(if paused { Command::ResumeFile(t.id) } else { Command::PauseFile(t.id) }) }
            }
        }
        b + 24.0
    }
    fn folder(&mut self, s: &State) {
        let set = s.settings.clone();
        self.later(move |h| if let Some(d) = pick(h, true, false).pop() { say(Command::Settings(Box::new(Settings { receive_dir: d, ..set }))) });
    }

    /// Group, check, passed (`None` = not run), measured, detail.
    fn checks(&self, s: &State) -> Vec<(&'static str, String, Option<bool>, String, String)> {
        let us = |v: u32| format!("{:.1} ms", v as f32 / 1000.0);
        let todo = || (None, DASH.to_string(), if self.testing { "Running".to_string() } else { "Choose Run all checks".into() });
        let find = |g, n: String, f: &dyn Fn(&Finding) -> Option<(Option<bool>, String, String)>| { let (r, m, d) = self.findings.iter().find_map(f).unwrap_or_else(todo); (g, n, r, m, d) };
        let mut v = vec![find("Capture", "DXGI Desktop Duplication".into(), &|f| match f {
            Finding::Capture(Ok((t, w, h))) => Some((Some(true), t.map_or(DASH.into(), us), format!("{w} x {h} picture taken on the graphics chip"))),
            Finding::Capture(Err(e)) => Some((Some(false), DASH.into(), e.clone())),
            _ => None,
        })];
        for c in [Codec::Hevc, Codec::H264] {
            v.push(find("Encoder", format!("{} video", codec(c)), &|f| match f {
                Finding::Encoder(k, Ok(t)) if *k == c => Some((Some(true), us(t.median_us), format!("{}, 99th percentile {}", t.name, us(t.p99_us)))),
                Finding::Encoder(k, Err(e)) if *k == c => Some((Some(false), DASH.into(), e.clone())),
                _ => None,
            }));
        }
        v.push(find("Input", "Mouse and keyboard injection".into(), &|f| match f { Finding::Input(Ok(t)) => Some((Some(true), us(*t), "Windows accepts injected input".into())), Finding::Input(Err(e)) => Some((Some(false), DASH.into(), e.clone())), _ => None }));
        let net = |p: Option<Profile>| p.map_or("Unknown".into(), |p| format!("{p:?}"));
        v.push(match self.network {
            Some((p, true)) => ("Network", "Windows Firewall".into(), Some(true), net(p), "Devices may connect on this network".into()),
            Some((p, false)) => ("Network", "Windows Firewall".into(), Some(false), net(p), "No rule lets LAN Remote accept connections here".into()),
            None => ("Network", "Windows Firewall".into(), None, DASH.into(), "Looking it up".into()),
        });
        v.push(("Network", "Listening port".into(), Some(s.blocked.is_none()), format!("TCP {}", s.port), s.blocked.clone().unwrap_or_else(|| "Open for devices on the local network".into())));
        v
    }
    /// What the last second of a game took. Nothing while none is shown.
    fn gaming(&self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let Some((l, g)) = s.live.as_ref().and_then(|l| Some((l, l.playing.as_ref()?))) else { return a.y };
        let (x, w, y) = (a.x + 24.0, a.w - 49.0, a.y);
        ui.text(x, y + 19.0, st::SECTION, col::TEXT, "Gaming Mode");
        ui.c.text(&playing("Active", g), rect(x + 200.0, y + 19.0, w - 200.0, 16.0), st::CAPTION_M, col::ACCENT, Align::Right);
        let (y, row, facts) = (y + 44.0, 25.0, game_facts(l));
        let (h, lw) = (row * facts.len() as f32, (w * 0.574).round());
        ui.c.panel(rect(x, y, w, h), col::SURFACE, col::LINE);
        ui.c.vline(x + lw, y, h, col::LINE);
        let put = |ui: &mut Ui, n: usize, t: &[String; 5], name: Style, first: Style, c: [Color; 3]| {
            let ry = y + n as f32 * row;
            if n > 0 { ui.c.hline(x + 1.0, ry, lw - 1.0, col::LINE) }
            ui.c.text(&t[0], rect(x + 16.0, ry, 150.0, row), name, c[0], Align::Left);
            for i in 1..5 {
                let to = x + 16.0 + (lw - 32.0) * (0.245 + 0.1835 * i as f32).min(1.0);
                ui.c.text(&t[i], rect(to - 110.0, ry, 110.0, row), first, if i == 1 { c[1] } else { c[2] }, Align::Right);
            }
        };
        put(ui, 0, &["Stage", "Half", "95 %", "99 %", "Slowest"].map(String::from), st::CAPTION_M, st::CAPTION_M, [col::MUTED; 3]);
        for (i, (n, v)) in game_stages(l).into_iter().enumerate() {
            put(ui, i + 1, &[n.into(), ms(v[0]), ms(v[2]), ms(v[3]), ms(v[4])], st::CAPTION_M, st::MONO_S, [col::TEXT, col::TEXT, col::MUTED]);
        }
        for (i, (n, v)) in facts.iter().enumerate() {
            let ry = y + i as f32 * row;
            if i > 0 { ui.c.hline(x + lw, ry, w - lw - 1.0, col::LINE) }
            ui.c.text(n, rect(x + lw + 16.0, ry, 120.0, row), st::CAPTION, col::MUTED, Align::Left);
            ui.c.text(v, rect(x + lw + 130.0, ry, w - lw - 146.0, row), st::MONO_S, col::TEXT, Align::Right);
        }
        ui.text(x, y + h + 10.0, st::CAPTION, col::MUTED, "Times that involve both devices compare their clocks and are estimates.");
        ui.c.hline(a.x, y + h + 41.0, a.w, col::LINE);
        y + h + 42.0
    }
    fn diagnostics(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let (x, w, y) = (a.x + 24.0, a.w - 49.0, self.gaming(ui, s, a));
        ui.text(x, y + 25.0, st::SECTION, col::TEXT, "Self-tests");
        let checks = self.checks(s);
        let rows: Vec<Vec<_>> = checks.iter().map(|(g, n, r, m, d)| {
            let (t, c) = match r { Some(true) => ("Pass", col::OK), Some(false) => ("Fail", col::FAULT), None => (DASH, col::MUTED) };
            vec![cell(*g, st::CAPTION, col::MUTED), cell(n.as_str(), st::MEDIUM, col::TEXT), cell(t, st::MEDIUM, c), cell(m.as_str(), st::MONO_S, if *r == Some(false) { col::FAULT } else { col::TEXT }), cell(format!("    {d}"), st::BODY, if *r == Some(false) { col::TEXT } else { col::MUTED })]
        }).collect();
        let b = ui.table(x, y + 53.0, w, &[("Group", 0.11, Align::Left), ("Check", 0.24, Align::Left), ("Result", 0.08, Align::Left), ("Measured", 0.11, Align::Right), ("    Detail", 0.46, Align::Left)], 33.0, 37.0, &rows, None, false).1;
        if let Some(i) = checks.iter().position(|c| c.1 == "Windows Firewall" && c.2 == Some(false)) {
            let r = rect(x + w - 65.0, y + 53.0 + 33.0 + i as f32 * 37.0 + 7.0, 49.0, 23.0);
            if ui.button(r, "Fix", Kind::Primary) { self.later(|_| facts::open_firewall(&std::env::current_exe().unwrap_or_default())) }
        }
        let y = b + 24.0;
        ui.c.hline(a.x, y, a.w, col::LINE);
        ui.text(x, y + 27.0, st::SECTION, col::TEXT, "Log viewer");
        if let Some(i) = ui.segments(x + w, y + 24.0, &["All", "Info", "Warning", "Error"], self.level).0 { self.level = i }
        let lines: Vec<&Entry> = self.log.iter().rev().filter(|e| match self.level { 0 => true, 1 => e.level == Level::Info, 2 => e.level == Level::Warning, _ => e.level == Level::Error }).collect();
        let h = (lines.len().max(1) as f32 * 20.0 + 31.0).max(a.h - (y - a.y) - 83.0);
        ui.c.panel(rect(x, y + 59.0, w, h), col::SURFACE, col::LINE);
        if lines.is_empty() { ui.text(x + 16.0, y + 76.0, st::MONO_S, col::MUTED, "No entries."); }
        for (i, e) in lines.iter().enumerate() {
            let ly = y + 75.0 + i as f32 * 20.0;
            if ly < TITLE || ly > ui.c.size.1 as f32 / ui.c.scale { continue }
            let (t, c) = match e.level { Level::Info => ("INFO", col::MUTED), Level::Warning => ("WARN", col::CAUTION), Level::Error => ("ERROR", col::FAULT) };
            let lx = ui.text(x + 16.0, ly, st::MONO_S, col::TEXT, &format!("{}.{:03}", clock(e.time_ms), e.time_ms % 1000)) + 8.0;
            ui.c.text(&format!("[{t}] {}: {}", e.event, e.detail), rect(lx, ly, x + w - 16.0 - lx, 16.0), st::MONO_S, c, Align::Left);
        }
        y + 59.0 + h + 24.0
    }
    fn report(&self, s: &State) -> String {
        let mut o = format!("LAN Remote Host {}\r\n{}\r\n\r\nPC: {}\r\nGraphics: {}\r\n", env!("CARGO_PKG_VERSION"), date(now_ms()), s.pc, self.gpu);
        for d in &self.displays { o += &format!("Display: {} {} x {} at {} Hz\r\n", d.name, d.width, d.height, d.hz) }
        for a in &s.adapters { o += &format!("Adapter: {} {} {}/{}\r\n", a.description, link(a.mbps), a.address, a.prefix) }
        o += "\r\nChecks\r\n";
        for (g, n, r, m, d) in self.checks(s) { o += &format!("{:<9}{n}: {} {m} {d}\r\n", g, match r { Some(true) => "pass", Some(false) => "FAIL", None => "not run" }) }
        if let Some((l, g)) = s.live.as_ref().and_then(|l| Some((l, l.playing.as_ref()?))) {
            o += &format!("\r\n{}\r\n", playing("Gaming Mode", g));
            for (n, v) in game_stages(l) { o += &format!("{n}: half {}, 90 % {}, 95 % {}, 99 % {}, slowest {}\r\n", ms(v[0]), ms(v[1]), ms(v[2]), ms(v[3]), ms(v[4])) }
            for (n, v) in game_facts(l) { o += &format!("{n}: {v}\r\n") }
            o += "Times that involve both devices compare their clocks and are estimates.\r\n";
        }
        o += "\r\nLog\r\n";
        for e in &self.log { o += &format!("{} {:?} {}: {}\r\n", date(e.time_ms) + &clock(e.time_ms)[5..], e.level, e.event, e.detail) }
        o
    }
    fn network_report(&self, s: &State) -> String {
        let Some(t) = &s.tested else { return String::new() };
        let r = &t.result;
        let mut o = format!("LAN Remote network test\r\n{} to {}, {}\r\n\r\nAverage round trip: {}\r\nShortest: {}\r\nLongest: {}\r\nJitter: {}\r\nPackets: {} sent, {} lost ({:.2} %)\r\nInterruptions: {}\r\nThroughput: {} Mbps\r\n\r\nRound trips in ms\r\n",
            s.pc, t.device, date(t.time * 1000), ms(r.average_us), ms(r.min_us), ms(r.max_us), ms(r.jitter_us), r.sent, r.lost, 100.0 * r.lost as f32 / r.sent.max(1) as f32, r.interruptions, r.mbps);
        for p in &t.points { o += &if *p == u32::MAX { "lost\r\n".into() } else { format!("{:.2}\r\n", *p as f32 / 1000.0) } }
        o
    }

    fn settings(&mut self, ui: &mut Ui, s: &State, a: Rect) -> f32 {
        let (x, w, y) = (a.x + 24.0, (a.w - 49.0).min(848.0), a.y);
        let mut n = s.settings.clone();
        let right = x + w - 16.0;
        ui.text(x, y + 25.0, st::SECTION, col::TEXT, "Startup and power");
        let p = y + 53.0;
        ui.c.panel(rect(x, p, w, 154.0), col::SURFACE, col::LINE);
        two(ui, x + 16.0, p + 9.0, "Start with Windows", "Runs in the background after you sign in, ready for the device");
        if ui.toggle(right - 40.0, p + 17.0, self.autostart) { facts::set_autostart(!self.autostart); self.autostart = facts::autostart() }
        ui.c.hline(x + 1.0, p + 53.0, w - 2.0, col::LINE);
        two(ui, x + 16.0, p + 62.0, "Start minimised to tray", "Keep this window closed when Windows starts the host");
        if ui.toggle(right - 40.0, p + 70.0, n.start_minimised) { n.start_minimised = !n.start_minimised }
        ui.c.hline(x + 1.0, p + 106.0, w - 2.0, col::LINE);
        ui.text(x + 16.0, p + 120.0, st::MEDIUM, col::TEXT, "Sleep behaviour during a session");
        let list = ["Keep display and system awake", "Keep the system awake", "Follow the power plan"].map(String::from);
        if let Some(i) = ui.select(rect(right - 260.0, p + 115.0, 260.0, 30.0), &list, n.awake.min(2) as usize) { n.awake = i as u8 }
        let y = p + 154.0;
        ui.text(x, y + 25.0, st::SECTION, col::TEXT, "When the device connects");
        let p = y + 53.0;
        ui.c.panel(rect(x, p, w, 107.0), col::SURFACE, col::LINE);
        two(ui, x + 16.0, p + 9.0, "Fit this display to the device", "Gives the desktop the device's size and text the device can show sharply, and changes both back");
        if ui.toggle(right - 40.0, p + 17.0, n.fit_display) { n.fit_display = !n.fit_display }
        ui.c.hline(x + 1.0, p + 53.0, w - 2.0, col::LINE);
        two(ui, x + 16.0, p + 62.0, "Open this window", "Shows this window on the PC as soon as a device connects");
        if ui.toggle(right - 40.0, p + 70.0, n.show_window) { n.show_window = !n.show_window }
        let y = p + 107.0;
        ui.text(x, y + 25.0, st::SECTION, col::TEXT, "Storage and appearance");
        let p = y + 53.0;
        ui.c.panel(rect(x, p, w, 95.0), col::SURFACE, col::LINE);
        ui.text(x + 16.0, p + 9.0, st::MEDIUM, col::TEXT, "Receive folder");
        ui.c.text(&n.receive_dir.display().to_string(), rect(x + 16.0, p + 33.0, w - 140.0, 16.0), st::MONO_S, col::MUTED, Align::Left);
        if ui.button_right(right, p + 14.0, "Browse", Kind::Plain, true).0 { self.folder(s) }
        ui.c.hline(x + 1.0, p + 57.0, w - 2.0, col::LINE);
        ui.text(x + 16.0, p + 66.0, st::MEDIUM, col::TEXT, "Theme");
        ui.right(right, p + 66.0, st::BODY, col::MUTED, "Engineering dark");
        let y = p + 95.0;
        ui.text(x, y + 25.0, st::SECTION, col::TEXT, "Updates and privacy");
        let p = y + 53.0;
        ui.c.panel(rect(x, p, w, 234.0), col::SURFACE, col::LINE);
        two(ui, x + 16.0, p + 9.0, "Look for updates", "Asks GitHub once an hour for the newest version and sends nothing about you or this PC");
        if ui.toggle(right - 40.0, p + 17.0, n.look_for_updates) { n.look_for_updates = !n.look_for_updates }
        ui.c.hline(x + 1.0, p + 53.0, w - 2.0, col::LINE);
        let u = &s.update;
        let known = match (&u.newer, &u.trouble, u.looked) { (Some(v), ..) => format!("Version {} is ready to install", v.version), _ if u.looking => "Looking".into(), (_, Some(t), _) => format!("GitHub could not be asked: {t}"), (.., Some(t)) => format!("This is the newest version. Asked {}", when(t * 1000)), _ => "Not asked yet".into() };
        two(ui, x + 16.0, p + 62.0, "Newest version", &known);
        if u.newer.is_some() { if ui.button_right(right, p + 64.0, "Update now", Kind::Primary, true).0 { self.open_offer() } } else if ui.button_right(right, p + 64.0, "Look now", Kind::Plain, !u.looking).0 { say(Command::LookForUpdate) }
        let p = p + 107.0;
        ui.c.hline(x + 1.0, p, w - 2.0, col::LINE);
        for (i, (t, v, st)) in [("Telemetry", "None. Nothing leaves the local network.", st::BODY), ("Version and build", concat!("LAN Remote Host ", env!("CARGO_PKG_VERSION"), " (win64)"), st::MONO_S)].into_iter().enumerate() {
            let ry = p + i as f32 * 37.0;
            if i > 0 { ui.c.hline(x + 1.0, ry, w - 2.0, col::LINE) }
            ui.text(x + 16.0, ry + 9.0, st::MEDIUM, col::TEXT, t);
            ui.right(right, ry + 9.0 + (20 - st.1) as f32 / 2.0, st, if i == 1 { col::TEXT } else { col::MUTED }, v);
        }
        let p = p + 74.0;
        ui.c.hline(x + 1.0, p, w - 2.0, col::LINE);
        two(ui, x + 16.0, p + 9.0, "Open source licenses", "LAN Remote is free software under the GNU GPL, version 3, and contains the work of others");
        if ui.button_right(right, p + 11.0, "Show", Kind::Plain, true).0 { self.go(Page::Licenses) }
        if n != s.settings { say(Command::Settings(Box::new(n))) }
        p + 77.0
    }

    fn approval(&mut self, ui: &mut Ui, p: &ApprovalView, w: f32, h: f32) {
        let r = rect(((w - 500.0) / 2.0).round(), ((h - 332.0) / 2.0).round(), 500.0, 332.0);
        ui.c.panel(r, col::SURFACE, col::LINE);
        ui.text(r.x + 25.0, r.y + 17.0, st::SECTION, col::TEXT, "Connection request");
        ui.right(r.right() - 25.0, r.y + 19.0, st::MONO_S, col::CAUTION, &format!("Expires in {} s (of 30 s)", p.seconds_left));
        ui.c.hline(r.x, r.y + 53.0, r.w, col::LINE);
        let x = ui.text(r.x + 25.0, r.y + 79.0, st::BODY, col::TEXT, "Allow ");
        let x = ui.text(x, r.y + 79.0, st::MEDIUM, col::TEXT, &p.name);
        ui.text(x, r.y + 79.0, st::BODY, col::TEXT, " to view and control this PC?");
        let q = rect(r.x + 25.0, r.y + 116.0, 450.0, 128.0);
        ui.facts(q.x, q.y, q.w, &[("Device name", cell(p.name.as_str(), st::MEDIUM, col::TEXT)), ("Address", cell(p.address.as_str(), st::MONO, col::TEXT))]);
        ui.c.panel(rect(q.x, q.y + 74.0, q.w, 54.0), col::BG, col::LINE);
        ui.text(q.x + 17.0, q.y + 84.0, st::CAPTION, col::MUTED, "Key fingerprint");
        ui.text(q.x + 17.0, q.y + 103.0, st::MONO_S, col::TEXT, &p.fingerprint);
        ui.c.hline(r.x, r.y + 268.0, r.w, col::LINE);
        let mut x = r.right() - 25.0;
        for (t, k, a) in [("Allow", Kind::Primary, Answer::Always), ("Allow once", Kind::Plain, Answer::Once), ("Reject", Kind::Plain, Answer::Reject)] {
            let (used, n) = ui.button_right(x, r.y + 285.0, t, k, true);
            if used { say(Command::Answer(a)) }
            x = n;
        }
    }
    fn display(&self, device: &str) -> Option<&Display> {
        self.displays.iter().find(|d| if device.is_empty() { d.primary } else { d.device == device })
    }
}

// ------------------------------------------------------------------------ parts

fn usb_question(ui: &mut Ui, q: &Question, w: f32, h: f32) {
    let r = rect(((w - 500.0) / 2.0).round(), ((h - 312.0) / 2.0).round(), 500.0, 312.0);
    ui.c.panel(r, col::SURFACE, col::LINE);
    ui.text(r.x + 25.0, r.y + 17.0, st::SECTION, col::TEXT, "USB device");
    ui.right(r.right() - 25.0, r.y + 19.0, st::MONO_S, col::CAUTION, &format!("Expires in {} s", q.seconds_left));
    ui.c.hline(r.x, r.y + 53.0, r.w, col::LINE);
    ui.c.wrapped("Use this device on the PC? Say yes only if it is yours: a USB device can also act as a keyboard.", r.x + 25.0, r.y + 72.0, 450.0, st::BODY, col::TEXT);
    ui.facts(r.x + 25.0, r.y + 126.0, 450.0, &[("Device", cell(q.name.as_str(), st::MEDIUM, col::TEXT)), ("Kind", cell(format!("{} ({})", q.category, q.numbers), st::BODY, col::TEXT)), ("Plugged into", cell(q.from.as_str(), st::MEDIUM, col::TEXT))]);
    ui.c.hline(r.x, r.y + 253.0, r.w, col::LINE);
    let mut x = r.right() - 25.0;
    for (t, k, a) in [("Always", Kind::Primary, Answer::Always), ("This time", Kind::Plain, Answer::Once), ("No", Kind::Plain, Answer::Reject)] {
        let (used, n) = ui.button_right(x, r.y + 267.0, t, k, true);
        if used { say(Command::AnswerUsb(q.id, a)) }
        x = n;
    }
}

fn address(s: &State) -> String { s.adapters.first().map_or("No network".into(), |a| a.address.to_string()) }
/// Colour, state and who it is about.
fn status(s: &State) -> (Color, &'static str, String) {
    if let Some(l) = &s.live {
        let (c, t) = if l.silent.is_some() { (col::FAULT, "Not answering") } else if l.fallback.is_some() { (col::CAUTION, "Fallback active") } else if l.stream.is_some() { (col::OK, "Streaming") } else { (col::CAUTION, "Starting") };
        return (c, t, l.name.clone());
    }
    if let Some((n, _)) = &s.missing { return (col::FAULT, "Reconnecting", n.clone()) }
    if let Some(a) = &s.approval { return (col::CAUTION, "Awaiting approval", a.name.clone()) }
    let (c, t) = if s.blocked.is_some() { (col::FAULT, "Not reachable") } else if s.paused { (col::CAUTION, "Paused") } else if s.adapters.is_empty() { (col::FAULT, "No network") } else { (col::OK, "Ready") };
    (c, t, "No client".into())
}
fn halves(a: Rect) -> (f32, f32, f32, f32, f32) {
    let mid = (a.x + a.w / 2.0).floor();
    (a.x + 24.0, mid - a.x - 48.0, mid + 25.0, a.right() - mid - 50.0, mid)
}
fn ui_text(ui: &mut Ui, x: f32, y: f32, s: Style, t: &str) -> f32 { ui.text(x, y, s, col::TEXT, t) }
fn times(minutes: usize, n: usize) -> Vec<(f32, String)> {
    (0..=n).map(|i| { let s = minutes * 60 * (n - i) / n; (i as f32 / n as f32, if s == 0 { "now".into() } else if minutes > 1 { format!("-{}:{:02}", s / 60, s % 60) } else { format!("-{s}s") }) }).collect()
}
fn outline(ui: &mut Ui, r: Rect, c: Color) {
    ui.c.hline(r.x, r.y, r.w, c);
    ui.c.hline(r.x, r.bottom(), r.w, c);
    ui.c.vline(r.x, r.y, r.h, c);
    ui.c.vline(r.right(), r.y, r.h, c);
}
fn dashed(ui: &mut Ui, r: Rect) {
    ui.c.dashes(r.x, r.y, r.w, col::LINE);
    ui.c.dashes(r.x, r.bottom(), r.w, col::LINE);
    let mut y = r.y;
    while y < r.bottom() {
        let h = 3.0f32.min(r.bottom() - y);
        ui.c.vline(r.x, y, h, col::LINE);
        ui.c.vline(r.right(), y, h, col::LINE);
        y += 6.0;
    }
}
fn two(ui: &mut Ui, x: f32, y: f32, a: &str, b: &str) {
    ui.text(x, y, st::MEDIUM, col::TEXT, a);
    ui.text(x, y + 20.0, st::CAPTION, col::MUTED, b);
}
fn nothing(ui: &mut Ui, x: f32, y: f32, w: f32, t: &str) -> f32 {
    ui.c.panel(rect(x, y, w, 74.0), col::SURFACE, col::LINE);
    ui.c.text(t, rect(x + 16.0, y, w - 32.0, 74.0), st::BODY, col::MUTED, Align::Left);
    y + 98.0
}
fn tiles_row(ui: &mut Ui, r: Rect, tiles: &[(&str, String); 6], c: Color, framed: bool) {
    if framed { ui.c.panel(r, col::SURFACE, col::LINE) } else { ui.c.fill(r, col::SURFACE); ui.c.hline(r.x, r.bottom(), r.w, col::LINE) }
    let w = r.w / 6.0;
    let (pad, st, dy) = if framed { (9.0, st::MONO, 9.0) } else { (16.0, st::READOUT_M, 19.0) };
    for (i, (n, v)) in tiles.iter().enumerate() {
        let x = r.x + i as f32 * w;
        if i > 0 { ui.c.vline(x, r.y, r.h, col::LINE) }
        ui.c.text(n, rect(x + pad, r.y + dy, w - pad - 4.0, 16.0), st::CAPTION, col::MUTED, Align::Left);
        ui.c.text(v, rect(x + pad, r.y + dy + if framed { 20.0 } else { 18.0 }, w - pad - 4.0, st.1 as f32), st, c, Align::Left);
    }
}
/// A bordered message with an optional button. Returns its lower edge and whether the button was used.
#[allow(clippy::too_many_arguments)]
fn card(ui: &mut Ui, x: f32, y: f32, w: f32, line: Color, title: &str, text: &str, button: Option<&str>) -> (f32, bool) {
    let lines = (ui.c.width(text, st::LONG) / (w - 70.0)).ceil().max(1.0);
    let h = 58.0 + lines * 22.0 + if button.is_some() { 71.0 } else { 24.0 };
    let r = rect(x, y, w, h);
    ui.c.panel(r, col::SURFACE, line);
    let plain = line == col::LINE;
    if !plain { ui.dot(x + 25.0, y + 31.0, line) }
    ui.text(x + if plain { 25.0 } else { 41.0 }, y + 25.0, st::SECTION, col::TEXT, title);
    ui.c.wrapped(text, x + 25.0, y + 58.0, w - 50.0, st::LONG, col::MUTED);
    let used = button.is_some_and(|b| { let bw = ui.button_width(b); ui.button(rect(x + 25.0, r.bottom() - 55.0, bw, 30.0), b, Kind::Primary) });
    (r.bottom(), used)
}
fn icon(ui: &mut Ui, i: usize, x: f32, y: f32) {
    let c = col::MUTED;
    let b = |ui: &mut Ui, w: f32, h: f32| ui.c.path(&[(x - w, y - h), (x + w, y - h), (x + w, y + h), (x - w, y + h), (x - w, y - h)], 1.5, c);
    match i {
        0 => { b(ui, 8.0, 5.5); ui.c.line((x - 4.0, y + 8.5), (x + 4.0, y + 8.5), 1.5, c) }
        1 => { b(ui, 6.5, 5.0); ui.c.line((x - 3.0, y - 5.0), (x - 3.0, y - 9.0), 1.5, c); ui.c.line((x + 3.0, y - 5.0), (x + 3.0, y - 9.0), 1.5, c) }
        _ => { b(ui, 8.0, 6.0); ui.c.line((x + 4.5, y - 1.0), (x + 4.5, y + 1.0), 1.5, c) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times_read_well() {
        assert_eq!(fit(2560, 1440, 1920, 1200), (1920, 1080));
        assert_eq!(fit(1920, 1080, 2560, 1600), (1920, 1080), "never enlarged");
        assert_eq!((span(6138), bytes(1_420_000_000), bytes(999)), ("01:42:18".into(), "1.42 GB".into(), "999 B".into()));
        assert_eq!((link(1000), link(2500), link(866)), ("1 Gbps".into(), "2.5 Gbps".into(), "866 Mbps".into()));
        assert_eq!(times(1, 4)[0].1, "-60s");
        assert_eq!(times(5, 4)[1].1, "-3:45");
    }

    fn sample(state: u8) -> State {
        use crate::agent::store::*;
        use lanremote_proto::control::*;
        use lanremote_proto::files::Item;
        let busy = state > 0;
        let permissions = Permissions::default();
        let usb = {
            use crate::agent::usb::*;
            let d = |id, name: &str, category: &str, stage| View { id, from: "HONOR Pad 9".into(), name: name.into(), maker: "SanDisk".into(), serial: "4C53".into(), vendor: 0x781, product: 0x5567, usb: 0x210, speed: 3, category: category.into(),
                interfaces: vec![(0, "Mass storage".into(), "81 bulk, 02 bulk".into())], stage, remembered: id == 1, seconds: 340, requests: 48_211, failed: 3, open: 2, received: 1_420_000_000, sent: 66_000_000 };
            UsbView {
                driver: match state { 0 => DriverState::Missing, 3 => DriverState::Old, _ => DriverState::Ready }, version: if state == 3 { "0.9.7.8".into() } else { String::new() },
                devices: if state == 1 { vec![d(1, "SanDisk Ultra", "Storage", Stage::Attached), d(2, "iPhone", "iPhone or iPad", Stage::Attaching)] } else { vec![] },
                allowed: if busy { vec![Allowed { from: [1; 32], vendor: 0x781, product: 0x5567, serial: "4C53".into(), name: "SanDisk Ultra".into(), since: 1_798_700_000, kinds: vec![8] }] } else { vec![] },
                question: (state == 4).then(|| Question { id: 3, from: "HONOR Pad 9".into(), name: "Apple Inc. iPhone".into(), category: "iPhone or iPad".into(), numbers: "05AC:12A8".into(), seconds_left: 31 }),
            }
        };
        let device = |n: u8, name: &str, trusted| Device { key: [n; 32], name: name.into(), model: "HEY2-W09".into(), address: "192.168.1.20".into(), paired: 1_790_000_000, last_seen: 1_798_700_000, trusted, permissions, screen: Screen { width: 2560, height: 1600, hz: 60 },
            history: (0..4).map(|i| PastSession { started: 1_798_700_000 - i * 90_000, seconds: 3600 + i as u32 * 700, rtt_us: 4100, bytes: 9_000_000_000 }).collect() };
        let item = |id, name: &str, outgoing, done, state| Item { id, name: name.into(), outgoing, size: 48_000_000, done, state, bytes_per_second: 12_000_000 };
        let stream = Stream { codec: Codec::Hevc, width: 2560, height: 1440, screen_width: 2560, screen_height: 1440, fps: 60, attention: false, gaming: false };
        State {
            usb, pc: "TEST-PC".into(), fingerprint: "A1B2 C3D4 E5F6 0718 2930 4152 6374 8596".into(), port: CONTROL_PORT, blocked: (state == 3).then(|| "TCP port 52712 is in use by another program".into()),
            adapters: vec![crate::agent::discovery::Adapter { name: "Ethernet".into(), description: "Realtek USB GbE Family Controller".into(), address: [192, 168, 1, 10].into(), prefix: 24, gateway: Some([192, 168, 1, 1].into()), mbps: 1000, wireless: false }],
            paused: false, settings: Settings { profile: if busy { 5 } else { 0 }, ..Settings::default() }, devices: if busy { vec![device(1, "HONOR Pad 9", true), device(2, "Living room tablet", false)] } else { vec![] },
            code: busy.then(|| ("123456".into(), 252)), burned: false, asking: None, fresh: None, update: UpdateView::default(),
            approval: (state == 2).then(|| ApprovalView { name: "HONOR Pad 9".into(), address: "192.168.1.20".into(), fingerprint: "0F1E 2D3C 4B5A 6978 8796 A5B4 C3D2 E1F0".into(), seconds_left: 24 }),
            live: (state == 1 || state == 4).then(|| LiveView { key: [1; 32], name: "HONOR Pad 9".into(), address: "192.168.1.20".into(), seconds: 6138, stream: Some(stream), settings: StreamSettings::default(), screen: Screen { width: 2560, height: 1600, hz: 60 }, host: numbers(0).host, client: numbers(0).client, silent: None, encoder: "HEVC, AMD AMF".into(), fallback: None, decoder: Some("c2.qti.hevc.decoder".into()),
                playing: (state == 4).then(|| "Example Game".into()),
                timing: (state == 4).then(|| (
                    HostTiming { pictures: 119, skipped: 1, bitrate_kbps: 92_000, peak_kbps: 110_000, target_kbps: 128_000, repair_percent: 7, repeated: 3, bridges: 1, starts: 0, capture: [420, 600, 680, 850, 1200], colour: [180, 240, 260, 340, 510], encode: [1840, 2300, 2450, 2920, 3600], send: [120, 190, 210, 300, 480], interval: [8300; 5], input: [90; 5] },
                    ClientTiming { pictures: 119, packets: 9000, lost: 18, network: [1900, 2500, 2800, 3950, 6400], decode: [1450, 1900, 2100, 2650, 3400], display: [820, 1000, 1150, 1400, 1850], total: [6730, 8100, 8900, 10_850, 14_200], response: [11_200, 13_900, 14_600, 17_400, 22_100], ..Default::default() },
                )) }),
            missing: (state == 3).then(|| ("HONOR Pad 9".into(), 12)),
            transfers: if busy { vec![item(1, "Holiday/photo 1.jpg", true, 24_000_000, Progress::Active), item(2, "report.pdf", false, 48_000_000, Progress::Verified), item(3, "film.mkv", true, 9_000_000, Progress::Paused), item(4, "notes.txt", false, 0, Progress::Failed("The disk is full".into()))] } else { vec![] },
            files_connected: busy,
            tested: busy.then(|| crate::agent::host::Tested { time: 1_798_700_000, device: "HONOR Pad 9".into(), result: TestResult { sent: 500, lost: 1, average_us: 4300, min_us: 2100, max_us: 19_000, jitter_us: 900, mbps: 310, interruptions: 0 }, points: (0..250).map(|i| 3000 + (i * 7919) % 4000).collect() }),
        }
    }
    fn numbers(i: u64) -> Sample {
        use lanremote_proto::control::*;
        Sample { time_ms: now_ms() - i * 1000, host: HostStats { fps: 59.8, capture_us: 1900, encode_us: 3700 + (i % 7) as u32 * 90, bitrate_kbps: 41_000, target_kbps: 50_000 },
            client: ClientStats { rtt_us: 4200, jitter_us: 700, packets: 3000, frames: 60, network_us: 3900, decode_us: 12_600, display_us: 20_000 + (i % 5) as u32 * 800, total_us: 43_000, ..Default::default() } }
    }

    #[test]
    fn the_licenses_open_and_close_with_clicks() {
        let mut ui = Ui::new(Canvas::new(1280, 800, 1.0).unwrap());
        let mut app = App::new(Post::nowhere());
        app.news(News::Agent(ToWindow::State(Box::new(sample(0)))));
        fn click(app: &mut App, ui: &mut Ui, on: impl Fn(&Rect) -> bool) {
            app.frame(ui);
            let r = ui.hot.iter().copied().filter(on).max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
            let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            ui.click = Some((at, at));
            app.frame(ui);
            app.frame(ui);
        }
        let back = |r: &Rect| r.h == 30.0 && r.y < TITLE + HEAD;
        app.go(Page::Settings);
        app.frame(&mut ui);
        app.scroll(2000.0);
        click(&mut app, &mut ui, |r| r.h == 30.0 && r.y < 770.0);
        assert!(app.page == Page::Licenses);
        assert_eq!(app.licenses_title(), "Open source licenses");
        click(&mut app, &mut ui, |r| r.h == 37.0 && r.y < 250.0);
        assert!(app.licenses_title().starts_with("AMD AMF"), "{}", app.licenses_title());
        click(&mut app, &mut ui, back);
        assert_eq!(app.licenses_title(), "Open source licenses");
        click(&mut app, &mut ui, back);
        assert!(app.page == Page::Settings);
    }

    /// Draws every page in every state. With OUT set to a folder, the pictures are kept there.
    #[test]
    fn every_page_draws_in_every_state() {
        std::thread::scope(|t| for (state, name, scale) in [(0, "empty", 1.0), (1, "live", 1.0), (2, "asking", 1.0), (3, "fault", 1.0), (1, "large", 1.75), (4, "gaming", 1.0)] {
            t.spawn(move || {
                let (w, h) = ((1280.0 * scale) as i32, (800.0 * scale) as i32);
                let mut ui = Ui::new(Canvas::new(w, h, scale).unwrap());
                let mut app = App::new(Post::nowhere());
                app.news(News::Agent(ToWindow::State(Box::new(sample(state as u8)))));
                if state > 0 {
                    app.news(News::Agent(ToWindow::Samples((0..50).rev().map(numbers).collect())));
                    let entry = |id, level, event: &str, detail: &str| Entry { id, time_ms: now_ms(), level, security: true, event: event.into(), detail: detail.into() };
                    app.news(News::Agent(ToWindow::Log(vec![entry(1, Level::Info, "Device paired", "HONOR Pad 9 (192.168.1.20)"), entry(2, Level::Warning, "Wrong pairing code", "HONOR Pad 9 (192.168.1.20), 2 tries left"), entry(3, Level::Error, "Stream stopped", "the encoder failed (AMF result 1)")])));
                    app.news(News::Network(Some(Profile::Private), state == 1));
                    app.news(News::Ping(Some(2.4)));
                }
                let steps = [(Page::GetApp, "step 3"), (Page::Code, "step 4"), (Page::Ready, "step 5"), (Page::Update, "step 6"), (Page::Install, "step 1")];
                for (page, title) in PAGES.into_iter().chain([(Page::Licenses, "Licenses"), (Page::Licenses, "License")]).chain(steps) {
                    if page == Page::GetApp {
                        // The steps get a window of their own size, once with an answer from GitHub and a device.
                        let mut s = sample(state as u8);
                        s.code = Some(("482917".into(), 200));
                        (s.asking, s.burned) = ((state == 1).then(|| "Pixel 9".into()), state == 3);
                        s.approval = None;
                        s.update.newer = Some(crate::update::Newer::sample());
                        app.news(News::Agent(ToWindow::State(Box::new(s))));
                        app.wiz.fixed = state != 2;
                    }
                    if page == Page::Ready { app.told().fresh = Some("Pixel 9".into()) }
                    let (w, h) = app.size_of(page).map_or((w, h), |(w, h)| ((w * scale) as i32, (h * scale) as i32));
                    if ui.c.size != (w, h) { ui.c.resize(w, h, scale).unwrap() }
                    app.go(page);
                    app.frame(&mut ui);
                    // Settings is long: its end is looked at as well.
                    if page == Page::Settings { app.scroll(2000.0); app.frame(&mut ui); }
                    if title == "License" { app.open_license(Some(1)); app.frame(&mut ui); }
                    let p = ui.c.pixels();
                    let mut colours: Vec<_> = p.iter().step_by(7).map(|c| c & 0xffffff).collect();
                    colours.sort_unstable();
                    colours.dedup();
                    assert!(colours.len() > 20, "{title} is empty");
                    if let Ok(dir) = std::env::var("OUT") {
                        let mut f = format!("P6 {w} {h} 255\n").into_bytes();
                        p.iter().for_each(|c| f.extend([(c >> 16) as u8, (c >> 8) as u8, *c as u8]));
                        std::fs::write(format!("{dir}/{name}-{title}.ppm"), f).unwrap();
                    }
                }
            });
        });
    }
}
