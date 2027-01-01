// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Finds out what the AMD encoder in this PC can do, and what each of its settings is worth.
//!
//!     encoder_lab caps
//!     encoder_lab reference FILE  [scene=2] [size=2560x1600] [frames=120] [bits=10]
//!     encoder_lab run [codec=hevc|h264|av1] [scene=..] [size=..] [fps=120] [mbps=80] [frames=..] [out=FILE] [paced] [base] [Setting=value ..]
//!         path=ready|shader|chip|compute   the encoder gets finished video colours (default), or the time includes turning desktop
//!                        colours into them, with our shader, inside the encoder, or on the compute queue
//!         bits=10        video colours with 10 bits, made by a shader of this program (HEVC and AV1)
//!         to=1920x1200   a smaller video than the picture, with path=compute
//!         priority=7     of our work on the graphics chip, 0 if not given; gpu=4 high, gpu=5 realtime for the process
//!         lose=30-32     leaves pictures out of the file, as if they had got lost
//!         ltr=2 keep=4   keeps every 4th picture as a long-term reference, in turns of 2
//!         back=8         after the loss the next picture builds on one kept at least 8 pictures before it
//!     encoder_lab desktop         what kind of texture Windows hands out for the desktop, and how long each way to use it takes
//!     encoder_lab burn SECONDS    keeps the graphics chip as busy as a demanding game does
//!
//! `run` prints one line of JSON. With `paced`, pictures come at their real speed from a store made beforehand, which
//! is how to measure time; without it every picture is drawn when needed, which is how to measure quality.
//! tools/encoder_lab.py runs whole series. Needs a build with the feature `trace`.

use lan_remote::stream::{color::Color, gaming::compute::{shared, Compute}};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::Write;
use std::time::{Duration, Instant};
use windows::core::{Interface, Result, PCSTR};
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{Fxc::*, *};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

extern "C" {
    fn lr_lab_describe(dev: *mut c_void, component: *const c_char, say: extern "C" fn(*mut c_void, *const c_char), to: *mut c_void);
    fn lr_amf_open(dev: *mut c_void, component: *const c_char, w: c_int, h: c_int, bgra: c_int, settings: *const c_char, err: *mut c_char, cap: c_int) -> *mut c_void;
    fn lr_amf_submit(e: *mut c_void, tex: *mut c_void, settings: *const c_char, err: *mut c_char, cap: c_int) -> c_int;
    fn lr_amf_query(e: *mut c_void, data: *mut *const u8, len: *mut c_int, want: *const c_char, said: *mut c_char, cap: c_int) -> c_int;
    fn lr_amf_close(e: *mut c_void);
}
extern "C" fn say(_: *mut c_void, t: *const c_char) { println!("  {}", unsafe { CStr::from_ptr(t) }.to_string_lossy()) }
fn c(s: &str) -> CString { CString::new(s).unwrap() }
fn words(b: &[u8]) -> String { String::from_utf8_lossy(b.split(|b| *b == 0).next().unwrap()).into_owned() }

fn component(codec: &str) -> &'static str { match codec { "hevc" => "AMFVideoEncoderHW_HEVC", "h264" => "AMFVideoEncoderVCE_AVC", "av1" => "AMFVideoEncoderHW_AV1", _ => panic!("codec {codec}") } }

