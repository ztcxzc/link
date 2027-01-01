// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The agent's main loop: tray icon, clipboard, announcements, and the window's other end.

use super::discovery::{adapters, announce, Mdns};
use super::host::{bind, locked, pc_name, Host, Look};
use super::store::Store;
use crate::ipc;
use crate::update::{self, Updates};
use crate::view::*;
use lanremote_proto::beacon::Beacon;
use lanremote_proto::files::Transfers;
use lanremote_proto::secure::fingerprint;
use lanremote_proto::CONTROL_PORT;
use std::process::{ChildStdin, Command as Process, Stdio};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TRAY: u32 = WM_APP + 1;
const CHANGED: u32 = WM_APP + 2;
const PASTE: u32 = WM_APP + 3;
const OPEN: u32 = WM_APP + 4;
const QUIT: u32 = WM_APP + 5;
pub const CLASS: PCWSTR = w!("LanRemoteAgent");
const BEACON_MS: u32 = 3000;
/// Enter on the tray icon; missing from the bindings.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

struct Agent {
    host: Arc<Host>,
    files: Arc<Transfers>,
    id: [u8; 8],
    port: u16,
    blocked: Option<String>,
    window: Mutex<Option<Window>>,
    /// Set when the window's picture of things is out of date.
    dirty: (Mutex<bool>, Condvar),
    /// Text from the tablet on its way to the clipboard, and the text last exchanged either way.
    updates: Mutex<Updates>,
    incoming: Mutex<Option<String>>,
    exchanged: Mutex<String>,
}
struct Window {
    to: ChildStdin,
    pid: u32,
    seen_log: u32,
    seen_sample: u64,
}

static AGENT: OnceLock<Agent> = OnceLock::new();
static HWND_: AtomicIsize = AtomicIsize::new(0);
static LIVE: AtomicBool = AtomicBool::new(false);

fn hwnd() -> HWND {
    HWND(HWND_.load(Relaxed) as *mut _)
}
fn post(m: u32, w: usize) {
    if HWND_.load(Relaxed) != 0 {
        unsafe { let _ = PostMessageW(Some(hwnd()), m, WPARAM(w), LPARAM(0)); }
    }
}

