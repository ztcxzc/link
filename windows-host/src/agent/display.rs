// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Gives the PC's display the tablet's shape while the tablet is connected, and puts it back afterwards.
//!
//! The change is never saved in Windows, so a restart undoes it too. A small note on disk lets the
//! next start undo it after a crash.
//!
//! Monitors rarely offer the tablet's exact size. AMD's driver can add it; the desktop then has the
//! tablet's pixels one to one, and the monitor keeps its usual signal, scaled by the graphics chip.

use lanremote_proto::control::Screen;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use windows::core::PCWSTR;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub w: u32,
    pub h: u32,
    pub hz: u32,
}

fn same_shape(a: (u32, u32), b: (u32, u32)) -> bool {
    let r = |(w, h): (u32, u32)| w as f32 / h.max(1) as f32;
    (r(a) / r(b) - 1.0).abs() < 0.01
}

/// The sharpest mode with the tablet's shape, or `None` if the display has it already or cannot.
pub fn choose(modes: &[Mode], now: Mode, tablet: (u32, u32)) -> Option<Mode> {
    let (long, short) = (tablet.0.max(tablet.1), tablet.0.min(tablet.1));
    if short == 0 {
        return None;
    }
    let tablet = if now.h > now.w { (short, long) } else { (long, short) };
    if same_shape((now.w, now.h), tablet) {
        return None;
    }
    modes.iter().copied()
        // A smoother or finer picture than the tablet can show has no use, a jerky or tiny one neither.
        .filter(|m| same_shape((m.w, m.h), tablet) && m.w <= tablet.0 && m.w.min(m.h) >= 720 && m.hz >= now.hz.min(59) && m.hz <= now.hz)
        .max_by_key(|m| (m.w * m.h, m.hz))
}