/// The same colours as in windows-host/native/color.hlsl, rounded to 10 bits instead of 8.
const TEN: &str = "
Texture2D<float4> desktop : register(t0);
RWTexture2D<unorm float> luma : register(u0);
RWTexture2D<unorm float2> chroma : register(u1);
static const float3 L = float3(0.2126, 0.7152, 0.0722);
float bright(int2 p) { return round(64 + 876 * dot(desktop[p].rgb, L)) * 64 / 65535; }
[numthreads(8, 8, 1)] void main(uint2 at : SV_DispatchThreadID) {
    uint w, h; desktop.GetDimensions(w, h);
    int2 p = int2(at) * 2, last = int2(w, h) - 1;
    luma[p] = bright(p); luma[p + int2(1, 0)] = bright(p + int2(1, 0)); luma[p + int2(0, 1)] = bright(p + int2(0, 1)); luma[p + 1] = bright(p + 1);
    float3 s = (desktop[clamp(p + int2(-1, 0), 0, last)].rgb + desktop[clamp(p + int2(-1, 1), 0, last)].rgb
        + 2 * (desktop[p].rgb + desktop[p + int2(0, 1)].rgb) + desktop[p + int2(1, 0)].rgb + desktop[p + 1].rgb) / 8;
    float l = dot(s, L);
    chroma[at] = round(512 + 896 * float2((s.b - l) / 1.8556, (s.r - l) / 1.5748)) * 64 / 65535;
}";
struct Ten { code: ID3D11ComputeShader, from: ID3D11ShaderResourceView, to: [Option<ID3D11UnorderedAccessView>; 2], target: ID3D11Texture2D, size: (u32, u32) }
impl Ten {
    fn new(p: &Painter) -> Result<Self> {
        let (dev, size) = (&p.gpu.dev, p.size);
        unsafe {
            let (mut b, mut code, mut from, mut target) = (None, None, None, None);
            D3DCompile(TEN.as_ptr().cast(), TEN.len(), PCSTR::null(), None, None, PCSTR(c"main".as_ptr().cast()), PCSTR(c"cs_5_0".as_ptr().cast()), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut b, None)?;
            let b = b.unwrap();
            dev.CreateComputeShader(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()), None, Some(&mut code))?;
            dev.CreateShaderResourceView(&p.picture, None, Some(&mut from))?;
            let d = D3D11_TEXTURE2D_DESC { Width: size.0, Height: size.1, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_P010, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: (D3D11_BIND_UNORDERED_ACCESS.0 | D3D11_BIND_RENDER_TARGET.0) as u32, ..Default::default() };
            dev.CreateTexture2D(&d, None, Some(&mut target))?;
            let target = target.unwrap();
            let mut to = [None, None];
            for (v, f) in to.iter_mut().zip([DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16_UNORM]) {
                dev.CreateUnorderedAccessView(&target, Some(&D3D11_UNORDERED_ACCESS_VIEW_DESC { Format: f, ViewDimension: D3D11_UAV_DIMENSION_TEXTURE2D, ..Default::default() }), Some(v))?;
            }
            Ok(Self { code: code.unwrap(), from: from.unwrap(), to, target, size })
        }
    }
    /// Of the picture painted last.
    fn convert(&self, g: &ID3D11DeviceContext) -> &ID3D11Texture2D {
        unsafe {
            g.CSSetShader(&self.code, None);
            g.CSSetShaderResources(0, Some(&[Some(self.from.clone())]));
            g.CSSetUnorderedAccessViews(0, 2, Some(self.to.as_ptr()), None);
            g.Dispatch(self.size.0.div_ceil(16), self.size.1.div_ceil(16), 1);
            g.CSSetUnorderedAccessViews(0, 2, Some([None, None].as_ptr()), None);
            g.CSSetShaderResources(0, Some(&[None]));
        }
        &self.target
    }
}

/// Pictures kept for timing.
const STORE: usize = 24;

struct Gpu { dev: ID3D11Device, ctx: ID3D11DeviceContext, idle: ID3D11Query }
impl Gpu {
    fn new() -> Result<Self> {
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx) = (dev.unwrap(), ctx.unwrap());
            let _ = ctx.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let mut idle = None;
            dev.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut idle))?;
            Ok(Self { dev, ctx, idle: idle.unwrap() })
        }
    }
    /// Waits until everything asked for so far has been drawn.
    fn finish(&self) {
        unsafe {
            self.ctx.End(&self.idle);
            self.ctx.Flush();
            let mut done = 0i32;
            while self.ctx.GetData(&self.idle, Some((&mut done as *mut i32).cast()), 4, 0).is_err() || done == 0 { std::thread::yield_now() }
        }
    }
}

