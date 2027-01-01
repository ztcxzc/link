// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Desktop capture through DXGI Desktop Duplication, entirely on the GPU.

use super::color::Color;
use windows::core::{Interface, Result};
use windows::Win32::Foundation::{E_INVALIDARG, E_NOINTERFACE, HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

pub struct Shape {
    pub width: u32,
    pub height: u32,
    pub hot: (i32, i32),
    pub rgba: Vec<u8>,
}

#[derive(Default)]
pub struct Update {
    /// QPC time of the newest picture, if there is one.
    pub presented: Option<i64>,
    pub shape: Option<Shape>,
    pub pointer_moved: bool,
}

pub enum Next {
    Update(Update),
    Nothing,
    /// The desktop switched (lock screen, resolution change, sleep). Open a new capture.
    Lost,
}

pub struct Capture {
    pub device: ID3D11Device,
    context: ID3D11DeviceContext,
    dup: IDXGIOutputDuplication,
    /// The captured display in virtual desktop coordinates.
    pub rect: RECT,
    /// Windows' own picture of the desktop, ours until the next call to `next`. Encoding this one
    /// directly saves the wait for a copy, about 3 ms.
    held: Option<ID3D11Texture2D>,
    /// Our copy of the latest picture, unscaled, for when Windows has its own back.
    latest: ID3D11Texture2D,
    scaler: Option<Scaler>,
    /// `None` if the scaler delivers the encoder's format itself.
    color: Option<Color>,
    pub out_size: (u32, u32),
    shape_buf: Vec<u8>,
    #[cfg(feature = "trace")]
    pattern: Option<Pattern>,
}

struct Scaler {
    ctx: ID3D11VideoContext,
    processor: ID3D11VideoProcessor,
    input: ID3D11VideoProcessorInputView,
    output: ID3D11VideoProcessorOutputView,
    target: ID3D11Texture2D,
}

fn texture(dev: &ID3D11Device, w: u32, h: u32) -> Result<ID3D11Texture2D> {
    let d = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        ..Default::default()
    };
    let mut t = None;
    unsafe { dev.CreateTexture2D(&d, None, Some(&mut t))? };
    Ok(t.unwrap())
}

/// On laptops with two graphics chips, only the one that has the display can record it, and Windows
/// may run us on the other. Its own setting for this counts from the next start. False if it was set already.
fn prefer_the_display_chip() -> bool {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::System::Registry::*;
    let Ok(exe) = std::env::current_exe() else { return false };
    let (key, name, value) = (w!(r"Software\Microsoft\DirectX\UserGpuPreferences"), HSTRING::from(exe.as_path()), "GpuPreference=1;\0".encode_utf16().collect::<Vec<u16>>());
    unsafe {
        let mut n = 0;
        if RegGetValueW(HKEY_CURRENT_USER, key, PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None, None, Some(&mut n)).is_ok() { return false }
        RegSetKeyValueW(HKEY_CURRENT_USER, key, PCWSTR(name.as_ptr()), REG_SZ.0, Some(value.as_ptr().cast()), value.len() as u32 * 2).is_ok()
    }
}

/// Largest size with the display's shape that fits the client. Never larger than the display.
pub fn fit(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let s = (max_w as f64 / w as f64).min(max_h as f64 / h as f64).min(1.0);
    (((w as f64 * s) as u32).max(64) & !1, ((h as f64 * s) as u32).max(64) & !1)
}

