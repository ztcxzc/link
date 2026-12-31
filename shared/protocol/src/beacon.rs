// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The host's broadcast. Only a hint where to connect: identity is always proven by the handshake.

use serde::{Deserialize, Serialize};

const MAGIC: &[u8; 8] = b"LANRMT01";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Beacon {
    /// First bytes of the hash of the host's key: stable, and says nothing about the key itself.
    pub id: [u8; 8],
    pub name: String,
    pub port: u16,
    pub busy: bool,
}

impl Beacon {
    pub fn encode(&self) -> Vec<u8> {
        [&MAGIC[..], &crate::control::encode(self)].concat()
    }
    pub fn decode(b: &[u8]) -> Option<Self> {
        let mut x: Self = crate::control::decode(b.strip_prefix(MAGIC)?)?;
        x.name = x.name.chars().filter(|c| !c.is_control()).take(40).collect();
        (x.port != 0).then_some(x)
    }
    pub fn id_of(key: &[u8; 32]) -> [u8; 8] {
        ring::digest::digest(&ring::digest::SHA256, key).as_ref()[..8].try_into().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_and_garbage() {
        let b = Beacon { id: Beacon::id_of(&[1; 32]), name: "PC\n".into(), port: 52712, busy: true };
        assert_eq!(Beacon::decode(&b.encode()), Some(Beacon { name: "PC".into(), ..b }));
        assert_eq!(Beacon::decode(b"LANRMT01"), None);
        assert_eq!(Beacon::decode(b"hello"), None);
    }
}
