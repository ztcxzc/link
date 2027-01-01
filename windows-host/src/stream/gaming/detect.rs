// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Is the program in front a game?
//!
//! Windows keeps a list of games for its own Game Mode, which comes first. Then: where stores put games, the file
//! every Xbox game carries, files of the common engines beside the program, their kinds of window, and Direct3D
//! owning the whole screen. Only names, places and the registry are looked at; games with cheat protection do not
//! like anybody in their memory.

use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::{w, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Game { pid: u32, name: String },
    /// Something that lies over a game and says nothing about it.
    Overlay,
    Other,
}

/// Programs that start games, or show them, and are none.
const NOT: &[&str] = &[
    "steam", "steamwebhelper", "steamservice", "epicgameslauncher", "epicwebhelper", "eadesktop", "ealauncher", "origin", "galaxyclient", "galaxyclient helper",
    "battle.net", "upc", "ubisoftconnect", "uplaywebcore", "riotclientservices", "riotclientux", "riotclientuxrender", "riot client", "rockstarservice", "socialclubhelper",
    "minecraftlauncher", "xboxpcapp", "xboxapp", "gamelaunchhelper", "launcher", "playnite.desktopapp", "playnite.fullscreenapp", "heroic", "itch", "amazon games ui",
    "chrome", "msedge", "msedgewebview2", "firefox", "opera", "brave", "vivaldi", "explorer", "unity", "unity hub", "unrealeditor", "ue4editor", "godot", "blender", "obs64",
    "wallpaper32", "wallpaper64", "vrmonitor", "vrserver", "unitycrashhandler64", "unitycrashhandler32", "crashreportclient", "discord", "vlc", "cheatengine-x86_64",
    "easyanticheat", "easyanticheat_eos", "start_protected_game", "beservice",
];
const OVERLAYS: &[&str] = &["gamebar", "gamebarftserver", "gameoverlayui", "gameoverlayui64", "textinputhost", "lan-remote", "armourycratese", "armourycrate.usersessionhelper", "rtss", "nvidia overlay", "amdrssrcext", "radeonsoftware", "shellexperiencehost"];

fn stem(path: &str) -> String {
    Path::new(path).file_stem().unwrap_or_default().to_string_lossy().to_lowercase()
}
/// The folder below one of the places where stores put games: its name is the game's.
fn store_folder(path: &str) -> Option<&str> {
    let low = path.to_ascii_lowercase();
    ["\\steamapps\\common\\", "\\xboxgames\\", "\\epic games\\", "\\gog games\\", "\\gog galaxy\\games\\", "\\riot games\\", "\\ea games\\", "\\origin games\\", "\\ubisoft game launcher\\games\\", "\\rockstar games\\", "\\amazon games\\library\\"]
        .iter().find_map(|p| {
            let rest = &path[low.find(p)? + p.len()..];
            let name = rest.split('\\').next()?;
            (rest.len() > name.len() && !["launcher", "riot client", "steamworks shared", "social club", "directxredist", "steamvr", "wallpaper_engine"].contains(&name.to_ascii_lowercase().as_str())).then_some(name)
        })
}
/// Files that tell a game, beside the program or a few folders above it.
fn files_say_so(path: &str) -> bool {
    let Some(dir) = Path::new(path).parent() else { return false };
    let beside = ["UnityPlayer.dll", "GameAssembly.dll", "steam_api64.dll", "steam_api.dll", "EOSSDK-Win64-Shipping.dll", "galaxy64.dll"];
    beside.iter().any(|f| dir.join(f).is_file()) || dir.ancestors().take(5).any(|d| d.join("MicrosoftGame.config").is_file())
}

/// What is known about a window without asking it.
#[derive(Default)]
struct Window { pid: u32, path: String, class: String, title: String, family: String, whole_screen: bool }

/// `listed`: Windows itself knows this as a game.
fn judge(w: &Window, listed: impl Fn(&Window) -> bool, files: impl Fn(&str) -> bool) -> Look {
    let exe = stem(&w.path);
    if OVERLAYS.contains(&exe.as_str()) { return Look::Overlay }
    if exe.is_empty() || NOT.contains(&exe.as_str()) { return Look::Other }
    let folder = store_folder(&w.path);
    let java = (exe == "javaw" || exe == "java") && w.title.starts_with("Minecraft");
    let engine = ["UnrealWindow", "UnityWndClass", "Valve001", "SDL_app_game", "CryENGINE"].contains(&w.class.as_str());
    // Windows' own folder holds no games, whatever covers the screen.
    let system = w.path.to_ascii_lowercase().starts_with("c:\\windows\\");
    if !(folder.is_some() || java || engine || (w.whole_screen && !system) || listed(w) || files(&w.path)) { return Look::Other }
    let title = w.title.trim();
    let name = match folder { Some(f) => f.into(), None if !title.is_empty() && title.chars().count() <= 48 => title.into(), None => Path::new(&w.path).file_stem().unwrap_or_default().to_string_lossy().into_owned() };
    Look::Game { pid: w.pid, name }
}