impl Capture {
    /// Opens the named display, or the main one if it is gone.
    pub fn open(display: &str, max_w: u32, max_h: u32) -> Result<Self> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut found: Option<(u8, _, _, _)> = None;
            for a in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(a) else { break };
                for o in 0.. {
                    let Ok(output) = adapter.EnumOutputs(o) else { break };
                    let d = output.GetDesc()?;
                    let name = String::from_utf16_lossy(&d.DeviceName);
                    let rank = if name.trim_end_matches('\0') == display { 2 } else { (d.DesktopCoordinates.left == 0 && d.DesktopCoordinates.top == 0) as u8 };
                    if d.AttachedToDesktop.as_bool() && found.as_ref().is_none_or(|(r, ..)| rank > *r) {
                        found = Some((rank, adapter.clone(), output, d));
                    }
                }
            }
            let (_, adapter, output, desc) = found.ok_or(DXGI_ERROR_NOT_FOUND)?;
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )?;
            let (device, context) = (dev.unwrap(), ctx.unwrap());
            // The encoder uses the device from its own threads.
            let _ = context.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            if let Ok(d) = device.cast::<IDXGIDevice1>() {
                let _ = d.SetMaximumFrameLatency(1);
                let _ = d.SetGPUThreadPriority(7); // needs rights we may not have; harmless if refused
            }
            // Asking for 8 bit makes Windows convert an HDR desktop for us.
            let mut dup = output.cast::<IDXGIOutput5>().and_then(|o| o.DuplicateOutput1(&device, 0, &[DXGI_FORMAT_B8G8R8A8_UNORM]));
            if dup.as_ref().is_err_and(|e| e.code() == E_INVALIDARG || e.code() == E_NOINTERFACE || e.code() == DXGI_ERROR_UNSUPPORTED) {
                // Older drivers know only the older call.
                dup = output.cast::<IDXGIOutput1>().and_then(|o| o.DuplicateOutput(&device));
            }
            if dup.as_ref().is_err_and(|e| e.code() == DXGI_ERROR_UNSUPPORTED) && prefer_the_display_chip() {
                return Err(windows::core::Error::new(DXGI_ERROR_UNSUPPORTED, "Windows ran LAN Remote on the graphics chip that has no display. This has been corrected; connect once more"));
            }
            let dup = dup?;
            let dd = dup.GetDesc();
            let (tw, th) = (dd.ModeDesc.Width, dd.ModeDesc.Height);
            let latest_size = if matches!(dd.Rotation, DXGI_MODE_ROTATION_ROTATE90 | DXGI_MODE_ROTATION_ROTATE270) { (th, tw) } else { (tw, th) };
            let latest = texture(&device, latest_size.0, latest_size.1)?;
            #[cfg(feature = "trace")]
            let latest = if std::env::var_os("LANREMOTE_PATTERN").is_some() { super::gaming::compute::shared(&device, latest_size.0, latest_size.1, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_FLAG(D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0))? } else { latest };
            let out_size = fit(tw, th, max_w, max_h);
            let rotated = !matches!(dd.Rotation, DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED);
            let color = Color::new(&device, &context, out_size.0, out_size.1).ok();
            // Chips that cannot draw into the encoder's format convert it with their video unit instead.
            let format = if color.is_some() { DXGI_FORMAT_B8G8R8A8_UNORM } else { DXGI_FORMAT_NV12 };
            let scaler = if rotated || out_size != (tw, th) || color.is_none() {
                Some(Scaler::new(&device, &context, &latest, latest_size, out_size, dd.Rotation, format)?)
            } else {
                None
            };
            Ok(Self {
                #[cfg(feature = "trace")]
                pattern: std::env::var("LANREMOTE_PATTERN").ok().and_then(|v| Pattern::new(&device, latest_size, v.parse().unwrap_or(8)).ok()),
                device, context, dup, rect: desc.DesktopCoordinates, held: None, latest, scaler, color, out_size, shape_buf: Vec::new(),
            })
        }
    }

    pub fn next(&mut self, timeout_ms: u32) -> Next {
        #[cfg(feature = "trace")]
        if let Some(p) = &mut self.pattern { return p.next(&self.context, &self.latest, timeout_ms) }
        unsafe {
            if let Some(t) = self.held.take() {
                self.context.CopyResource(&self.latest, &t);
                if self.dup.ReleaseFrame().is_err() {
                    return Next::Lost;
                }
            }
            let (mut info, mut res) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.dup.AcquireNextFrame(timeout_ms, &mut info, &mut res) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Next::Nothing,
                Err(_) => return Next::Lost,
            }
            let mut u = Update { pointer_moved: info.LastMouseUpdateTime != 0, ..Default::default() };
            if info.LastPresentTime != 0 {
                if let Some(t) = res.and_then(|r| r.cast::<ID3D11Texture2D>().ok()) {
                    self.held = Some(t);
                    u.presented = Some(info.LastPresentTime);
                }
            }
            if info.PointerShapeBufferSize > 0 {
                u.shape = self.shape(info.PointerShapeBufferSize);
            }
            if self.held.is_none() && self.dup.ReleaseFrame().is_err() {
                return Next::Lost;
            }
            Next::Update(u)
        }
    }

    /// For games: Windows' own picture, if there is one. It may be read until `give_back`.
    pub fn held(&self) -> Option<&ID3D11Texture2D> {
        #[cfg(feature = "trace")]
        if self.pattern.is_some() { return Some(&self.latest) }
        self.held.as_ref()
    }
    /// Returns it without keeping a copy. False if the capture is lost.
    pub fn give_back(&mut self) -> bool {
        self.held.take().is_none() || unsafe { self.dup.ReleaseFrame().is_ok() }
    }
    /// The size of Windows' picture, and whether it lies on its side.
    pub fn source(&self) -> ((u32, u32), bool) {
        let d = unsafe { self.dup.GetDesc() };
        ((d.ModeDesc.Width, d.ModeDesc.Height), !matches!(d.Rotation, DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED))
    }

    /// The picture to encode, scaled if needed, in the encoder's colours.
    pub fn picture(&self) -> Result<&ID3D11Texture2D> {
        let ready = match (&self.scaler, &self.held) {
            (None, held) => held.as_ref().unwrap_or(&self.latest),
            (Some(s), held) => {
                if let Some(t) = held {
                    unsafe { self.context.CopyResource(&self.latest, t) };
                }
                s.run()?;
                &s.target
            }
        };
        match &self.color { Some(c) => c.convert(ready), None => Ok(ready) }
    }

    unsafe fn shape(&mut self, size: u32) -> Option<Shape> {
        self.shape_buf.resize(size as usize, 0);
        let (mut need, mut i) = (0, DXGI_OUTDUPL_POINTER_SHAPE_INFO::default());
        self.dup.GetFramePointerShape(size, self.shape_buf.as_mut_ptr().cast(), &mut need, &mut i).ok()?;
        convert_shape(&i, &self.shape_buf)
    }
}

