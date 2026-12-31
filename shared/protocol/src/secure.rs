// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Device identity, the encrypted control connection, and pairing.
//!
//! Every connection is a Noise XX handshake between the two devices' permanent X25519 keys. A known
//! key is the authorisation. An unknown client may only pair: both sides run SPAKE2 over the
//! six-digit code, bound to this exact handshake, so an eavesdropper learns nothing, a man in the
//! middle fails, and every guess costs one attempt that the host counts.

use ring::{digest, hmac};
use snow::{params::NoiseParams, Builder, StatelessTransportState};
use spake2::{Ed25519Group, Identity as SpakeId, Password, Spake2};
use std::io::{self, Read, Write};
use std::sync::Arc;

const PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const PROLOGUE: &[u8] = b"LAN-Remote 1";
const CHUNK: usize = 65535 - 16;

pub type PublicKey = [u8; 32];

#[derive(Clone)]
pub struct Identity {
    pub public: PublicKey,
    pub private: [u8; 32],
}

fn params() -> NoiseParams {
    PATTERN.parse().unwrap()
}
fn bad<E: std::fmt::Display>(e: E) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

impl Identity {
    pub fn generate() -> Self {
        let k = Builder::new(params()).generate_keypair().expect("system random numbers");
        Self { public: k.public.try_into().unwrap(), private: k.private.try_into().unwrap() }
    }
}

/// Short form for people to compare: SHA-256 of the key, first 10 bytes.
pub fn fingerprint(k: &PublicKey) -> String {
    let d = digest::digest(&digest::SHA256, k);
    let hex: Vec<String> = d.as_ref()[..10].chunks(2).map(|c| format!("{:02x}{:02x}", c[0], c[1])).collect();
    format!("SHA256:{}", hex.join(":"))
}

fn write_frame(w: &mut impl Write, b: &[u8]) -> io::Result<()> {
    // One write call, so that a small message leaves as one TCP segment.
    let mut v = Vec::with_capacity(b.len() + 2);
    v.extend_from_slice(&(b.len() as u16).to_le_bytes());
    v.extend_from_slice(b);
    w.write_all(&v)
}
fn read_frame(r: &mut impl Read, buf: &mut Vec<u8>) -> io::Result<()> {
    let mut n = [0; 2];
    r.read_exact(&mut n)?;
    buf.resize(u16::from_le_bytes(n) as usize, 0);
    r.read_exact(buf)
}

pub struct Secured {
    pub peer: PublicKey,
    /// Unique to this connection and known to both ends.
    pub binding: [u8; 32],
    state: Arc<StatelessTransportState>,
}

pub fn handshake<S: Read + Write>(s: &mut S, me: &Identity, client: bool) -> io::Result<Secured> {
    let b = Builder::new(params()).prologue(PROLOGUE).local_private_key(&me.private);
    let mut h = if client { b.build_initiator() } else { b.build_responder() }.map_err(bad)?;
    let (mut out, mut inp) = (vec![0; 256], Vec::new());
    while !h.is_handshake_finished() {
        if h.is_my_turn() {
            let n = h.write_message(&[], &mut out).map_err(bad)?;
            write_frame(s, &out[..n])?;
        } else {
            read_frame(s, &mut inp)?;
            if inp.len() > 256 {
                return Err(bad("oversized handshake"));
            }
            h.read_message(&inp, &mut out).map_err(bad)?;
        }
    }
    let peer = h.get_remote_static().and_then(|k| k.try_into().ok()).ok_or_else(|| bad("no peer key"))?;
    let binding = h.get_handshake_hash().try_into().map_err(|_| bad("hash size"))?;
    Ok(Secured { peer, binding, state: Arc::new(h.into_stateless_transport_mode().map_err(bad)?) })
}

/// Sending half. The nonce is a counter, and TCP keeps both ends in step.
pub struct Tx<W> {
    w: W,
    state: Arc<StatelessTransportState>,
    n: u64,
    buf: Vec<u8>,
}
pub struct Rx<R> {
    r: R,
    state: Arc<StatelessTransportState>,
    n: u64,
    buf: Vec<u8>,
}

