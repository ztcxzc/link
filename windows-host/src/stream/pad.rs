// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Game controllers of the tablet, as Xbox 360 controllers on this PC.
//!
//! Windows lets no ordinary program pretend to be a controller that games see. ViGEmBus, a driver by Nefarius that many
//! streaming programs use, does it for us if the user has installed it. This speaks to it directly.

use std::ffi::c_void;
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_SUCCESS};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;

/// How many controllers at once. Most games know no more.
pub const MOST: usize = 4;
const BUS: GUID = GUID::from_u128(0x96E42B22_F5E9_42F8_B043_ED0F932F014F);

const fn code(n: u32) -> u32 { 0x2A << 16 | 2 << 14 | n << 2 }
const PLUG: u32 = code(0x801);
const UNPLUG: u32 = code(0x802);
const VERSION: u32 = code(0x803);
const REPORT: u32 = code(0xA02);

/// Buttons as Windows numbers them, triggers 0 to 255, sticks with up and right positive.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct State { pub buttons: u16, pub left: u8, pub right: u8, pub lx: i16, pub ly: i16, pub rx: i16, pub ry: i16 }

#[repr(C)]
struct Plug { size: u32, serial: u32, kind: u32, vendor: u16, product: u16 }
#[repr(C)]
struct Two { size: u32, value: u32 }
#[repr(C)]
struct Report { size: u32, serial: u32, state: State }

/// The path of a driver that offers this interface, if one is running.
pub(crate) fn interface(what: &GUID) -> Option<Vec<u16>> {
    unsafe {
        let mut n = 0;
        if CM_Get_Device_Interface_List_SizeW(&mut n, what, None, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS || n < 2 { return None }
        let mut v = vec![0u16; n as usize];
        (CM_Get_Device_Interface_ListW(what, None, &mut v, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) == CR_SUCCESS && v[0] != 0).then_some(v)
    }
}
/// Whether the driver is there.
pub fn possible() -> bool { interface(&BUS).is_some() }

struct Bus(HANDLE);
unsafe impl Send for Bus {}
impl Bus {
    fn open() -> Option<Self> {
        let p = interface(&BUS)?;
        let h = unsafe { CreateFileW(PCWSTR(p.as_ptr()), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) }.ok()?;
        let b = Self(h);
        b.ask(VERSION, &Two { size: 8, value: 1 }).then_some(b)
    }
    fn ask<T>(&self, what: u32, with: &T) -> bool {
        let mut n = 0;
        unsafe { DeviceIoControl(self.0, what, Some(with as *const T as *const c_void), size_of::<T>() as u32, None, 0, Some(&mut n), None) }.is_ok()
    }
}
impl Drop for Bus {
    fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } }
}

#[derive(Default, Clone, Copy)]
struct Pad { serial: u32, state: State, told: bool, awake: bool }

/// The controllers of one session. They disappear from Windows together with it.
#[derive(Default)]
pub struct Pads { bus: Option<Bus>, tried: bool, pads: [Pad; MOST] }
impl Pads {
    pub fn plug(&mut self, i: usize, on: bool) {
        let Some(p) = self.pads.get(i).copied() else { return };
        if on == (p.serial != 0) { return }
        if !on {
            if let Some(b) = &self.bus { b.ask(UNPLUG, &Two { size: 8, value: p.serial }); }
            self.pads[i] = Pad::default();
            return;
        }
        if !self.tried { (self.bus, self.tried) = (Bus::open(), true) }
        let Some(b) = &self.bus else { return };
        // Other programs use the same numbers; a taken one is refused.
        if let Some(serial) = (1..64).find(|&serial| b.ask(PLUG, &Plug { size: 16, serial, kind: 0, vendor: 0x045E, product: 0x028E })) {
            self.pads[i] = Pad { serial, ..Pad::default() };
        }
    }
    pub fn change(&mut self, i: usize, f: impl FnOnce(&mut State)) {
        self.plug(i, true);
        let Some(p) = self.pads.get_mut(i) else { return };
        let before = p.state;
        f(&mut p.state);
        p.told &= p.state == before;
    }
    /// Tells Windows what has changed. A controller plugged in just now takes nothing yet and is told next time.
    pub fn tell(&mut self) {
        let Some(b) = &self.bus else { return };
        for p in self.pads.iter_mut().filter(|p| p.serial != 0 && !p.told) {
            let say = |state| b.ask(REPORT, &Report { size: 20, serial: p.serial, state });
            // A new one starts with its sticks off the middle, and the driver keeps back a first report of all at rest,
            // as that is no change to it. One that differs by a hair goes ahead of it.
            if !p.awake { p.awake = say(State { lx: p.state.lx ^ 1, ..p.state }) }
            p.told = p.awake && say(p.state);
        }
    }
    pub fn let_go(&mut self) {
        for p in &mut self.pads { p.told &= p.state == State::default(); p.state = State::default() }
        self.tell();
    }
}
impl Drop for Pads {
    fn drop(&mut self) { for i in 0..MOST { self.plug(i, false) } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::XboxController::{XInputGetState, XINPUT_STATE};

    fn seen() -> Vec<State> {
        (0..4).filter_map(|i| {
            let mut s = XINPUT_STATE::default();
            let g = (unsafe { XInputGetState(i, &mut s) } == 0).then_some(s.Gamepad)?;
            Some(State { buttons: g.wButtons.0, left: g.bLeftTrigger, right: g.bRightTrigger, lx: g.sThumbLX, ly: g.sThumbLY, rx: g.sThumbRX, ry: g.sThumbRY })
        }).collect()
    }
    /// Needs the driver; without it there is nothing to test.
    #[test]
    #[ignore]
    fn games_see_the_controller() {
        if !possible() { return println!("no ViGEmBus on this PC") }
        let (wait, before, mut p) = (|ms| std::thread::sleep(std::time::Duration::from_millis(ms)), seen().len(), Pads::default());
        let all = State { buttons: 0x1001, left: 7, right: 255, lx: -32768, ly: 32767, rx: 1234, ry: -4321 };
        p.plug(0, true);
        let rest = (0..60).find(|_| { p.tell(); wait(50); seen().len() > before && seen().last() == Some(&State::default()) });
        println!("at rest after about {rest:?} x 50 ms");
        assert!(rest.is_some(), "a new controller is not at rest: {:?}", seen());
        p.change(0, |s| *s = all);
        let took = (0..60).find(|_| { p.tell(); wait(50); seen().contains(&all) });
        println!("seen after about {:?} x 50 ms", took);
        assert!(took.is_some(), "{:?}", seen());
        p.let_go();
        wait(100);
        assert!(!seen().contains(&all));
        drop(p);
        wait(500);
        assert_eq!(seen().len(), before);
    }
}
