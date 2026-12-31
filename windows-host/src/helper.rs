// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Lock screen access. Windows shows the lock screen and its permission prompts on a desktop that
//! only SYSTEM may see, so the stream worker has to run as SYSTEM to reach them.
//!
//! A service does nothing but start that worker, and stops again at once: between sessions nothing
//! runs. It is off until the user switches it on. It only exists for a copy in Program Files, which
//! programs without administrator rights cannot replace, and the worker refuses to take orders from
//! anything but that same program.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, PIPE_ACCESS_OUTBOUND};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Pipes::*;
use windows::Win32::System::RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId};
use windows::Win32::System::Services::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;

pub const NAME: PCWSTR = w!("LanRemoteHelper");
const PIPE: &str = r"\\.\pipe\LanRemote-";
const ATTENTION: &str = "attention";

fn z(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
fn err(e: windows::core::Error) -> io::Error { io::Error::other(e.message()) }

fn service<T>(rights: u32, f: impl FnOnce(SC_HANDLE) -> windows::core::Result<T>) -> io::Result<T> {
    unsafe {
        let m = OpenSCManagerW(None, None, SC_MANAGER_CONNECT).map_err(err)?;
        let r = OpenServiceW(m, NAME, rights).and_then(|s| {
            let r = f(s);
            let _ = CloseServiceHandle(s);
            r
        });
        let _ = CloseServiceHandle(m);
        r.map_err(err)
    }
}
/// Whether lock screen access has been switched on.
pub fn enabled() -> bool {
    service(SERVICE_QUERY_STATUS, |_| Ok(())).is_ok()
}
fn ask(what: &str) -> io::Result<()> {
    let arg = z(what);
    let since = Instant::now();
    loop {
        let r = service(SERVICE_START, |s| unsafe { StartServiceW(s, Some(&[PCWSTR(arg.as_ptr())])).map_err(|e| e) });
        match r {
            // Still ending its previous job, which takes a few milliseconds.
            Err(_) if since.elapsed() < Duration::from_millis(1000) => std::thread::sleep(Duration::from_millis(50)),
            r => return r,
        }
    }
}
/// Presses Ctrl+Alt+Del, which no ordinary program can.
pub fn attention() -> io::Result<()> {
    ask(ATTENTION)
}

// ------------------------------------------------------------------ the agent's side

/// Starts a stream worker with SYSTEM rights and returns the pipes to and from it.
pub fn worker() -> io::Result<(File, File)> {
    let id: [u8; 16] = lanremote_proto::secure::random();
    let name = format!("{PIPE}{}", id.map(|b| format!("{b:02x}")).concat());
    // Only SYSTEM can connect: the session's keys go through here.
    serve(&name, w!("D:P(A;;GA;;;SY)"), || ask(&name))
}
/// Creates both pipes, lets `start` cause the other side to connect, and waits for it.
fn serve(name: &str, who: PCWSTR, start: impl FnOnce() -> io::Result<()>) -> io::Result<(File, File)> {
    let to = pipe(&format!("{name}-in"), who, true)?;
    let from = pipe(&format!("{name}-out"), who, false)?;
    start()?;
    let until = Instant::now() + Duration::from_secs(5);
    for p in [&to, &from] {
        let h = HANDLE(p.as_raw_handle());
        loop {
            match unsafe { ConnectNamedPipe(h, None) } {
                Ok(()) => {}
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => break,
                Err(e) if e.code() == ERROR_PIPE_LISTENING.to_hresult() => {}
                Err(e) => return Err(err(e)),
            }
            if Instant::now() > until {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the helper did not start the stream in time"));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let mode = PIPE_READMODE_BYTE | PIPE_WAIT;
        unsafe { SetNamedPipeHandleState(h, Some(&mode), None, None) }.map_err(err)?;
    }
    Ok((to, from))
}
fn pipe(name: &str, who: PCWSTR, outbound: bool) -> io::Result<File> {
    let n = z(name);
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(who, SDDL_REVISION_1, &mut sd, None).map_err(err)?;
        let a = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
        let open = FILE_FLAG_FIRST_PIPE_INSTANCE | if outbound { PIPE_ACCESS_OUTBOUND } else { PIPE_ACCESS_DUPLEX }; // changing the mode later needs more than reading
        let h = CreateNamedPipeW(PCWSTR(n.as_ptr()), open, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 64 << 10, 64 << 10, 0, Some(&a));
        let e = windows::core::Error::from_win32();
        LocalFree(Some(HLOCAL(sd.0)));
        if h == INVALID_HANDLE_VALUE { Err(err(e)) } else { Ok(File::from_raw_handle(h.0 as RawHandle)) }
    }
}

// ------------------------------------------------------------------ the worker's side

fn program(pid: u32) -> Option<PathBuf> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&b[..n as usize])))
    }
}
pub fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}
/// Connects back to the agent, after making sure that it is one.
pub fn connect(name: &str) -> io::Result<(File, File)> {
    use std::os::windows::fs::OpenOptionsExt;
    if !valid(name) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let open = |end: &str, write: bool| {
        // Without this the other side could act with our rights.
        std::fs::OpenOptions::new().read(!write).write(write).security_qos_flags(windows::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION.0).open(format!("{name}{end}"))
    };
    let (from, to) = (open("-in", false)?, open("-out", true)?);
    let me = std::env::current_exe()?;
    let (mut pid, mut theirs, mut ours) = (0, 0, 1);
    for p in [&from, &to] {
        unsafe {
            GetNamedPipeServerProcessId(HANDLE(p.as_raw_handle()), &mut pid).map_err(err)?;
            ProcessIdToSessionId(pid, &mut theirs).map_err(err)?;
            ProcessIdToSessionId(GetCurrentProcessId(), &mut ours).map_err(err)?;
        }
        if theirs != ours || !program(pid).is_some_and(|p| same(&p, &me)) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok((from, to))
}
fn valid(name: &str) -> bool {
    name.strip_prefix(PIPE).is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Moves the calling thread to the desktop that is in front: the normal one, the lock screen or a
/// permission prompt. Does nothing without the rights for it.
pub fn follow_desktop() {
    thread_local!(static HELD: std::cell::Cell<HDESK> = const { std::cell::Cell::new(HDESK(std::ptr::null_mut())) });
    unsafe {
        let Ok(d) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(GENERIC_ALL.0)) else { return };
        if SetThreadDesktop(d).is_ok() {
            let old = HELD.replace(d);
            if !old.is_invalid() { let _ = CloseDesktop(old); }
        } else {
            let _ = CloseDesktop(d);
        }
    }
}

// ------------------------------------------------------------------ the service

static STATUS: AtomicIsize = AtomicIsize::new(0);

pub fn run() {
    let mut name = z("LanRemoteHelper");
    let table = [SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(service_main) }, SERVICE_TABLE_ENTRYW::default()];
    unsafe { let _ = StartServiceCtrlDispatcherW(table.as_ptr()); }
}
unsafe extern "system" fn control(_: u32, _: u32, _: *mut c_void, _: *mut c_void) -> u32 { 0 }
fn status(state: SERVICE_STATUS_CURRENT_STATE, code: u32) {
    let s = SERVICE_STATUS { dwServiceType: SERVICE_WIN32_OWN_PROCESS, dwCurrentState: state, dwWin32ExitCode: code, ..Default::default() };
    unsafe { let _ = SetServiceStatus(SERVICE_STATUS_HANDLE(STATUS.load(Relaxed) as *mut _), &s); }
}
unsafe extern "system" fn service_main(n: u32, args: *mut PWSTR) {
    let Ok(h) = RegisterServiceCtrlHandlerExW(NAME, Some(control), None) else { return };
    STATUS.store(h.0 as isize, Relaxed);
    status(SERVICE_RUNNING, 0);
    let what = if n > 1 { (*args.add(1)).to_string().unwrap_or_default() } else { String::new() };
    let r = if what == ATTENTION { secure_attention() } else if valid(&what) { launch(&what) } else { Err(E_INVALIDARG.into()) };
    status(SERVICE_STOPPED, r.err().map_or(0, |e| (e.code().0 & 0xffff) as u32));
}
unsafe fn secure_attention() -> windows::core::Result<()> {
    let m = LoadLibraryExW(w!("sas.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
    let f = GetProcAddress(m, windows::core::s!("SendSAS")).ok_or_else(windows::core::Error::from_win32)?;
    let f: unsafe extern "system" fn(i32) = std::mem::transmute(f);
    f(0);
    Ok(())
}
/// Starts the worker as SYSTEM, but in front of the user rather than in the services' own session.
unsafe fn launch(pipe: &str) -> windows::core::Result<()> {
    let (mut mine, mut token) = (HANDLE::default(), HANDLE::default());
    OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY, &mut mine)?;
    let r = DuplicateTokenEx(mine, TOKEN_ALL_ACCESS, None, SecurityIdentification, TokenPrimary, &mut token);
    let _ = CloseHandle(mine);
    r?;
    let session = WTSGetActiveConsoleSessionId();
    let r = SetTokenInformation(token, TokenSessionId, (&session as *const u32).cast(), 4).and_then(|_| {
        let exe = std::env::current_exe().unwrap_or_default();
        let mut line = z(&format!("\"{}\" --stream {pipe}", exe.display()));
        let mut desktop = z(r"winsta0\default");
        let s = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desktop.as_mut_ptr()), ..Default::default() };
        let mut p = PROCESS_INFORMATION::default();
        CreateProcessAsUserW(Some(token), None, Some(PWSTR(line.as_mut_ptr())), None, None, false, CREATE_NO_WINDOW, None, None, &s, &mut p)?;
        let _ = CloseHandle(p.hThread);
        let _ = CloseHandle(p.hProcess);
        Ok(())
    });
    let _ = CloseHandle(token);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_pipe_names_are_accepted() {
        let good = format!("{PIPE}{}", "0a".repeat(16));
        assert!(valid(&good));
        for bad in [String::new(), good.clone() + "0", good.clone() + r"\..\x", good.replace("0a", "zz"), good.replace(r"\\.\", r"\\server\")] {
            assert!(!valid(&bad), "{bad}");
        }
    }
    #[test]
    fn ordinary_programs_cannot_open_the_pipe() {
        let name = format!("{PIPE}{:032x}", std::process::id());
        let system = w!("D:P(A;;GA;;;SY)");
        let _p = pipe(&name, system, true).unwrap();
        assert_eq!(File::open(&name).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(pipe(&name, system, true).is_err(), "a second pipe of that name must be refused");
    }
    #[test]
    fn both_sides_meet_and_notice_the_end() {
        use std::io::{Read, Write};
        let name = format!("{PIPE}{:032x}", std::process::id() as u64 + (1 << 40));
        let n = name.clone();
        let mut other = None;
        let (mut to, mut from) = serve(&name, w!("D:P(A;;GA;;;WD)"), || {
            other = Some(std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                let (mut from, mut to) = connect(&n).unwrap();
                let mut b = [0; 5];
                from.read_exact(&mut b).unwrap();
                to.write_all(&b).unwrap();
                from.read(&mut b)
            }));
            Ok(())
        }).unwrap();
        to.write_all(b"hello").unwrap();
        let mut b = [0; 5];
        from.read_exact(&mut b).unwrap(); // must wait rather than fail while nothing is there
        assert_eq!(&b, b"hello");
        drop(to);
        assert!(!matches!(other.unwrap().join().unwrap(), Ok(1..)), "closing the pipe ends the worker");
    }
}