/// Windows' list: programs by path, and apps from its store by their family.
fn windows_lists(w: &Window) -> bool {
    unsafe {
        let text = |key: HKEY, name: PCWSTR| {
            let (mut b, mut n) = ([0u16; 600], 1200);
            RegGetValueW(key, None, name, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).is_ok().then(|| String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
        };
        let names = |key: HKEY| (0..).map_while(move |i| {
            let (mut b, mut n) = ([0u16; 256], 256);
            RegEnumKeyExW(key, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None).is_ok().then(|| HSTRING::from_wide(&b[..n as usize]))
        });
        // As the system's own account, which the helper gives us, "current user" would be somebody else.
        names(HKEY_USERS).any(|user| {
            let mut list = HKEY::default();
            if RegOpenKeyExW(HKEY_USERS, &HSTRING::from(format!("{user}\\System\\GameConfigStore\\Children")), None, KEY_READ, &mut list).is_err() { return false }
            let found = names(list).any(|child| {
                let mut c = HKEY::default();
                if RegOpenKeyExW(list, &child, None, KEY_READ, &mut c).is_err() { return false }
                let hit = text(c, w!("MatchedExeFullPath")).is_some_and(|p| p.eq_ignore_ascii_case(&w.path))
                    || !w.family.is_empty() && text(c, w!("UtmItemId")).is_some_and(|u| u.strip_prefix("P~").and_then(|u| u.split('!').next()) == Some(&w.family));
                let _ = RegCloseKey(c);
                hit
            });
            let _ = RegCloseKey(list);
            found
        })
    }
}

fn process(pid: u32) -> (String, String) {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return Default::default() };
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let path = if QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok() { String::from_utf16_lossy(&b[..n as usize]) } else { String::new() };
        let mut n = 128;
        let family = if windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName(p, &mut n, Some(PWSTR(b.as_mut_ptr()))).is_ok() { String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1)]) } else { String::new() };
        let _ = CloseHandle(p);
        (path, family)
    }
}
fn alive(pid: u32) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0;
        let ok = GetExitCodeProcess(p, &mut code).is_ok() && code == 259; // still active
        let _ = CloseHandle(p);
        ok
    }
}

/// Looks at the window in front. Remembers the last answer, because the files of a game do not change.
#[derive(Default)]
pub struct Eyes { last: Option<(isize, u32, bool, String, Look)> }
impl Eyes {
    pub fn look(&mut self) -> Look {
        unsafe {
            let front = GetForegroundWindow();
            if front.is_invalid() { return Look::Overlay }
            let mut pid = 0;
            GetWindowThreadProcessId(front, Some(&mut pid));
            let words = |f: unsafe fn(HWND, &mut [u16]) -> i32| { let mut b = [0u16; 256]; let n = f(front, &mut b); String::from_utf16_lossy(&b[..n.max(0) as usize]) };
            let whole = SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
            let title = words(|h, b| GetWindowTextW(h, b));
            if let Some((h, p, w, t, l)) = &self.last { if (*h, *p, *w, t) == (front.0 as isize, pid, whole, &title) { return l.clone() } }
            let (mut path, mut family) = process(pid);
            if stem(&path) == "applicationframehost" {
                // Apps from the store live in a frame that belongs to Windows.
                unsafe extern "system" fn inner(h: HWND, to: LPARAM) -> BOOL {
                    let (frame, found) = &mut *(to.0 as *mut (u32, u32));
                    let mut pid = 0;
                    GetWindowThreadProcessId(h, Some(&mut pid));
                    if pid != *frame { *found = pid }
                    (*found == 0).into()
                }
                let mut look = (pid, 0);
                let _ = EnumChildWindows(Some(front), Some(inner), LPARAM(&mut look as *mut _ as isize));
                if look.1 != 0 { pid = look.1; (path, family) = process(pid) }
            }
            let win = Window { pid, path, class: words(|h, b| GetClassNameW(h, b)), title: title.clone(), family, whole_screen: whole };
            let l = judge(&win, windows_lists, files_say_so);
            self.last = Some((front.0 as isize, pid, whole, title, l.clone()));
            l
        }
    }
}

/// Turns what is in front into one steady answer.
#[derive(Default)]
pub struct Watch {
    /// The game that is on, and since when it has not been in front.
    on: Option<(u32, String, Option<Instant>)>,
    /// A game that may be about to be on.
    coming: Option<(u32, Instant)>,
}
impl Watch {
    /// A splash screen or a passing window is not a game yet.
    const SETTLE: Duration = Duration::from_millis(800);
    /// Looking something up does not end a game.
    const AWAY: Duration = Duration::from_secs(6);

