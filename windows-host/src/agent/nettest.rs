// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The host's half of the tablet's network test.

use super::host::{locked, Host, Tested};
use lanremote_proto::control::*;
use lanremote_proto::datagram::{Opener, Sealer};
use lanremote_proto::secure::{random, Rx, Tx};
use std::io;
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub fn serve(host: &Host, rx: &mut Rx<TcpStream>, tx: &mut Tx<TcpStream>, socket: &TcpStream, name: &str) -> io::Result<()> {
    rx.get_ref().set_read_timeout(Some(Duration::from_secs(90)))?;
    let stop = Arc::new(AtomicBool::new(false));
    let r = (|| loop {
        let m: ToHost = decode(&rx.recv(4096)?).ok_or(io::ErrorKind::InvalidData)?;
        match m {
            ToHost::Echo { port } => {
                let (up, down) = (random(), random());
                let mut local = socket.local_addr()?;
                local.set_port(0);
                let udp = UdpSocket::bind(local)?;
                let to = SocketAddr::new(socket.peer_addr()?.ip(), port);
                udp.connect(to)?;
                udp.set_read_timeout(Some(Duration::from_millis(200)))?;
                tx.send(&encode(&ToClient::Echoing { up, down }))?;
                let stop = stop.clone();
                thread::Builder::new().stack_size(64 << 10).spawn(move || echo(&udp, Opener::new(&up), Sealer::new(&down), &stop))?;
            }
            ToHost::Flood { ms } => {
                let block = encode(&ToClient::Bulk(vec![0x5a; 60_000]));
                let end = Instant::now() + Duration::from_millis(ms.min(10_000) as u64);
                while Instant::now() < end {
                    tx.send(&block)?;
                }
                tx.send(&encode(&ToClient::BulkEnd))?;
            }
            ToHost::Measured(r, points) => {
                *locked(&host.tested) = Some(Tested { time: super::store::unix_now(), device: name.into(), result: r, points });
                host.note(super::host::Level::Info, "Network test", format!("{name}: {:.1} ms average, {} of {} packets lost, {} Mbps", r.average_us as f32 / 1000.0, r.lost, r.sent, r.mbps));
                return Ok(());
            }
            ToHost::Ping => tx.send(&encode(&ToClient::Pong))?,
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
    })();
    stop.store(true, Relaxed);
    r
}

/// Answers authenticated packets only, so it cannot be used to bounce traffic at others.
fn echo(udp: &UdpSocket, mut open: Opener, mut seal: Sealer, stop: &AtomicBool) {
    let mut buf = [0u8; 1500];
    let mut out = Vec::with_capacity(256);
    let mut heard = false;
    while !stop.load(Relaxed) {
        if !heard {
            // Opens the way through this PC's firewall; repeated in case it gets lost.
            seal.seal(&mut out, |v| v.extend_from_slice(&u32::MAX.to_le_bytes()));
            let _ = udp.send(&out);
        }
        while let Ok(n) = udp.recv(&mut buf) {
            if let Some(d) = open.open(&mut buf[..n]) {
                heard = true;
                seal.seal(&mut out, |v| v.extend_from_slice(d));
                let _ = udp.send(&out);
            }
        }
    }
}