impl Secured {
    pub fn split<R: Read, W: Write>(self, r: R, w: W) -> (Rx<R>, Tx<W>) {
        (Rx { r, state: self.state.clone(), n: 0, buf: Vec::new() }, Tx { w, state: self.state, n: 0, buf: Vec::new() })
    }
}

impl<W: Write> Tx<W> {
    /// Sends one message of any size as `[u32 length]` followed by encrypted chunks.
    pub fn send(&mut self, m: &[u8]) -> io::Result<()> {
        let head = (m.len() as u32).to_le_bytes();
        if m.len() + 4 <= CHUNK {
            let mut v = Vec::with_capacity(m.len() + 4);
            v.extend_from_slice(&head);
            v.extend_from_slice(m);
            return self.chunk(&v);
        }
        self.chunk(&head)?;
        m.chunks(CHUNK).try_for_each(|c| self.chunk(c))
    }
    fn chunk(&mut self, c: &[u8]) -> io::Result<()> {
        self.buf.resize(c.len() + 16, 0);
        let n = self.state.write_message(self.n, c, &mut self.buf).map_err(bad)?;
        self.n += 1;
        write_frame(&mut self.w, &self.buf[..n])
    }
    pub fn get_ref(&self) -> &W {
        &self.w
    }
}

impl<R: Read> Rx<R> {
    pub fn recv(&mut self, max: usize) -> io::Result<Vec<u8>> {
        let mut first = self.chunk()?;
        if first.len() < 4 {
            return Err(bad("short message"));
        }
        let len = u32::from_le_bytes(first[..4].try_into().unwrap()) as usize;
        if len > max {
            return Err(bad("message too large"));
        }
        first.drain(..4);
        while first.len() < len {
            let c = self.chunk()?;
            if c.is_empty() {
                return Err(bad("empty chunk"));
            }
            first.extend_from_slice(&c);
        }
        if first.len() != len { Err(bad("length mismatch")) } else { Ok(first) }
    }
    fn chunk(&mut self) -> io::Result<Vec<u8>> {
        read_frame(&mut self.r, &mut self.buf)?;
        let mut out = vec![0; self.buf.len()];
        let n = self.state.read_message(self.n, &self.buf, &mut out).map_err(bad)?;
        self.n += 1;
        out.truncate(n);
        Ok(out)
    }
    /// The stream it reads from. Timeouts must be set here: on Windows each copy of a socket has its own.
    pub fn get_ref(&self) -> &R {
        &self.r
    }
}

/// One pairing attempt. The client starts; the host proves itself only after the client did.
pub struct Pairing {
    spake: Spake2<Ed25519Group>,
    binding: [u8; 32],
}
pub struct Proof {
    key: hmac::Key,
    binding: [u8; 32],
}

impl Pairing {
    pub fn new(code: &str, client: bool, client_key: &PublicKey, host_key: &PublicKey, binding: &[u8; 32]) -> (Self, Vec<u8>) {
        let id = |who: &[u8], k: &PublicKey| SpakeId::new(&[who, k, binding].concat());
        let (a, b, pw) = (id(b"client", client_key), id(b"host", host_key), Password::new(code.as_bytes()));
        let (spake, m) = if client { Spake2::<Ed25519Group>::start_a(&pw, &a, &b) } else { Spake2::<Ed25519Group>::start_b(&pw, &a, &b) };
        (Self { spake, binding: *binding }, m)
    }
    pub fn finish(self, theirs: &[u8]) -> Option<Proof> {
        let k = self.spake.finish(theirs).ok()?;
        Some(Proof { key: hmac::Key::new(hmac::HMAC_SHA256, &k), binding: self.binding })
    }
}

