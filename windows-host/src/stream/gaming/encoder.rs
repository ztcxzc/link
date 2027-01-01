// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Encoders as games need them: each format with settings of its own, chosen by measurement, and the ability to
//! build a picture on an older one when something was lost.
//!
//! Where the numbers come from: documentation/08-gaming-mode.md.

use crate::stream::encoder::{self, Way};
use lanremote_proto::control::Codec;
use std::ffi::{c_char, c_int, c_void, CString};
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

extern "C" {
    fn lr_amf_open(dev: *mut c_void, component: *const c_char, w: c_int, h: c_int, bgra: c_int, settings: *const c_char, err: *mut c_char, cap: c_int) -> *mut c_void;
    fn lr_amf_set(e: *mut c_void, settings: *const c_char, err: *mut c_char, cap: c_int) -> c_int;
    fn lr_amf_submit(e: *mut c_void, tex: *mut c_void, settings: *const c_char, err: *mut c_char, cap: c_int) -> c_int;
    fn lr_amf_query(e: *mut c_void, data: *mut *const u8, len: *mut c_int, want: *const c_char, said: *mut c_char, cap: c_int) -> c_int;
    fn lr_amf_close(e: *mut c_void);
}

/// What the next picture builds on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Base {
    Previous,
    /// The reference kept in this slot.
    Kept(usize),
    Nothing,
}

pub enum Encoder {
    Amf(Amf),
    /// Any other chip, through Windows. It has no kept references, so a loss needs a new start.
    Other(encoder::Encoder, Codec),
}

pub fn name(c: Codec) -> &'static str { match c { Codec::Hevc => "HEVC", Codec::H264 => "H.264", Codec::Av1 => "AV1" } }

impl Encoder {
    pub fn open(dev: &ID3D11Device, codec: Codec, w: u32, h: u32, fps: u32, bps: i64, preset: u8) -> Result<Self, String> {
        let why = match Amf::open(dev, codec, w, h, fps, bps, preset) { Ok(e) => return Ok(Self::Amf(e)), Err(e) => e };
        if codec == Codec::Av1 { return Err(why) }
        // Never the processor: a game needs it, and it would be too slow.
        encoder::Encoder::open(dev, Way::Windows(codec), w, h, fps, bps, preset).map(|e| Self::Other(e, codec)).map_err(|e| format!("{why}; {e}"))
    }
    pub fn name(&self) -> String {
        match self { Self::Amf(e) => format!("{}, AMD AMF", name(e.codec)), Self::Other(e, _) => e.name() }
    }
    pub fn codec(&self) -> Codec { match self { Self::Amf(e) => e.codec, Self::Other(_, c) => *c } }
    /// How many pictures after the last one the tablet has a picture may come that builds on a kept one. 0: never.
    ///
    /// HEVC numbers its pictures in the stream with as few as four bits, and AMD uses no more. After a gap of more than
    /// half of that range a decoder takes the next picture for an older one, and then looks for references that never
    /// existed. AV1 names the place of a reference instead of counting.
    pub fn bridge_span(&self) -> u32 {
        match self { Self::Amf(e) if e.codec == Codec::Hevc => 8, Self::Amf(e) if e.codec == Codec::Av1 => u32::MAX, _ => 0 }
    }
    /// Blocks until the picture is encoded; the result is valid until the next call. `keep` names a slot for this
    /// picture as a reference. Also says whether the picture stands alone.
    pub fn encode(&mut self, tex: &ID3D11Texture2D, base: Base, keep: Option<usize>) -> Result<(&[u8], bool), String> {
        match self {
            Self::Amf(e) => e.encode(tex, base, keep),
            Self::Other(e, _) => e.encode(tex, base != Base::Previous),
        }
    }
    pub fn set_bitrate(&mut self, bps: i64) -> bool {
        match self { Self::Amf(e) => e.set_bitrate(bps), Self::Other(e, _) => e.set_bitrate(bps) }
    }
}

pub struct Amf { e: *mut c_void, codec: Codec, fps: u32 }

fn words(b: &[u8]) -> String { String::from_utf8_lossy(b.split(|x| *x == 0).next().unwrap_or_default()).into_owned() }