struct Painter { gpu: Gpu, corner: ID3D11VertexShader, paint: ID3D11PixelShader, numbers: ID3D11Buffer, picture: ID3D11Texture2D, view: ID3D11RenderTargetView, color: Color, size: (u32, u32) }
impl Painter {
    fn new(size: (u32, u32)) -> Result<Self> {
        let gpu = Gpu::new()?;
        let source = include_bytes!("scenes.hlsl");
        let build = |entry: &str, model: &str| unsafe {
            let (e, m, mut code, mut errors) = (c(entry), c(model), None, None);
            if let Err(x) = D3DCompile(source.as_ptr().cast(), source.len(), PCSTR::null(), None, None, PCSTR(e.as_ptr().cast()), PCSTR(m.as_ptr().cast()), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, Some(&mut errors)) {
                panic!("{x} {}", errors.map(|b| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).into_owned()).unwrap_or_default());
            }
            let b = code.unwrap();
            std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec()
        };
        unsafe {
            let (mut corner, mut paint, mut numbers, mut picture, mut view) = (None, None, None, None, None);
            gpu.dev.CreateVertexShader(&build("corner", "vs_5_0"), None, Some(&mut corner))?;
            gpu.dev.CreatePixelShader(&build("paint", "ps_5_0"), None, Some(&mut paint))?;
            gpu.dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: 32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut numbers))?;
            let d = D3D11_TEXTURE2D_DESC { Width: size.0, Height: size.1, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, ..Default::default() };
            gpu.dev.CreateTexture2D(&d, None, Some(&mut picture))?;
            let picture = picture.unwrap();
            gpu.dev.CreateRenderTargetView(&picture, None, Some(&mut view))?;
            let color = Color::new(&gpu.dev, &gpu.ctx, size.0, size.1)?;
            Ok(Self { gpu, corner: corner.unwrap(), paint: paint.unwrap(), numbers: numbers.unwrap(), picture, view: view.unwrap(), color, size })
        }
    }
    fn paint(&self, scene: i32, seconds: f32, steps: i32) { self.paint_in(scene, seconds, steps, 1) }
    /// In `parts` strips, each drawn by its own command.
    fn paint_in(&self, scene: i32, seconds: f32, steps: i32, parts: u32) {
        let n = [(self.size.0 as f32).to_bits(), (self.size.1 as f32).to_bits(), seconds.to_bits(), scene as u32, steps as u32, 0, 0, 0];
        let g = &self.gpu.ctx;
        unsafe {
            g.UpdateSubresource(&self.numbers, 0, None, n.as_ptr().cast(), 0, 0);
            g.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            g.VSSetShader(&self.corner, None);
            g.PSSetShader(&self.paint, None);
            g.PSSetConstantBuffers(0, Some(&[Some(self.numbers.clone())]));
            g.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: self.size.0 as f32, Height: self.size.1 as f32, MaxDepth: 1.0, ..Default::default() }]));
            g.OMSetRenderTargets(Some(&[Some(self.view.clone())]), None);
            for i in 0..parts {
                if parts > 1 { g.RSSetScissorRects(Some(&[RECT { left: 0, top: (self.size.1 * i / parts) as i32, right: self.size.0 as i32, bottom: (self.size.1 * (i + 1) / parts) as i32 }])) }
                g.Draw(3, 0);
            }
            g.OMSetRenderTargets(None, None);
        }
    }
    /// Picture number `n` at `fps`, in the encoder's colours.
    fn video(&self, scene: i32, n: u32, fps: u32) -> Result<&ID3D11Texture2D> {
        // Starts two seconds in, where everything moves.
        self.paint(scene, 2.0 + n as f32 / fps as f32, 110);
        self.color.convert(&self.picture)
    }
}

fn nv12(dev: &ID3D11Device, like: &ID3D11Texture2D, read: bool) -> Result<ID3D11Texture2D> {
    unsafe {
        let (mut d, mut t) = (D3D11_TEXTURE2D_DESC::default(), None);
        like.GetDesc(&mut d);
        if read { (d.Usage, d.BindFlags, d.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32) }
        dev.CreateTexture2D(&d, None, Some(&mut t))?;
        Ok(t.unwrap())
    }
}

