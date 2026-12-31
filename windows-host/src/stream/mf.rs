// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Encoding through Windows' own Media Foundation, which every graphics driver plugs into: NVIDIA,
//! Intel, Qualcomm, and AMD as well. With `software` the processor does it, for PCs whose graphics
//! chip has no usable encoder.
//!
//! Drivers differ in what they accept, so an encoder is only used after it has really turned a few
//! pictures into video, one out for each one in.

use lanremote_proto::control::Codec;
use std::mem::ManuallyDrop;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::{Interface, Result, GUID, PWSTR};
use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL, LUID};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::VARIANT;

pub struct Encoder {
    mft: IMFTransform,
    events: Option<IMFMediaEventGenerator>,
    api: Option<ICodecAPI>,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    /// For the software encoder, which cannot read from the graphics chip.
    copy: Option<ID3D11Texture2D>,
    codec: Codec,
    size: (u32, u32),
    fps: u32,
    /// The encoder may ask for a picture before we have one.
    wanted: u32,
    count: i64,
    header: Vec<u8>,
    out: Vec<u8>,
    pub name: String,
    // Last, so that everything above lets go of the device first.
    _manager: Option<IMFDXGIDeviceManager>,
}

/// Starts Media Foundation once. "N" editions of Windows come without it.
fn ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| unsafe {
        crate::has("mfplat.dll") && MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok()
    })
}
fn pair(a: u32, b: u32) -> u64 { (a as u64) << 32 | b as u64 }
fn subtype(c: Codec) -> GUID { if c == Codec::Hevc { MFVideoFormat_HEVC } else { MFVideoFormat_H264 } }

/// The encoders that Windows knows for the chip that draws this desktop, or the software ones.
unsafe fn candidates(luid: LUID, codec: Codec, software: bool) -> Result<Vec<IMFActivate>> {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
    let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype(codec) };
    let flags = if software { MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT } else { MFT_ENUM_FLAG_HARDWARE } | MFT_ENUM_FLAG_SORTANDFILTER;
    let mut filter = None;
    if !software {
        MFCreateAttributes(&mut filter, 1)?;
        let raw = std::slice::from_raw_parts((&luid as *const LUID).cast::<u8>(), size_of::<LUID>());
        filter.as_ref().unwrap().SetBlob(&MFT_ENUM_ADAPTER_LUID, raw)?;
    }
    let (mut list, mut n) = (std::ptr::null_mut(), 0);
    MFTEnum2(MFT_CATEGORY_VIDEO_ENCODER, flags, Some(&input), Some(&output), filter.as_ref(), &mut list, &mut n)?;
    let all = (0..n as usize).filter_map(|i| std::ptr::read(list.add(i))).collect();
    CoTaskMemFree(Some(list.cast()));
    Ok(all)
}