/// The rate, and a buffer of one picture: a larger one makes single pictures larger, and those arrive later.
fn rate(codec: Codec, bps: i64, fps: u32) -> String {
    let (p, vbv) = (match codec { Codec::Hevc => "Hevc", Codec::H264 => "", Codec::Av1 => "Av1" }, bps / fps as i64);
    format!("{p}TargetBitrate={bps}\n{p}PeakBitrate={bps}\n{p}VBVBufferSize={vbv}\n")
}
fn settings(codec: Codec, fps: u32, bps: i64, preset: u8) -> String {
    let at = |v: [u8; 3]| v[preset.min(2) as usize];
    rate(codec, bps, fps) + &match codec {
        Codec::Hevc => format!("HevcUsage=1\nHevcQualityPreset={}\nHevcRateControlMethod=3\nHevcFrameRate={fps}/1\nLowLatencyInternal=true\nHevcGOPSize=0\nHevcFillerDataEnable=false\nHevcQueryTimeout=50\nHevcMaxOfLTRFrames=2\nHevcLTRMode=0\nHevcInColorProfile=1\nHevcOutColorProfile=1\nHevcOutColorTransferChar=1\nHevcOutColorPrimaries=1\nHevcNominalRange=0", at([10, 5, 0])),
        Codec::H264 => format!("Usage=1\nProfile=100\nQualityPreset={}\nRateControlMethod=1\nFrameRate={fps}/1\nLowLatencyInternal=true\nBPicturesPattern=0\nIDRPeriod=0\nFillerDataEnable=false\nQueryTimeout=50\nInColorProfile=1\nOutColorProfile=1\nOutColorTransferChar=1\nOutColorPrimaries=1\nFullRangeColor=false", at([1, 0, 2])),
        Codec::Av1 => format!("Av1Usage=2\nAv1QualityPreset={}\nAv1RateControlMethod=3\nAv1FrameRate={fps}/1\nAv1EncodingLatencyMode=3\nAv1GOPSize=0\nAv1FillerData=false\nAv1QueryTimeout=50\nAv1MaxNumLTRFrames=2\nAv1LTRMode=0\nAv1InputColorProfile=1\nAv1OutputColorProfile=1\nAv1OutputColorTransferChar=1\nAv1OutputColorPrimaries=1\nAv1NominalRange=false", at([100, 70, 30])),
    }
}
/// What is special about one picture.
fn orders(codec: Codec, base: Base, keep: Option<usize>) -> String {
    let mut o = match (codec, base) {
        (_, Base::Previous) | (Codec::H264, Base::Kept(_)) => String::new(),
        (Codec::Hevc, Base::Nothing) => "HevcForcePictureType=2\nHevcInsertHeader=true\n".into(),
        (Codec::H264, Base::Nothing) => "ForcePictureType=2\nInsertSPS=true\nInsertPPS=true\n".into(),
        (Codec::Av1, Base::Nothing) => "Av1ForceFrameType=1\nAv1ForceInsertSequenceHeader=true\n".into(),
        (Codec::Hevc, Base::Kept(i)) => format!("HevcForceLTRReferenceBitfield={}\n", 1 << i),
        (Codec::Av1, Base::Kept(i)) => format!("Av1ForceLTRReferenceBitfield={}\n", 1 << i),
    };
    if let (Some(i), Codec::Hevc | Codec::Av1) = (keep, codec) {
        o += &format!("{}MarkCurrentWithLTRIndex={i}\n", if codec == Codec::Hevc { "Hevc" } else { "Av1" });
    }
    o
}

impl Amf {
    fn open(dev: &ID3D11Device, codec: Codec, w: u32, h: u32, fps: u32, bps: i64, preset: u8) -> Result<Self, String> {
        // This generation writes AV1 in blocks of 64 x 16, and a picture that does not fill them would show a seam.
        if codec == Codec::Av1 && (w % 64 != 0 || h % 16 != 0) { return Err("AV1 needs a size in steps of 64 x 16 here".into()) }
        let component = match codec { Codec::Hevc => c"AMFVideoEncoderHW_HEVC", Codec::H264 => c"AMFVideoEncoderVCE_AVC", Codec::Av1 => c"AMFVideoEncoderHW_AV1" };
        let (mut err, set) = ([0u8; 200], CString::new(settings(codec, fps, bps, preset)).unwrap());
        let e = unsafe { lr_amf_open(dev.as_raw(), component.as_ptr(), w as c_int, h as c_int, 0, set.as_ptr(), err.as_mut_ptr().cast(), err.len() as c_int) };
        if e.is_null() { Err(format!("{}: {}", name(codec), words(&err))) } else { Ok(Self { e, codec, fps }) }
    }
    fn encode(&mut self, tex: &ID3D11Texture2D, base: Base, keep: Option<usize>) -> Result<(&[u8], bool), String> {
        let base = if self.codec == Codec::H264 && base != Base::Previous { Base::Nothing } else { base };
        let (mut err, set) = ([0u8; 200], CString::new(orders(self.codec, base, keep)).unwrap());
        if unsafe { lr_amf_submit(self.e, tex.as_raw(), set.as_ptr(), err.as_mut_ptr().cast(), err.len() as c_int) } == 0 { return Err(words(&err)) }
        let (until, mut data, mut len) = (Instant::now() + Duration::from_millis(300), std::ptr::null(), 0);
        loop {
            match unsafe { lr_amf_query(self.e, &mut data, &mut len, std::ptr::null(), err.as_mut_ptr().cast(), err.len() as c_int) } {
                1 if !data.is_null() && len > 0 => return Ok((unsafe { std::slice::from_raw_parts(data, len as usize) }, base == Base::Nothing)),
                0 if Instant::now() < until => std::thread::yield_now(),
                0 => return Err("the encoder gave no result within 300 ms".into()),
                _ => return Err(words(&err)),
            }
        }
    }
    fn set_bitrate(&mut self, bps: i64) -> bool {
        let (mut err, set) = ([0u8; 200], CString::new(rate(self.codec, bps, self.fps)).unwrap());
        unsafe { lr_amf_set(self.e, set.as_ptr(), err.as_mut_ptr().cast(), err.len() as c_int) != 0 }
    }
}
impl Drop for Amf {
    fn drop(&mut self) { unsafe { lr_amf_close(self.e) } }
}