impl Proof {
    fn text(&self, client: bool) -> Vec<u8> {
        [if client { &b"client proves"[..] } else { &b"host proves"[..] }, &self.binding].concat()
    }
    pub fn mac(&self, client: bool) -> [u8; 32] {
        hmac::sign(&self.key, &self.text(client)).as_ref().try_into().unwrap()
    }
    pub fn check(&self, client: bool, mac: &[u8; 32]) -> bool {
        hmac::verify(&self.key, &self.text(client), mac).is_ok()
    }
}

pub fn random<const N: usize>() -> [u8; N] {
    use ring::rand::SecureRandom;
    let mut b = [0; N];
    ring::rand::SystemRandom::new().fill(&mut b).expect("system random numbers");
    b
}

/// Six digits without modulo bias.
pub fn pairing_code() -> String {
    loop {
        let n = u32::from_le_bytes(random());
        if n < 4_294_000_000 {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    fn pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        (TcpStream::connect(l.local_addr().unwrap()).unwrap(), l.accept().unwrap().0)
    }

    #[test]
    fn connection_and_messages() {
        let (mut c, mut h) = pair();
        let (ci, hi) = (Identity::generate(), Identity::generate());
        let (hp, cp) = (hi.public, ci.public);
        let t = std::thread::spawn(move || {
            let s = handshake(&mut h, &hi, false).unwrap();
            assert_eq!(s.peer, cp);
            let b = s.binding;
            let (mut r, mut w) = s.split(h.try_clone().unwrap(), h);
            for _ in 0..5 {
                let m = r.recv(1 << 20).unwrap();
                w.send(&m).unwrap();
            }
            assert!(r.recv(10).is_err(), "over the limit");
            b
        });
        let s = handshake(&mut c, &ci, true).unwrap();
        assert_eq!(s.peer, hp);
        let b = s.binding;
        let (mut r, mut w) = s.split(c.try_clone().unwrap(), c);
        for n in [0, 1, CHUNK - 4, CHUNK - 3, 300_000] {
            let m: Vec<u8> = (0..n).map(|i| i as u8).collect();
            w.send(&m).unwrap();
            assert!(r.recv(1 << 20).unwrap() == m);
        }
        w.send(&[0; 11]).unwrap();
        assert_eq!(t.join().unwrap(), b);
    }

    #[test]
    fn pairing_needs_the_code_and_the_same_connection() {
        let (c, h) = (Identity::generate().public, Identity::generate().public);
        let run = |cc: &str, hc: &str, cb: [u8; 32], hb: [u8; 32]| {
            let (a, am) = Pairing::new(cc, true, &c, &h, &cb);
            let (b, bm) = Pairing::new(hc, false, &c, &h, &hb);
            let (a, b) = (a.finish(&bm).unwrap(), b.finish(&am).unwrap());
            (b.check(true, &a.mac(true)), a.check(false, &b.mac(false)), b.check(false, &a.mac(true)))
        };
        assert_eq!(run("482913", "482913", [1; 32], [1; 32]), (true, true, false));
        assert_eq!(run("482913", "482914", [1; 32], [1; 32]), (false, false, false));
        assert_eq!(run("482913", "482913", [1; 32], [2; 32]), (false, false, false));
        let (a, _) = Pairing::new("1", true, &c, &h, &[0; 32]);
        assert!(a.finish(&[1, 2, 3]).is_none());
    }

    #[test]
    fn codes_have_six_digits() {
        for _ in 0..200 {
            assert!(pairing_code().len() == 6 && pairing_code().bytes().all(|b| b.is_ascii_digit()));
        }
    }

    #[test]
    fn decoding_garbage_never_panics() {
        for i in 0..50_000u32 {
            let b = digest::digest(&digest::SHA256, &i.to_le_bytes());
            let _ = crate::control::decode::<crate::control::ToHost>(&b.as_ref()[..i as usize % 33]);
            let _ = crate::control::decode::<crate::control::ToClient>(&b.as_ref()[..i as usize % 33]);
        }
    }
}