/// Windows has three pointer formats; the client gets plain RGBA. Pixels that invert the desktop
/// cannot be expressed that way and become black with a white surround, which stays visible on
/// any background.
fn convert_shape(i: &DXGI_OUTDUPL_POINTER_SHAPE_INFO, b: &[u8]) -> Option<Shape> {
    let (w, pitch) = (i.Width as usize, i.Pitch as usize);
    let mono = i.Type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32;
    let h = if mono { i.Height / 2 } else { i.Height } as usize;
    if w == 0 || h == 0 || w > 256 || h > 256 || b.len() < pitch * i.Height as usize || pitch < if mono { w.div_ceil(8) } else { w * 4 } {
        return None;
    }
    let mut rgba = vec![0u8; w * h * 4];
    let mut invert = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let o = (y * w + x) * 4;
            if mono {
                let bit = |row: usize| b[row * pitch + x / 8] >> (7 - x % 8) & 1 != 0;
                match (bit(y), bit(y + h)) {
                    (false, white) => rgba[o..o + 4].copy_from_slice(&if white { [255; 4] } else { [0, 0, 0, 255] }),
                    (true, false) => {}
                    (true, true) => invert[y * w + x] = true,
                }
            } else {
                let p = &b[y * pitch + x * 4..][..4];
                let masked = i.Type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 as u32;
                if masked && p[3] != 0 {
                    invert[y * w + x] = p[..3] != [0, 0, 0];
                } else {
                    rgba[o..o + 4].copy_from_slice(&[p[2], p[1], p[0], if masked { 255 } else { p[3] }]);
                }
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            if !invert[y * w + x] {
                continue;
            }
            rgba[(y * w + x) * 4..][..4].copy_from_slice(&[0, 0, 0, 255]);
            for (ny, nx) in [(y.wrapping_sub(1), x), (y + 1, x), (y, x.wrapping_sub(1)), (y, x + 1)] {
                if nx < w && ny < h && !invert[ny * w + nx] && rgba[(ny * w + nx) * 4 + 3] == 0 {
                    rgba[(ny * w + nx) * 4..][..4].copy_from_slice(&[255; 4]);
                }
            }
        }
    }
    Some(Shape { width: w as u32, height: h as u32, hot: (i.HotSpot.x, i.HotSpot.y), rgba })
}

