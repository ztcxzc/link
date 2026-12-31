// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The steps from the download to a connected device, and the question whether to update, as drawn in
//! documentation/design/setup. The setup file shows the first step by itself; the others belong to the installed program.

use super::canvas::*;
use super::pages::App;
use super::ui::{Kind, Ui};
use super::{say, News, Post, TITLE};
use crate::setup::{self, Step};
use crate::update::{self, Newer};
use crate::view::*;
use std::f32::consts::TAU;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, ShowWindow, SW_MINIMIZE};

const SIZE: (f32, f32) = (920.0, 640.0);
const DIALOG: (f32, f32) = (480.0, 300.0);
const SIDE: f32 = 64.0;
/// How long a code renews itself on a page nobody looks at.
const PATIENCE: Duration = Duration::from_secs(1800);

#[derive(Clone, Default, PartialEq)]
enum Row {
    #[default]
    Waiting,
    Running,
    Done(String),
    Failed(String),
}

pub struct Wizard {
    /// The window has the size of a step instead of its own.
    pub fixed: bool,
    /// The question about an update lies over a normal page.
    pub offer: bool,
    /// Runs an installer, which ends the rest of the program: the window has to outlive it.
    pub busy: bool,
    /// Where a step was opened from.
    back: Page,
    began: Instant,
    since: Instant,
    /// An older version is installed already.
    before: bool,
    rows: [Row; 3],
    finished: bool,
    declined: bool,
    /// The page has asked for a code and not seen it yet.
    waiting: bool,
    progress: Option<f32>,
    trouble: Option<String>,
}
impl Wizard {
    pub fn new() -> Self {
        let now = Instant::now();
        Self { fixed: false, offer: false, busy: false, back: Page::Dashboard, began: now, since: now, before: false, rows: Default::default(), finished: false, declined: false, waiting: false, progress: None, trouble: None }
    }
}

fn qr() -> &'static (usize, Vec<bool>) {
    static QR: OnceLock<(usize, Vec<bool>)> = OnceLock::new();
    QR.get_or_init(|| {
        let q = qrcodegen::QrCode::encode_text(update::APP, qrcodegen::QrCodeEcc::Low).expect("a short address fits");
        let n = q.size();
        (n as usize, (0..n * n).map(|i| q.get_module(i % n, i / n)).collect())
    })
}

/// Half transparent colours are mixed beforehand, so that overlapping pieces do not add up.
fn mix(a: Color, b: Color, k: f32) -> Color {
    [16, 8, 0].iter().fold(0, |o, s| { let c = |v: u32| (v >> s & 255) as f32; o | ((c(a) * k + c(b) * (1.0 - k)) as u32) << s })
}
fn tick(ui: &mut Ui, x: f32, y: f32) { ui.c.path(&[(x + 3.0, y + 8.5), (x + 6.5, y + 12.0), (x + 13.0, y + 4.5)], 1.75, col::OK) }
fn cross(ui: &mut Ui, x: f32, y: f32) {
    ui.c.line((x + 4.0, y + 4.0), (x + 12.0, y + 12.0), 1.75, col::FAULT);
    ui.c.line((x + 4.0, y + 12.0), (x + 12.0, y + 4.0), 1.75, col::FAULT);
}
/// One turn in 1.2 seconds.
fn spinner(ui: &mut Ui, x: f32, y: f32, t: Duration) {
    let arc = |from: f32, part: f32| -> Vec<(f32, f32)> { (0..=(32.0 * part) as usize).map(|i| { let a = (from + i as f32 / 32.0) * TAU; (x + 8.0 + 6.0 * a.cos(), y + 8.0 + 6.0 * a.sin()) }).collect() };
    ui.c.path(&arc(0.0, 1.0), 1.5, mix(col::ACCENT, col::BG, 0.25));
    ui.c.path(&arc((t.as_millis() % 1200) as f32 / 1200.0, 0.25), 1.5, col::ACCENT);
}