fn reference(path: &str, scene: i32, size: (u32, u32), fps: u32, frames: u32, ten: bool) -> Result<()> {
    let p = Painter::new(size)?;
    let (deep, wide) = (if ten { Some(Ten::new(&p)?) } else { None }, size.0 as usize * if ten { 2 } else { 1 });
    let mut f = std::io::BufWriter::with_capacity(8 << 20, std::fs::File::create(path).unwrap());
    let mut copy = None;
    for n in 0..frames {
        let t = p.video(scene, n, fps)?;
        let t = deep.as_ref().map_or(t, |d| d.convert(&p.gpu.ctx));
        let copy = match &copy { Some(c) => c, None => copy.insert(nv12(&p.gpu.dev, t, true)?) };
        unsafe {
            p.gpu.ctx.CopyResource(copy, t);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            p.gpu.ctx.Map(copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            for y in 0..size.1 as usize * 3 / 2 { f.write_all(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), wide)).unwrap() }
            p.gpu.ctx.Unmap(copy, 0);
        }
    }
    Ok(())
}

/// What the program for everyone sets, see native/amf_shim.cpp, and the closest to it for AV1.
fn usual(codec: &str, fps: u32, bps: u64) -> String {
    let vbv = bps / fps as u64;
    match codec {
        "hevc" => format!("HevcUsage=1\nHevcQualityPreset=5\nHevcRateControlMethod=3\nHevcFrameRate={fps}/1\nLowLatencyInternal=true\nHevcGOPSize=0\nHevcFillerDataEnable=false\nHevcTargetBitrate={bps}\nHevcPeakBitrate={bps}\nHevcVBVBufferSize={vbv}\nHevcQueryTimeout=50"),
        "h264" => format!("Usage=1\nProfile=100\nQualityPreset=0\nRateControlMethod=1\nFrameRate={fps}/1\nLowLatencyInternal=true\nBPicturesPattern=0\nIDRPeriod=0\nFillerDataEnable=false\nTargetBitrate={bps}\nPeakBitrate={bps}\nVBVBufferSize={vbv}\nQueryTimeout=50"),
        _ => format!("Av1Usage=2\nAv1QualityPreset=70\nAv1RateControlMethod=3\nAv1FrameRate={fps}/1\nAv1EncodingLatencyMode=3\nAv1GOPSize=0\nAv1FillerData=false\nAv1TargetBitrate={bps}\nAv1PeakBitrate={bps}\nAv1VBVBufferSize={vbv}\nAv1QueryTimeout=50"),
    }
}
fn cpu_us() -> u64 {
    use windows::Win32::{Foundation::FILETIME, System::Threading::*};
    let (mut a, mut b, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { let _ = GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u); }
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 10;
    t(k) + t(u)
}
fn spread(mut v: Vec<u32>) -> String {
    v.sort_unstable();
    let at = |p: f64| v[((v.len() as f64 * p) as usize).min(v.len() - 1)];
    format!("{{\"p50\":{},\"p90\":{},\"p95\":{},\"p99\":{},\"max\":{}}}", at(0.5), at(0.9), at(0.95), at(0.99), v[v.len() - 1])
}

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| a.iter().find_map(|x| x.strip_prefix(k)?.strip_prefix('='));
    let num = |k: &str, d: u32| get(k).map_or(d, |v| v.parse().unwrap());
    let size = get("size").map_or((2560, 1600), |v| { let (w, h) = v.split_once('x').unwrap(); (w.parse().unwrap(), h.parse().unwrap()) });
    let (scene, fps) = (num("scene", 2) as i32, num("fps", 120));
    unsafe { windows::Win32::Media::timeBeginPeriod(1); }
    match a.first().map(String::as_str) {
        Some("caps") => {
            let g = Gpu::new()?;
            for codec in ["hevc", "av1", "h264"] { println!("{codec}"); unsafe { lr_lab_describe(g.dev.as_raw(), c(component(codec)).as_ptr(), say, std::ptr::null_mut()) } }
        }
        Some("reference") => reference(&a[1], scene, size, fps, num("frames", 120), num("bits", 8) == 10)?,
        Some("burn") => {
            let (p, t, mut n) = (Painter::new(size)?, Instant::now(), 0u32);
            // Like a game: many commands for each picture, and the next one prepared while this one is still being drawn.
            unsafe {
                let mut r = None;
                p.gpu.dev.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: true.into(), DepthClipEnable: true.into(), ..Default::default() }, Some(&mut r))?;
                p.gpu.ctx.RSSetState(r.as_ref());
            }
            let parts = num("parts", 200);
            while t.elapsed().as_secs_f32() < a[1].parse().unwrap() { p.paint_in(2, n as f32 / 60.0, num("steps", 110) as i32, parts); p.gpu.finish(); n += 1 }
            println!("{{\"burn_fps\":{:.1}}}", n as f32 / t.elapsed().as_secs_f32());
        }
        Some("desktop") => desktop()?,
        Some("run") => run(&a, scene, size, fps, num("frames", 120))?,
        _ => println!("see the top of examples/encoder_lab/main.rs"),
    }
    Ok(())
}