    pub fn see(&mut self, l: Look, now: Instant, alive: impl Fn(u32) -> bool) -> Option<&str> {
        match l {
            Look::Game { pid, name } => match &mut self.on {
                Some((p, n, away)) if *p == pid => { *n = name; *away = None }
                // From one game, or its launcher window, to the next: nothing to switch.
                Some(on) => *on = (pid, name, None),
                None => match self.coming {
                    Some((p, t)) if p == pid => if now.duration_since(t) >= Self::SETTLE { (self.on, self.coming) = (Some((pid, name, None)), None) },
                    _ => self.coming = Some((pid, now)),
                },
            },
            Look::Overlay => {
                if self.on.as_ref().is_some_and(|(p, ..)| !alive(*p)) { self.on = None }
            }
            Look::Other => {
                self.coming = None;
                if let Some((p, _, away)) = &mut self.on {
                    let since = *away.get_or_insert(now);
                    if now.duration_since(since) >= Self::AWAY || !alive(*p) { self.on = None }
                }
            }
        }
        self.on.as_ref().map(|(_, n, _)| n.as_str())
    }
}
pub fn running(pid: u32) -> bool { alive(pid) }

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str) -> Window { Window { pid: 1, path: path.into(), ..Default::default() } }
    fn of(w: &Window) -> Look { judge(w, |_| false, |_| false) }
    fn game(name: &str) -> Look { Look::Game { pid: 1, name: name.into() } }

    #[test]
    fn places_and_windows() {
        assert_eq!(of(&at(r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe")), game("Counter-Strike Global Offensive"));
        assert_eq!(of(&at(r"D:\XboxGames\Halo Infinite\Content\HaloInfinite.exe")), game("Halo Infinite"));
        assert_eq!(of(&at(r"C:\Program Files\Epic Games\Fortnite\FortniteGame\Binaries\Win64\FortniteClient-Win64-Shipping.exe")), game("Fortnite"));
        for no in [r"C:\Program Files (x86)\Steam\steam.exe", r"C:\Program Files\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe", r"C:\Program Files\Epic Games\Launcher\x.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe", r"C:\Windows\System32\notepad.exe", r"C:\XboxGames\Minecraft Launcher\Content\MinecraftLauncher.exe", r"C:\Program Files (x86)\Steam\steamapps\common\Blender\blender.exe", ""] {
            assert_eq!(of(&at(no)), Look::Other, "{no}");
        }
        assert_eq!(of(&at(r"C:\x\GameBar.exe")), Look::Overlay);
        // A film in a browser fills the screen too; a program nobody knows that owns it through Direct3D is a game.
        assert_eq!(of(&Window { whole_screen: true, ..at(r"C:\x\chrome.exe") }), Look::Other);
        assert_eq!(of(&Window { whole_screen: true, ..at(r"C:\Windows\System32\mstsc.exe") }), Look::Other);
        assert_eq!(of(&Window { whole_screen: true, title: "Old Game".into(), ..at(r"D:\old\play.exe") }), game("Old Game"));
        assert_eq!(of(&Window { class: "UnrealWindow".into(), ..at(r"D:\mine\Thing.exe") }), game("Thing"));
        assert_eq!(of(&Window { title: "Minecraft 1.21".into(), ..at(r"C:\java\bin\javaw.exe") }), game("Minecraft 1.21"));
        assert_eq!(of(&Window { title: "Ledger".into(), ..at(r"C:\java\bin\javaw.exe") }), Look::Other);
        assert_eq!(judge(&at(r"D:\g\a.exe"), |_| true, |_| false), game("a"));
        assert_eq!(judge(&at(r"D:\g\steam.exe"), |_| true, |_| true), Look::Other);
    }

    #[test]
    fn steady_through_short_changes() {
        let (mut w, t) = (Watch::default(), Instant::now());
        let g = |p| Look::Game { pid: p, name: format!("g{p}") };
        let mut see = |ms: u64, l: Look, alive: bool| w.see(l, t + Duration::from_millis(ms), |_| alive).map(str::to_string);
        assert_eq!(see(0, g(1), true), None);
        assert_eq!(see(250, Look::Other, true), None);
        assert_eq!(see(500, g(1), true), None);
        assert_eq!(see(1000, g(1), true), None);
        assert_eq!(see(1300, g(1), true).as_deref(), Some("g1"));
        assert_eq!(see(2000, Look::Other, true).as_deref(), Some("g1"), "a short look elsewhere");
        assert_eq!(see(7900, Look::Other, true).as_deref(), Some("g1"));
        assert_eq!(see(7950, g(1), true).as_deref(), Some("g1"));
        assert_eq!(see(8000, Look::Overlay, true).as_deref(), Some("g1"));
        assert_eq!(see(60_000, Look::Overlay, true).as_deref(), Some("g1"));
        assert_eq!(see(60_250, g(2), true).as_deref(), Some("g2"), "the launcher started the real one");
        assert_eq!(see(61_000, Look::Other, true).as_deref(), Some("g2"));
        assert_eq!(see(67_000, Look::Other, true), None);
        see(70_000, g(3), true);
        assert!(see(71_000, g(3), true).is_some());
        assert_eq!(see(71_250, Look::Other, false), None, "closed");
    }

    /// Prints what it makes of every game Windows lists here, and of some that are none.
    #[test]
    #[ignore = "depends on what is installed"]
    fn on_this_pc() {
        println!("{:?}", Eyes::default().look());
        for p in std::env::var("LOOK").unwrap_or_default().split(';').filter(|p| !p.is_empty()) { println!("{p}: {:?}", judge(&at(p), windows_lists, files_say_so)) }
    }
}
