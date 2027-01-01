// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Facts about this PC that only the window shows. Looked up here so that the agent stays small.

use std::net::Ipv4Addr;
use std::path::Path;
use windows::core::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::NetworkListManager::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::GetSystemTimes;

fn z(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Profile { Public, Private, Domain }

/// How Windows classifies the connected network, which decides the firewall rules in force.
pub fn network_profile() -> Option<Profile> {
    unsafe {
        let m: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL).ok()?;
        let list = m.GetNetworks(NLM_ENUM_NETWORK_CONNECTED).ok()?;
        let mut worst = None;
        loop {
            let (mut n, mut got) = ([None], 0);
            if list.Next(&mut n, Some(&mut got)).is_err() || got == 0 { break }
            match n[0].take()?.GetCategory().ok()? {
                NLM_NETWORK_CATEGORY_PUBLIC => return Some(Profile::Public),
                NLM_NETWORK_CATEGORY_PRIVATE => worst = Some(Profile::Private),
                _ => worst = worst.or(Some(Profile::Domain)),
            }
        }
        worst
    }
}

/// Whether one stored firewall rule lets this program accept TCP connections; `None` if it is about something else.
fn rule(text: &str, exe: &str, now: Profile) -> Option<bool> {
    let field = |k: &'static str| text.split('|').filter_map(move |f| f.split_once('=')).filter(move |(n, _)| *n == k).map(|(_, v)| v);
    let is = |k: &'static str, v: &str| field(k).any(|x| x.eq_ignore_ascii_case(v));
    let applies = is("Active", "TRUE") && is("Dir", "In") && is("App", exe) && (field("Protocol").next().is_none() || is("Protocol", "6"))
        && (field("Profile").next().is_none() || is("Profile", match now { Profile::Public => "Public", Profile::Private => "Private", Profile::Domain => "Domain" }));
    applies.then(|| is("Action", "Allow"))
}
/// True when Windows Firewall lets tablets reach this program on the current network.
pub fn firewall_open(exe: &Path, now: Profile) -> bool {
    let exe = exe.display().to_string();
    let mut allowed = false;
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, w!(r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules"), None, KEY_READ, &mut k).is_err() { return false }
        let (mut name, mut data) = (vec![0u16; 16384], vec![0u16; 16384]);
        for i in 0.. {
            let (mut n, mut d) = (name.len() as u32, data.len() as u32 * 2);
            let r = RegEnumValueW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, Some(data.as_mut_ptr().cast()), Some(&mut d));
            if r == ERROR_MORE_DATA { continue }
            if r.is_err() { break }
            // A rule that blocks beats every rule that allows.
            match rule(&String::from_utf16_lossy(&data[..d as usize / 2]).trim_end_matches('\0').replace("%SystemDrive%", "C:"), &exe, now) {
                Some(false) => { allowed = false; break }
                Some(true) => allowed = true,
                None => {}
            }
        }
        let _ = RegCloseKey(k);
    }
    allowed
}
/// Adds the missing rule. Windows asks the user for permission first.
pub fn open_firewall(exe: &Path) {
    let e = exe.display();
    let args = format!(r#"/c netsh advfirewall firewall delete rule name=all program="{e}" & netsh advfirewall firewall add rule name="LAN Remote" dir=in action=allow protocol=TCP localport={} remoteip=localsubnet profile=any program="{e}""#, lanremote_proto::CONTROL_PORT);
    elevated("cmd.exe", &args);
}
pub fn elevated(program: &str, args: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    let (p, a) = (z(program), z(args));
    unsafe { ShellExecuteW(None, w!("runas"), PCWSTR(p.as_ptr()), PCWSTR(a.as_ptr()), None, windows::Win32::UI::WindowsAndMessaging::SW_HIDE) };
}

/// Opens a page in the user's browser.
pub fn browse(page: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    let p = z(page);
    unsafe { ShellExecuteW(None, w!("open"), PCWSTR(p.as_ptr()), None, None, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
}

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("LAN Remote"), RRF_RT_REG_SZ, None, None, None).is_ok() }
}
pub fn set_autostart(on: bool) {
    crate::setup::autostart(&std::env::current_exe().unwrap_or_default(), on)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Display { pub device: String, pub name: String, pub width: u32, pub height: u32, pub hz: u32, pub primary: bool }

pub fn displays() -> Vec<Display> {
    let s = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
    let mut names = Vec::new();
    unsafe {
        let (mut np, mut nm) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).is_ok() {
            let (mut p, mut m) = (vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize]);
            if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, p.as_mut_ptr(), &mut nm, m.as_mut_ptr(), None).is_ok() {
                for p in &p[..np as usize] {
                    let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
                    src.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size: size_of_val(&src) as u32, adapterId: p.sourceInfo.adapterId, id: p.sourceInfo.id };
                    let mut dst = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
                    dst.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size: size_of_val(&dst) as u32, adapterId: p.targetInfo.adapterId, id: p.targetInfo.id };
                    if DisplayConfigGetDeviceInfo(&mut src.header) == 0 && DisplayConfigGetDeviceInfo(&mut dst.header) == 0 {
                        names.push((s(&src.viewGdiDeviceName), s(&dst.monitorFriendlyDeviceName)));
                    }
                }
            }
        }
        let mut out = Vec::new();
        for i in 0.. {
            let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            if !EnumDisplayDevicesW(None, i, &mut d, 0).as_bool() { break }
            let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            if d.StateFlags.0 & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP.0 == 0 || !EnumDisplaySettingsW(PCWSTR(d.DeviceName.as_ptr()), ENUM_CURRENT_SETTINGS, &mut m).as_bool() { continue }
            let device = s(&d.DeviceName);
            let name = names.iter().find(|n| n.0 == device).map(|n| n.1.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Built-in screen".into());
            out.push(Display { name, width: m.dmPelsWidth, height: m.dmPelsHeight, hz: m.dmDisplayFrequency, primary: d.StateFlags.0 & DISPLAY_DEVICE_PRIMARY_DEVICE.0 != 0, device });
        }
        out
    }
}
pub fn gpu_name() -> String {
    unsafe {
        for i in 0.. {
            let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            if !EnumDisplayDevicesW(None, i, &mut d, 0).as_bool() { break }
            if d.StateFlags.0 & DISPLAY_DEVICE_PRIMARY_DEVICE.0 != 0 { return String::from_utf16_lossy(&d.DeviceString).trim_end_matches('\0').into() }
        }
    }
    "Graphics".into()
}

