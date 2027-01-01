// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Everything the host remembers, in one file encrypted with the Windows account's own key (DPAPI).

use lanremote_proto::control::{Screen, StreamSettings};
use lanremote_proto::secure::{Identity, PublicKey};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Permissions {
    pub view: bool,
    pub control: bool,
    pub clipboard: bool,
    pub files: bool,
}
impl Default for Permissions {
    fn default() -> Self {
        Self { view: true, control: true, clipboard: true, files: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PastSession {
    pub started: u64,
    pub seconds: u32,
    pub rtt_us: u32,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub key: PublicKey,
    pub name: String,
    pub model: String,
    pub address: String,
    pub paired: u64,
    pub last_seen: u64,
    /// Connects without asking. Set by pairing with the code or by choosing "Allow".
    pub trusted: bool,
    pub permissions: Permissions,
    /// The tablet's display, known after its first session.
    pub screen: Screen,
    pub history: Vec<PastSession>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub ask_always: bool,
    /// Hours after which a session must be started again; 0 means never.
    pub expiry_hours: u8,
    pub start_minimised: bool,
    /// 0 keep display and system awake, 1 system only, 2 follow the power plan.
    pub awake: u8,
    pub receive_dir: PathBuf,
    /// Mbps while a session is running; 0 means unlimited.
    pub file_limit: u16,
    /// Only accept connections arriving at this address; empty means all local ones.
    pub interface: String,
    /// 0 the tablet decides, 1 low latency, 2 balanced, 3 high quality, 4 maximum performance, 5 custom.
    pub profile: u8,
    /// Used instead of the tablet's wishes when `profile` is not 0.
    pub stream: StreamSettings,
    /// Display to show, such as `\\\\.\\DISPLAY1`; empty means the main one.
    pub display: String,
    /// Encoder preset 0 to 2, or 3 to follow the tablet.
    pub preset: u8,
    /// Give the display the tablet's shape during a session. New in version 2, as is the next one;
    /// `ADDED` holds what an older file gets.
    pub fit_display: bool,
    /// Open the window when a tablet connects.
    pub show_window: bool,
    /// New in version 3.
    pub look_for_updates: bool,
}
/// The settings that version 1 did not have; version 2 lacked all but the first two.
const ADDED: [u8; 3] = [1, 0, 1];
impl Default for Settings {
    fn default() -> Self {
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        Self {
            ask_always: false,
            expiry_hours: 0,
            start_minimised: true,
            awake: 0,
            receive_dir: home.join("Downloads").join("LAN Remote"),
            file_limit: 120,
            interface: String::new(),
            profile: 0,
            stream: StreamSettings::default(),
            display: String::new(),
            preset: 3,
            fit_display: true,
            show_window: false,
            look_for_updates: true,
        }
    }
}

const VERSION: u16 = 3;

#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    /// Changes with the layout below, so that a later version can read an older file.
    version: u16,
    public: PublicKey,
    private: [u8; 32],
    devices: Vec<Device>,
    settings: Settings,
}

pub struct Store {
    path: PathBuf,
    data: Saved,
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub(super) fn protect(data: &[u8]) -> io::Result<Vec<u8>> { dpapi(data, true) }
pub(super) fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> { dpapi(data, false) }

fn dpapi(data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect {
            CryptProtectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        }
        .map_err(|e| io::Error::other(e.message()))?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(v)
    }
}

/// Reads this version's layout, or an older one. Those are the same without the last settings, and the settings come last.
fn parse(mut b: Vec<u8>) -> Option<Saved> {
    if let Some(had) = match b.first()? { 1 => Some(0), 2 => Some(2), _ => None } {
        b[0] = VERSION as u8;
        b.extend(&ADDED[had..]);
    }
    postcard::from_bytes::<Saved>(&b).ok().filter(|d| d.version == VERSION)
}

impl Store {
    pub fn default_path() -> PathBuf {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default().join("LAN-Remote").join("host.dat")
    }
    /// A missing file means a first start. An unreadable one is kept aside, never overwritten.
    pub fn open(path: &Path) -> io::Result<(Self, Option<String>)> {
        let fresh = || {
            let i = Identity::generate();
            Saved { version: VERSION, public: i.public, private: i.private, devices: Vec::new(), settings: Settings::default() }
        };
        let (data, warning) = match std::fs::read(path) {
            Ok(b) => match dpapi(&b, false).ok().and_then(parse) {
                Some(d) => (d, None),
                None => {
                    let aside = path.with_extension("unreadable");
                    std::fs::rename(path, &aside)?;
                    (fresh(), Some(format!("The saved data could not be read and was moved to {}. Devices must be paired again.", aside.display())))
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => (fresh(), None),
            Err(e) => return Err(e),
        };
        let s = Self { path: path.into(), data };
        s.save()?;
        Ok((s, warning))
    }
    /// Written to a second file first, so that a crash cannot leave half a file behind.
    pub fn save(&self) -> io::Result<()> {
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, dpapi(&postcard::to_allocvec(&self.data).map_err(io::Error::other)?, true)?)?;
        std::fs::rename(&tmp, &self.path)
    }
    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("."))
    }
    pub fn identity(&self) -> Identity {
        Identity { public: self.data.public, private: self.data.private }
    }
    pub fn settings(&self) -> &Settings {
        &self.data.settings
    }
    pub fn set_settings(&mut self, s: Settings) -> io::Result<()> {
        self.data.settings = s;
        self.save()
    }
    pub fn devices(&self) -> &[Device] {
        &self.data.devices
    }
    pub fn device(&self, k: &PublicKey) -> Option<&Device> {
        self.data.devices.iter().find(|d| d.key == *k)
    }
    pub fn update(&mut self, k: &PublicKey, f: impl FnOnce(&mut Device)) -> io::Result<()> {
        if let Some(d) = self.data.devices.iter_mut().find(|d| d.key == *k) {
            f(d);
            d.history.truncate(50);
        }
        self.save()
    }
    pub fn add(&mut self, d: Device) -> io::Result<()> {
        self.data.devices.retain(|x| x.key != d.key);
        self.data.devices.push(d);
        self.save()
    }
    pub fn remove(&mut self, k: &PublicKey) -> io::Result<()> {
        self.data.devices.retain(|x| x.key != *k);
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_restart_and_damage() {
        let dir = std::env::temp_dir().join(format!("lr-store-{}", std::process::id()));
        let p = dir.join("host.dat");
        let (mut s, w) = Store::open(&p).unwrap();
        assert!(w.is_none());
        let key = s.identity().public;
        let d = Device { key: [3; 32], name: "Tablet".into(), model: "M".into(), address: String::new(), paired: 1, last_seen: 2, trusted: true, permissions: Permissions::default(), screen: Screen::default(), history: vec![] };
        s.add(d.clone()).unwrap();
        let raw = std::fs::read(&p).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"Tablet"), "must be encrypted on disk");
        let (s, _) = Store::open(&p).unwrap();
        assert_eq!((s.identity().public, s.devices()), (key, &[d.clone()][..]));
        // Files from before 0.2 and before 0.4 keep their devices.
        for (version, lacks) in [(1, 3), (2, 1)] {
            let mut old = postcard::to_allocvec(&s.data).unwrap();
            old[0] = version;
            old.truncate(old.len() - lacks);
            std::fs::write(&p, dpapi(&old, true).unwrap()).unwrap();
            let (s, w) = Store::open(&p).unwrap();
            assert!(w.is_none());
            assert_eq!((s.identity().public, s.devices(), s.settings()), (key, &[d.clone()][..], &Settings::default()));
        }
        std::fs::write(&p, b"damaged").unwrap();
        let (s, w) = Store::open(&p).unwrap();
        assert!(w.is_some() && s.devices().is_empty() && dir.join("host.unreadable").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