impl App {
    /// For the setup file, which has nothing running behind it yet.
    pub fn setup(post: Post) -> Self {
        let mut a = Self::new(post);
        a.page = Page::Install;
        a.wiz.fixed = true;
        a.wiz.before = setup::installed_exe().is_ok_and(|e| e.exists());
        a
    }
    /// The agent wants a page to be seen. Returns whether the window should come to the front.
    pub fn show(&mut self, p: Option<Page>) -> bool {
        let first = !self.ready();
        let Some(p) = p else { return true };
        if self.wiz.busy { return true }
        if p == Page::Update && !first {
            if self.page == p || self.wiz.offer || self.page.is_step() { return false }
            self.wiz.offer = true;
            return true;
        }
        self.wiz.fixed = p.is_step() && (first || self.wiz.fixed);
        self.enter(p);
        true
    }
    fn enter(&mut self, p: Page) {
        if !self.page.is_step() { self.wiz.back = self.page }
        self.wiz.since = Instant::now();
        self.page = p;
    }
    /// Closes a window that only shows a step, or goes back to where the step was opened.
    fn leave(&mut self) {
        self.wiz.offer = false;
        if self.wiz.fixed { self.later(|h| unsafe { let _ = DestroyWindow(h); }) } else if self.page.is_step() { self.page = self.wiz.back }
    }
    pub fn open_offer(&mut self) { self.wiz.offer = true }
    pub fn open_pairing(&mut self) { self.enter(Page::GetApp) }

    /// The size the window has to have now, unless it is a normal one.
    pub fn size(&self) -> Option<(f32, f32)> {
        self.wiz.fixed.then_some(if self.page == Page::Update { DIALOG } else { SIZE })
    }
    /// Something on the page turns.
    pub fn moving(&self) -> bool {
        match self.page { Page::Code => true, Page::Install => self.wiz.rows.contains(&Row::Running), _ => false }
    }

    pub fn wizard_news(&mut self, n: News) {
        let z = &mut self.wiz;
        match n {
            News::Setup(Step::Allowed) => z.rows = [Row::Running, Row::Waiting, Row::Waiting],
            News::Setup(Step::Declined) => (z.busy, z.declined) = (false, true),
            News::Setup(Step::Copied(r)) => {
                let what = "Restart the PC and open this file again.".to_string();
                match r {
                    Ok(()) => z.rows = [Row::Done("Program installed".into()), Row::Done("Allowed on your home network".into()), Row::Running],
                    Err(true) => (z.rows, z.busy) = ([Row::Done("Program installed".into()), Row::Failed("Windows Firewall did not accept the rule. Try again, or look whether another firewall is in charge.".into()), Row::Waiting], false),
                    Err(false) => (z.rows, z.busy) = ([Row::Failed(what), Row::Waiting, Row::Waiting], false),
                }
            }
            News::Setup(Step::Encoder(name)) => z.rows[2] = Row::Done(name.map_or("No video chip found, the processor does its work".into(), |n| format!("Video encoder found: {n}"))),
            News::Setup(Step::Running) => (z.finished, z.busy) = (true, false),
            News::Fetching(Ok(p)) => z.progress = Some(p),
            News::Fetching(Err(e)) => (z.progress, z.trouble, z.busy) = (None, Some(e), false),
            _ => {}
        }
    }

    /// Draws a step. `s` is missing while there is only the setup file.
    pub fn step(&mut self, ui: &mut Ui, s: Option<&State>, w: f32, h: f32) {
        if self.page == Page::Update {
            ui.c.fill(rect(0.0, 0.0, w, h), col::SURFACE);
            return self.offer(ui, s, rect(0.0, 0.0, w, h));
        }
        ui.c.fill(rect(0.0, 0.0, w, h), col::BG);
        if self.wiz.fixed { self.caption(ui, w) }
        // In a normal window the step keeps its size and stands in the middle.
        let o = if self.wiz.fixed { (0.0, 0.0) } else { (((w - SIZE.0) / 2.0).round().max(0.0), ((h - SIZE.1) / 2.0).round().max(0.0)) };
        let at = |x: f32, y: f32| (o.0 + x, o.1 + y);
        let on = match self.page { Page::Install => 0, Page::GetApp => 1, _ => 2 };
        for (i, t) in ["Install", "Get the app", "Type the code"].into_iter().enumerate() {
            let (x, y) = at(SIDE + 152.0 * i as f32, 76.0);
            ui.c.fill(rect(x, y, 120.0, 2.0), if i <= on { col::ACCENT } else { col::LINE });
            ui.text(x, y + 10.0, st::MEDIUM, if i <= on { col::TEXT } else { col::MUTED }, t);
        }
        match (self.page, s) {
            (Page::Install, _) => self.installing(ui, at),
            (Page::GetApp, _) => self.get_app(ui, at),
            (Page::Code, Some(s)) => self.type_code(ui, s, at),
            (_, Some(s)) => self.connected(ui, s, at),
            _ => {}
        }
    }
    fn caption(&mut self, ui: &mut Ui, w: f32) {
        ui.c.fill(rect(0.0, 0.0, w, TITLE), col::SURFACE);
        ui.c.hline(0.0, TITLE, w, col::LINE);
        ui.text(16.0, 8.0, st::MEDIUM, col::TEXT, "LAN Remote");
        for i in 0..2 {
            let r = rect(w - 44.0 * (2 - i) as f32, 0.0, 44.0, TITLE);
            let (used, over, _) = ui.control(r);
            if over { ui.c.fill(r, col::RAISED) }
            let (x, y, c) = (r.x + 22.0, 18.0, if over { col::TEXT } else { col::MUTED });
            if i == 0 { ui.c.line((x - 5.0, y), (x + 5.0, y), 1.25, c) } else { ui.c.line((x - 4.5, y - 4.5), (x + 4.5, y + 4.5), 1.25, c); ui.c.line((x - 4.5, y + 4.5), (x + 4.5, y - 4.5), 1.25, c) }
            if used && i == 0 { self.later(|h| unsafe { let _ = ShowWindow(h, SW_MINIMIZE); }) }
            if used && i == 1 && !self.wiz.busy {
                if self.page == Page::Code { say(Command::CancelCode) }
                self.later(|h| unsafe { let _ = DestroyWindow(h); })
            }
        }
    }
    fn title(ui: &mut Ui, (x, y): (f32, f32), t: &str) { ui.text(x, y, st::STEP, col::TEXT, t); }
    /// The one button of a step; Enter does the same.
    fn main(ui: &mut Ui, (x, y): (f32, f32), t: &str) -> bool {
        let w = (ui.c.width(t, st::ACTION) + 48.0).max(180.0);
        let enter = ui.key && ui.focus.is_none();
        ui.button(rect(x - w, y, w, 44.0), t, Kind::Primary) || enter
    }