fn run(a: &[String], scene: i32, size: (u32, u32), fps: u32, frames: u32) -> Result<()> {
    let get = |k: &str| a.iter().find_map(|x| x.strip_prefix(k)?.strip_prefix('='));
    let (codec, mbps) = (get("codec").unwrap_or("hevc"), get("mbps").map_or(80.0, |v| v.parse::<f64>().unwrap()));
    let path = get("path").unwrap_or("ready");
    let paced = a.iter().any(|x| x == "paced");
    let extra: Vec<&str> = a.iter().filter(|x| x.contains('=') && x.starts_with(|c: char| c.is_uppercase())).map(String::as_str).collect();
    let settings = format!("{}\n{}", usual(codec, fps, (mbps * 1e6) as u64), extra.join("\n"));
    let fail = |why: &str| println!("{{\"codec\":\"{codec}\",\"extra\":\"{}\",\"error\":\"{why}\"}}", extra.join(" "));
    if let Some(class) = get("gpu").and_then(|v| v.parse().ok()) {
        use windows::{core::{s, w}, Win32::System::{LibraryLoader::*, Threading::GetCurrentProcess}};
        // Windows' own function for this has no import library.
        type Set = unsafe extern "system" fn(windows::Win32::Foundation::HANDLE, i32) -> i32;
        let r = unsafe { std::mem::transmute::<_, Set>(GetProcAddress(LoadLibraryW(w!("gdi32.dll"))?, s!("D3DKMTSetProcessSchedulingPriorityClass")).unwrap())(GetCurrentProcess(), class) };
        eprintln!("priority class {class}: {r:#x}");
    }
    let p = Painter::new(size)?;
    if let Some(n) = get("priority").and_then(|v| v.parse().ok()) { unsafe { eprintln!("thread priority {n}: {:?}", p.gpu.dev.cast::<windows::Win32::Graphics::Dxgi::IDXGIDevice>()?.SetGPUThreadPriority(n)) } }
    let mut err = [0u8; 400];
    let deep = if get("bits") == Some("10") { Some(Ten::new(&p)?) } else { None };
    let to = get("to").map_or(size, |v| { let (w, h) = v.split_once('x').unwrap(); (w.parse().unwrap(), h.parse().unwrap()) });
    assert!(to == size || path == "compute" && deep.is_none(), "to= needs path=compute and 8 bits");
    // For time: a store of pictures, run through forwards and backwards.
    let store: Vec<ID3D11Texture2D> = if paced { (0..STORE).map(|n| { let t = p.video(scene, n as u32, fps)?; let t = deep.as_ref().map_or(t, |d| d.convert(&p.gpu.ctx)); let t = if path == "ready" { t } else { &p.picture }; let s = if path == "compute" { shared(&p.gpu.dev, size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET)? } else { nv12(&p.gpu.dev, t, false)? }; unsafe { p.gpu.ctx.CopyResource(&s, t) }; Ok(s) }).collect::<Result<_>>()? } else { Vec::new() };
    p.gpu.finish();
    let mut compute = if path == "compute" { let c = Compute::new(&p.gpu.dev, size, to.0, to.1)?; eprintln!("compute queue, realtime: {}", c.realtime); Some(c) } else { None };
    // Compute needs its picture in a shared texture.
    let share = if path == "compute" && !paced { Some(shared(&p.gpu.dev, size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET)?) } else { None };
    let mut convert = Vec::new();
    let e = unsafe { lr_amf_open(p.gpu.dev.as_raw(), c(component(codec)).as_ptr(), to.0 as i32, to.1 as i32, if deep.is_some() { 2 } else { (path == "chip") as i32 }, c(&settings).as_ptr(), err.as_mut_ptr().cast(), 400) };
    if e.is_null() { fail(&words(&err)); return Ok(()) }
    // The first picture starts the stream.
    let first = c(match codec { "hevc" => "HevcForcePictureType=2\nHevcInsertHeader=true", "h264" => "ForcePictureType=2\nInsertSPS=true\nInsertPPS=true", _ => "Av1ForceFrameType=1\nAv1ForceInsertSequenceHeader=true" });
    let (none, mut out) = (c(""), get("out").map(|f| std::io::BufWriter::new(std::fs::File::create(f).unwrap())));
    let n_of = |k: &str| get(k).map(|v| v.parse::<u32>().unwrap());
    let lost = get("lose").map(|v| { let (a, b) = v.split_once('-').unwrap(); (a.parse::<u32>().unwrap(), b.parse::<u32>().unwrap()) });
    let (ltr, keep, back) = (n_of("ltr").unwrap_or(0), n_of("keep").unwrap_or(4), n_of("back"));
    let mut kept: Vec<Option<u32>> = vec![None; ltr as usize];
    let prefix = match codec { "hevc" => "Hevc", "av1" => "Av1", _ => "" };
    let (mut took, mut bytes, mut late) = (Vec::new(), Vec::new(), 0);
    let began = Instant::now();
    let cpu = cpu_us();
    for n in 0..frames {
        let t = if paced { let k = n as usize % (2 * STORE - 2); &store[if k < STORE { k } else { 2 * STORE - 2 - k }] } else { let t = p.video(scene, n, fps)?; let t = deep.as_ref().map_or(t, |d| d.convert(&p.gpu.ctx)); p.gpu.finish(); if let Some(s) = &share { unsafe { p.gpu.ctx.CopyResource(s, &p.picture) }; p.gpu.finish(); s } else if path == "ready" { t } else { &p.picture } };
        if paced {
            let due = began + Duration::from_secs_f64(n as f64 / fps as f64);
            if Instant::now() > due + Duration::from_secs_f64(0.5 / fps as f64) { late += 1 }
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
        }
        let mut orders = if n == 0 { first.to_str().unwrap().to_string() } else { String::new() };
        if let (Some((_, end)), Some(back)) = (lost, back) {
            if n == end + 1 {
                // The newest one the other side surely has.
                let (slot, _) = kept.iter().enumerate().filter_map(|(i, k)| Some((i, (*k).filter(|k| k + back <= n)?))).max_by_key(|x| x.1).expect("nothing kept that is old enough");
                orders = format!("{prefix}{}={}", "ForceLTRReferenceBitfield", 1 << slot);
            }
        }
        if ltr > 0 && n % keep == 0 {
            let slot = n / keep % ltr;
            kept[slot as usize] = Some(n);
            orders += &format!("\n{prefix}{}={slot}", "MarkCurrentWithLTRIndex");
        }
        let orders = c(&orders);
        let t0 = Instant::now();
        let t = if let Some(c) = &mut compute { c.convert(t)? } else if path == "shader" { p.color.convert(t)? } else { t };
        convert.push(t0.elapsed().as_micros() as u32);
        if unsafe { lr_amf_submit(e, t.as_raw(), orders.as_ptr(), err.as_mut_ptr().cast(), 400) } == 0 { fail(&words(&err)); return Ok(()) }
        let (mut data, mut len) = (std::ptr::null(), 0);
        loop {
            match unsafe { lr_amf_query(e, &mut data, &mut len, none.as_ptr(), err.as_mut_ptr().cast(), 400) } {
                1 => break,
                0 if t0.elapsed() > Duration::from_millis(400) => { fail(&format!("no result for picture {n}")); return Ok(()) }
                0 => std::thread::yield_now(),
                _ => { fail(&words(&err)); return Ok(()) }
            }
        }
        took.push(t0.elapsed().as_micros() as u32);
        bytes.push(len as u32);
        if let Some(f) = out.as_mut().filter(|_| !lost.is_some_and(|(a, b)| n >= a && n <= b)) { f.write_all(unsafe { std::slice::from_raw_parts(data, len as usize) }).unwrap() }
    }
    let after = lost.map_or(0, |(_, b)| bytes.get(b as usize + 1).copied().unwrap_or(0));
    let (wall, used) = (began.elapsed().as_secs_f64(), (cpu_us() - cpu) as f64 * 1e-6);
    // The start of the stream is large and would hide everything else.
    let (took, rest) = (took.split_off(5.min(took.len() - 1)), bytes.split_off(5.min(bytes.len() - 1)));
    let mean = rest.iter().map(|b| *b as f64).sum::<f64>() / rest.len() as f64;
    println!("{{\"codec\":\"{codec}\",\"scene\":{scene},\"size\":\"{}x{}\",\"fps\":{fps},\"mbps\":{mbps},\"extra\":\"{}\",\"path\":\"{path}\",\"bits\":{},\"to\":\"{}x{}\",\"gpu\":\"{}\",\"priority\":\"{}\",\"paced\":{paced},\"frames\":{frames},\"encode_us\":{},\"convert_us\":{},\"bytes\":{},\"real_mbps\":{:.1},\"key_bytes\":{},\"late\":{late},\"after_loss_bytes\":{after},\"core_percent\":{:.1}}}",
        size.0, size.1, extra.join(" "), if deep.is_some() { 10 } else { 8 }, to.0, to.1, get("gpu").unwrap_or(""), get("priority").unwrap_or(""), spread(took), spread(convert), spread(rest), mean * 8.0 * fps as f64 / 1e6, bytes[0], used / wall * 100.0);
    unsafe { lr_amf_close(e) };
    Ok(())
}