/// A picture that fills the display and scrolls, for load tests that must not disturb the desktop.
/// LANREMOTE_PATTERN holds how many pixels it moves each time, 120 times per second.
#[cfg(feature = "trace")]
struct Pattern {
    source: ID3D11Texture2D,
    size: (u32, u32),
    step: u32,
    at: u32,
    due: std::time::Instant,
    done: ID3D11Query,
}
#[cfg(feature = "trace")]
impl Pattern {
    /// Twice the display's height; the second half repeats the first, so that scrolling never jumps.
    fn new(dev: &ID3D11Device, (w, h): (u32, u32), step: u32) -> Result<Self> {
        let (mut px, mut seed) = (vec![0u8; (w * h * 8) as usize], 1u32);
        for y in 0..h {
            for x in 0..w {
                // Lines of small "letters", and every third band a colourful, slightly noisy photograph.
                let c = if y / 160 % 3 == 2 {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let n = seed >> 28;
                    [(x * 255 / w + n) as u8, (y * 255 / h + n) as u8, ((x + y) / 9 % 200 + n) as u8]
                } else {
                    let cell = (x / 3).wrapping_mul(73_856_093) ^ (y / 3).wrapping_mul(19_349_663) ^ (x / 11 * 83_492_791);
                    let ink = y % 24 < 15 && x % 11 < 8 && (cell >> 7) % 5 < 2;
                    if ink { [220, 215, 205] } else { [32, 30, 30] }
                };
                let i = ((y * w + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        px.copy_within(..(w * h * 4) as usize, (w * h * 4) as usize);
        let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h * 2, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
        let mut t = None;
        unsafe { dev.CreateTexture2D(&d, Some(&D3D11_SUBRESOURCE_DATA { pSysMem: px.as_ptr().cast(), SysMemPitch: w * 4, SysMemSlicePitch: 0 }), Some(&mut t))? };
        let mut q = None;
        unsafe { dev.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut q))? };
        Ok(Self { source: t.unwrap(), size: (w, h), step, at: 0, due: std::time::Instant::now(), done: q.unwrap() })
    }
    fn next(&mut self, ctx: &ID3D11DeviceContext, to: &ID3D11Texture2D, timeout_ms: u32) -> Next {
        let (now, most) = (std::time::Instant::now(), std::time::Duration::from_millis(timeout_ms as u64));
        if self.due > now + most {
            std::thread::sleep(most);
            return Next::Nothing;
        }
        std::thread::sleep(self.due.saturating_duration_since(now));
        self.due = (self.due + std::time::Duration::from_micros(8333)).max(now);
        self.at = (self.at + self.step) % self.size.1;
        let from = D3D11_BOX { left: 0, top: self.at, front: 0, right: self.size.0, bottom: self.at + self.size.1, back: 1 };
        let mut t = 0;
        unsafe {
            ctx.CopySubresourceRegion(to, 0, 0, 0, 0, &self.source, 0, Some(&from));
            // The gaming profile reads it with another version of Direct3D, which does not wait for this one.
            ctx.End(&self.done);
            let mut b = windows::core::BOOL(0);
            while ctx.GetData(&self.done, Some(&mut b as *mut _ as *mut _), 4, 0).is_ok() && !b.as_bool() { std::thread::yield_now() }
            let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&mut t);
        }
        Next::Update(Update { presented: Some(t), ..Default::default() })
    }
}

impl Scaler {
    unsafe fn new(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, src: &ID3D11Texture2D, from: (u32, u32), to: (u32, u32), rot: DXGI_MODE_ROTATION, format: DXGI_FORMAT) -> Result<Self> {
        let vd: ID3D11VideoDevice = dev.cast()?;
        let vc: ID3D11VideoContext = ctx.cast()?;
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputWidth: from.0,
            InputHeight: from.1,
            OutputWidth: to.0,
            OutputHeight: to.1,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_QUALITY,
            ..Default::default()
        };
        let en = vd.CreateVideoProcessorEnumerator(&desc)?;
        let processor = vd.CreateVideoProcessor(&en, 0)?;
        let target = if format == DXGI_FORMAT_NV12 { super::color::target(dev, to.0, to.1)? } else { texture(dev, to.0, to.1)? };
        let mut input = None;
        let id = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() };
        vd.CreateVideoProcessorInputView(src, &en, &id, Some(&mut input))?;
        let mut output = None;
        let od = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() };
        vd.CreateVideoProcessorOutputView(&target, &en, &od, Some(&mut output))?;
        let r = match rot {
            DXGI_MODE_ROTATION_ROTATE90 => Some(D3D11_VIDEO_PROCESSOR_ROTATION_90),
            DXGI_MODE_ROTATION_ROTATE180 => Some(D3D11_VIDEO_PROCESSOR_ROTATION_180),
            DXGI_MODE_ROTATION_ROTATE270 => Some(D3D11_VIDEO_PROCESSOR_ROTATION_270),
            _ => None,
        };
        if let Some(r) = r {
            vc.VideoProcessorSetStreamRotation(&processor, 0, true, r);
        }
        if let (DXGI_FORMAT_NV12, Ok(c)) = (format, vc.cast::<ID3D11VideoContext1>()) {
            c.VideoProcessorSetStreamColorSpace1(&processor, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            c.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
        }
        // The driver must not "improve" a desktop with denoising or sharpening.
        vc.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
        Ok(Self { ctx: vc, processor, input: input.unwrap(), output: output.unwrap(), target })
    }
    fn run(&self) -> Result<()> {
        let s = D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: std::mem::ManuallyDrop::new(Some(self.input.clone())), ..Default::default() };
        let streams = [s];
        let r = unsafe { self.ctx.VideoProcessorBlt(&self.processor, &self.output, 0, &streams) };
        let [s] = streams;
        drop(std::mem::ManuallyDrop::into_inner(s.pInputSurface));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting_keeps_the_shape_and_never_enlarges() {
        assert_eq!(fit(2560, 1440, 2560, 1600), (2560, 1440));
        assert_eq!(fit(1920, 1080, 2560, 1600), (1920, 1080));
        assert_eq!(fit(2560, 1440, 1920, 1080), (1920, 1080));
        assert_eq!(fit(3840, 2160, 2560, 1600), (2560, 1440));
        assert_eq!(fit(1080, 1920, 2560, 1600), (900, 1600));
    }

    #[test]
    fn monochrome_pointer() {
        // 8x1: AND 11110000, XOR 11001100 -> invert, invert, clear, clear, white, white, black, black
        let i = DXGI_OUTDUPL_POINTER_SHAPE_INFO { Type: DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32, Width: 8, Height: 2, Pitch: 1, ..Default::default() };
        let s = convert_shape(&i, &[0b1111_0000, 0b1100_1100]).unwrap();
        let px: Vec<_> = s.rgba.chunks(4).map(|p| (p[0], p[3])).collect();
        assert_eq!(px, [(0, 255), (0, 255), (255, 255), (0, 0), (255, 255), (255, 255), (0, 255), (0, 255)]);
        assert!(convert_shape(&i, &[0]).is_none());
    }

    /// The stand-in for color.hlsl on chips that cannot run it.
    #[test]
    #[ignore = "needs a graphics chip"]
    fn the_video_unit_converts_colours_too() {
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx)).unwrap();
            let (dev, ctx) = (dev.unwrap(), ctx.unwrap());
            for (bgra, want) in [([30u8, 30, 30, 255], [42, 128, 128]), ([255, 255, 255, 255], [235, 128, 128]), ([0, 0, 255, 255], [63, 102, 240]), ([255, 0, 0, 255], [32, 240, 118])] {
                let src = texture(&dev, 256, 128).unwrap();
                ctx.UpdateSubresource(&src, 0, None, bgra.repeat(256 * 128).as_ptr().cast(), 256 * 4, 0);
                let sc = Scaler::new(&dev, &ctx, &src, (256, 128), (256, 128), DXGI_MODE_ROTATION_IDENTITY, DXGI_FORMAT_NV12).unwrap();
                sc.run().unwrap();
                let mut d = D3D11_TEXTURE2D_DESC::default();
                sc.target.GetDesc(&mut d);
                (d.Usage, d.BindFlags, d.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
                let mut copy = None;
                dev.CreateTexture2D(&d, None, Some(&mut copy)).unwrap();
                let copy = copy.unwrap();
                ctx.CopyResource(&copy, &sc.target);
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
                let at = |row: usize, x: usize| *(m.pData as *const u8).add(row * m.RowPitch as usize + x) as i32;
                let got = [at(64, 128), at(128 + 32, 128), at(128 + 32, 129)];
                assert!(got.iter().zip(want).all(|(g, w): (&i32, i32)| (g - w).abs() <= 2), "{bgra:?}: {got:?} instead of {want:?}");
            }
        }
    }
}