/// The tablet's own size, if the display could use it but does not offer it.
fn missing(modes: &[Mode], now: Mode, tablet: (u32, u32)) -> Option<Mode> {
    let m = Mode { w: tablet.0.max(tablet.1), h: tablet.0.min(tablet.1), hz: now.hz };
    // A much smaller display would only get a picture nobody can read there.
    let useful = m.h > 0 && now.w > now.h && m.w <= now.w * 3 / 2 && m.h <= now.h * 3 / 2;
    (useful && (now.w, now.h) != (m.w, m.h) && !modes.iter().any(|x| (x.w, x.h) == (m.w, m.h) && x.hz >= now.hz.min(59))).then_some(m)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn ptr(name: &[u16]) -> PCWSTR {
    if name.len() < 2 { PCWSTR::null() } else { PCWSTR(name.as_ptr()) }
}
fn read(name: &[u16], which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut d = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe { EnumDisplaySettingsW(ptr(name), which, &mut d) }.as_bool().then_some(d)
}
/// "W H HZ", as in the note.
fn parse(s: &str) -> Option<Mode> {
    let mut n = s.split(' ').map(|x| x.parse().ok());
    Some(Mode { w: n.next()??, h: n.next()??, hz: n.next()?? })
}
fn offered(name: &[u16]) -> Vec<Mode> {
    (0..).map_while(|i| read(name, ENUM_DISPLAY_SETTINGS_MODE(i))).map(|d| mode(&d)).collect()
}
fn mode(d: &DEVMODEW) -> Mode {
    Mode { w: d.dmPelsWidth, h: d.dmPelsHeight, hz: d.dmDisplayFrequency }
}

extern "C" {
    fn lr_display_size(on: i32, w: i32, h: i32, hz: i32, now_w: i32, now_h: i32) -> i32;
}
/// The process that talks to AMD's driver: --display-size add|remove W H HZ [present W H].
pub fn size_step() -> ExitCode {
    let a: Vec<_> = std::env::args().skip(2).collect();
    let n = |i: usize| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(0);
    let ok = unsafe { lr_display_size((a.first().map(String::as_str) == Some("add")) as i32, n(1), n(2), n(3), n(4), n(5)) } != 0;
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
fn size(args: &[String]) -> bool {
    use std::os::windows::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else { return false };
    std::process::Command::new(exe).arg("--display-size").args(args).creation_flags(0x0800_0000).status().is_ok_and(|s| s.success())
}
const ADDED: &str = "display.added";
/// Removes the sizes this program has added to the driver. For the uninstaller, which ends right after.
pub fn remove_added(folder: &Path) {
    let note = folder.join(ADDED);
    for l in std::fs::read_to_string(&note).unwrap_or_default().lines() {
        if let Some(m) = parse(l) {
            unsafe { lr_display_size(0, m.w as i32, m.h as i32, m.hz as i32, 0, 0) };
        }
    }
    let _ = std::fs::remove_file(note);
}

/// Gives the desktop another size without touching the signal the monitor gets.
fn resize(name: &[u16], w: u32, h: u32) -> bool {
    unsafe {
        let (mut np, mut nm) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS {
            return false;
        }
        let (mut p, mut m) = (vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize]);
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, p.as_mut_ptr(), &mut nm, m.as_mut_ptr(), None) != ERROR_SUCCESS {
            return false;
        }
        (p.truncate(np as usize), m.truncate(nm as usize));
        let wanted = p.iter().find_map(|p| {
            let i = p.sourceInfo.Anonymous.modeInfoIdx as usize;
            let at = m.get(i)?.Anonymous.sourceMode.position;
            let mut d = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            d.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size: size_of_val(&d) as u32, adapterId: p.sourceInfo.adapterId, id: p.sourceInfo.id };
            let same = DisplayConfigGetDeviceInfo(&mut d.header) == 0 && d.viewGdiDeviceName.iter().zip(name).take_while(|(_, n)| **n != 0).all(|(a, b)| a == b);
            // An empty name stands for the main display, which is always at the origin.
            (if name.len() < 2 { (at.x, at.y) == (0, 0) } else { same }).then_some(i)
        });
        let Some(i) = wanted else { return false };
        (m[i].Anonymous.sourceMode.width, m[i].Anonymous.sourceMode.height) = (w, h);
        let exact = SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG;
        SetDisplayConfig(Some(&p), Some(&m), exact) == 0 || SetDisplayConfig(Some(&p), Some(&m), exact | SDC_ALLOW_CHANGES) == 0
    }
}

/// ClearType draws the edges of letters in colours that video cannot carry; plain grey edges survive.
fn plain_text(on: bool) -> bool {
    let mut now = 0u32;
    let (from, to) = if on { (FE_FONTSMOOTHINGCLEARTYPE, FE_FONTSMOOTHINGSTANDARD) } else { (FE_FONTSMOOTHINGSTANDARD, FE_FONTSMOOTHINGCLEARTYPE) };
    unsafe {
        let none = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        if SystemParametersInfoW(SPI_GETFONTSMOOTHINGTYPE, 0, Some((&mut now as *mut u32).cast()), none).is_err() || now != from {
            return false;
        }
        // Not saved, so signing out undoes it. Telling all windows can take a while if one of them hangs.
        if SystemParametersInfoW(SPI_SETFONTSMOOTHINGTYPE, 0, Some(to as usize as *mut _), none).is_err() {
            return false;
        }
    }
    let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(|| unsafe {
        let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, windows::Win32::Foundation::WPARAM(SPI_SETFONTSMOOTHINGTYPE.0 as usize), windows::Win32::Foundation::LPARAM(0), SMTO_ABORTIFHUNG, 1000, None);
        let _ = RedrawWindow(None, None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
    });
    true
}

pub struct Fitter {
    /// Text smoothing was changed; the note is there for the next start.
    text: PathBuf,
    folder: PathBuf,
    /// The driver was asked for the tablet's size and refused.
    refused: bool,
    note: PathBuf,
    /// The display we changed, and what it showed before.
    changed: Option<(Vec<u16>, Option<Mode>)>,
}

