// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The video encoder: AMD's own interface where there is one, because it is the quickest there, then
//! whatever the graphics driver offers through Windows, and the processor when nothing else works.

use super::mf;

use lanremote_proto::control::Codec;
use std::ffi::{c_char, c_int, c_void};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

extern "C" {
    fn lr_enc_open(dev: *mut c_void, hevc: c_int, w: c_int, h: c_int, fps: c_int, bps: i64, preset: c_int, err: *mut c_char, cap: c_int) -> *mut c_void;
    fn lr_enc_encode(e: *mut c_void, tex: *mut c_void, key: c_int, data: *mut *const u8, len: *mut c_int, is_key: *mut c_int, err: *mut c_char, cap: c_int) -> c_int;
    fn lr_enc_bitrate(e: *mut c_void, bps: i64) -> c_int;
    fn lr_enc_close(e: *mut c_void);
}

/// One way to encode, and the format it makes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Amf(Codec),
    Windows(Codec),
    Processor,
}
impl Way {
    pub fn codec(self) -> Codec {
        match self { Self::Amf(c) | Self::Windows(c) => c, Self::Processor => Codec::H264 }
    }
    /// All ways, best first.
    pub fn all(wanted: Codec) -> [Self; 5] {
        let other = if wanted == Codec::Hevc { Codec::H264 } else { Codec::Hevc };
        [Self::Amf(wanted), Self::Windows(wanted), Self::Amf(other), Self::Windows(other), Self::Processor]
    }
}

pub enum Encoder {
    Amf(Amf, Codec),
    Windows(mf::Encoder, bool),
}
impl Encoder {
    #[allow(clippy::too_many_arguments)]
    pub fn open(dev: &ID3D11Device, way: Way, w: u32, h: u32, fps: u32, bps: i64, preset: u8) -> Result<Self, String> {
        match way {
            Way::Amf(c) => Amf::open(dev, c, w, h, fps, bps, preset).map(|e| Self::Amf(e, c)),
            Way::Windows(c) => mf::Encoder::open(dev, c, w, h, fps, bps, preset, false).map(|e| Self::Windows(e, false)),
            Way::Processor => mf::Encoder::open(dev, Codec::H264, w, h, fps, bps, 0, true).map(|e| Self::Windows(e, true)),
        }
    }
    /// The first way that works, not looking at the first `skip`; also why the ones before did not.
    #[allow(clippy::too_many_arguments)]
    pub fn best(dev: &ID3D11Device, wanted: Codec, skip: usize, w: u32, h: u32, fps: u32, bps: i64, preset: u8) -> Result<(Self, usize, String), String> {
        let mut why = Vec::new();
        for (i, way) in Way::all(wanted).into_iter().enumerate().skip(skip) {
            // The processor needs a smaller picture, which only the caller can arrange.
            if way == Way::Processor && skip < i { break }
            match Self::open(dev, way, w, h, fps, bps, preset) {
                Ok(e) => return Ok((e, i, why.join("; "))),
                Err(e) => why.push(e),
            }
        }
        Err(why.join("; "))
    }
    /// For people: what makes the video.
    pub fn name(&self) -> String {
        match self {
            Self::Amf(_, Codec::Hevc) => "HEVC, AMD AMF".into(),
            Self::Amf(_, Codec::H264) => "H.264, AMD AMF".into(),
            Self::Amf(_, Codec::Av1) => unreachable!("only for games"),
            Self::Windows(_, true) => "H.264, processor".into(),
            Self::Windows(e, _) => format!("{}, {}", if e.codec() == Codec::Hevc { "HEVC" } else { "H.264" }, e.name),
        }
    }
    /// Blocks until the frame is encoded. The result is valid until the next call.
    pub fn encode(&mut self, tex: &ID3D11Texture2D, force_key: bool) -> Result<(&[u8], bool), String> {
        match self { Self::Amf(e, _) => e.encode(tex, force_key), Self::Windows(e, _) => e.encode(tex, force_key) }
    }
    pub fn set_bitrate(&mut self, bps: i64) -> bool {
        match self { Self::Amf(e, _) => e.set_bitrate(bps), Self::Windows(e, _) => e.set_bitrate(bps) }
    }
}

/// Safe wrapper around native/amf_shim.cpp.
pub struct Amf(*mut c_void);

fn message(err: &[u8]) -> String {
    String::from_utf8_lossy(err.split(|b| *b == 0).next().unwrap_or_default()).into_owned()
}

impl Amf {
    pub fn open(dev: &ID3D11Device, codec: Codec, w: u32, h: u32, fps: u32, bps: i64, preset: u8) -> Result<Self, String> {
        let mut err = [0u8; 160];
        let p = unsafe {
            lr_enc_open(dev.as_raw(), (codec == Codec::Hevc) as c_int, w as c_int, h as c_int, fps as c_int, bps, preset.min(2) as c_int, err.as_mut_ptr().cast(), err.len() as c_int)
        };
        if p.is_null() { Err(message(&err)) } else { Ok(Self(p)) }
    }
    /// Blocks until the frame is encoded; about 3 ms at 1440p.
    pub fn encode(&mut self, tex: &ID3D11Texture2D, force_key: bool) -> Result<(&[u8], bool), String> {
        let (mut err, mut data, mut len, mut key) = ([0u8; 160], std::ptr::null(), 0, 0);
        let ok = unsafe { lr_enc_encode(self.0, tex.as_raw(), force_key as c_int, &mut data, &mut len, &mut key, err.as_mut_ptr().cast(), err.len() as c_int) };
        if ok == 0 || data.is_null() || len <= 0 {
            return Err(message(&err));
        }
        // Valid until the next call, which needs `&mut self` and so ends this borrow.
        Ok((unsafe { std::slice::from_raw_parts(data, len as usize) }, key != 0))
    }
    pub fn set_bitrate(&mut self, bps: i64) -> bool {
        unsafe { lr_enc_bitrate(self.0, bps) != 0 }
    }
}

impl Drop for Amf {
    fn drop(&mut self) {
        unsafe { lr_enc_close(self.0) }
    }
}
