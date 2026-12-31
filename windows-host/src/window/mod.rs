// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The host's window: a process of its own that ends when the window is closed.

mod canvas;
mod facts;
mod licenses;
mod pages;
mod ui;
mod wizard;

pub use licenses::TEXT as LICENSES;
use crate::ipc;
use crate::view::*;
use canvas::Canvas;
use pages::App;
use std::cell::RefCell;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;
use ui::Ui;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const NEWS: u32 = WM_APP + 1;
pub const TITLE: f32 = 36.0;

/// Results of things that take a while, and messages from the agent.
pub enum News {
    Agent(ToWindow),
    Gone,
    Test(crate::stream::selftest::Finding),
    TestsDone,
    Ping(Option<f32>),
    Load(f32, f32),
    Network(Option<facts::Profile>, bool),
    Locks(bool),
    Setup(crate::setup::Step),
    Fetching(std::result::Result<f32, String>),
    /// The new version runs.
    Finished,
}

/// The window has a size of its own instead of the user's.
static FIXED: AtomicBool = AtomicBool::new(false);
const TURN: usize = 7;

/// Lets any thread hand something to the window.
#[derive(Clone)]
pub struct Post(Sender<News>, isize);
impl Post {
    #[cfg(test)]
    pub fn nowhere() -> Self { Self(channel().0, 0) }
    pub fn send(&self, n: News) {
        if self.0.send(n).is_ok() {
            unsafe { let _ = PostMessageW(Some(HWND(self.1 as *mut _)), NEWS, WPARAM(0), LPARAM(0)); }
        }
    }
}

struct Main {
    ui: Ui,
    app: App,
    news: Receiver<News>,
    tracking: bool,
    over: Option<usize>,
    size: Option<(f32, f32)>,
    /// The window stays hidden until there is something to see.
    shown: bool,
}
thread_local!(static MAIN: RefCell<Option<Main>> = const { RefCell::new(None) });

pub fn run() { open(false) }
/// The window of the setup file, which nothing stands behind.
pub fn setup() { open(true) }

