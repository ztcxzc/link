// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Finds newer versions on GitHub, downloads them and checks that they are ours.
//!
//! This is the only part of the program that uses the internet. It asks one public address for the
//! newest version and sends nothing about this PC. It runs in short processes of its own, so the
//! waiting part of the program stays as small as it is.

use crate::ipc;
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

const LATEST: &str = "https://api.github.com/repos/ztcxzc/link/releases/latest";
const SETUP: &str = "LAN-Remote-Setup.exe";
/// Where people get the Android app; always the newest one.
pub const APP: &str = "https://github.com/ztcxzc/link/releases/latest/download/LAN-Remote.apk";
/// The public half of the key that signs every release, in the form Windows reads.
static KEY: &[u8] = include_bytes!("../res/update-key.bin");

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Newer {
    pub version: String,
    /// What changed, in up to three short lines.
    pub notes: Vec<String>,
    file: String,
    signature: String,
}
fn number(v: &str) -> Option<[u32; 3]> {
    let mut n = v.trim_start_matches('v').split('.').map(|x| x.parse().ok());
    let r = [n.next()??, n.next()??, n.next()??];
    n.next().is_none().then_some(r)
}
pub fn is_newer(a: &str, b: &str) -> bool {
    matches!((number(a), number(b)), (Some(a), Some(b)) if a > b)
}

/// The points of a release's description, without their marks and cut to what fits a small window.
fn points(body: &str) -> Vec<String> {
    body.lines().filter_map(|l| l.trim().strip_prefix("- ")).map(|l| l.replace("**", "").replace('`', "")).map(|l| {
        if l.chars().count() <= 64 { return l }
        let cut: String = l.chars().take(62).collect();
        format!("{}…", cut.rsplit_once(' ').map_or(cut.as_str(), |c| c.0))
    }).take(3).collect()
}
fn read(json: &str, now: &str) -> Option<Newer> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let version = v["tag_name"].as_str()?.trim_start_matches('v').to_string();
    let find = |name: &str| v["assets"].as_array()?.iter().find(|a| a["name"] == name)?["browser_download_url"].as_str().map(String::from);
    is_newer(&version, now).then_some(())?;
    Some(Newer { notes: points(v["body"].as_str().unwrap_or_default()), file: find(SETUP)?, signature: find(&format!("{SETUP}.sig"))?, version })
}

// ------------------------------------------------------------------ the short processes

/// --update-check: writes the newer version, if there is one.
pub fn check() {
    let from = if cfg!(feature = "trace") { std::env::var("LANREMOTE_UPDATES").unwrap_or(LATEST.into()) } else { LATEST.into() };
    let mut b = Vec::new();
    let r = get(&from, 1 << 20, |d, _| { b.extend_from_slice(d); Ok(()) }).map(|_| read(&String::from_utf8_lossy(&b), env!("CARGO_PKG_VERSION")));
    let _ = ipc::send(&mut io::stdout().lock(), &r);
}
#[cfg(test)]
impl Newer {
    pub fn sample() -> Self {
        Self { version: "0.5.0".into(), notes: ["Works on every graphics chip.", "Fits phones as well as tablets.", "Updates itself from now on."].map(String::from).into(), file: String::new(), signature: String::new() }
    }
}

/// A verified installer. Nobody can change the file while this exists.
pub struct Download {
    pub path: PathBuf,
    _keep: File,
}
fn folder() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("LAN-Remote").join("update")
}
/// Blocking. `tell` hears how much of it is done, from 0 to 1.
pub fn fetch(n: &Newer, tell: impl Fn(f32)) -> Result<Download, String> {
    let (dir, bad) = (folder(), |e: io::Error| e.to_string());
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(bad)?;
    let mut signature = Vec::new();
    get(&n.signature, 4096, |d, _| { signature.extend_from_slice(d); Ok(()) })?;
    let path = dir.join(SETUP);
    let mut f = File::create(&path).map_err(bad)?;
    let (mut done, mut told) = (0u64, 0.0);
    get(&n.file, 100 << 20, |d, all| {
        done += d.len() as u64;
        if let Some(p) = all.map(|a| done as f32 / a.max(1) as f32).filter(|p| p - told > 0.01) { told = p; tell(p) }
        f.write_all(d).map_err(bad)
    })?;
    f.sync_all().map_err(bad)?;
    drop(f);
    // Checked through the handle that also keeps everybody else from writing.
    let mut keep = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(&path).map_err(bad)?;
    let (mut hash, mut b) = (Sha::new()?, vec![0u8; 64 << 10]);
    loop {
        match keep.read(&mut b).map_err(bad)? { 0 => break, l => hash.add(&b[..l]) }
    }
    if ours(&message(&n.version, &hash.end()), &signature) { return Ok(Download { path, _keep: keep }) }
    drop(keep);
    let _ = std::fs::remove_dir_all(&dir);
    Err("The download is damaged or not from us. Nothing was installed.".into())
}
/// Removes what an update has left behind.
pub fn tidy() {
    if folder().exists() { let _ = std::fs::remove_dir_all(folder()); }
}

