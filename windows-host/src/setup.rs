// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Installing, updating and removing the program, and switching lock screen access on and off.
//! Everything that needs administrator rights is here, runs in its own short process, and Windows
//! asks the user first.

use crate::helper;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;
use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TITLE: PCWSTR = w!("LAN Remote");
const UNINSTALL: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\LAN Remote");
const OURS: PCWSTR = w!(r"Software\LAN Remote");
const POLICY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Policies\System");
const ATTENTION: PCWSTR = w!("SoftwareSASGeneration");
const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NOTHING: u32 = u32::MAX;
/// The owner has switched lock screen access off, so an update must not switch it on.
const UNWANTED: PCWSTR = w!("LockScreenOff");
/// Exit code of a step: everything is in place, but the firewall refused.
const CLOSED: u32 = 2;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn err(e: windows::core::Error) -> io::Error { io::Error::other(e.message()) }
fn known(id: &windows::core::GUID) -> io::Result<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map_err(err)?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0.cast()));
        Ok(s.map_err(io::Error::other)?.into())
    }
}
/// The licenses of this program and of everything in it, beside the program.
const LICENSES: &str = "Licenses.txt";
fn home() -> io::Result<PathBuf> { Ok(known(&FOLDERID_ProgramFiles)?.join("LAN Remote")) }
pub fn installed_exe() -> io::Result<PathBuf> { Ok(home()?.join("lan-remote.exe")) }
/// Whether this very process runs from the installed copy.
pub fn installed() -> bool {
    matches!((std::env::current_exe(), installed_exe()), (Ok(a), Ok(b)) if helper::same(&a, &b))
}

// ------------------------------------------------------------------ what the user starts

fn dialog(text: &str, style: MESSAGEBOX_STYLE) -> bool {
    unsafe { MessageBoxW(None, &HSTRING::from(text), TITLE, style | MB_SETFOREGROUND) == IDOK }
}
/// How far an installation is.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Windows' question was answered with yes, or with no.
    Allowed,
    Declined,
    /// An error is `true` if only the firewall refused.
    Copied(Result<(), bool>),
    /// What will make the video; `None` means the processor.
    Encoder(Option<String>),
    /// The installed program runs and shows no window of its own, because it knows its devices already.
    Running,
}
/// Installs or updates, with the setup window `owner` in front. Blocking.
pub fn install(owner: isize, tell: impl Fn(Step)) {
    let Ok(exe) = installed_exe() else { return tell(Step::Copied(Err(false))) };
    let first = !exe.exists();
    match elevated(owner, None, "install", || tell(Step::Allowed)) {
        Err(_) => return tell(Step::Declined),
        Ok(0) => tell(Step::Copied(Ok(()))),
        Ok(c) => return tell(Step::Copied(Err(c == CLOSED))),
    }
    tell(Step::Encoder(encoder(&exe)));
    if first { autostart(&exe, true) }
    start(&exe, "--welcome");
    // Its window takes over from ours, if it has something to say.
    let window = crate::window::class_name(false);
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if unsafe { FindWindowW(window, None).is_ok_and(|h| IsWindowVisible(h).as_bool()) } {
            unsafe { let _ = PostMessageW(Some(HWND(owner as _)), WM_CLOSE, WPARAM(0), LPARAM(0)); }
            return;
        }
    }
    tell(Step::Running);
}
/// Replaces this program by a newer one and starts that. Blocking; an error leaves everything as it was.
pub fn update(owner: isize, d: crate::update::Download) -> Result<(), String> {
    match elevated(owner, Some(&d.path), "install", || {}) {
        Err(_) => Err("Windows did not get your permission. Nothing was changed.".into()),
        Ok(1) => Err("The new version could not be put in place. Restart the PC and try again.".into()),
        Ok(_) => { start(&installed_exe().map_err(|e| e.to_string())?, "--updated"); Ok(()) }
    }
}
fn start(exe: &Path, why: &str) {
    unsafe { let _ = AllowSetForegroundWindow(ASFW_ANY); }
    let _ = Command::new(exe).args(["--background", why]).spawn();
}
/// Asks the installed program, which knows how; in a process that can be ended if a driver hangs.
fn encoder(exe: &Path) -> Option<String> {
    use std::process::Stdio;
    let mut c = Command::new(exe).arg("--encoder").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW).spawn().ok()?;
    let mut from = c.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(crate::ipc::recv::<Option<String>>(&mut from).ok().flatten()));
    let r = rx.recv_timeout(Duration::from_secs(10)).ok().flatten();
    let _ = c.kill();
    let _ = c.wait();
    r
}
pub fn uninstall() {
    if !dialog("Remove LAN Remote from this PC?\n\nReceived files stay where they are. Paired devices and settings stay in your user profile for a later installation.", MB_OKCANCEL | MB_ICONQUESTION) {
        return;
    }
    if let Ok(exe) = installed_exe() {
        if elevated(0, None, "remove", || {}).is_ok_and(|c| c == 0) {
            autostart(&exe, false);
            if let Some(f) = crate::agent::store::Store::default_path().parent() {
                crate::agent::display::remove_added(f);
            }
            dialog("LAN Remote was removed.", MB_ICONINFORMATION);
        }
    }
}
pub fn autostart(exe: &Path, on: bool) {
    unsafe {
        let _ = if on { set_text(HKEY_CURRENT_USER, RUN, w!("LAN Remote"), &format!("\"{}\" --background", exe.display())) } else { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("LAN Remote")).ok() };
    }
}
/// Runs one of the steps below with administrator rights and waits for its answer. `program` is another copy that
/// should do it. An error means the user declined.
pub fn elevated(owner: isize, program: Option<&Path>, step: &str, allowed: impl FnOnce()) -> io::Result<u32> {
    let me = std::env::current_exe()?;
    let (exe, args) = (HSTRING::from(program.unwrap_or(&me)), HSTRING::from(format!("--setup {step}")));
    unsafe {
        let mut i = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC, hwnd: HWND(owner as _), lpVerb: w!("runas"), lpFile: PCWSTR(exe.as_ptr()), lpParameters: PCWSTR(args.as_ptr()), nShow: SW_HIDE.0, ..Default::default() };
        ShellExecuteExW(&mut i).map_err(err)?;
        allowed();
        WaitForSingleObject(i.hProcess, 60_000);
        let mut code = 1;
        let _ = GetExitCodeProcess(i.hProcess, &mut code);
        let _ = CloseHandle(i.hProcess);
        Ok(code)
    }
}