pub fn run(background: bool) {
    unsafe {
        let _only = CreateMutexW(None, false, w!("Local\\LanRemoteAgent"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Starting it again means: show me the window.
            if let Ok(h) = FindWindowW(CLASS, None) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let _ = PostMessageW(Some(h), OPEN, WPARAM(0), LPARAM(0));
            }
            return;
        }
    }
    let (store, warning) = match Store::open(&Store::default_path()) {
        Ok(s) => s,
        Err(e) => return complain(&format!("The settings in {} cannot be opened:\n{e}", Store::default_path().display())),
    };
    let settings = store.settings().clone();
    let me = store.identity().public;
    let (folder, known) = (store.folder().to_path_buf(), !store.devices().is_empty());
    let exe = std::env::current_exe().unwrap_or_default();
    let files = Arc::new(Transfers::new(settings.receive_dir.clone(), Box::new(|| post(CHANGED, 0))));
    let mut host = Host::new(store, exe);
    host.notify = Box::new(|look| post(CHANGED, look as usize));
    host.clipboard_in = Box::new(|t| {
        if let Some(a) = AGENT.get() {
            *locked(&a.incoming) = Some(t);
            post(PASTE, 0);
        }
    });
    let f = files.clone();
    host.files_in = Box::new(move |l| {
        let s = l.socket;
        let _ = f.run(l.rx, l.tx, || { let _ = s.shutdown(std::net::Shutdown::Both); });
    });
    let host = Arc::new(host);
    let (listener, blocked) = match bind(CONTROL_PORT) {
        Ok(l) => (Some(l), None),
        Err(e) => (None, Some(format!("TCP port {CONTROL_PORT} is in use by another program: {e}"))),
    };
    if let Some(w) = warning {
        host.note(super::host::Level::Warning, "Saved data", w);
    }
    if let Some(b) = &blocked {
        host.note(super::host::Level::Error, "Not reachable", b.clone());
    }
    // When signing in, the PC has enough to do at first. A session in the meantime goes by what its encoders do then.
    let h = host.clone();
    let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(move || {
        // A device that connects by itself is often here before that, and then its session comes first.
        loop {
            std::thread::sleep(std::time::Duration::from_secs(20));
            if locked(&h.live).is_none() { return h.probe() }
        }
    });
    let agent = Agent {
        host: host.clone(), files, id: Beacon::id_of(&me), port: CONTROL_PORT, blocked, window: Mutex::default(), dirty: Default::default(),
        updates: Mutex::new(Updates::new(&folder)), incoming: Mutex::default(), exchanged: Mutex::default(),
    };
    let _ = AGENT.set(agent);
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        // A normal but never shown window; message-only ones miss broadcasts such as TaskbarCreated.
        let Ok(h) = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!("LAN Remote"), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None) else { return };
        HWND_.store(h.0 as isize, Relaxed);
        icon(NIM_ADD, None);
        let _ = AddClipboardFormatListener(h);
        SetTimer(Some(h), 1, BEACON_MS, None);
    }
    if let Some(l) = listener {
        let _ = thread::Builder::new().stack_size(64 << 10).spawn(move || host.listen(l));
    }
    let _ = thread::Builder::new().stack_size(128 << 10).spawn(feed);
    let mut mdns = Announcer::default();
    mdns.tick();
    let because = |w: &str| std::env::args().any(|a| a == w);
    let version = env!("CARGO_PKG_VERSION");
    if because("--welcome") && !known {
        open(Some(Page::GetApp));
    } else if because("--welcome") || because("--updated") {
        update::tidy();
        unsafe { icon(NIM_MODIFY, Some((&format!("LAN Remote {version} is ready"), "Open the app on your Android to use this PC."))) };
    } else if !background || !settings.start_minimised {
        open(if known { None } else { Some(Page::GetApp) });
    }
    unsafe {
        let (a, mut idle) = (AGENT.get().unwrap(), 0u32);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.message == WM_TIMER && m.hwnd == hwnd() && m.wParam.0 == 1 {
                mdns.tick();
                a.host.tick();
                updates(a);
                rest(a, &mut idle);
            }
            DispatchMessageW(&m);
        }
        if m.wParam.0 == 1 { a.host.close() } else { a.host.end_session() }
        if let Some(w) = locked(&a.window).as_mut() {
            let _ = ipc::send(&mut w.to, &ToWindow::Close);
        }
        icon(NIM_DELETE, None);
    }
    AGENT.get().unwrap().host.usb.end(None, lanremote_proto::usb::Why::Stopped);
    // Gives the worker a moment to release keys and say goodbye to the tablet.
    let t = Instant::now();
    while locked(&AGENT.get().unwrap().host.live).is_some() && t.elapsed() < Duration::from_secs(3) {
        thread::sleep(Duration::from_millis(20));
    }
    AGENT.get().unwrap().host.leave_display();
}