// ------------------------------------------------------------------ is it ours?

/// What a release's signature covers. The version is part of it, so an old release cannot pose as a new one.
fn message(version: &str, sha: &[u8; 32]) -> String {
    format!("LAN Remote {version}\n{}\n", sha.map(|b| format!("{b:02x}")).concat())
}
struct Sha(BCRYPT_HASH_HANDLE);
impl Sha {
    fn new() -> Result<Self, String> {
        let mut h = BCRYPT_HASH_HANDLE::default();
        unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, None, None, 0) }.ok().map_err(|e| e.message())?;
        Ok(Self(h))
    }
    fn add(&mut self, d: &[u8]) { unsafe { let _ = BCryptHashData(self.0, d, 0); } }
    fn end(self) -> [u8; 32] {
        let mut o = [0; 32];
        unsafe { let _ = BCryptFinishHash(self.0, &mut o, 0); let _ = BCryptDestroyHash(self.0); }
        o
    }
}
/// OpenSSL writes the two numbers of a signature as a small structure, Windows wants them side by side.
fn side_by_side(sig: &[u8]) -> Option<[u8; 64]> {
    let mut o = [0; 64];
    let (&[0x30, all], mut rest) = sig.split_first_chunk::<2>()? else { return None };
    if all as usize != rest.len() { return None }
    for half in o.chunks_mut(32) {
        let (&[0x02, n], r) = rest.split_first_chunk::<2>()? else { return None };
        let (v, r) = r.split_at_checked(n as usize)?;
        let v = &v[v.iter().position(|b| *b != 0).unwrap_or(v.len())..];
        half.get_mut(32usize.checked_sub(v.len())?..)?.copy_from_slice(v);
        rest = r;
    }
    rest.is_empty().then_some(o)
}
fn ours(text: &str, signature: &[u8]) -> bool {
    let (Some(sig), Ok(mut h)) = (side_by_side(signature), Sha::new()) else { return false };
    h.add(text.as_bytes());
    let hash = h.end();
    unsafe {
        let mut key = BCRYPT_KEY_HANDLE::default();
        if BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut key, KEY, 0).is_err() { return false }
        let ok = BCryptVerifySignature(key, None, &hash, &sig, BCRYPT_FLAGS(0)).is_ok();
        let _ = BCryptDestroyKey(key);
        ok
    }
}

// ------------------------------------------------------------------ HTTPS, by Windows

struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) { unsafe { let _ = WinHttpCloseHandle(self.0); } }
}
fn handle(h: *mut c_void) -> Result<Handle, String> {
    if h.is_null() { Err(windows::core::Error::from_win32().message()) } else { Ok(Handle(h)) }
}
/// Hands over the content piece by piece, with its full length if the server said so.
fn get(url: &str, limit: u64, mut take: impl FnMut(&[u8], Option<u64>) -> Result<(), String>) -> Result<(), String> {
    let wide: Vec<u16> = url.encode_utf16().collect();
    let (mut host, mut path) = ([0u16; 256], vec![0u16; 4096]);
    let mut u = URL_COMPONENTS { dwStructSize: size_of::<URL_COMPONENTS>() as u32, lpszHostName: PWSTR(host.as_mut_ptr()), dwHostNameLength: 255, lpszUrlPath: PWSTR(path.as_mut_ptr()), dwUrlPathLength: 4095, ..Default::default() };
    let said = |e: windows::core::Error| e.message();
    unsafe {
        WinHttpCrackUrl(&wide, 0, &mut u).map_err(said)?;
        let safe = u.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;
        if !safe && !cfg!(feature = "trace") { return Err("Not a secure address".into()) }
        let s = handle(WinHttpOpen(w!("LAN-Remote"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(s.0, 10_000, 10_000, 15_000, 30_000).map_err(said)?;
        let c = handle(WinHttpConnect(s.0, PCWSTR(host.as_ptr()), u.nPort, 0))?;
        let r = handle(WinHttpOpenRequest(c.0, w!("GET"), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), if safe { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) }))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0).map_err(said)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(said)?;
        let ask = |what: u32| -> Option<u32> {
            let (mut v, mut n) = (0u32, 4u32);
            WinHttpQueryHeaders(r.0, what | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&mut v as *mut u32).cast()), &mut n, std::ptr::null_mut()).ok().map(|_| v)
        };
        match ask(WINHTTP_QUERY_STATUS_CODE) { Some(200) => {} c => return Err(format!("The server answered {}", c.unwrap_or(0))) }
        let all = ask(WINHTTP_QUERY_CONTENT_LENGTH).map(u64::from);
        let (mut b, mut sum) = (vec![0u8; 64 << 10], 0u64);
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, b.as_mut_ptr().cast(), b.len() as u32, &mut n).map_err(said)?;
            if n == 0 { break }
            sum += n as u64;
            if sum > limit { return Err("Too large".into()) }
            take(&b[..n as usize], all)?;
        }
        if all.is_some_and(|a| a != sum) { return Err("The connection broke off".into()) }
        Ok(())
    }
}

// ------------------------------------------------------------------ the waiting part's side

/// Blocking. An error is the reason why nothing could be found out.
pub fn look() -> Result<Option<Newer>, String> {
    use std::os::windows::process::CommandExt;
    use std::process::*;
    let run = || Command::new(std::env::current_exe()?).arg("--update-check").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn();
    let mut c = run().map_err(|e| e.to_string())?;
    let r = ipc::recv(&mut c.stdout.take().unwrap());
    let _ = c.wait();
    r.unwrap_or_else(|e| Err(e.to_string()))
}