// ------------------------------------------------------------------ what administrators may do

pub fn step(name: &str) -> ExitCode {
    let r = match name {
        "install" => put(),
        "remove" => remove(),
        // A copy that anyone can replace must not get SYSTEM rights.
        "lock-on" if installed() => { let _ = unsafe { RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, OURS, UNWANTED) }; lock_on() }
        "lock-off" => lock_off().and_then(|_| set_number(OURS, UNWANTED, 1).map_err(err)),
        _ => Err(io::ErrorKind::InvalidInput.into()),
    };
    match r { Ok(()) => ExitCode::SUCCESS, Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => ExitCode::from(CLOSED as u8), Err(_) => ExitCode::FAILURE }
}

/// Asks a running copy to end, which also lets it say goodbye to the tablet.
fn stop() {
    unsafe {
        let Ok(h) = FindWindowW(crate::agent::run::CLASS, None) else { return };
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let p = OpenProcess(PROCESS_SYNCHRONIZE, false, pid);
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        if let Ok(p) = p {
            WaitForSingleObject(p, 8000);
            let _ = CloseHandle(p);
        }
        // Its window and worker follow a moment later.
        std::thread::sleep(Duration::from_millis(500));
    }
}
/// Puts a file that may still be in use out of the way.
fn clear(exe: &Path) -> io::Result<()> {
    if !exe.exists() || std::fs::remove_file(exe).is_ok() {
        return Ok(());
    }
    let aside = std::env::temp_dir().join(format!("lan-remote-{}.old", std::process::id()));
    std::fs::rename(exe, &aside)?;
    unsafe { let _ = MoveFileExW(&HSTRING::from(aside.as_path()), None, MOVEFILE_DELAY_UNTIL_REBOOT); }
    Ok(())
}
fn quiet(program: &str, args: &str) -> io::Result<bool> {
    let p = known(&FOLDERID_System)?.join(program);
    Ok(Command::new(p).raw_arg(args).creation_flags(CREATE_NO_WINDOW).status()?.success())
}
fn put() -> io::Result<()> {
    let (me, dir, exe) = (std::env::current_exe()?, home()?, installed_exe()?);
    if !helper::same(&me, &exe) {
        stop();
        std::fs::create_dir_all(&dir)?;
        clear(&exe)?;
        std::fs::copy(&me, &exe)?;
    }
    // The licenses ask for their texts to come with every copy of the program.
    std::fs::write(dir.join(LICENSES), crate::window::LICENSES)?;
    let set = |k, v: &str| unsafe { set_text(HKEY_LOCAL_MACHINE, UNINSTALL, k, v).map_err(err) };
    set(w!("DisplayName"), "LAN Remote")?;
    set(w!("DisplayVersion"), env!("CARGO_PKG_VERSION"))?;
    set(w!("DisplayIcon"), &exe.display().to_string())?;
    set(w!("InstallLocation"), &dir.display().to_string())?;
    set(w!("UninstallString"), &format!("\"{}\" --uninstall", exe.display()))?;
    let size = std::fs::metadata(&exe)?.len() as u32 / 1024;
    for (k, v) in [(w!("NoModify"), 1), (w!("NoRepair"), 1), (w!("EstimatedSize"), size)] {
        set_number(UNINSTALL, k, v).map_err(err)?;
    }
    shortcut(&exe)?;
    // Without this a permission prompt or the lock screen would stop everything until somebody walks to the PC.
    // Everything else works without it, so its failure is not one of the installation; Security shows the switch.
    if number(OURS, UNWANTED).is_none() { let _ = lock_on(); }
    firewall(&exe, true)
}
fn remove() -> io::Result<()> {
    let exe = installed_exe()?;
    stop();
    lock_off()?;
    firewall(&exe, false)?;
    let _ = std::fs::remove_file(link()?);
    clear(&exe)?;
    let _ = std::fs::remove_file(home()?.join(LICENSES));
    let _ = std::fs::remove_dir(home()?);
    unsafe {
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, UNINSTALL);
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, OURS);
    }
    Ok(())
}
/// Only the one port, and only for this local network.
fn firewall(exe: &Path, on: bool) -> io::Result<()> {
    let e = exe.display();
    quiet("netsh.exe", &format!(r#"advfirewall firewall delete rule name=all program="{e}""#))?; // fails when there is none
    if on && !quiet("netsh.exe", &format!(r#"advfirewall firewall add rule name="LAN Remote" dir=in action=allow protocol=TCP localport={} remoteip=localsubnet profile=any program="{e}""#, lanremote_proto::CONTROL_PORT))? {
        return Err(io::ErrorKind::ConnectionRefused.into());
    }
    Ok(())
}
fn link() -> io::Result<PathBuf> { Ok(known(&FOLDERID_CommonPrograms)?.join("LAN Remote.lnk")) }
fn shortcut(exe: &Path) -> io::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(err)?;
        l.SetPath(&HSTRING::from(exe)).and_then(|_| l.SetDescription(w!("Use this PC from your Android phone or tablet"))).map_err(err)?;
        l.cast::<IPersistFile>().and_then(|f| f.Save(&HSTRING::from(link().unwrap_or_default().as_path()), true)).map_err(err)
    }
}

/// Creates the service. It runs only while it starts a stream; the signed-in user may start it, nothing more.
fn lock_on() -> io::Result<()> {
    let line = HSTRING::from(format!("\"{}\" --helper", installed_exe()?.display()));
    unsafe {
        let m = OpenSCManagerW(None, None, SC_MANAGER_CREATE_SERVICE).map_err(err)?;
        let made = CreateServiceW(m, helper::NAME, w!("LAN Remote lock screen access"), SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_DEMAND_START, SERVICE_ERROR_NORMAL, &line, None, None, None, None, None);
        let _ = CloseServiceHandle(m);
        let s = match made { Err(e) if e.code() == ERROR_SERVICE_EXISTS.to_hresult() => return Ok(()), r => r.map_err(err)? };
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let rights = w!("D:(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)(A;;CCLCSWRPLORC;;;IU)");
        let r = ConvertStringSecurityDescriptorToSecurityDescriptorW(rights, SDDL_REVISION_1, &mut sd, None).and_then(|_| SetServiceObjectSecurity(s, DACL_SECURITY_INFORMATION, sd));
        LocalFree(Some(HLOCAL(sd.0)));
        if r.is_err() {
            let _ = DeleteService(s);
        }
        let _ = CloseServiceHandle(s);
        r.map_err(err)?;
    }
    // Ctrl+Alt+Del from a service has to be allowed as well. The old value is kept to be put back.
    let old = number(POLICY, ATTENTION);
    if old.unwrap_or(0) & 1 == 0 {
        set_number(OURS, ATTENTION, old.unwrap_or(NOTHING)).and_then(|_| set_number(POLICY, ATTENTION, old.unwrap_or(0) | 1)).map_err(err)?;
    }
    Ok(())
}
fn lock_off() -> io::Result<()> {
    unsafe {
        let m = OpenSCManagerW(None, None, SC_MANAGER_CONNECT).map_err(err)?;
        if let Ok(s) = OpenServiceW(m, helper::NAME, SERVICE_ALL_ACCESS) {
            let r = DeleteService(s);
            let _ = CloseServiceHandle(s);
            r.map_err(err)?;
        }
        let _ = CloseServiceHandle(m);
        if let Some(old) = number(OURS, ATTENTION) {
            if old == NOTHING { let _ = RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, POLICY, ATTENTION); } else { let _ = set_number(POLICY, ATTENTION, old); }
            let _ = RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, OURS, ATTENTION);
        }
    }
    Ok(())
}

fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4);
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_DWORD, None, Some((&mut v as *mut u32).cast()), Some(&mut n)).is_ok().then_some(v) }
}
fn set_number(key: PCWSTR, name: PCWSTR, v: u32) -> windows::core::Result<()> {
    unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, key, name, REG_DWORD.0, Some((&v as *const u32).cast()), 4).ok() }
}
unsafe fn set_text(root: HKEY, key: PCWSTR, name: PCWSTR, v: &str) -> windows::core::Result<()> {
    let v: Vec<u16> = v.encode_utf16().chain([0]).collect();
    RegSetKeyValueW(root, key, name, REG_SZ.0, Some(v.as_ptr().cast()), v.len() as u32 * 2).ok()
}
