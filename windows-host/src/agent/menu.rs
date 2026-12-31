// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The tray menu: a normal Windows menu, drawn in the application's colours.

use std::sync::OnceLock;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;

const fn rgb(c: u32) -> COLORREF {
    COLORREF((c & 0xff) << 16 | c & 0xff00 | c >> 16)
}

struct Row {
    id: usize,
    text: Vec<u16>,
    second: Vec<u16>,
    colour: u32,
    dot: bool,
    line: bool,
    height: i32,
}

/// Fonts for this process only; the files are part of the program.
pub fn fonts() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        for f in crate::FONTS {
            let n = 0;
            unsafe { AddFontMemResourceEx(f.as_ptr().cast(), f.len() as u32, None, &n) };
        }
    });
}

unsafe extern "system" fn draw(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    let dpi = GetDpiForSystem() as i32;
    let px = |v: i32| (v * dpi + 48) / 96;
    match m {
        WM_MEASUREITEM => {
            let i = &mut *(lp.0 as *mut MEASUREITEMSTRUCT);
            let r = &*(i.itemData as *const Row);
            i.itemWidth = px(264 - 16) as u32; // Windows adds the width of a check mark
            i.itemHeight = px(r.height) as u32;
            LRESULT(1)
        }
        WM_DRAWITEM => {
            let i = &*(lp.0 as *const DRAWITEMSTRUCT);
            let r = &*(i.itemData as *const Row);
            let fill = |r: &RECT, c: u32| { let b = CreateSolidBrush(rgb(c)); FillRect(i.hDC, r, b); let _ = DeleteObject(b.into()); };
            let on = i.itemState.0 & ODS_SELECTED.0 != 0 && r.id != 0;
            fill(&i.rcItem, if on { 0x24282B } else { 0x1B1E20 });
            if r.line {
                fill(&RECT { bottom: i.rcItem.top + 1, ..i.rcItem }, 0x30353A);
            }
            SetBkMode(i.hDC, TRANSPARENT);
            let text = |t: &[u16], face: PCWSTR, size: i32, weight: i32, colour: u32, mut at: RECT| {
                let f = CreateFontW(-px(size), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, face);
                let old = SelectObject(i.hDC, f.into());
                SetTextColor(i.hDC, rgb(colour));
                DrawTextW(i.hDC, &mut t.to_vec(), &mut at, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                SelectObject(i.hDC, old);
                let _ = DeleteObject(f.into());
            };
            let mut at = RECT { left: i.rcItem.left + px(16), right: i.rcItem.right - px(16), ..i.rcItem };
            if r.second.is_empty() {
                text(&r.text, w!("Barlow Medium"), 14, 500, r.colour, at);
            } else {
                if r.dot {
                    let y = i.rcItem.top + px(15);
                    fill(&RECT { left: at.left, top: y, right: at.left + px(8), bottom: y + px(8) }, 0x6FB58A);
                }
                at.left += px(16);
                text(&r.text, w!("Barlow Medium"), 14, 500, r.colour, RECT { top: at.top + px(8), bottom: at.top + px(30), ..at });
                text(&r.second, w!("IBM Plex Mono"), 12, 400, 0x9BA3A9, RECT { top: at.top + px(31), bottom: at.top + px(49), ..at });
            }
            LRESULT(1)
        }
        _ => windows::Win32::UI::Shell::DefSubclassProc(h, m, wp, lp),
    }
}

/// 1 open, 2 end session, 3 pause or resume, 4 quit, 0 nothing.
pub unsafe fn show(h: HWND, x: i32, y: i32, live: Option<(String, u64)>, paused: bool) -> i32 {
    use windows::Win32::UI::Shell::{RemoveWindowSubclass, SetWindowSubclass};
    fonts();
    let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let row = |id, text: &str, colour, line| Row { id, text: u(text), second: vec![], colour, dot: false, line, height: 36 };
    let mut rows = Vec::new();
    match &live {
        Some((n, s)) => rows.push(Row { second: u(&format!("Session {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)), dot: true, height: 56, ..row(0, &format!("{n} connected"), 0xE6E8E9, false) }),
        None => rows.push(Row { second: u(if paused { "Not accepting connections" } else { "Ready for connections" }), dot: !paused, height: 56, ..row(0, "No device connected", 0xE6E8E9, false) }),
    }
    rows.push(row(1, "Open LAN Remote Host", 0xE6E8E9, true));
    if live.is_some() {
        rows.push(row(2, "End session", 0xD9675F, false));
    }
    rows.push(row(3, if paused { "Accept connections" } else { "Pause accepting connections" }, 0xE6E8E9, false));
    rows.push(row(4, "Quit", 0x9BA3A9, true));
    let Ok(menu) = CreatePopupMenu() else { return 0 };
    let back = CreateSolidBrush(rgb(0x1B1E20));
    let _ = SetMenuInfo(menu, &MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_BACKGROUND | MIM_STYLE, dwStyle: MNS_NOCHECK, hbrBack: back, ..Default::default() });
    for r in &rows {
        let i = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE | MIIM_ID | MIIM_DATA | MIIM_STATE | MIIM_STRING, fType: MFT_OWNERDRAW,
            fState: if r.id == 0 { MFS_DISABLED } else { MFS_ENABLED }, wID: r.id as u32, dwItemData: r as *const Row as usize, ..Default::default()
        };
        let _ = InsertMenuItemW(menu, u32::MAX, true, &i);
    }
    let _ = SetWindowSubclass(h, Some(draw), 1, 0);
    let _ = SetForegroundWindow(h); // otherwise the menu stays open when clicking elsewhere
    let r = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_BOTTOMALIGN | TPM_NONOTIFY | TPM_RIGHTBUTTON).0, x, y, h, None);
    let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
    let _ = RemoveWindowSubclass(h, Some(draw), 1);
    let _ = DestroyMenu(menu);
    let _ = DeleteObject(back.into());
    r.0
}