/// When to ask, what came out, and what the owner said to it.
#[derive(Default)]
pub struct Updates {
    pub newer: Option<Newer>,
    pub looking: bool,
    pub looked: Option<u64>,
    pub trouble: Option<String>,
    next: Option<Instant>,
    /// The owner asked for it and wants to see the answer.
    asked: bool,
    offered: bool,
    /// The version the owner does not want yet, and since when.
    later: Option<(String, u64)>,
    file: PathBuf,
}
const EVERY: Duration = Duration::from_secs(3600);
const LATER: u64 = 86_400;
impl Updates {
    pub fn new(folder: &Path) -> Self {
        let file = folder.join("later.txt");
        let later = std::fs::read_to_string(&file).ok().and_then(|t| { let (v, t) = t.split_once(' ')?; Some((v.to_string(), t.trim().parse().ok()?)) });
        // Not right after signing in, when everything else starts as well.
        Self { next: Some(Instant::now() + Duration::from_secs(60)), file, later, ..Self::default() }
    }
    /// Whether to ask now.
    pub fn due(&mut self, on: bool) -> bool {
        let due = !self.looking && (self.asked || on && self.next.is_none_or(|t| Instant::now() >= t));
        self.looking |= due;
        due
    }
    pub fn ask(&mut self) { self.asked = true }
    pub fn heard(&mut self, r: Result<Option<Newer>, String>, now: u64) {
        self.looking = false;
        self.next = Some(Instant::now() + if r.is_ok() { EVERY } else { EVERY / 4 });
        match r {
            Ok(n) => {
                if self.asked { self.later = None }
                (self.newer, self.trouble, self.looked, self.offered) = (n, None, Some(now), false);
            }
            Err(e) => self.trouble = Some(e),
        }
        self.asked = false;
    }
    /// Whether to show the question now. Says yes once per answer from GitHub.
    pub fn offer(&mut self, now: u64) -> bool {
        let Some(n) = &self.newer else { return false };
        if self.offered || self.later.as_ref().is_some_and(|(v, t)| *v == n.version && now < t + LATER) { return false }
        self.offered = true;
        true
    }
    pub fn postpone(&mut self, now: u64) {
        let Some(n) = &self.newer else { return };
        let _ = std::fs::write(&self.file, format!("{} {now}", n.version));
        self.later = Some((n.version.clone(), now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_means_newer() {
        for (a, b, r) in [("0.4.0", "0.3.9", true), ("v0.10.0", "0.9.0", true), ("0.4.0", "0.4.0", false), ("0.3.0", "0.4.0", false), ("1.0", "0.4.0", false), ("0.5.0-beta", "0.4.0", false)] {
            assert_eq!(is_newer(a, b), r, "{a} {b}");
        }
    }
    #[test]
    fn reads_what_github_says() {
        let j = r#"{"tag_name":"v9.1.0","body":"Hello\r\n- **Fast**: on `busy` Wi-Fi.\r\n- Two words that go on and on and on until nobody can read them in one line any more\r\n- c\r\n- d","assets":[{"name":"LAN-Remote.apk","browser_download_url":"https://x/a"},{"name":"LAN-Remote-Setup.exe","browser_download_url":"https://x/e"},{"name":"LAN-Remote-Setup.exe.sig","browser_download_url":"https://x/s"}]}"#;
        let n = read(j, "0.4.0").unwrap();
        assert_eq!((n.version.as_str(), n.file.as_str(), n.signature.as_str(), n.notes.len()), ("9.1.0", "https://x/e", "https://x/s", 3));
        assert_eq!(n.notes[0], "Fast: on busy Wi-Fi.");
        assert!(n.notes[1].ends_with('…') && n.notes[1].chars().count() <= 64);
        assert!(read(j, "9.1.0").is_none());
        assert!(read(&j.replace(".sig", ".txt"), "0.4.0").is_none(), "a release without a signature is no update");
        assert!(read("{}", "0.4.0").is_none() && read("<html>", "0.4.0").is_none());
    }
    #[test]
    fn asks_and_offers_at_the_right_times() {
        let dir = std::env::temp_dir().join(format!("lr-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let new = |v: &str| Ok(Some(Newer { version: v.into(), notes: vec![], file: String::new(), signature: String::new() }));
        let mut u = Updates::new(&dir);
        assert!(!u.due(true), "not right after the start");
        u.next = None;
        assert!(!u.due(false), "switched off");
        assert!(u.due(true) && !u.due(true), "one question at a time");
        u.heard(new("0.5.0"), 1000);
        assert!(!u.due(true) && u.offer(1000) && !u.offer(1000), "offered once");
        u.postpone(1000);
        u.heard(new("0.5.0"), 5000);
        assert!(!u.offer(5000));
        let mut again = Updates::new(&dir);
        again.heard(new("0.5.0"), 6000);
        assert!(!again.offer(6000), "remembered over a restart");
        assert!(again.offer(1000 + LATER), "a day later it asks again");
        u.heard(new("0.5.1"), 7000);
        assert!(u.offer(7000), "a newer one is another question");
        u.postpone(7000);
        u.ask();
        assert!(u.due(false), "asking by hand always works");
        u.heard(new("0.5.1"), 7001);
        assert!(u.offer(7001));
        u.ask();
        u.due(true);
        u.heard(Err("no network".into()), 7002);
        assert!(u.newer.is_some() && u.trouble.is_some() && !u.looking);
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// Signed with the real key by tools/sign.sh, like a release.
    #[test]
    fn only_our_signature_counts() {
        let (sha, sig) = ([0xab; 32], include_bytes!("../res/update-test.sig"));
        assert!(ours(&message("0.0.1", &sha), sig));
        assert!(!ours(&message("0.0.2", &sha), sig), "another version");
        assert!(!ours(&message("0.0.1", &[0xac; 32]), sig), "another file");
        assert!(!ours(&message("0.0.1", &sha), &sig[1..]) && !ours(&message("0.0.1", &sha), &[]));
    }
}
