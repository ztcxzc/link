// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! A host for tests beside the real one: testhost PORT FOLDER [control] [files]
//!
//! Listens on this PC only, so an emulator reaches it at 10.0.2.2. It has no window and no tray icon, leaves the display
//! alone, and lets devices only watch unless told otherwise. Codes and events are written to the output.

use lan_remote::agent::host::{locked, Host, Look};
use lan_remote::agent::store::{Settings, Store};
use lanremote_proto::files::Transfers;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (port, folder) = (args[1].parse::<u16>().unwrap(), PathBuf::from(&args[2]));
    let has = |w: &str| args.iter().any(|a| a == w);
    let (control, dir) = (has("control"), folder.join("received"));
    let (mut store, _) = Store::open(&folder.join("host.dat")).unwrap();
    store.set_settings(Settings { fit_display: false, receive_dir: dir.clone(), awake: 2, ..Settings::default() }).unwrap();
    let exe = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("lan-remote.exe");
    let mut host = Host::new(store, exe);
    static HOST: OnceLock<Arc<Host>> = OnceLock::new();
    host.notify = Box::new(move |look| {
        let Some(h) = HOST.get() else { return };
        if look == Look::Code { println!("CODE {}", h.code().unwrap().0) }
    });
    host.clipboard_in = Box::new(|t| println!("CLIPBOARD {} characters", t.chars().count()));
    let files = Arc::new(Transfers::new(dir, Box::new(|| {})));
    host.files_in = Box::new(move |l| {
        let s = l.socket;
        let _ = files.run(l.rx, l.tx, || { let _ = s.shutdown(std::net::Shutdown::Both); });
    });
    let host = Arc::new(host);
    let _ = HOST.set(host.clone());
    let l = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let h = host.clone();
    std::thread::spawn(move || h.listen(l));
    println!("READY");
    let mut seen = 0;
    loop {
        std::thread::sleep(Duration::from_millis(20));
        if !control {
            let mut s = locked(&host.store);
            let keys: Vec<_> = s.devices().iter().filter(|d| d.permissions.control).map(|d| d.key).collect();
            for k in keys { let _ = s.update(&k, |d| d.permissions.control = false); }
        }
        for e in locked(&host.log).iter().filter(|e| e.id > seen) { println!("{:?} {}: {}", e.level, e.event, e.detail) }
        seen = locked(&host.log).back().map_or(seen, |e| e.id);
    }
}