/// Once there has been nothing to do for a while, hands memory that waiting does not need back to
/// Windows. It comes back by itself, page by page, when used.
unsafe fn rest(a: &Agent, idle: &mut u32) {
    if locked(&a.host.live).is_some() || locked(&a.window).is_some() || a.files.connected() || a.host.usb.busy() {
        *idle = 0;
        return;
    }
    *idle = idle.saturating_add(1);
    if *idle == 5 {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Asks GitHub when it is time, and shows a newer version when nobody is in the middle of something.
fn updates(a: &'static Agent) {
    let on = locked(&a.host.store).settings().look_for_updates;
    let mut u = locked(&a.updates);
    if u.due(on) {
        let _ = thread::Builder::new().stack_size(64 << 10).spawn(move || {
            let r = update::look();
            locked(&a.updates).heard(r, super::store::unix_now());
            changed(a);
        });
    }
    let free = !LIVE.load(Relaxed) && unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_ACCEPTS_NOTIFICATIONS || s == QUNS_QUIET_TIME || s == QUNS_APP);
    if free && u.offer(super::store::unix_now()) {
        drop(u);
        open(Some(Page::Update));
    }
}

pub fn complain(text: &str) {
    let t: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe { MessageBoxW(None, PCWSTR(t.as_ptr()), w!("LAN Remote"), MB_ICONERROR) };
}

/// Keeps both ways of being found up to date with the network.
#[derive(Default)]
struct Announcer {
    mdns: Option<Mdns>,
    addresses: Vec<std::net::Ipv4Addr>,
}
impl Announcer {
    fn tick(&mut self) {
        let a = AGENT.get().unwrap();
        let on = !a.host.paused.load(Relaxed) && a.blocked.is_none();
        let now: Vec<_> = if on { adapters().iter().map(|a| a.address).collect() } else { vec![] };
        if now != self.addresses {
            self.mdns = None;
            if on {
                self.mdns = Mdns::register(&pc_name(), &a.id.map(|x| format!("{x:02x}")).concat(), a.port);
            }
            self.addresses = now;
            changed(a);
        }
        if on {
            announce(&Beacon { id: a.id, name: pc_name(), port: a.port, busy: LIVE.load(Relaxed) });
        }
    }
}

// -------------------------------------------------------------------- tray

fn wide<const N: usize>(s: &str) -> [u16; N] {
    let mut b = [0; N];
    s.encode_utf16().take(N - 1).enumerate().for_each(|(i, c)| b[i] = c);
    b
}
unsafe fn icon(what: NOTIFY_ICON_MESSAGE, message: Option<(&str, &str)>) {
    let live = AGENT.get().and_then(|a| locked(&a.host.live).as_ref().map(|l| l.name.clone()));
    let paused = AGENT.get().is_some_and(|a| a.host.paused.load(Relaxed));
    let tip = match &live { Some(n) => format!("LAN Remote: {n} is connected"), None if paused => "LAN Remote: not accepting connections".into(), None => "LAN Remote: ready".into() };
    let module = GetModuleHandleW(None).unwrap_or_default();
    let id = if live.is_some() { 2 } else { 1 };
    let mut size = GetSystemMetrics(SM_CXSMICON);
    if size == 0 { size = 16 }
    let mut n = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd(), uID: 1, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP, uCallbackMessage: TRAY,
        hIcon: LoadImageW(Some(module.into()), PCWSTR(id as *const u16), IMAGE_ICON, size, size, LR_SHARED).map(|h| HICON(h.0)).unwrap_or_default(),
        szTip: wide(&tip), ..Default::default()
    };
    if let Some((title, text)) = message {
        n.uFlags |= NIF_INFO;
        n.szInfoTitle = wide(title);
        n.szInfo = wide(text);
        n.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
    }
    let _ = Shell_NotifyIconW(what, &n);
    if what == NIM_ADD {
        n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &n);
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    static RESTART: OnceLock<u32> = OnceLock::new();
    if m == *RESTART.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated"))) {
        icon(NIM_ADD, None); // Explorer was restarted and has forgotten the icon
        return LRESULT(0);
    }
    let Some(a) = AGENT.get() else { return DefWindowProcW(h, m, wp, lp) };
    match m {
        WM_CLOSE => PostQuitMessage(1), // an update is about to replace this program
        QUIT => PostQuitMessage(0),
        TRAY => match lp.0 as u32 & 0xffff {
            NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONDBLCLK | NIN_BALLOONUSERCLICK => open(None),
            WM_CONTEXTMENU => {
                let (x, y) = (wp.0 as i16 as i32, (wp.0 >> 16) as i16 as i32);
                match super::menu::show(h, x, y, locked(&a.host.live).as_ref().map(|l| (l.name.clone(), l.since.elapsed().as_secs())), a.host.paused.load(Relaxed)) {
                    1 => open(None),
                    2 => a.host.end_session(),
                    3 => command(a, Command::Pause(!a.host.paused.load(Relaxed))),
                    4 => PostQuitMessage(0),
                    _ => {}
                }
            }
            _ => {}
        },
        CHANGED => {
            let live = locked(&a.host.live).as_ref().filter(|l| l.stream.is_some()).map(|l| l.name.clone());
            let before = LIVE.swap(live.is_some(), Relaxed);
            if live.is_some() != before {
                let limit = locked(&a.host.store).settings().file_limit as u64 * 1_000_000;
                a.files.set_limit(if live.is_some() { limit } else { 0 });
                match &live {
                    Some(n) => icon(NIM_MODIFY, Some((&format!("{n} is connected"), "It can see and control this PC. Right-click the LAN Remote icon to end the session."))),
                    None => icon(NIM_MODIFY, None),
                }
                if let (Some(_), Some(t)) = (&live, read_clipboard(h)) {
                    *locked(&a.exchanged) = t; // what was there before is not news to the tablet
                }
            }
            if wp.0 == Look::Code as usize { open(Some(Page::Code)) }
            else if wp.0 == Look::Window as usize || live.is_some() && !before && locked(&a.host.store).settings().show_window { open(None) }
            changed(a);
        }
        OPEN => open(None),
        WM_CLIPBOARDUPDATE => {
            if LIVE.load(Relaxed) {
                if let Some(t) = read_clipboard(h).filter(|t| !t.is_empty()) {
                    let mut last = locked(&a.exchanged);
                    if *last != t {
                        *last = t.clone();
                        drop(last);
                        let host = a.host.clone();
                        // The network may block; the tray must not.
                        let _ = thread::Builder::new().stack_size(64 << 10).spawn(move || host.clipboard_out(t));
                    }
                }
            }
        }
        PASTE => {
            if let Some(t) = locked(&a.incoming).take() {
                *locked(&a.exchanged) = t.clone();
                write_clipboard(h, &t);
            }
        }
        // Shutting down or signing out: the tablet should hear it from us.
        WM_ENDSESSION if wp.0 != 0 => a.host.close(),
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

// -------------------------------------------------------------------- clipboard

const TEXT: u32 = 13; // CF_UNICODETEXT

unsafe fn read_clipboard(h: HWND) -> Option<String> {
    // Password managers mark what must not leave the PC.
    if IsClipboardFormatAvailable(RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"))).is_ok() || IsClipboardFormatAvailable(TEXT).is_err() {
        return None;
    }
    open_clipboard(h)?;
    let r = (|| {
        let g = HGLOBAL(GetClipboardData(TEXT).ok()?.0);
        let p = GlobalLock(g) as *const u16;
        if p.is_null() {
            return None;
        }
        let s = std::slice::from_raw_parts(p, GlobalSize(g) / 2);
        let s = String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())]);
        let _ = GlobalUnlock(g);
        Some(s)
    })();
    let _ = CloseClipboard();
    r.filter(|s| s.len() <= lanremote_proto::control::MAX_CLIPBOARD)
}
unsafe fn write_clipboard(h: HWND, t: &str) {
    if open_clipboard(h).is_none() {
        return;
    }
    let t: Vec<u16> = t.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().chain([0]).collect();
    let _ = EmptyClipboard();
    if let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, t.len() * 2) {
        let p = GlobalLock(g) as *mut u16;
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(t.as_ptr(), p, t.len());
            let _ = GlobalUnlock(g);
            let _ = SetClipboardData(TEXT, Some(HANDLE(g.0))); // now owned by Windows
        }
    }
    let _ = CloseClipboard();
}
/// Another program may hold it for a moment.
unsafe fn open_clipboard(h: HWND) -> Option<()> {
    (0..10).any(|i| {
        if i > 0 { thread::sleep(Duration::from_millis(5)) }
        OpenClipboard(Some(h)).is_ok()
    }).then_some(())
}