    fn installing(&mut self, ui: &mut Ui, at: impl Fn(f32, f32) -> (f32, f32)) {
        let fresh = self.wiz.rows == [Row::Waiting, Row::Waiting, Row::Waiting];
        let failed = self.wiz.rows.iter().any(|r| matches!(r, Row::Failed(_)));
        if fresh {
            Self::title(ui, at(SIDE, 162.0), if self.wiz.before { "Update LAN Remote" } else { "Install LAN Remote" });
            let (x, y) = at(SIDE, 220.0);
            ui.c.wrapped(if self.wiz.before { "Your devices and settings stay. A running session ends." } else { "See and control this PC from your Android phone or tablet." }, x, y, 560.0, st::TEXT, col::MUTED);
            let mb = std::env::current_exe().and_then(std::fs::metadata).map_or(0, |m| m.len());
            let lines = [
                (if self.wiz.declined { "Windows did not get your permission. Nothing was changed." } else { "Windows asks for permission once." }, if self.wiz.declined { col::CAUTION } else { col::MUTED }),
                ("Only devices you pair, on your home network, can connect. They also reach the lock screen and permission prompts.", col::MUTED),
                (&format!("Version {}, {:.0} MB", env!("CARGO_PKG_VERSION"), mb as f64 / 1e6), col::MUTED),
            ];
            let mut y = 510.0;
            for (t, c) in lines { let (x, yy) = at(SIDE, y); y += ui.c.wrapped(t, x, yy, 440.0, st::LONG, c).max(22.0) }
        } else {
            Self::title(ui, at(SIDE, 162.0), if self.wiz.finished { "LAN Remote is up to date" } else if self.wiz.before { "Updating" } else { "Installing" });
            for (i, (r, t)) in self.wiz.rows.iter().zip(["Installing the program", "Allowing it on your home network", "Looking for the video encoder"]).enumerate() {
                let (x, y) = at(SIDE, 341.0 + 48.0 * i as f32);
                let (t, c) = match r {
                    Row::Waiting => (t, col::MUTED),
                    Row::Running => { spinner(ui, x, y + 4.0, self.wiz.began.elapsed()); (t, col::MUTED) }
                    Row::Done(t) => { tick(ui, x, y + 4.0); (t.as_str(), col::TEXT) }
                    Row::Failed(why) => { cross(ui, x, y + 4.0); ui.text(x + 32.0, y + 24.0, st::LONG, col::MUTED, why); (["The program could not be installed", "The network is still closed", t][i], col::TEXT) }
                };
                ui.text(x + 32.0, y - 1.0, st::TEXT, c, t);
            }
        }
        let button = if fresh { if self.wiz.before { "Update" } else { "Install" } } else if failed { "Try again" } else if self.wiz.finished { "Finish" } else { return };
        if !Self::main(ui, at(SIZE.0 - SIDE, 554.0), button) || self.wiz.busy { return }
        if self.wiz.finished { return self.leave() }
        (self.wiz.busy, self.wiz.declined) = (true, false);
        let post = self.post();
        self.later(move |h| { let h = h.0 as isize; std::thread::spawn(move || setup::install(h, |s| post.send(News::Setup(s)))); });
    }
    fn get_app(&mut self, ui: &mut Ui, at: impl Fn(f32, f32) -> (f32, f32)) {
        Self::title(ui, at(SIDE, 162.0), "Get the app on your Android");
        let (x, y) = at(SIDE, 239.0);
        ui.c.panel(rect(x, y, 280.0, 280.0), 0xFFFFFF, 0xFFFFFF);
        // Whole pixels per module, with the white margin that cameras need.
        let (n, dark) = qr();
        let k = ui.c.scale;
        let m = (280.0 * k / (n + 8) as f32).floor().max(1.0);
        let (x0, y0) = ((x * k + (280.0 * k - m * *n as f32) / 2.0).round(), (y * k + (280.0 * k - m * *n as f32) / 2.0).round());
        for (i, _) in dark.iter().enumerate().filter(|(_, d)| **d) {
            ui.c.fill(rect((x0 + m * (i % n) as f32) / k, (y0 + m * (i / n) as f32) / k, m / k, m / k), 0);
        }
        for (i, t) in ["Point your camera at the code", "Allow the installation", "Open LAN Remote"].into_iter().enumerate() {
            let (x, y) = at(392.0, 308.0 + 58.0 * i as f32);
            ui.text(x, y, st::TEXT, col::MUTED, &format!("{}", i + 1));
            ui.text(x + 26.0, y, st::TEXT, col::TEXT, t);
        }
        if !self.wiz.fixed && Self::quiet(ui, at(SIDE - 16.0, 554.0), "Back", false) { return self.leave() }
        if Self::main(ui, at(SIZE.0 - SIDE, 554.0), "I have it") {
            self.wiz.waiting = true;
            say(Command::NewCode);
            self.enter(Page::Code);
        }
    }
    fn quiet(ui: &mut Ui, (x, y): (f32, f32), t: &str, right: bool) -> bool {
        let w = ui.c.width(t, st::ACTION) + 32.0;
        let r = rect(if right { x - w } else { x }, y, w, 44.0);
        let (used, over, _) = ui.control(r);
        ui.c.text(t, r, st::ACTION, if over { col::TEXT } else { col::MUTED }, Align::Center);
        used
    }
    fn type_code(&mut self, ui: &mut Ui, s: &State, at: impl Fn(f32, f32) -> (f32, f32)) {
        if s.code.is_some() { self.wiz.waiting = false }
        if s.fresh.is_some() && !self.wiz.waiting { self.page = Page::Ready; return self.connected(ui, s, at) }
        let old = self.wiz.since.elapsed() > PATIENCE;
        if s.code.as_ref().is_none_or(|c| c.1 == 0) && !s.burned && !old && !self.wiz.waiting && !s.paused {
            self.wiz.waiting = true;
            say(Command::RenewCode);
        }
        Self::title(ui, at(SIDE, 162.0), if s.burned { "Three wrong codes" } else { "Type this code on your Android" });
        let (cx, y) = at(SIZE.0 / 2.0, 306.0);
        let below = if let (Some((c, _)), false) = (&s.code, s.burned) {
            let half = ui.c.width(&c[..3], st::CODE);
            ui.text(cx - 20.0 - half, y, st::CODE, col::TEXT, &c[..3]);
            ui.text(cx + 20.0, y, st::CODE, col::TEXT, &c[3..]);
            match &s.asking { Some(who) => format!("{who} wants to connect to {}.", s.pc), None => format!("Open LAN Remote and tap {}.", s.pc) }
        } else if s.paused { "Connections are paused on this PC.".into() }
        else if s.burned { "If that was you, make a new code. If not, somebody on your network tried to connect.".into() }
        else { String::new() };
        ui.c.text(&below, rect(cx - 396.0, y + 120.0, 792.0, 26.0), st::TEXT, col::MUTED, Align::Center);
        let (x, y) = at(SIDE, 568.0);
        if s.burned || old && s.code.is_none() {
            if Self::main(ui, at(SIZE.0 - SIDE, 554.0), "New code") { self.wiz.waiting = true; self.wiz.since = Instant::now(); say(Command::NewCode) }
            if Self::quiet(ui, at(SIDE - 16.0, 554.0), "Later", false) { self.leave() }
            return;
        }
        spinner(ui, x, y, self.wiz.began.elapsed());
        ui.text(x + 28.0, y - 3.0, st::LONG, col::MUTED, "Waiting for your Android");
        if Self::quiet(ui, at(SIZE.0 - SIDE + 16.0, 554.0), "Later", true) { say(Command::CancelCode); self.leave() }
    }
    fn connected(&mut self, ui: &mut Ui, s: &State, at: impl Fn(f32, f32) -> (f32, f32)) {
        Self::title(ui, at(SIDE, 162.0), "You are ready");
        let (x, y) = at(SIDE, 224.0);
        tick(ui, x, y + 5.0);
        let x = ui.text(x + 26.0, y, st::TEXT, col::TEXT, &format!("{} is connected.", s.fresh.as_deref().unwrap_or("Your Android")));
        ui.text(x + 5.0, y, st::TEXT, col::MUTED, "From now on, just open the app.");
        if Self::main(ui, at(SIZE.0 - SIDE, 554.0), "Finish") { self.leave() }
    }