impl Encoder {
    pub fn open(dev: &ID3D11Device, codec: Codec, w: u32, h: u32, fps: u32, bps: i64, preset: u8, software: bool) -> std::result::Result<Self, String> {
        if !ready() {
            return Err("Windows' media features are not installed".into());
        }
        unsafe {
            let luid = dev.cast::<IDXGIDevice>().and_then(|d| d.GetAdapter()).and_then(|a| a.GetDesc()).map_err(|e| e.message())?.AdapterLuid;
            let mut last = "no encoder for this format".to_string();
            for a in candidates(luid, codec, software).map_err(|e| e.message())? {
                match Self::start(&a, dev, codec, w, h, fps, bps, preset, software).map_err(|e| e.message()).and_then(|mut e| e.prove().map(|_| e)) {
                    Ok(e) => return Ok(e),
                    Err(e) => {
                        let _ = a.ShutdownObject();
                        last = e;
                    }
                }
            }
            Err(last)
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn start(a: &IMFActivate, dev: &ID3D11Device, codec: Codec, w: u32, h: u32, fps: u32, bps: i64, preset: u8, software: bool) -> Result<Self> {
        let mft: IMFTransform = a.ActivateObject()?;
        let (mut text, mut n) = (PWSTR::null(), 0);
        let name = if a.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut text, &mut n).is_ok() {
            let s = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0.cast()));
            s
        } else { "Media Foundation".into() };
        let mut asynchronous = false;
        if let Ok(t) = mft.GetAttributes() {
            asynchronous = t.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0;
            if asynchronous { t.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?; }
            let _ = t.SetUINT32(&MF_LOW_LATENCY, 1);
        }
        let mut manager = None;
        if !software {
            let mut token = 0;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let m = manager.as_ref().unwrap();
            m.ResetDevice(dev, token)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, m.as_raw() as usize)?;
        }
        let api: Option<ICodecAPI> = mft.cast().ok();
        let set = |k: &GUID, v: VARIANT| api.as_ref().is_some_and(|a| a.SetValue(k, &v).is_ok());
        // Before the formats: some drivers fix these when the output format is set.
        // Unlike a constant rate, this does not fill small pictures up with nothing.
        let modes = [eAVEncCommonRateControlMode_LowDelayVBR, eAVEncCommonRateControlMode_PeakConstrainedVBR, eAVEncCommonRateControlMode_CBR];
        let _ = modes.iter().any(|m| set(&CODECAPI_AVEncCommonRateControlMode, (m.0 as u32).into()));
        set(&CODECAPI_AVEncCommonMaxBitRate, (bps as u32).into());
        set(&CODECAPI_AVEncCommonMeanBitRate, (bps as u32).into());
        set(&CODECAPI_AVLowLatencyMode, true.into());
        set(&CODECAPI_AVEncCommonLowLatency, true.into());
        set(&CODECAPI_AVEncMPVDefaultBPictureCount, 0u32.into());
        set(&CODECAPI_AVEncCommonQualityVsSpeed, [20u32, 50, 80][preset.min(2) as usize].into());
        // Keyframes come on demand only.
        if !set(&CODECAPI_AVEncMPVGOPSize, u32::MAX.into()) { set(&CODECAPI_AVEncMPVGOPSize, 65_535u32.into()); }

        let kind = |sub: &GUID| -> Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, sub)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            // What color.hlsl produces.
            t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            Ok(t)
        };
        let to = kind(&subtype(codec))?;
        to.SetUINT32(&MF_MT_AVG_BITRATE, bps as u32)?;
        let profile = if codec == Codec::Hevc { eAVEncH265VProfile_Main_420_8.0 } else { eAVEncH264VProfile_High.0 };
        to.SetUINT32(&MF_MT_MPEG2_PROFILE, profile as u32)?;
        mft.SetOutputType(0, &to, 0)?;
        mft.SetInputType(0, &kind(&MFVideoFormat_NV12)?, 0)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        let events = if asynchronous { Some(mft.cast()?) } else { None };
        let mut e = Self { mft, events, api, device: dev.clone(), context: dev.GetImmediateContext()?, copy: None, codec, size: (w, h), fps, wanted: 0, count: 0, header: Vec::new(), out: Vec::new(), name, _manager: manager };
        if software { e.copy = Some(e.texture(D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32)?) }
        e.set_bitrate(bps);
        Ok(e)
    }

    unsafe fn texture(&self, usage: D3D11_USAGE, bind: u32, cpu: u32) -> Result<ID3D11Texture2D> {
        let d = D3D11_TEXTURE2D_DESC { Width: self.size.0, Height: self.size.1, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_NV12, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: usage, BindFlags: bind, CPUAccessFlags: cpu, ..Default::default() };
        let mut t = None;
        self.device.CreateTexture2D(&d, None, Some(&mut t))?;
        Ok(t.unwrap())
    }

    /// Encodes a few empty pictures. An encoder that keeps pictures back would add their time to the delay.
    fn prove(&mut self) -> std::result::Result<(), String> {
        let t = unsafe { self.texture(D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET.0 as u32, 0) }.map_err(|e| e.message())?;
        for i in 0..3 {
            let key = self.run(&t, i == 0).map_err(|e| e.message())?;
            if self.out.is_empty() || i == 0 && !key {
                return Err(format!("{} does not deliver every picture at once", self.name));
            }
        }
        Ok(())
    }

    pub fn codec(&self) -> Codec { self.codec }
    pub fn encode(&mut self, tex: &ID3D11Texture2D, force_key: bool) -> std::result::Result<(&[u8], bool), String> {
        let key = self.run(tex, force_key).map_err(|e| e.message())?;
        if self.out.is_empty() { Err("the encoder gave no result".into()) } else { Ok((&self.out, key)) }
    }

    fn run(&mut self, tex: &ID3D11Texture2D, force_key: bool) -> Result<bool> {
        unsafe {
            self.out.clear();
            let until = Instant::now() + Duration::from_millis(500);
            if self.events.is_some() {
                while self.wanted == 0 {
                    if self.event(until)? == METransformNeedInput { self.wanted += 1 }
                }
                self.wanted -= 1;
            }
            if force_key {
                if let Some(a) = &self.api { let _ = a.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &1u32.into()); }
            }
            let length = 10_000_000 / self.fps.max(1) as i64;
            let s = self.sample(tex)?;
            s.SetSampleTime(self.count * length)?;
            s.SetSampleDuration(length)?;
            self.count += 1;
            self.mft.ProcessInput(0, &s, 0)?;
            if self.events.is_some() {
                loop {
                    let e = self.event(until)?;
                    if e == METransformHaveOutput { break }
                    if e == METransformNeedInput { self.wanted += 1 }
                }
            }
            self.collect()
        }
    }

    unsafe fn event(&self, until: Instant) -> Result<MF_EVENT_TYPE> {
        let g = self.events.as_ref().unwrap();
        loop {
            match g.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                Ok(e) => {
                    e.GetStatus()?.ok()?;
                    let k = MF_EVENT_TYPE(e.GetType()? as i32);
                    if k == MEError { return Err(E_FAIL.into()) }
                    return Ok(k);
                }
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {}
                Err(e) => return Err(e),
            }
            if Instant::now() > until {
                return Err(windows::core::Error::new(E_FAIL, "the encoder gave no result within 500 ms"));
            }
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    unsafe fn sample(&self, tex: &ID3D11Texture2D) -> Result<IMFSample> {
        let s = MFCreateSample()?;
        let Some(copy) = &self.copy else {
            let b = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, tex, 0, false)?;
            b.SetCurrentLength(b.GetMaxLength()?)?;
            s.AddBuffer(&b)?;
            return Ok(s);
        };
        self.context.CopyResource(copy, tex);
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let b = MFCreateMemoryBuffer((w * h * 3 / 2) as u32)?;
        let mut to = std::ptr::null_mut();
        b.Lock(&mut to, None, None)?;
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        let r = self.context.Map(copy, 0, D3D11_MAP_READ, 0, Some(&mut m));
        if r.is_ok() {
            for y in 0..h * 3 / 2 {
                std::ptr::copy_nonoverlapping((m.pData as *const u8).add(y * m.RowPitch as usize), to.add(y * w), w);
            }
            self.context.Unmap(copy, 0);
        }
        b.Unlock()?;
        r?;
        b.SetCurrentLength((w * h * 3 / 2) as u32)?;
        s.AddBuffer(&b)?;
        Ok(s)
    }

    /// Fetches the finished picture into `out`; true if it is a keyframe.
    unsafe fn collect(&mut self) -> Result<bool> {
        for _ in 0..3 {
            let info = self.mft.GetOutputStreamInfo(0)?;
            let own = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32 != 0;
            let given = if own { None } else {
                let s = MFCreateSample()?;
                s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(self.size.0 * self.size.1 * 3 / 2))?)?;
                Some(s)
            };
            let mut o = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(given), ..Default::default() }];
            let mut status = 0;
            let r = self.mft.ProcessOutput(0, &mut o, &mut status);
            let [mut o] = o;
            let sample = ManuallyDrop::take(&mut o.pSample);
            drop(ManuallyDrop::take(&mut o.pEvents));
            match r {
                Ok(()) => {
                    let Some(s) = sample else { return Err(E_FAIL.into()) };
                    return self.keep(&s);
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(false),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    let t = self.mft.GetOutputAvailableType(0, 0)?;
                    self.mft.SetOutputType(0, &t, 0)?;
                }
                Err(e) => return Err(e),
            }
        }
        Err(E_NOTIMPL.into())
    }
    unsafe fn keep(&mut self, s: &IMFSample) -> Result<bool> {
        let b = s.ConvertToContiguousBuffer()?;
        let (mut p, mut n) = (std::ptr::null_mut(), 0);
        b.Lock(&mut p, None, Some(&mut n))?;
        let data = std::slice::from_raw_parts(p, n as usize);
        let key = s.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
        if key && !has_header(data, self.codec) {
            // Some drivers hand out the stream's description only separately.
            if self.header.is_empty() {
                if let Ok(t) = self.mft.GetOutputCurrentType(0) {
                    if let Ok(size) = t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) {
                        self.header.resize(size as usize, 0);
                        let _ = t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut self.header, None);
                    }
                }
            }
            self.out.extend_from_slice(&self.header);
        }
        without_filler(data, self.codec, &mut self.out);
        b.Unlock()?;
        Ok(key)
    }

    pub fn set_bitrate(&mut self, bps: i64) -> bool {
        let Some(a) = &self.api else { return false };
        unsafe {
            let _ = a.SetValue(&CODECAPI_AVEncCommonMaxBitRate, &(bps as u32).into());
            let _ = a.SetValue(&CODECAPI_AVEncCommonBufferSize, &((bps / self.fps.max(1) as i64 * 2) as u32).into());
            a.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &(bps as u32).into()).is_ok()
        }
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Ok(s) = self.mft.cast::<IMFShutdown>() { let _ = s.Shutdown(); }
        }
    }
}