fn open(setup: bool) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let module = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: class_name(setup), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: LoadIconW(Some(module.into()), PCWSTR(1 as *const u16)).unwrap_or_default(), ..Default::default()
        };
        RegisterClassW(&class);
        let Ok(h) = CreateWindowExW(WS_EX_ACCEPTFILES, class_name(setup), if setup { w!("LAN Remote") } else { w!("LAN Remote Host") }, WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 1280, 800, None, None, Some(module.into()), None) else { return };
        let dpi = GetDpiForWindow(h);
        let scale = dpi as f32 / 96.0;
        // As drawn, or as much of that as the screen has room for.
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
        let (rw, rh) = (mi.rcWork.right - mi.rcWork.left, mi.rcWork.bottom - mi.rcWork.top);
        let (w, hh) = (((1280.0 * scale) as i32).min(rw), ((800.0 * scale) as i32).min(rh));
        let _ = SetWindowPos(h, None, mi.rcWork.left + (rw - w) / 2, mi.rcWork.top + (rh - hh) / 2, w, hh, SWP_NOZORDER | SWP_FRAMECHANGED);
        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, (&dark as *const BOOL).cast(), 4);
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cyTopHeight: 1, ..Default::default() }); // keeps the shadow
        let c = match Canvas::new(w, hh, scale) {
            Ok(c) => c,
            Err(e) => return crate::agent::run::complain(&format!("The window cannot be drawn: {}", e.message())),
        };
        let (tx, rx) = channel();
        let post = Post(tx, h.0 as isize);
        MAIN.with(|m| *m.borrow_mut() = Some(Main { ui: Ui::new(c), app: if setup { App::setup(post.clone()) } else { App::new(post.clone()) }, news: rx, tracking: false, over: None, size: None, shown: false }));
        if setup { let _ = PostMessageW(Some(h), NEWS, WPARAM(0), LPARAM(0)); } else {
        std::thread::spawn(move || {
            while let Ok(m) = ipc::recv::<ToWindow>(&mut io::stdin().lock()) {
                post.send(News::Agent(m));
            }
            post.send(News::Gone);
        });
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

pub fn class_name(setup: bool) -> PCWSTR { if setup { w!("LanRemoteSetup") } else { w!("LanRemoteWindow") } }

/// Gives the window the size of a step, or back its own, in the middle of the screen.
unsafe fn resize(h: HWND, to: Option<(f32, f32)>) {
    let s = GetDpiForWindow(h) as f32 / 96.0;
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
    let (rw, rh) = (mi.rcWork.right - mi.rcWork.left, mi.rcWork.bottom - mi.rcWork.top);
    let (w, hh) = to.unwrap_or((1280.0, 800.0));
    let (w, hh) = (((w * s).round() as i32).min(rw), ((hh * s).round() as i32).min(rh));
    FIXED.store(to.is_some(), Relaxed);
    let free = (WS_THICKFRAME | WS_MAXIMIZEBOX).0 as isize;
    let style = GetWindowLongPtrW(h, GWL_STYLE);
    SetWindowLongPtrW(h, GWL_STYLE, if to.is_some() { style & !free } else { style | free });
    let _ = SetWindowPos(h, None, mi.rcWork.left + (rw - w) / 2, mi.rcWork.top + (rh - hh) / 2, w, hh, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
}

pub fn say(c: Command) {
    let _ = ipc::send(&mut io::stdout().lock(), &c);
}

fn show(h: HWND) {
    unsafe {
        let _ = ShowWindow(h, if IsIconic(h).as_bool() { SW_RESTORE } else { SW_SHOW });
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            // Opened because a tablet connected: Windows then keeps the focus where it was and leaves the window behind the others.
            for z in [HWND_TOPMOST, HWND_NOTOPMOST] { let _ = SetWindowPos(h, Some(z), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
        }
    }
}
fn repaint(h: HWND) {
    unsafe { let _ = InvalidateRect(Some(h), None, false); }
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pos = |lp: LPARAM| (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    match m {
        // The whole window is ours; the title bar is drawn like everything else.
        WM_NCCALCSIZE if wp.0 != 0 => {
            if IsZoomed(h).as_bool() {
                let dpi = GetDpiForWindow(h);
                let (bx, by) = (GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi), GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi));
                let p = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                p.rgrc[0].left += bx; p.rgrc[0].right -= bx; p.rgrc[0].top += by; p.rgrc[0].bottom -= by;
            }
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            let (x, y) = pos(lp);
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            let s = GetDpiForWindow(h) as f32 / 96.0;
            let b = (6.0 * s) as i32;
            if !IsZoomed(h).as_bool() && !FIXED.load(Relaxed) {
                let (l, t, rr, bb) = (x < r.left + b, y < r.top + b, x >= r.right - b, y >= r.bottom - b);
                let hit = match (l, t, rr, bb) { (true, true, ..) => HTTOPLEFT, (_, true, true, _) => HTTOPRIGHT, (true, _, _, true) => HTBOTTOMLEFT, (_, _, true, true) => HTBOTTOMRIGHT, (true, ..) => HTLEFT, (_, true, ..) => HTTOP, (_, _, true, _) => HTRIGHT, (_, _, _, true) => HTBOTTOM, _ => 0 };
                if hit != 0 { return LRESULT(hit as isize) }
            }
            if FIXED.load(Relaxed) {
                // The small dialog has no title bar but can be moved by its upper part.
                let small = ((r.bottom - r.top) as f32) / s < 400.0;
                return LRESULT(if (y - r.top) as f32 / s < if small { 64.0 } else { TITLE } && (small || ((r.right - x) as f32) / s > 88.0) { HTCAPTION } else { HTCLIENT } as isize);
            }
            return LRESULT(if (y - r.top) as f32 / s < TITLE && ((r.right - x) as f32) / s > 144.0 { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCACTIVATE => return DefWindowProcW(h, m, wp, LPARAM(-1)), // no classic frame
        WM_GETMINMAXINFO if !FIXED.load(Relaxed) => {
            let s = GetDpiForWindow(h) as f32 / 96.0;
            let i = &mut *(lp.0 as *mut MINMAXINFO);
            i.ptMinTrackSize = POINT { x: (1000.0 * s) as i32, y: (560.0 * s) as i32 };
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TURN => { let _ = KillTimer(Some(h), TURN); repaint(h); return LRESULT(0) }
        WM_DESTROY => { PostQuitMessage(0); return LRESULT(0) }
        _ => {}
    }
    let mut after: Option<Box<dyn FnOnce()>> = None;
    let handled = MAIN.with(|cell| {
        // Windows calls back into this function from some calls; those messages need nothing of ours.
        let Ok(mut g) = cell.try_borrow_mut() else { return false };
        let Some(me) = g.as_mut() else { return false };
        let s = me.ui.c.scale;
        let at = |lp: LPARAM| { let (x, y) = pos(lp); ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s) };
        match m {
            WM_PAINT => {
                let mut p = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut p);
                if me.app.ready() {
                    let mut frames = 0;
                    while me.app.frame(&mut me.ui) && frames < 3 { frames += 1 }
                    me.ui.c.show(dc);
                    let (hot, mouse) = (&me.ui.hot, me.ui.mouse);
                    me.over = hot.iter().rposition(|r| r.has(mouse));
                }
                let _ = EndPaint(h, &p);
                if me.app.ready() && me.app.moving() { SetTimer(Some(h), TURN, 33, None); }
                let (f, size) = (me.app.later.take(), me.app.size());
                let other = me.size != size;
                me.size = size;
                if f.is_some() || other { after = Some(Box::new(move || { if other { resize(h, size) } if let Some(f) = f { f(h) } })) }
            }
            WM_SIZE if wp.0 != SIZE_MINIMIZED as usize => {
                let (w, hh) = (lp.0 as i32 & 0xffff, (lp.0 >> 16) as i32 & 0xffff);
                if (w, hh) != me.ui.c.size { let _ = me.ui.c.resize(w, hh, s); }
                repaint(h);
            }
            WM_DPICHANGED => {
                let r = *(lp.0 as *const RECT);
                me.ui.c.scale = (wp.0 & 0xffff) as f32 / 96.0;
                let n = me.ui.c.scale;
                let _ = me.ui.c.resize(r.right - r.left, r.bottom - r.top, n);
                after = Some(Box::new(move || { let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE); repaint(h) }));
            }
            WM_MOUSEMOVE => {
                me.ui.mouse = at(lp);
                if !me.tracking {
                    me.tracking = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 }).is_ok();
                }
                let over = me.ui.hot.iter().rposition(|r| r.has(me.ui.mouse));
                if over != me.over || me.ui.down.is_some() || me.app.follows_mouse() { repaint(h) }
            }
            WM_MOUSELEAVE => { me.tracking = false; me.ui.mouse = (-1.0, -1.0); repaint(h) }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => { SetCapture(h); me.ui.mouse = at(lp); me.ui.down = Some(at(lp)); me.ui.focus = None; repaint(h) }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                if let Some(d) = me.ui.down.take() { me.ui.click = Some((d, at(lp))) }
                repaint(h);
            }
            WM_CAPTURECHANGED => me.ui.down = None,
            WM_MOUSEWHEEL => { me.app.scroll(-((wp.0 >> 16) as i16 as f32) / 120.0 * 60.0); repaint(h) }
            WM_KEYDOWN => {
                match VIRTUAL_KEY(wp.0 as u16) {
                    VK_TAB => me.ui.tab(GetKeyState(VK_SHIFT.0 as i32) < 0),
                    VK_RETURN | VK_SPACE => me.ui.key = true,
                    VK_ESCAPE => me.ui.popup = None,
                    VK_NEXT => me.app.scroll(400.0),
                    VK_PRIOR => me.app.scroll(-400.0),
                    _ => return false,
                }
                repaint(h);
            }
            WM_DROPFILES => {
                let d = HDROP(wp.0 as *mut _);
                let n = DragQueryFileW(d, u32::MAX, None);
                let paths: Vec<PathBuf> = (0..n).map(|i| {
                    let mut b = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
                    let l = DragQueryFileW(d, i, Some(&mut b)) as usize;
                    use std::os::windows::ffi::OsStringExt;
                    PathBuf::from(std::ffi::OsString::from_wide(&b[..l]))
                }).collect();
                DragFinish(d);
                me.app.dropped(paths);
                repaint(h);
            }
            NEWS => {
                let (mut front, mut close) = (false, false);
                while let Ok(n) = me.news.try_recv() {
                    match n {
                        News::Agent(ToWindow::Show(p)) => front |= me.app.show(p),
                        News::Agent(ToWindow::Close) | News::Gone => close = !me.app.wiz.busy,
                        News::Finished => close = true,
                        n => front |= me.app.news(n),
                    }
                }
                let (ready, size) = (me.app.ready(), me.app.size());
                let other = ready && me.size != size;
                if other { me.size = size }
                let first = ready && !me.shown;
                me.shown |= ready;
                after = Some(Box::new(move || {
                    if close { let _ = DestroyWindow(h); return }
                    if other { resize(h, size) }
                    if first || ready && front { show(h) }
                    repaint(h);
                }));
            }
            _ => return false,
        }
        true
    });
    if let Some(f) = after { f() }
    if handled { LRESULT(0) } else { DefWindowProcW(h, m, wp, lp) }
}