    /// "Version x is ready", in a window of its own or over a page.
    pub fn offer(&mut self, ui: &mut Ui, s: Option<&State>, r: Rect) {
        let r = rect(r.x + ((r.w - DIALOG.0) / 2.0).round(), r.y + ((r.h - DIALOG.1) / 2.0).round(), DIALOG.0, DIALOG.1);
        ui.c.panel(r, col::SURFACE, col::LINE);
        let Some(n) = s.and_then(|s| s.update.newer.clone()) else { return self.leave() };
        let (x, right, y) = (r.x + 33.0, r.right() - 33.0, r.bottom() - 69.0);
        let title = if self.wiz.trouble.is_some() { "The update did not work".into() } else if self.wiz.busy { format!("Updating to {}", n.version) } else { format!("Version {} is ready", n.version) };
        ui.text(x, r.y + 33.0, st::PAGE, col::TEXT, &title);
        if let (true, None) = (self.wiz.busy, &self.wiz.trouble) {
            let p = self.wiz.progress.unwrap_or(0.0);
            ui.c.fill(rect(x, r.y + 94.0, right - x, 2.0), col::LINE);
            ui.c.fill(rect(x, r.y + 94.0, (right - x) * p, 2.0), col::ACCENT);
            ui.text(x, r.y + 108.0, st::LONG, col::MUTED, if p < 1.0 { "Downloading" } else { "Windows asks for your permission" });
            return;
        }
        match &self.wiz.trouble {
            Some(t) => { ui.c.wrapped(t, x, r.y + 77.0, right - x, st::LONG, col::MUTED); }
            None => for (i, l) in n.notes.iter().enumerate() { ui.c.text(l, rect(x, r.y + 77.0 + 22.0 * i as f32, right - x, 22.0), st::LONG, col::MUTED, Align::Left) },
        }
        let go = if self.wiz.trouble.is_some() { "Try again" } else { "Update now" };
        let (gw, lw) = (ui.c.width(go, st::CHOICE) + 34.0, ui.c.width("Later", st::CHOICE) + 34.0);
        let later = ui.button(rect(right - gw - 12.0 - lw, y, lw, 36.0), "Later", Kind::Plain);
        let enter = ui.key && ui.focus.is_none();
        if ui.button(rect(right - gw, y, gw, 36.0), go, Kind::Primary) || enter { return self.update(n) }
        if later { self.wiz.trouble = None; say(Command::Later); self.leave() }
    }
    fn update(&mut self, n: Newer) {
        (self.wiz.busy, self.wiz.trouble, self.wiz.progress) = (true, None, Some(0.0));
        let post = self.post();
        self.later(move |h| {
            let h = h.0 as isize;
            std::thread::spawn(move || {
                let r = update::fetch(&n, |p| post.send(News::Fetching(Ok(p)))).and_then(|f| { post.send(News::Fetching(Ok(1.0))); setup::update(h, f) });
                post.send(match r { Ok(()) => News::Finished, Err(e) => News::Fetching(Err(e)) });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_leads_to_the_app() {
        let (n, m) = qr();
        assert!(*n >= 21 && m.len() == n * n && m[0] && m[n - 1] && m[n * (n - 1)] && !m[n * n - 1], "three corners are marked");
        assert!((280 / (n + 8)) >= 5, "modules are large enough for a camera");
    }
}
