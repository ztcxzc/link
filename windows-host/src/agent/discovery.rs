// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Makes the PC findable: Windows' own mDNS service, plus a small broadcast for networks that
//! filter multicast. Both only send, so neither needs a firewall rule.

use lanremote_proto::{beacon::Beacon, BEACON_PORT};
use std::net::{Ipv4Addr, UdpSocket};
use windows::core::PWSTR;
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
use windows::Win32::NetworkManagement::Dns::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Adapter {
    pub name: String,
    pub description: String,
    pub address: Ipv4Addr,
    pub prefix: u8,
    pub gateway: Option<Ipv4Addr>,
    pub mbps: u32,
    pub wireless: bool,
}

unsafe fn wide(p: PWSTR) -> String {
    if p.is_null() { String::new() } else { p.to_string().unwrap_or_default() }
}
unsafe fn v4(a: *const windows::Win32::Networking::WinSock::SOCKADDR) -> Option<Ipv4Addr> {
    let a = a.as_ref()?;
    (a.sa_family == AF_INET).then(|| Ipv4Addr::from(u32::from_be((*(a as *const _ as *const SOCKADDR_IN)).sin_addr.S_un.S_addr)))
}

/// Connected adapters with an IPv4 address. Those with a gateway come first.
pub fn adapters() -> Vec<Adapter> {
    let mut out = Vec::new();
    unsafe {
        let mut size = 16 << 10;
        let mut buf: Vec<u64>;
        loop {
            buf = vec![0; size as usize / 8 + 1];
            let r = GetAdaptersAddresses(AF_INET.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST, None, Some(buf.as_mut_ptr().cast()), &mut size);
            if r == NO_ERROR.0 {
                break;
            }
            if r != ERROR_BUFFER_OVERFLOW.0 {
                return out;
            }
        }
        let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while let Some(a) = p.as_ref() {
            p = a.Next;
            if a.OperStatus != IfOperStatusUp || a.IfType == 24 {
                continue;
            }
            let Some(u) = a.FirstUnicastAddress.as_ref() else { continue };
            let Some(address) = v4(u.Address.lpSockaddr) else { continue };
            out.push(Adapter {
                name: wide(a.FriendlyName),
                description: wide(a.Description),
                address,
                prefix: u.OnLinkPrefixLength,
                gateway: a.FirstGatewayAddress.as_ref().and_then(|g| v4(g.Address.lpSockaddr)),
                mbps: (a.TransmitLinkSpeed / 1_000_000).min(u32::MAX as u64) as u32,
                wireless: a.IfType == 71,
            });
        }
    }
    out.sort_by_key(|a| a.gateway.is_none());
    out
}

/// One announcement on every local network.
pub fn announce(b: &Beacon) {
    let m = b.encode();
    for a in adapters() {
        let host_bits = if a.prefix >= 31 { continue } else { u32::MAX >> a.prefix };
        let to = Ipv4Addr::from(u32::from(a.address) | host_bits);
        if let Ok(s) = UdpSocket::bind((a.address, 0)) {
            let _ = s.set_broadcast(true);
            let _ = s.send_to(&m, (to, BEACON_PORT));
        }
    }
}

/// Registration with the Windows DNS service, which answers mDNS queries on our behalf.
pub struct Mdns {
    _text: [Vec<u16>; 2],
    instance: *mut DNS_SERVICE_INSTANCE,
    request: Box<DNS_SERVICE_REGISTER_REQUEST>,
}

unsafe extern "system" fn registered(_: u32, _: *const core::ffi::c_void, instance: *const DNS_SERVICE_INSTANCE) {
    if !instance.is_null() {
        DnsServiceFreeInstance(instance);
    }
}

impl Mdns {
    pub fn register(name: &str, id: &str, port: u16) -> Option<Self> {
        let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let label: String = name.chars().filter(|c| *c != '.').take(50).collect();
        let mut text = [w(&format!("{label}.{}.local", lanremote_proto::SERVICE_TYPE)), w(&format!("{name}.local"))];
        let (k, v) = (w("id"), w(id));
        unsafe {
            let (keys, values) = ([windows::core::PCWSTR(k.as_ptr())], [windows::core::PCWSTR(v.as_ptr())]);
            let instance = DnsServiceConstructInstance(PWSTR(text[0].as_mut_ptr()), PWSTR(text[1].as_mut_ptr()), None, None, port, 0, 0, 1, keys.as_ptr(), values.as_ptr());
            if instance.is_null() {
                return None;
            }
            let request = Box::new(DNS_SERVICE_REGISTER_REQUEST { Version: DNS_QUERY_REQUEST_VERSION1.0, pServiceInstance: instance, pRegisterCompletionCallback: Some(registered), ..Default::default() });
            const PENDING: u32 = 9506; // DNS_REQUEST_PENDING
            if DnsServiceRegister(&*request, None) != PENDING {
                DnsServiceFreeInstance(instance);
                return None;
            }
            Some(Self { _text: text, instance, request })
        }
    }
}
impl Drop for Mdns {
    fn drop(&mut self) {
        unsafe {
            DnsServiceDeRegister(&*self.request, None);
            // The instance must outlive the asynchronous removal; the process is about to end anyway.
            let _ = self.instance;
        }
    }
}
