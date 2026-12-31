// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Tries capture, both encoders and input on this PC, and measures them. Runs in its own process,
//! so the graphics driver is unloaded again afterwards.

use super::capture::{Capture, Next};
use super::encoder::{Encoder, Way};
use super::{clock_us, qpc_us};
use crate::ipc;
use lanremote_proto::control::Codec;
use serde::{Deserialize, Serialize};
use std::io;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timing {
    pub median_us: u32,
    pub p99_us: u32,
    pub width: u32,
    /// What makes the video.
    pub name: String,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Finding {
    /// Microseconds from the picture's appearance until we had it; `None` if the desktop stood still.
    Capture(Result<(Option<u32>, u32, u32), String>),
    Encoder(Codec, Result<Timing, String>),
    Input(Result<u32, String>),
}

/// --encoder: writes what would make the video here; nothing if that is the processor.
pub fn name() {
    let r = Capture::open("", 1920, 1200).ok().and_then(|c| Encoder::best(&c.device, Codec::Hevc, 0, c.out_size.0, c.out_size.1, 60, 20_000_000, 1).ok()).map(|(e, ..)| e.name());
    let _ = ipc::send(&mut io::stdout().lock(), &r);
}
pub fn run() {
    let frames: usize = std::env::args().nth(2).and_then(|a| a.parse().ok()).unwrap_or(60);
    let display = std::env::args().nth(3).unwrap_or_default();
    let tell = |f: Finding| { let _ = ipc::send(&mut io::stdout().lock(), &f); };
    tell(Finding::Input(input()));
    let mut cap = match Capture::open(&display, 2560, 1600) {
        Ok(c) => c,
        Err(e) => return tell(Finding::Capture(Err(e.message()))),
    };
    let (w, h) = cap.out_size;
    let (since, mut delay) = (Instant::now(), None);
    let mut any = false;
    while since.elapsed() < Duration::from_millis(1500) && delay.is_none() {
        if let Next::Update(u) = cap.next(100) {
            if let Some(t) = u.presented {
                // The first picture is the standing desktop, which may be old.
                if any { delay = Some(clock_us().wrapping_sub(qpc_us(t))) }
                any = true;
            }
        }
        if any && delay.is_none() {
            nudge();
        }
    }
    tell(Finding::Capture(if any { Ok((delay, w, h)) } else { Err("no picture arrived within 1.5 s".into()) }));
    if !any {
        return;
    }
    for codec in [Codec::Hevc, Codec::H264] {
        tell(Finding::Encoder(codec, encoder(&mut cap, codec, w, h, frames)));
    }
}

fn encoder(cap: &mut Capture, codec: Codec, w: u32, h: u32, frames: usize) -> Result<Timing, String> {
    let mut e = only(&cap.device, codec, w, h)?;
    let name = e.name();
    let mut t = Vec::with_capacity(frames);
    for i in 0..frames + 5 {
        let began = Instant::now();
        let p = cap.picture().map_err(|e| e.message())?;
        e.encode(p, i == 0)?;
        if i >= 5 {
            t.push(began.elapsed().as_micros() as u32);
        }
        // At a real session's pace, so that the GPU clocks behave as they would then.
        std::thread::sleep(Duration::from_micros(16_667).saturating_sub(began.elapsed()));
    }
    t.sort_unstable();
    Ok(Timing { median_us: t[t.len() / 2], p99_us: t[(t.len() * 99 / 100).min(t.len() - 1)], name, width: w, height: h })
}

/// The best way to make exactly this format.
fn only(dev: &windows::Win32::Graphics::Direct3D11::ID3D11Device, codec: Codec, w: u32, h: u32) -> Result<Encoder, String> {
    let r = Encoder::best(dev, codec, 0, w, h, 60, 50_000_000, 1).map(|(e, i, why)| (e, Way::all(codec)[i].codec(), why))?;
    if r.1 == codec { Ok(r.0) } else { Err(r.2) }
}

fn relative(dx: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dwFlags: MOUSEEVENTF_MOVE, ..Default::default() } } }
}
/// A movement by nothing: proves that input is accepted without disturbing anyone.
fn input() -> Result<u32, String> {
    let t = Instant::now();
    if unsafe { SendInput(&[relative(0)], size_of::<INPUT>() as i32) } == 1 { Ok(t.elapsed().as_micros() as u32) } else { Err(windows::core::Error::from_win32().message()) }
}
/// Makes the desktop change without anything visible: a one pixel window comes and goes.
fn nudge() {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        if let Ok(h) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, w!("STATIC"), None, WS_POPUP | WS_VISIBLE, 0, 0, 1, 1, None, None, None, None) {
            std::thread::sleep(Duration::from_millis(30));
            let _ = DestroyWindow(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::ProcessStatus::*;
    use windows::Win32::System::Threading::GetCurrentProcess;

    /// Windows copies a screen for one capture per program at a time, so these tests take turns.
    static SCREEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// (private, in RAM) in MB.
    fn memory() -> (f32, f32) {
        let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), size_of_val(&m) as u32).unwrap() };
        (m.PrivateUsage as f32 / 1048576.0, m.WorkingSetSize as f32 / 1048576.0)
    }

    /// Where the stream worker's memory goes: cargo test --release -p lan-remote --lib memory -- --ignored --nocapture
    #[test]
    #[ignore = "needs a desktop and a video encoder"]
    fn memory_by_stage() {
        let _turn = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        println!("start      {:?}", memory());
        let mut cap = Capture::open("", 2560, 1600).unwrap();
        println!("capture    {:?}", memory());
        cap.next(500);
        println!("picture    {:?}", memory());
        let (w, h) = cap.out_size;
        for codec in [Codec::Hevc, Codec::H264] {
            let mut e = only(&cap.device, codec, w, h).unwrap();
            println!("{codec:?} open  {:?}", memory());
            for i in 0..60 {
                e.encode(cap.picture().unwrap(), i == 0).unwrap();
            }
            println!("{codec:?} 60    {:?}", memory());
        }
    }

    /// Writes one picture encoded straight from Windows and one from our copy, to be looked at.
    #[test]
    #[ignore = "needs a desktop and a video encoder"]
    fn both_pictures() {
        let _turn = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::var("OUT").unwrap_or(".".into());
        let mut cap = Capture::open("", 2560, 1600).unwrap();
        let (w, h) = cap.out_size;
        while !matches!(cap.next(100), Next::Update(u) if u.presented.is_some()) {
            nudge();
        }
        for name in ["direct", "copy"] {
            let mut e = only(&cap.device, Codec::Hevc, w, h).unwrap();
            let mut all = Vec::new();
            for i in 0..12 { all.extend_from_slice(e.encode(cap.picture().unwrap(), i == 0).unwrap().0); }
            std::fs::write(format!("{dir}/{name}.hevc"), all).unwrap();
            drop(e);
            cap.next(1);
            while let Next::Update(_) = cap.next(1) {}
        }
    }

    /// Every way to encode, on real pictures. Those this PC lacks are only reported.
    #[test]
    #[ignore = "needs a desktop"]
    fn every_way_to_encode() {
        let _turn = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        let mut cap = Capture::open("", 1920, 1200).unwrap();
        let (w, h) = cap.out_size;
        while !matches!(cap.next(100), Next::Update(u) if u.presented.is_some()) { nudge() }
        let mut working = 0;
        for way in [Way::Amf(Codec::Hevc), Way::Amf(Codec::H264), Way::Windows(Codec::Hevc), Way::Windows(Codec::H264), Way::Processor] {
            let began = Instant::now();
            let mut e = match Encoder::open(&cap.device, way, w, h, 60, 20_000_000, 1) { Ok(e) => e, Err(m) => { println!("{way:?}: {m}"); continue } };
            let opened = began.elapsed();
            let (mut t, mut all) = (Vec::new(), Vec::new());
            for i in 0..60 {
                // At the pace of a real session, with whatever the desktop shows by then.
                std::thread::sleep(Duration::from_millis(12));
                cap.next(5);
                let s = Instant::now();
                let (d, key) = e.encode(cap.picture().unwrap(), i == 0 || i == 30).unwrap_or_else(|m| panic!("{way:?} picture {i}: {m}"));
                assert_eq!(key, i == 0 || i == 30, "{way:?} picture {i}: keyframes come only on demand");
                all.extend_from_slice(d);
                t.push(s.elapsed().as_micros());
                if i == 40 { assert!(e.set_bitrate(8_000_000), "{way:?} cannot change its bitrate"); }
            }
            t.sort_unstable();
            println!("{way:?} {}: open {opened:?}, median {} us, worst {} us, {} bytes", e.name(), t[30], t[59], all.len());
            if let Ok(dir) = std::env::var("OUT") { std::fs::write(format!("{dir}/way-{working}-{}", if way.codec() == Codec::Hevc { "x.hevc" } else { "x.h264" }), &all).unwrap(); }
            working += 1;
        }
        assert!(working >= 1);
    }
}