fn desktop() -> Result<()> {
    use windows::Win32::Graphics::Dxgi::*;
    let g = Gpu::new()?;
    unsafe {
        let out = g.dev.cast::<IDXGIDevice>()?.GetAdapter()?.EnumOutputs(0)?;
        let dup = out.cast::<IDXGIOutput5>()?.DuplicateOutput1(&g.dev, 0, &[DXGI_FORMAT_B8G8R8A8_UNORM])?;
        let (mut compute, mut copy) = (None, None);
        let (mut waits, mut direct, mut copied, mut ages) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_secs(4) {
            let (mut info, mut res) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            if dup.AcquireNextFrame(50, &mut info, &mut res).is_err() { continue }
            if info.LastPresentTime != 0 {
                let t: ID3D11Texture2D = res.unwrap().cast()?;
                let mut d = D3D11_TEXTURE2D_DESC::default();
                t.GetDesc(&mut d);
                if compute.is_none() {
                    println!("{}x{} format {} bind {:#x} misc {:#x} usage {}", d.Width, d.Height, d.Format.0, d.BindFlags, d.MiscFlags, d.Usage.0);
                    let handle = t.cast::<IDXGIResource1>().and_then(|r| r.CreateSharedHandle(None, 0x10000000, windows::core::PCWSTR::null()));
                    println!("new kind of handle: {handle:?}, old kind: {:?}", t.cast::<IDXGIResource>()?.GetSharedHandle());
                    compute = Some(Compute::new(&g.dev, (d.Width, d.Height), d.Width, d.Height)?);
                    copy = Some(shared(&g.dev, d.Width, d.Height, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET)?);
                }
                let (mut now, mut f) = (0, 0);
                let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&mut now);
                let _ = windows::Win32::System::Performance::QueryPerformanceFrequency(&mut f);
                ages.push(((now - info.LastPresentTime) * 1_000_000 / f) as u32);
                let (c, copy) = (compute.as_mut().unwrap(), copy.as_ref().unwrap());
                let t0 = Instant::now();
                match c.convert(&t) { Ok(_) => direct.push(t0.elapsed().as_micros() as u32), Err(e) => if direct.is_empty() && waits.is_empty() { println!("not directly: {e}") } }
                let t1 = Instant::now();
                g.ctx.CopyResource(copy, &t);
                g.finish();
                waits.push(t1.elapsed().as_micros() as u32);
                c.convert(copy)?;
                copied.push(t1.elapsed().as_micros() as u32);
            }
            let _ = dup.ReleaseFrame();
        }
        println!("{} pictures; age on arrival {}", ages.len(), spread(ages.clone()));
        if !direct.is_empty() { println!("compute directly {}", spread(direct)) }
        println!("copy {}\ncopy, then compute {}", spread(waits), spread(copied));
    }
    Ok(())
}