/// Whether a keyframe starts with what a decoder has to know first.
fn has_header(d: &[u8], c: Codec) -> bool {
    let mut i = 0;
    while i + 4 < d.len().min(1024) {
        if d[i..i + 3] == [0, 0, 1] {
            let n = d[i + 3];
            if if c == Codec::Hevc { matches!(n >> 1 & 0x3f, 32 | 33) } else { n & 0x1f == 7 } { return true }
            i += 3;
        }
        i += 1;
    }
    false
}

/// Copies the stream except for units that only fill up the data rate, which some drivers add.
fn without_filler(d: &[u8], c: Codec, out: &mut Vec<u8>) {
    let filler = |n: u8| if c == Codec::Hevc { n >> 1 & 0x3f == 38 } else { n & 0x1f == 12 };
    // Start of what is to be kept, and whether we are inside a filler unit.
    let (mut from, mut skipping, mut i) = (0, false, 0);
    while i + 3 < d.len() {
        if d[i + 2] > 1 { i += 3; continue }
        if d[i] == 0 && d[i + 1] == 0 && d[i + 2] == 1 {
            let start = if i > 0 && d[i - 1] == 0 { i - 1 } else { i };
            let f = filler(d[i + 3]);
            if f && !skipping { out.extend_from_slice(&d[from..start]) }
            if !f && skipping { from = start }
            skipping = f;
            i += 3;
        }
        i += 1;
    }
    if !skipping { out.extend_from_slice(&d[from..]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filler_is_left_out() {
        let cut = |d: &[u8], c| { let mut o = Vec::new(); without_filler(d, c, &mut o); o };
        let (a, b, fill) = ([0, 0, 0, 1, 0x67, 1, 2, 3], [0, 0, 1, 0x65, 9, 0, 3, 8], [0, 0, 0, 1, 12, 255, 255, 255, 0x80]);
        assert_eq!(cut(&[&a[..], &fill, &b, &fill, &fill].concat(), Codec::H264), [&a[..], &b].concat());
        assert_eq!(cut(&[&a[..], &b].concat(), Codec::H264), [&a[..], &b].concat());
        assert_eq!(cut(&[&a[..], &fill].concat(), Codec::H264), a);
        let h = [0, 0, 0, 1, 0x26, 1, 5, 5]; // 12 would be another kind of unit here
        assert_eq!(cut(&[&h[..], &[0, 0, 0, 1, 38 << 1, 1, 255, 0x80]].concat(), Codec::Hevc), h);
    }

    #[test]
    fn finds_the_stream_description() {
        assert!(has_header(&[0, 0, 0, 1, 9, 16, 0, 0, 0, 1, 0x67, 100, 0, 31], Codec::H264));
        assert!(!has_header(&[0, 0, 0, 1, 0x65, 0x88, 0x80, 1, 2, 3], Codec::H264));
        assert!(has_header(&[0, 0, 0, 1, 0x40, 1, 12, 1, 255, 255], Codec::Hevc));
        assert!(!has_header(&[0, 0, 0, 1, 0x26, 1, 0xaf, 9, 8, 7], Codec::Hevc));
    }
}
