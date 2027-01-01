// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Finds out what this PC's graphics chip really encodes, and how fast, by letting it encode.
//!
//! A chip that knows a format on paper may have no driver for it, or be out of sessions. So nothing is concluded from names.
//! This runs in a process of its own, for a few seconds, and again only after the chip, its driver or this program changed.

use super::capture::Capture;
use super::encoder::{Encoder, Way};
use super::{color, gaming};
use crate::ipc;
use lanremote_proto::choose::{Maker, MEASURED};
use lanremote_proto::control::Codec;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;

pub const FILE: &str = "encoders.dat";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    /// The chip, its driver and this program's version.
    key: String,
    makers: Vec<Maker>,
}
impl Found {
    /// The last result; empty if there is none.
    pub fn read(folder: &Path) -> Self {
        std::fs::File::open(folder.join(FILE)).ok().and_then(|mut f| ipc::recv(&mut f).ok()).unwrap_or_default()
    }
    /// What was measured, if it was this chip with this driver.
    pub fn on(&self, dev: &ID3D11Device) -> &[Maker] {
        if !self.makers.is_empty() && chip(dev).is_some_and(|k| k == self.key) { &self.makers } else { &[] }
    }
}

fn chip(dev: &ID3D11Device) -> Option<String> {
    unsafe {
        let a = dev.cast::<IDXGIDevice>().ok()?.GetAdapter().ok()?;
        let d = a.GetDesc().ok()?;
        let driver = a.CheckInterfaceSupport(&IDXGIDevice::IID).unwrap_or_default();
        Some(format!("{:x}:{:x}:{:x} {driver:x} {}", d.VendorId, d.DeviceId, d.Revision, env!("CARGO_PKG_VERSION")))
    }
}

enum Any { Everyday(Encoder), Game(gaming::encoder::Encoder) }
impl Any {
    fn open(dev: &ID3D11Device, c: Codec, (w, h): (u32, u32)) -> Option<Self> {
        if c == Codec::Av1 { return gaming::encoder::Encoder::open(dev, c, w, h, 60, 30_000_000, 1).ok().map(Self::Game) }
        Encoder::best(dev, &[Way::Amf(c), Way::Windows(c)], 0, w, h, 60, 30_000_000, 1).ok().map(|x| Self::Everyday(x.0))
    }
    fn name(&self) -> String { match self { Self::Everyday(e) => e.name(), Self::Game(e) => e.name() } }
    fn encode(&mut self, t: &ID3D11Texture2D, first: bool) -> bool {
        use gaming::encoder::Base;
        match self {
            Self::Everyday(e) => e.encode(t, first).is_ok_and(|(d, _)| !d.is_empty()),
            Self::Game(e) => e.encode(t, if first { Base::Nothing } else { Base::Previous }, None).is_ok_and(|(d, _)| !d.is_empty()),
        }
    }
}

fn try_one(dev: &ID3D11Device, codec: Codec) -> Option<Maker> {
    let mut e = Any::open(dev, codec, MEASURED)?;
    let t = color::target(dev, MEASURED.0, MEASURED.1).ok()?;
    let mut took = Vec::new();
    for i in 0..40 {
        let s = Instant::now();
        if !e.encode(&t, i == 0) { return None }
        // The first ones wake the chip up.
        if i >= 10 { took.push(s.elapsed().as_micros() as u32) }
        // A chip that gets no rest runs faster than it does in a session.
        std::thread::sleep(Duration::from_micros(8333).saturating_sub(s.elapsed()));
    }
    took.sort_unstable();
    let name = e.name();
    drop(e);
    let (long, short) = [(4096, 2304), (3840, 2160), (2560, 1600)].into_iter().find(|s| {
        Any::open(dev, codec, *s).is_some_and(|mut e| color::target(dev, s.0, s.1).is_ok_and(|t| e.encode(&t, true)))
    }).unwrap_or(MEASURED);
    Some(Maker { codec, name, long: long as u16, short: short as u16, encode_us: took[took.len() / 2] })
}

fn measure(dev: &ID3D11Device, key: String) -> Found {
    Found { key, makers: [Codec::Hevc, Codec::H264, Codec::Av1].into_iter().filter_map(|c| try_one(dev, c)).collect() }
}

/// --probe FOLDER DISPLAY: measures if that is needed, and then also writes the result to the output.
pub fn run() {
    let (Some(folder), display) = (std::env::args_os().nth(2), std::env::args().nth(3).unwrap_or_default()) else { return };
    let folder = Path::new(&folder);
    // No capture while the lock screen is up: the next start will do.
    let Ok(cap) = Capture::open(&display, 640, 480) else { return };
    let (dev, Some(key)) = (cap.device.clone(), chip(&cap.device)) else { return };
    drop(cap);
    if Found::read(folder).key == key { return }
    let f = measure(&dev, key);
    let (to, new) = (folder.join(FILE), folder.join("encoders.new"));
    if std::fs::File::create(&new).is_ok_and(|mut x| ipc::send(&mut x, &f).is_ok()) { let _ = std::fs::rename(new, to); }
    let _ = ipc::send(&mut io::stdout().lock(), &f.makers);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a graphics chip and a desktop.
    #[test]
    #[ignore]
    fn this_pc() {
        let dev = Capture::open("", 640, 480).unwrap().device;
        let f = measure(&dev, chip(&dev).unwrap());
        for m in &f.makers { println!("{:?}: {} {}x{}, {} us", m.codec, m.name, m.long, m.short, m.encode_us) }
        assert_eq!(f.on(&dev), f.makers);
        assert!(Found { key: "another chip".into(), ..f.clone() }.on(&dev).is_empty());
        let folder = std::env::temp_dir().join(format!("lr-probe-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        ipc::send(&mut std::fs::File::create(folder.join(FILE)).unwrap(), &f).unwrap();
        assert_eq!(Found::read(&folder), f);
        std::fs::write(folder.join(FILE), b"broken").unwrap();
        assert_eq!(Found::read(&folder), Found::default());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