impl Fitter {
    /// Undoes what an earlier run could not.
    pub fn new(folder: &Path) -> Self {
        let mut f = Self { note: folder.join("display.changed"), changed: None, text: folder.join("text.changed"), folder: folder.into(), refused: false };
        if f.text.exists() {
            f.text(false);
        }
        if let Ok(n) = std::fs::read_to_string(&f.note) {
            let mut l = n.lines();
            f.changed = Some((wide(l.next().unwrap_or_default()), l.next().and_then(parse)));
            f.restore();
        }
        f
    }
    fn text(&mut self, plain: bool) {
        if plain {
            if plain_text(true) { let _ = std::fs::write(&self.text, ""); }
        } else if self.text.exists() {
            plain_text(false);
            let _ = std::fs::remove_file(&self.text);
        }
    }
    /// Returns what the display was changed to, `Ok(None)` if it can stay as it is.
    pub fn fit(&mut self, display: &str, tablet: Screen) -> Result<Option<Mode>, String> {
        let mut name = wide(display);
        // Like the capture, falls back to the main display if the chosen one is gone.
        let now = read(&name, ENUM_CURRENT_SETTINGS).or_else(|| { name = wide(""); read(&name, ENUM_CURRENT_SETTINGS) }).ok_or("the display cannot be read")?;
        self.text(true);
        let mut modes = offered(&name);
        let size = (tablet.width as u32, tablet.height as u32);
        // Judged by the owner's own size: the present one may be for a device that has been unfolded since.
        let base = self.changed.as_ref().and_then(|c| c.1).unwrap_or(mode(&now));
        if let Some(m) = missing(&modes, base, size).filter(|_| !self.refused) {
            let list = [m.w, m.h, m.hz, now.dmPelsWidth, now.dmPelsHeight].map(|n| n.to_string());
            self.refused = !self::size(&["add".to_string()].into_iter().chain(list.iter().cloned()).collect::<Vec<_>>());
            if !self.refused {
                let note = self.folder.join(ADDED);
                let _ = std::fs::write(&note, std::fs::read_to_string(&note).unwrap_or_default() + &list[..3].join(" ") + "\n");
                // Windows learns of the new size a moment later.
                for _ in 0..20 {
                    modes = offered(&name);
                    if modes.contains(&m) { break }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
        let Some(m) = choose(&modes, mode(&now), size) else {
            let fits = same_shape((now.dmPelsWidth.max(now.dmPelsHeight), now.dmPelsWidth.min(now.dmPelsHeight)), (size.0.max(size.1).max(1), size.0.min(size.1).max(1)));
            // Better the owner's own shape than that of another screen.
            if !fits && self.changed.is_some() { self.restore(); self.text(true); }
            return if fits { Ok(None) } else { Err("this display offers no size with the device's shape".into()) };
        };
        let mut d = now;
        (d.dmPelsWidth, d.dmPelsHeight, d.dmDisplayFrequency) = (m.w, m.h, m.hz);
        d.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
        // The size before the first change is the owner's own.
        let own = self.changed.as_ref().map_or(Some(mode(&now)), |c| c.1);
        let _ = std::fs::write(&self.note, own.map_or(display.to_string(), |o| format!("{display}\n{} {} {}", o.w, o.h, o.hz)));
        let r = if resize(&name, m.w, m.h) { DISP_CHANGE_SUCCESSFUL } else { unsafe { ChangeDisplaySettingsExW(ptr(&name), Some(&d), None, CDS_TYPE(0), None) } };
        if r != DISP_CHANGE_SUCCESSFUL {
            if self.changed.is_none() {
                let _ = std::fs::remove_file(&self.note);
            }
            return Err(format!("Windows refused {} x {} (code {})", m.w, m.h, r.0));
        }
        self.changed = Some((name, own));
        Ok(Some(m))
    }
    /// Back to the owner's own size. Does nothing if nothing was changed.
    pub fn restore(&mut self) -> bool {
        self.text(false);
        let Some((name, own)) = self.changed.take() else { return false };
        unsafe { ChangeDisplaySettingsExW(ptr(&name), None, None, CDS_TYPE(0), None) };
        // What Windows has saved is normally the same, but the driver sometimes saves what it finds.
        if let (Some(own), Some(mut d)) = (own, read(&name, ENUM_CURRENT_SETTINGS)) {
            if mode(&d) != own {
                (d.dmPelsWidth, d.dmPelsHeight, d.dmDisplayFrequency) = (own.w, own.h, own.hz);
                d.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
                unsafe { ChangeDisplaySettingsExW(ptr(&name), Some(&d), None, CDS_UPDATEREGISTRY, None) };
            }
        }
        let _ = std::fs::remove_file(&self.note);
        true
    }
    pub fn active(&self) -> bool {
        self.changed.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(w: u32, h: u32, hz: u32) -> Mode {
        Mode { w, h, hz }
    }
    /// What the ROG Ally's external monitor really offers, shortened.
    fn monitor() -> Vec<Mode> {
        vec![m(3840, 2160, 60), m(2560, 1440, 60), m(2560, 1440, 120), m(2048, 1536, 30), m(1920, 1200, 60), m(1920, 1200, 120), m(1920, 1080, 120), m(1680, 1050, 120), m(1280, 800, 120)]
    }
    const PAD: (u32, u32) = (2560, 1600);

    #[test]
    fn picks_the_sharpest_size_with_the_tablets_shape() {
        assert_eq!(choose(&monitor(), m(2560, 1440, 120), PAD), Some(m(1920, 1200, 120)));
        assert_eq!(choose(&monitor(), m(2560, 1440, 60), PAD), Some(m(1920, 1200, 60)));
        let mut more = monitor();
        more.push(m(2560, 1600, 120));
        assert_eq!(choose(&more, m(2560, 1440, 120), PAD), Some(m(2560, 1600, 120)));
    }
    #[test]
    fn leaves_a_display_alone_that_fits_or_cannot() {
        assert_eq!(choose(&monitor(), m(1920, 1200, 120), PAD), None);
        assert_eq!(choose(&[m(2560, 1440, 120), m(1920, 1080, 120)], m(2560, 1440, 120), PAD), None);
        assert_eq!(choose(&monitor(), m(2560, 1440, 120), (0, 0)), None);
        // Neither a slide show nor a postage stamp.
        assert_eq!(choose(&[m(1920, 1200, 30), m(800, 500, 120)], m(2560, 1440, 120), PAD), None);
    }
    #[test]
    fn asks_the_driver_only_for_sizes_that_help() {
        assert_eq!(missing(&monitor(), m(2560, 1440, 120), PAD), Some(m(2560, 1600, 120)));
        assert_eq!(missing(&monitor(), m(1920, 1080, 120), PAD), Some(m(2560, 1600, 120)));
        let mut more = monitor();
        more.push(m(2560, 1600, 120));
        assert_eq!(missing(&more, m(2560, 1440, 120), PAD), None);
        assert_eq!(missing(&monitor(), m(1280, 720, 60), PAD), None);
        assert_eq!(missing(&monitor(), m(1440, 2560, 60), PAD), None);
        assert_eq!(missing(&monitor(), m(2560, 1440, 120), (0, 0)), None);
    }
    #[test]
    fn notes_are_read_back() {
        assert_eq!(parse("2560 1440 120"), Some(m(2560, 1440, 120)));
        assert_eq!(parse(""), None);
        assert_eq!(parse("2560 1440"), None);
    }
    #[test]
    fn upright_displays_get_the_tablet_turned() {
        assert_eq!(choose(&[m(1200, 1920, 60), m(1920, 1200, 60)], m(1440, 2560, 60), PAD), Some(m(1200, 1920, 60)));
    }
}