/// Round trip to the router in milliseconds. Blocking.
pub fn ping(to: Ipv4Addr) -> Option<f32> {
    unsafe {
        let h = IcmpCreateFile().ok()?;
        let mut buf = [0u64; 32];
        let t = std::time::Instant::now();
        let n = IcmpSendEcho(h, u32::from_ne_bytes(to.octets()), [0u8; 32].as_ptr().cast(), 32, None, buf.as_mut_ptr().cast(), size_of_val(&buf) as u32, 1000);
        let ms = t.elapsed().as_secs_f32() * 1000.0;
        let _ = IcmpCloseHandle(h);
        (n > 0 && (*(buf.as_ptr() as *const ICMP_ECHO_REPLY)).Status == 0).then_some(ms)
    }
}

/// Load of the whole PC in percent. The first reading after creation covers no time and is skipped.
pub struct Load { cpu: Option<(u64, u64)>, query: PDH_HQUERY, gpu: PDH_HCOUNTER, primed: bool }
impl Load {
    pub fn new() -> Self {
        let (mut query, mut gpu) = (PDH_HQUERY::default(), PDH_HCOUNTER::default());
        unsafe {
            PdhOpenQueryW(None, 0, &mut query);
            PdhAddEnglishCounterW(query, w!(r"\GPU Engine(*engtype_3D)\Utilization Percentage"), 0, &mut gpu);
        }
        Self { cpu: None, query, gpu, primed: false }
    }
    pub fn read(&mut self) -> Option<(f32, f32)> {
        unsafe {
            let (mut i, mut k, mut u) = Default::default();
            GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)).ok()?;
            let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
            let (idle, all) = (n(i), n(k) + n(u));
            let cpu = self.cpu.replace((idle, all)).map(|(a, b)| 100.0 * (1.0 - (idle - a) as f32 / (all - b).max(1) as f32));
            PdhCollectQueryData(self.query);
            if !std::mem::replace(&mut self.primed, true) { return None }
            let (mut size, mut count) = (0, 0);
            PdhGetFormattedCounterArrayW(self.gpu, PDH_FMT_DOUBLE, &mut size, &mut count, None);
            let mut buf = vec![0u64; size as usize / 8 + 1];
            let mut gpu = 0.0;
            if size > 0 && PdhGetFormattedCounterArrayW(self.gpu, PDH_FMT_DOUBLE, &mut size, &mut count, Some(buf.as_mut_ptr().cast())) == 0 {
                for x in std::slice::from_raw_parts(buf.as_ptr() as *const PDH_FMT_COUNTERVALUE_ITEM_W, count as usize) {
                    gpu += x.FmtValue.Anonymous.doubleValue;
                }
            }
            Some((cpu?.clamp(0.0, 100.0), (gpu as f32).clamp(0.0, 100.0)))
        }
    }
}
impl Drop for Load {
    fn drop(&mut self) { unsafe { PdhCloseQuery(self.query); } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firewall_rules_are_read_correctly() {
        let exe = r"C:\Users\a\lan-remote.exe";
        let r = |s: &str| rule(s, exe, Profile::Public);
        assert_eq!(r(r"v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=6|Profile=Public|App=C:\users\a\LAN-remote.exe|Name=x|"), Some(true));
        assert_eq!(r(r"v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=6|App=C:\users\a\LAN-remote.exe|"), Some(true), "no profile means all");
        assert_eq!(r(r"v2.33|Action=Block|Active=TRUE|Dir=In|Protocol=6|Profile=Public|App=C:\users\a\LAN-remote.exe|"), Some(false));
        for other in [r"v2.33|Action=Allow|Active=FALSE|Dir=In|App=C:\users\a\LAN-remote.exe|", r"v2.33|Action=Allow|Active=TRUE|Dir=In|Profile=Private|App=C:\users\a\LAN-remote.exe|",
            r"v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=17|App=C:\users\a\LAN-remote.exe|", r"v2.33|Action=Allow|Active=TRUE|Dir=In|App=C:\other.exe|"] {
            assert_eq!(r(other), None, "{other}");
        }
    }
}