/// Runs something later, repeatedly, until it says stop.
pub fn every(t: Duration, mut f: impl FnMut() -> bool + Send + 'static) {
    std::thread::spawn(move || while f() { std::thread::sleep(t) });
}
/// The normal Windows dialogs.
pub fn pick(h: HWND, folder: bool, many: bool) -> Vec<PathBuf> {
    unsafe {
        (|| -> Result<Vec<PathBuf>> {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let mut o = d.GetOptions()? | FOS_FORCEFILESYSTEM;
            if folder { o |= FOS_PICKFOLDERS }
            if many { o |= FOS_ALLOWMULTISELECT }
            d.SetOptions(o)?;
            d.Show(Some(h))?;
            let r = d.GetResults()?;
            (0..r.GetCount()?).map(|i| {
                let p = r.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0.cast()));
                Ok(PathBuf::from(s))
            }).collect()
        })().unwrap_or_default()
    }
}
pub fn save_text(h: HWND, name: &str, text: &str) {
    unsafe {
        let _ = (|| -> Result<()> {
            let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            let n: Vec<u16> = name.encode_utf16().chain([0]).collect();
            d.SetFileName(PCWSTR(n.as_ptr()))?;
            d.Show(Some(h))?;
            let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0.cast()));
            if let Err(e) = std::fs::write(&path, text) { crate::agent::run::complain(&format!("{path} cannot be written: {e}")) }
            Ok(())
        })();
    }
}