// -------------------------------------------------------------------- window

fn open(page: Option<Page>) {
    use std::os::windows::process::CommandExt;
    let a = AGENT.get().unwrap();
    let mut w = locked(&a.window);
    if let Some(x) = w.as_mut() {
        unsafe { let _ = AllowSetForegroundWindow(x.pid); }
        if ipc::send(&mut x.to, &ToWindow::Show(page)).is_ok() {
            return;
        }
        *w = None;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let Ok(mut child) = Process::new(exe).arg("--window").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn() else { return };
    let pid = child.id();
    unsafe { let _ = AllowSetForegroundWindow(pid); }
    let (mut to, mut from) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    if page.is_some() {
        let _ = ipc::send(&mut to, &ToWindow::Show(page));
    }
    *w = Some(Window { to, pid, seen_log: 0, seen_sample: 0 });
    drop(w);
    changed(a);
    let _ = thread::Builder::new().stack_size(128 << 10).spawn(move || {
        while let Ok(c) = ipc::recv::<Command>(&mut from) {
            command(a, c);
        }
        let mut w = locked(&a.window);
        if w.as_ref().is_some_and(|x| x.pid == pid) {
            *w = None;
        }
        drop(w);
        let _ = child.wait();
    });
}

fn changed(a: &Agent) {
    *locked(&a.dirty.0) = true;
    a.dirty.1.notify_one();
}

fn state(a: &Agent) -> State {
    let h = &a.host;
    let live = locked(&h.live).as_ref().map(|l| LiveView {
        key: l.key, name: l.name.clone(), address: l.address.to_string(), seconds: l.since.elapsed().as_secs() as u32, stream: l.stream, settings: l.settings, screen: l.screen,
        host: l.host, client: l.client, silent: l.silent_since.map(|t| t.elapsed().as_secs() as u32), fallback: l.fallback.clone(), encoder: l.encoder.clone(),
        playing: l.playing.clone(), timing: l.timing, decoder: l.stream.and_then(|s| l.gaming.as_ref()?.decoders.iter().find(|d| d.codec == s.codec).map(|d| d.name.clone())),
    });
    let approval = locked(&h.approval).as_ref().map(|p| ApprovalView {
        name: p.name.clone(), address: p.address.clone(), fingerprint: fingerprint(&p.key),
        seconds_left: super::host::APPROVAL_LIFE.saturating_sub(p.since.elapsed()).as_secs() as u32,
    });
    let missing = if live.is_some() { None } else { h.missing() };
    let (settings, devices, me) = {
        let s = locked(&h.store);
        (s.settings().clone(), s.devices().to_vec(), s.identity().public)
    };
    let (asking, burned) = h.invited();
    let update = { let u = locked(&a.updates); UpdateView { newer: u.newer.clone(), looking: u.looking, looked: u.looked, trouble: u.trouble.clone() } };
    State {
        asking, burned, update, fresh: locked(&h.fresh).clone(),
        pc: pc_name(), fingerprint: fingerprint(&me), port: a.port, blocked: a.blocked.clone(), adapters: adapters(), paused: h.paused.load(Relaxed),
        missing: missing.and_then(|(k, t)| devices.iter().find(|d| d.key == k).map(|d| (d.name.clone(), t.as_secs() as u32))),
        settings, devices, code: h.code(), approval, live, transfers: a.files.items(), files_connected: a.files.connected(), tested: locked(&h.tested).clone(), usb: h.usb.view(),
    }
}

/// Sends the window what changed, at most ten times per second. Sleeps while there is no window.
fn feed() {
    let a = AGENT.get().unwrap();
    loop {
        let open = locked(&a.window).is_some();
        let g = locked(&a.dirty.0);
        // Clocks and countdowns on the pages need a new state each second.
        let wait = if open { Duration::from_secs(1) } else { Duration::from_secs(3600) };
        let (mut g, _) = a.dirty.1.wait_timeout_while(g, wait, |d| !*d).unwrap_or_else(|e| e.into_inner());
        *g = false;
        drop(g);
        if locked(&a.window).is_none() {
            continue;
        }
        let s = state(a);
        let log: Vec<_> = locked(&a.host.log).iter().cloned().collect();
        let samples: Vec<_> = locked(&a.host.samples).iter().copied().collect();
        {
            let mut w = locked(&a.window);
            let Some(x) = w.as_mut() else { continue };
            let log: Vec<_> = log.into_iter().filter(|e| e.id > x.seen_log).collect();
            let samples: Vec<_> = samples.into_iter().filter(|e| e.time_ms > x.seen_sample).collect();
            x.seen_log = log.last().map_or(x.seen_log, |e| e.id);
            x.seen_sample = samples.last().map_or(x.seen_sample, |e| e.time_ms);
            let ok = (log.is_empty() || ipc::send(&mut x.to, &ToWindow::Log(log)).is_ok())
                && (samples.is_empty() || ipc::send(&mut x.to, &ToWindow::Samples(samples)).is_ok())
                && ipc::send(&mut x.to, &ToWindow::State(Box::new(s))).is_ok();
            if !ok {
                *w = None;
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn command(a: &'static Agent, c: Command) {
    let h = &a.host;
    match c {
        Command::NewCode => { h.new_code(); }
        Command::RenewCode => { h.renew_code(); }
        Command::LookForUpdate => { locked(&a.updates).ask(); updates(a); }
        Command::Later => locked(&a.updates).postpone(super::store::unix_now()),
        Command::CancelCode => h.cancel_code(),
        Command::Answer(x) => h.answer(x),
        Command::AnswerUsb(id, x) => h.usb.answer(id, x),
        Command::EndUsb(id) => h.usb.disconnect(id),
        Command::RevokeUsb(x) => h.usb.revoke(h, &x),
        Command::EndSession => h.end_session(),
        Command::Pause(p) => {
            h.paused.store(p, Relaxed);
            if p { h.end_session(); h.usb.end(None, lanremote_proto::usb::Why::Stopped) }
            h.security(super::host::Level::Info, if p { "Paused" } else { "Accepting connections" }, "");
            unsafe { icon(NIM_MODIFY, None) };
        }
        Command::Forget(k) => h.forget(&k),
        Command::Permissions(k, p) => {
            let _ = locked(&h.store).update(&k, |d| d.permissions = p);
            // They are fixed for the length of a session, so a running one has to start again.
            if locked(&h.live).as_ref().is_some_and(|l| l.key == k && l.permissions != p) {
                h.end_session();
            }
        }
        Command::Settings(s) => {
            a.files.set_folder(s.receive_dir.clone());
            a.files.set_limit(if LIVE.load(Relaxed) { s.file_limit as u64 * 1_000_000 } else { 0 });
            if let Err(e) = locked(&h.store).set_settings(*s) {
                h.note(super::host::Level::Error, "Settings", format!("could not be saved: {e}"));
            }
            h.refresh();
        }
        Command::Send(paths) => {
            for p in paths {
                if let Err(e) = a.files.send_path(&p) {
                    h.note(super::host::Level::Warning, "File transfer", format!("{} cannot be read: {e}", p.display()));
                }
            }
        }
        Command::PauseFile(i) => a.files.pause(i),
        Command::ResumeFile(i) => a.files.resume(i),
        Command::CancelFile(i) => a.files.cancel(i),
        Command::ClearFiles => a.files.clear_finished(),
        Command::RunTest => { h.ask_for_test(); }
        Command::Quit => post(QUIT, 0),
    }
    changed(a);
}
