// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// Host pipeline benchmark: measures desktop capture latency (DXGI Desktop Duplication vs
// Windows Graphics Capture), AMF encode latency, and the combined present-to-bitstream path.
//
// Every number printed is measured with QueryPerformanceCounter on this machine.
//
//   bench caps                 encoder capabilities reported by the driver
//   bench encode [seconds]     submit -> bitstream latency per codec / size / preset
//   bench capture [seconds]    present -> frame-available latency, DXGI DD and WGC
//   bench pipeline [seconds]   present -> capture -> GPU copy -> AMF -> bitstream
//   bench dump <h264|hevc> <w> <h> <fps> <mbps> <frames> <file> [hard]
//                              writes [int32 length][access unit] records for the tablet decoder test;
//                              "hard" adds per-frame noise so the stream really fills its bitrate
//
// Capture tests open a small topmost window that animates at vsync. Each presented frame
// carries a 16-bit frame number drawn as black/white blocks, so a captured frame can be
// matched to the exact Present() that produced it.

#define NOMINMAX
#include <windows.h>
#include <d3d11_4.h>
#include <dxgi1_6.h>
#include <windows.graphics.capture.interop.h>
#include <windows.graphics.directx.direct3d11.interop.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Foundation.Metadata.h>
#include <winrt/Windows.Graphics.Capture.h>
#include <winrt/Windows.Graphics.DirectX.h>
#include <winrt/Windows.Graphics.DirectX.Direct3D11.h>

#include <algorithm>
#include <atomic>
#include <cstdint>
#include <cstdio>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

#include "components/VideoEncoderAV1.h"
#include "components/VideoEncoderHEVC.h"
#include "components/VideoEncoderVCE.h"
#include "core/Context.h"
#include "core/Factory.h"

using winrt::com_ptr;
using winrt::check_hresult;
namespace WGC = winrt::Windows::Graphics::Capture;
namespace WGD = winrt::Windows::Graphics::DirectX;

// ---------------------------------------------------------------- timing and statistics

static double nowMs() {
    static const double freq = [] { LARGE_INTEGER f; QueryPerformanceFrequency(&f); return f.QuadPart / 1000.0; }();
    LARGE_INTEGER c;
    QueryPerformanceCounter(&c);
    return c.QuadPart / freq;
}

struct Stats {
    std::vector<double> v;
    void add(double x) { v.push_back(x); }
    double pct(double p) {
        if (v.empty()) return -1;
        std::sort(v.begin(), v.end());
        return v[std::min(v.size() - 1, size_t(p * (v.size() - 1) + 0.5))];
    }
};

static void header(const char* what) {
    printf("%-44s %6s %8s %8s %8s %8s %8s  %s\n", what, "n", "min", "p50", "p95", "p99", "max", "notes");
}
static void row(const std::string& name, Stats& s, const std::string& note) {
    printf("%-44s %6zu %8.2f %8.2f %8.2f %8.2f %8.2f  %s\n", name.c_str(), s.v.size(), s.pct(0), s.pct(.5),
           s.pct(.95), s.pct(.99), s.pct(1), note.c_str());
    fflush(stdout);
}

struct Pacer {
    HANDLE t = CreateWaitableTimerExW(nullptr, nullptr, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
    ~Pacer() { CloseHandle(t); }
    void until(double targetMs) {
        double left = targetMs - nowMs();
        if (left <= 0) return;
        LARGE_INTEGER due;
        due.QuadPart = -LONGLONG(left * 10000.0);
        SetWaitableTimer(t, &due, 0, nullptr, nullptr, FALSE);
        WaitForSingleObject(t, INFINITE);
    }
};

// ---------------------------------------------------------------- D3D11

struct Gpu {
    com_ptr<IDXGIAdapter1> adapter;
    com_ptr<ID3D11Device> dev;
    com_ptr<ID3D11DeviceContext> ctx;
    com_ptr<IDXGIOutput6> output;
    DXGI_OUTPUT_DESC1 od{};
    UINT w = 0, h = 0;
};

static Gpu makeGpu() {
    Gpu g;
    com_ptr<IDXGIFactory1> f;
    check_hresult(CreateDXGIFactory1(IID_PPV_ARGS(f.put())));
    for (UINT i = 0; f->EnumAdapters1(i, g.adapter.put()) == S_OK; i++) {
        DXGI_ADAPTER_DESC1 d;
        g.adapter->GetDesc1(&d);
        com_ptr<IDXGIOutput> o;
        if (d.VendorId == 0x1002 && g.adapter->EnumOutputs(0, o.put()) == S_OK) {
            g.output = o.as<IDXGIOutput6>();
            break;
        }
        g.adapter = nullptr;
    }
    if (!g.adapter) throw std::runtime_error("no AMD adapter with an attached display");
    D3D_FEATURE_LEVEL fl = D3D_FEATURE_LEVEL_11_1;
    check_hresult(D3D11CreateDevice(g.adapter.get(), D3D_DRIVER_TYPE_UNKNOWN, nullptr,
                                    D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, &fl, 1,
                                    D3D11_SDK_VERSION, g.dev.put(), nullptr, g.ctx.put()));
    g.ctx.as<ID3D11Multithread>()->SetMultithreadProtected(TRUE);
    g.output->GetDesc1(&g.od);
    g.w = g.od.DesktopCoordinates.right - g.od.DesktopCoordinates.left;
    g.h = g.od.DesktopCoordinates.bottom - g.od.DesktopCoordinates.top;
    return g;
}

static com_ptr<ID3D11Texture2D> makeTex(ID3D11Device* dev, UINT w, UINT h, const void* px) {
    D3D11_TEXTURE2D_DESC d{w, h, 1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT,
                           D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE, 0, 0};
    D3D11_SUBRESOURCE_DATA s{px, w * 4, 0};
    com_ptr<ID3D11Texture2D> t;
    check_hresult(dev->CreateTexture2D(&d, px ? &s : nullptr, t.put()));
    return t;
}

// Desktop-like high-motion source: dense text-like glyph rows that scroll 12 px per frame,
// next to a flat panel and a smooth photographic-style area.
static std::vector<com_ptr<ID3D11Texture2D>> makeSource(ID3D11Device* dev, UINT w, UINT h, int frames, bool noise = false) {
    std::vector<com_ptr<ID3D11Texture2D>> out;
    std::vector<uint32_t> px(size_t(w) * h);
    uint32_t rng = 2463534242u;
    for (int f = 0; f < frames; f++) {
        for (UINT y = 0; y < h; y++)
            for (UINT x = 0; x < w; x++) {
                uint32_t c;
                if (x < w / 6) {
                    c = 0xFF1E2022;
                } else if (x < w * 3 / 4) {
                    UINT sy = y + f * 12, line = sy / 20, gy = sy % 20, gx = x % 9, col = x / 9;
                    uint32_t hsh = (line * 2654435761u) ^ (col * 40503u);
                    hsh ^= hsh >> 13;
                    bool ink = gy > 4 && gy < 16 && gx < 7 && (hsh % 7) && (((hsh >> (gy % 5 * 3 + gx / 2)) & 1));
                    c = ink ? 0xFFD8DADC : 0xFF16181A;
                } else {
                    UINT a = (x + f * 9) & 511, b = (y + f * 5) & 511;
                    a = a > 255 ? 511 - a : a;
                    b = b > 255 ? 511 - b : b;
                    c = 0xFF000000 | (a << 16) | (((a + b) / 2) << 8) | b;
                }
                if (noise) {
                    rng ^= rng << 13; rng ^= rng >> 17; rng ^= rng << 5;
                    c = (c & 0xFFF0F0F0) | (rng & 0x0F0F0F);
                }
                px[size_t(y) * w + x] = c;
            }
        out.push_back(makeTex(dev, w, h, px.data()));
    }
    return out;
}

// ---------------------------------------------------------------- AMF encoder

enum Codec { H264, HEVC, AV1 };
static const char* codecName[] = {"H264", "HEVC", "AV1"};
static const wchar_t* codecId[] = {AMFVideoEncoderVCE_AVC, AMFVideoEncoder_HEVC, AMFVideoEncoder_AV1};

static amf::AMFFactory* amfFactory(amf_uint64* ver = nullptr) {
    static amf::AMFFactory* f = nullptr;
    static amf_uint64 v = 0;
    if (!f) {
        HMODULE m = LoadLibraryW(AMF_DLL_NAME);
        if (!m) throw std::runtime_error("amfrt64.dll not found");
        ((AMFQueryVersion_Fn)GetProcAddress(m, AMF_QUERY_VERSION_FUNCTION_NAME))(&v);
        if (((AMFInit_Fn)GetProcAddress(m, AMF_INIT_FUNCTION_NAME))(v, &f) != AMF_OK)
            throw std::runtime_error("AMFInit failed");
    }
    if (ver) *ver = v;
    return f;
}

struct Encoder {
    amf::AMFContextPtr ctx;
    amf::AMFComponentPtr enc;
    std::string error;
    int rejected = 0;

    template <class T> void set(const wchar_t* k, const T& v) {
        if (enc->SetProperty(k, v) != AMF_OK) rejected++;
    }
    // preset: 0 speed, 1 balanced, 2 quality
    bool open(ID3D11Device* dev, Codec c, int w, int h, int fps, int64_t bps, bool ultra, int preset) {
        amfFactory()->CreateContext(&ctx);
        if (ctx->InitDX11(dev) != AMF_OK) { error = "InitDX11"; return false; }
        if (amfFactory()->CreateComponent(ctx, codecId[c], &enc) != AMF_OK) { error = "CreateComponent"; return false; }
        const int64_t vbv = bps / fps;
        if (c == H264) {
            set(AMF_VIDEO_ENCODER_USAGE, amf_int64(ultra ? AMF_VIDEO_ENCODER_USAGE_ULTRA_LOW_LATENCY : AMF_VIDEO_ENCODER_USAGE_LOW_LATENCY));
            const amf_int64 q[] = {AMF_VIDEO_ENCODER_QUALITY_PRESET_SPEED, AMF_VIDEO_ENCODER_QUALITY_PRESET_BALANCED, AMF_VIDEO_ENCODER_QUALITY_PRESET_QUALITY};
            set(AMF_VIDEO_ENCODER_QUALITY_PRESET, q[preset]);
            set(AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD, amf_int64(AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD_CBR));
            set(AMF_VIDEO_ENCODER_TARGET_BITRATE, amf_int64(bps));
            set(AMF_VIDEO_ENCODER_PEAK_BITRATE, amf_int64(bps));
            set(AMF_VIDEO_ENCODER_VBV_BUFFER_SIZE, amf_int64(vbv));
            set(AMF_VIDEO_ENCODER_FRAMERATE, ::AMFConstructRate(fps, 1));
            set(AMF_VIDEO_ENCODER_LOWLATENCY_MODE, true);
            set(AMF_VIDEO_ENCODER_B_PIC_PATTERN, amf_int64(0));
            set(AMF_VIDEO_ENCODER_IDR_PERIOD, amf_int64(0));
            set(AMF_VIDEO_ENCODER_QUERY_TIMEOUT, amf_int64(100));
        } else if (c == HEVC) {
            set(AMF_VIDEO_ENCODER_HEVC_USAGE, amf_int64(ultra ? AMF_VIDEO_ENCODER_HEVC_USAGE_ULTRA_LOW_LATENCY : AMF_VIDEO_ENCODER_HEVC_USAGE_LOW_LATENCY));
            const amf_int64 q[] = {AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET_SPEED, AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET_BALANCED, AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET_QUALITY};
            set(AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET, q[preset]);
            set(AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD, amf_int64(AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD_CBR));
            set(AMF_VIDEO_ENCODER_HEVC_TARGET_BITRATE, amf_int64(bps));
            set(AMF_VIDEO_ENCODER_HEVC_PEAK_BITRATE, amf_int64(bps));
            set(AMF_VIDEO_ENCODER_HEVC_VBV_BUFFER_SIZE, amf_int64(vbv));
            set(AMF_VIDEO_ENCODER_HEVC_FRAMERATE, ::AMFConstructRate(fps, 1));
            set(AMF_VIDEO_ENCODER_HEVC_LOWLATENCY_MODE, true);
            set(AMF_VIDEO_ENCODER_HEVC_GOP_SIZE, amf_int64(0));
            set(AMF_VIDEO_ENCODER_HEVC_QUERY_TIMEOUT, amf_int64(100));
        } else {
            set(AMF_VIDEO_ENCODER_AV1_USAGE, amf_int64(ultra ? AMF_VIDEO_ENCODER_AV1_USAGE_ULTRA_LOW_LATENCY : AMF_VIDEO_ENCODER_AV1_USAGE_LOW_LATENCY));
            const amf_int64 q[] = {AMF_VIDEO_ENCODER_AV1_QUALITY_PRESET_SPEED, AMF_VIDEO_ENCODER_AV1_QUALITY_PRESET_BALANCED, AMF_VIDEO_ENCODER_AV1_QUALITY_PRESET_QUALITY};
            set(AMF_VIDEO_ENCODER_AV1_QUALITY_PRESET, q[preset]);
            set(AMF_VIDEO_ENCODER_AV1_RATE_CONTROL_METHOD, amf_int64(AMF_VIDEO_ENCODER_AV1_RATE_CONTROL_METHOD_CBR));
            set(AMF_VIDEO_ENCODER_AV1_TARGET_BITRATE, amf_int64(bps));
            set(AMF_VIDEO_ENCODER_AV1_PEAK_BITRATE, amf_int64(bps));
            set(AMF_VIDEO_ENCODER_AV1_VBV_BUFFER_SIZE, amf_int64(vbv));
            set(AMF_VIDEO_ENCODER_AV1_FRAMERATE, ::AMFConstructRate(fps, 1));
            set(AMF_VIDEO_ENCODER_AV1_ENCODING_LATENCY_MODE, amf_int64(AMF_VIDEO_ENCODER_AV1_ENCODING_LATENCY_MODE_LOWEST_LATENCY));
            set(AMF_VIDEO_ENCODER_AV1_ALIGNMENT_MODE, amf_int64(AMF_VIDEO_ENCODER_AV1_ALIGNMENT_MODE_NO_RESTRICTIONS));
            set(AMF_VIDEO_ENCODER_AV1_GOP_SIZE, amf_int64(0));
            set(AMF_VIDEO_ENCODER_AV1_QUERY_TIMEOUT, amf_int64(100));
        }
        AMF_RESULT r = enc->Init(amf::AMF_SURFACE_BGRA, w, h);
        if (r != AMF_OK) { error = "Init result " + std::to_string(r); return false; }
        return true;
    }
    // Encodes one frame and blocks until its bitstream is ready. Returns bytes, or -1.
    int64_t encode(ID3D11Texture2D* tex, std::vector<uint8_t>* bits = nullptr) {
        amf::AMFSurfacePtr s;
        AMF_RESULT r = ctx->CreateSurfaceFromDX11Native(tex, &s, nullptr);
        if (r != AMF_OK) { error = "CreateSurface " + std::to_string(r); return -1; }
        r = enc->SubmitInput(s);
        if (r != AMF_OK) { error = "SubmitInput " + std::to_string(r); return -1; }
        const double deadline = nowMs() + 500;
        for (;;) {
            amf::AMFDataPtr d;
            r = enc->QueryOutput(&d);
            if (r == AMF_OK && d) {
                amf::AMFBufferPtr b(d);
                if (bits) bits->assign((uint8_t*)b->GetNative(), (uint8_t*)b->GetNative() + b->GetSize());
                return int64_t(b->GetSize());
            }
            if (r != AMF_OK && r != AMF_REPEAT) { error = "QueryOutput " + std::to_string(r); return -1; }
            if (nowMs() > deadline) { error = "no output within 500 ms"; return -1; }
            YieldProcessor();
        }
    }
    ~Encoder() {
        if (enc) enc->Terminate();
        enc = nullptr;
        if (ctx) ctx->Terminate();
    }
};

static void runCaps() {
    Gpu g = makeGpu();
    DXGI_ADAPTER_DESC1 d;
    g.adapter->GetDesc1(&d);
    amf_uint64 v;
    amfFactory(&v);
    printf("adapter        %ls\n", d.Description);
    printf("dedicated MB   %llu\n", d.DedicatedVideoMemory >> 20);
    printf("output         %ux%u, %u bpc, colorspace %d%s\n", g.w, g.h, g.od.BitsPerColor, g.od.ColorSpace,
           g.od.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 ? " (HDR on)" : " (SDR)");
    printf("feature level  0x%x\n", g.dev->GetFeatureLevel());
    printf("AMF runtime    %llu.%llu.%llu\n", v >> 48, (v >> 32) & 0xffff, (v >> 16) & 0xffff);
    for (int c = 0; c < 3; c++) {
        Encoder e;
        amfFactory()->CreateContext(&e.ctx);
        e.ctx->InitDX11(g.dev.get());
        if (amfFactory()->CreateComponent(e.ctx, codecId[c], &e.enc) != AMF_OK) { printf("%s: not available\n", codecName[c]); continue; }
        amf::AMFCapsPtr caps;
        e.enc->GetCaps(&caps);
        amf::AMFIOCapsPtr in;
        caps->GetInputCaps(&in);
        amf_int32 wmin, wmax, hmin, hmax;
        in->GetWidthRange(&wmin, &wmax);
        in->GetHeightRange(&hmin, &hmax);
        const wchar_t* thr[] = {AMF_VIDEO_ENCODER_CAP_MAX_THROUGHPUT, AMF_VIDEO_ENCODER_HEVC_CAP_MAX_THROUGHPUT, AMF_VIDEO_ENCODER_AV1_CAP_MAX_THROUGHPUT};
        const wchar_t* hw[] = {AMF_VIDEO_ENCODER_CAP_NUM_OF_HW_INSTANCES, AMF_VIDEO_ENCODER_HEVC_CAP_NUM_OF_HW_INSTANCES, AMF_VIDEO_ENCODER_AV1_CAP_NUM_OF_HW_INSTANCES};
        const wchar_t* lvl[] = {AMF_VIDEO_ENCODER_CAP_MAX_LEVEL, AMF_VIDEO_ENCODER_HEVC_CAP_MAX_LEVEL, AMF_VIDEO_ENCODER_AV1_CAP_MAX_LEVEL};
        amf_int64 t = -1, n = -1, l = -1;
        caps->GetProperty(thr[c], &t);
        caps->GetProperty(hw[c], &n);
        caps->GetProperty(lvl[c], &l);
        printf("%-5s max %dx%d  hw instances %lld  max level %lld  throughput %lld MB/s (= %.0f fps at 2560x1600)\n",
               codecName[c], wmax, hmax, n, l, t, t / (160.0 * 100.0));
    }
}

static void runEncode(double seconds) {
    Gpu g = makeGpu();
    struct Size { UINT w, h; int fps; int mbps; };
    const Size sizes[] = {{1920, 1080, 120, 40}, {2560, 1440, 120, 60}, {2560, 1600, 120, 60}};
    header("encode: submit -> bitstream (ms)");
    for (auto& s : sizes) {
        auto src = makeSource(g.dev.get(), s.w, s.h, 8);
        for (int c = 0; c < 3; c++)
            for (int preset = 0; preset < 3; preset++) {
                Encoder e;
                char name[96];
                const char* pn[] = {"speed", "balanced", "quality"};
                snprintf(name, sizeof name, "%s %ux%u@%d %dMbps ULL %s", codecName[c], s.w, s.h, s.fps, s.mbps, pn[preset]);
                if (!e.open(g.dev.get(), Codec(c), s.w, s.h, s.fps, s.mbps * 1000000LL, true, preset)) {
                    printf("%-44s unavailable: %s\n", name, e.error.c_str());
                    continue;
                }
                Stats st;
                Pacer p;
                int64_t bytes = 0;
                int late = 0;
                const int warm = 20, total = warm + int(seconds * s.fps);
                double next = nowMs();
                bool ok = true;
                for (int i = 0; i < total; i++) {
                    next += 1000.0 / s.fps;
                    if (nowMs() > next) { late++; next = nowMs(); }
                    p.until(next);
                    double t0 = nowMs();
                    int64_t n = e.encode(src[i % src.size()].get());
                    if (n < 0) { ok = false; break; }
                    if (i >= warm) { st.add(nowMs() - t0); bytes += n; }
                }
                if (!ok) { printf("%-44s failed: %s\n", name, e.error.c_str()); continue; }
                char note[128];
                snprintf(note, sizeof note, "avg %.0f KB/frame, late %d, rejected props %d", bytes / 1024.0 / st.v.size(), late, e.rejected);
                row(name, st, note);
            }
    }
}

// ---------------------------------------------------------------- marker window

static const int kBits = 16, kBlock = 16;
struct Marker {
    std::atomic<bool> stop{false}, ready{false};
    double present[1 << kBits]{};
    std::atomic<uint32_t> frames{0};
    std::thread th;

    void start() {
        th = std::thread([this] { run(); });
        while (!ready) Sleep(1);
    }
    ~Marker() { stop = true; if (th.joinable()) th.join(); }

    void run() {
        Gpu g = makeGpu();
        WNDCLASSW wc{};
        wc.lpfnWndProc = DefWindowProcW;
        wc.hInstance = GetModuleHandleW(nullptr);
        wc.lpszClassName = L"LanRemoteBenchMarker";
        RegisterClassW(&wc);
        const int W = 960, H = 540;
        HWND w = CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, wc.lpszClassName, L"bench", WS_POPUP,
                                 g.od.DesktopCoordinates.left, g.od.DesktopCoordinates.top, W, H, nullptr, nullptr, wc.hInstance, nullptr);
        ShowWindow(w, SW_SHOWNOACTIVATE);
        com_ptr<IDXGIFactory2> f;
        check_hresult(g.adapter->GetParent(IID_PPV_ARGS(f.put())));
        DXGI_SWAP_CHAIN_DESC1 d{};
        d.Width = W; d.Height = H;
        d.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        d.SampleDesc.Count = 1;
        d.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
        d.BufferCount = 2;
        d.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
        d.Flags = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
        com_ptr<IDXGISwapChain1> sc;
        check_hresult(f->CreateSwapChainForHwnd(g.dev.get(), w, &d, nullptr, nullptr, sc.put()));
        auto sc2 = sc.as<IDXGISwapChain2>();
        sc2->SetMaximumFrameLatency(1);
        HANDLE wait = sc2->GetFrameLatencyWaitableObject();
        auto ctx1 = g.ctx.as<ID3D11DeviceContext1>();
        uint32_t id = 0;
        while (!stop) {
            MSG m;
            while (PeekMessageW(&m, nullptr, 0, 0, PM_REMOVE)) DispatchMessageW(&m);
            WaitForSingleObjectEx(wait, 100, FALSE);
            id = (id + 1) & 0xffff;
            com_ptr<ID3D11Texture2D> bb;
            sc->GetBuffer(0, IID_PPV_ARGS(bb.put()));
            com_ptr<ID3D11RenderTargetView> rtv;
            g.dev->CreateRenderTargetView(bb.get(), nullptr, rtv.put());
            const float bg[] = {.09f, .095f, .1f, 1}, on[] = {1, 1, 1, 1}, off[] = {0, 0, 0, 1}, bar[] = {.49f, .7f, .85f, 1};
            ctx1->ClearRenderTargetView(rtv.get(), bg);
            for (int b = 0; b < kBits; b++) {
                D3D11_RECT r{b * kBlock, 0, (b + 1) * kBlock, kBlock};
                ctx1->ClearView(rtv.get(), (id >> b) & 1 ? on : off, &r, 1);
            }
            for (int b = 0; b < 12; b++) {
                LONG x = LONG((id * 8 + b * 80) % W);
                D3D11_RECT r{x, 60 + b * 36, std::min<LONG>(x + 60, W), 84 + b * 36};
                ctx1->ClearView(rtv.get(), bar, &r, 1);
            }
            present[id] = nowMs();
            sc->Present(1, 0);
            frames++;
            ready = true;
        }
        CloseHandle(wait);
        sc2 = nullptr; sc = nullptr;
        DestroyWindow(w);
    }
};

struct MarkerReader {
    com_ptr<ID3D11Texture2D> st;
    DXGI_FORMAT fmt{};
    // Reads the frame number out of a captured desktop texture.
    int read(Gpu& g, ID3D11Texture2D* t) {
        D3D11_TEXTURE2D_DESC d;
        t->GetDesc(&d);
        if (!st || fmt != d.Format) {
            fmt = d.Format;
            D3D11_TEXTURE2D_DESC s{UINT(kBits * kBlock), 1, 1, 1, d.Format, {1, 0}, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ, 0};
            st = nullptr;
            check_hresult(g.dev->CreateTexture2D(&s, nullptr, st.put()));
        }
        D3D11_BOX b{0, kBlock / 2, 0, UINT(kBits * kBlock), kBlock / 2 + 1, 1};
        g.ctx->CopySubresourceRegion(st.get(), 0, 0, 0, 0, t, 0, &b);
        D3D11_MAPPED_SUBRESOURCE m;
        if (g.ctx->Map(st.get(), 0, D3D11_MAP_READ, 0, &m) != S_OK) return -1;
        int id = 0;
        for (int i = 0; i < kBits; i++) {
            const int x = i * kBlock + kBlock / 2;
            bool on = fmt == DXGI_FORMAT_R16G16B16A16_FLOAT ? ((uint16_t*)m.pData)[x * 4 + 1] > 0x3400
                                                             : ((uint8_t*)m.pData)[x * 4 + 1] > 127;
            if (on) id |= 1 << i;
        }
        g.ctx->Unmap(st.get(), 0);
        return id;
    }
};

struct CaptureResult { Stats lat, interval; int distinct = 0; uint32_t presented = 0; DXGI_FORMAT fmt{}; std::string error; };

static void account(CaptureResult& r, Marker& m, int id, double t, int& last, double& lastT) {
    if (id < 0 || id == last || m.present[id] == 0) return;
    double l = t - m.present[id];
    if (l < 0 || l > 1000) return;
    r.lat.add(l);
    if (last >= 0) r.interval.add(t - lastT);
    last = id;
    lastT = t;
    r.distinct++;
}

static std::string captureNote(CaptureResult& r, double seconds) {
    char b[160];
    snprintf(b, sizeof b, "presented %.0f fps, captured %.0f fps, frame gap p50 %.2f p99 %.2f, fmt %d",
             r.presented / seconds, r.distinct / seconds, r.interval.pct(.5), r.interval.pct(.99), r.fmt);
    return b;
}

static com_ptr<IDXGIOutputDuplication> duplicate(Gpu& g) {
    com_ptr<IDXGIOutputDuplication> dup;
    const DXGI_FORMAT want[] = {DXGI_FORMAT_B8G8R8A8_UNORM};
    HRESULT hr = g.output->DuplicateOutput1(g.dev.get(), 0, 1, want, dup.put());
    if (FAILED(hr)) hr = g.output->DuplicateOutput(g.dev.get(), dup.put());
    if (FAILED(hr)) { printf("DuplicateOutput failed 0x%08lx\n", hr); return nullptr; }
    return dup;
}

static CaptureResult captureDD(Marker& m, double seconds) {
    CaptureResult r;
    Gpu g = makeGpu();
    auto dup = duplicate(g);
    if (!dup) { r.error = "duplication unavailable"; return r; }
    MarkerReader mr;
    int last = -1; double lastT = 0;
    uint32_t f0 = m.frames;
    for (double end = nowMs() + seconds * 1000; nowMs() < end;) {
        DXGI_OUTDUPL_FRAME_INFO fi;
        com_ptr<IDXGIResource> res;
        HRESULT hr = dup->AcquireNextFrame(100, &fi, res.put());
        double t = nowMs();
        if (hr == DXGI_ERROR_WAIT_TIMEOUT) continue;
        if (FAILED(hr)) { r.error = "AcquireNextFrame failed"; break; }
        if (fi.LastPresentTime.QuadPart) {
            auto tex = res.as<ID3D11Texture2D>();
            int id = mr.read(g, tex.get());
            r.fmt = mr.fmt;
            account(r, m, id, t, last, lastT);
        }
        dup->ReleaseFrame();
    }
    r.presented = m.frames - f0;
    return r;
}

static CaptureResult captureWGC(Marker& m, double seconds, bool uncapped) {
    CaptureResult r;
    Gpu g = makeGpu();
    auto interop = winrt::get_activation_factory<WGC::GraphicsCaptureItem, IGraphicsCaptureItemInterop>();
    WGC::GraphicsCaptureItem item{nullptr};
    check_hresult(interop->CreateForMonitor(g.od.Monitor, winrt::guid_of<ABI::Windows::Graphics::Capture::IGraphicsCaptureItem>(), winrt::put_abi(item)));
    winrt::com_ptr<::IInspectable> insp;
    check_hresult(CreateDirect3D11DeviceFromDXGIDevice(g.dev.as<IDXGIDevice>().get(), insp.put()));
    auto wdev = insp.as<WGD::Direct3D11::IDirect3DDevice>();
    auto pool = WGC::Direct3D11CaptureFramePool::CreateFreeThreaded(wdev, WGD::DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, item.Size());
    auto ses = pool.CreateCaptureSession(item);
    using MD = winrt::Windows::Foundation::Metadata::ApiInformation;
    if (uncapped && MD::IsPropertyPresent(L"Windows.Graphics.Capture.GraphicsCaptureSession", L"MinUpdateInterval"))
        ses.MinUpdateInterval(std::chrono::milliseconds(1));
    MarkerReader mr;
    int last = -1; double lastT = 0;
    std::mutex mu;
    auto rev = pool.FrameArrived(winrt::auto_revoke, [&](auto& p, auto&) {
        double t = nowMs();
        std::lock_guard<std::mutex> lk(mu);
        auto fr = p.TryGetNextFrame();
        if (!fr) return;
        auto acc = fr.Surface().template as<::Windows::Graphics::DirectX::Direct3D11::IDirect3DDxgiInterfaceAccess>();
        com_ptr<ID3D11Texture2D> tex;
        if (acc->GetInterface(IID_PPV_ARGS(tex.put())) != S_OK) return;
        int id = mr.read(g, tex.get());
        r.fmt = mr.fmt;
        account(r, m, id, t, last, lastT);
    });
    uint32_t f0 = m.frames;
    ses.StartCapture();
    Sleep(DWORD(seconds * 1000));
    rev.revoke();
    { std::lock_guard<std::mutex> lk(mu); }
    r.presented = m.frames - f0;
    ses.Close();
    pool.Close();
    return r;
}

static void runCapture(double seconds) {
    Marker m;
    m.start();
    Sleep(500);
    header("capture: Present() -> frame available (ms)");
    auto show = [&](const char* n, CaptureResult r) {
        if (!r.error.empty()) printf("%-44s %s\n", n, r.error.c_str());
        else row(n, r.lat, captureNote(r, seconds));
    };
    // Alternated so that drift in background load affects both methods equally.
    for (int pass = 1; pass <= 2; pass++) {
        show("DXGI Desktop Duplication", captureDD(m, seconds));
        show("Windows Graphics Capture (default)", captureWGC(m, seconds, false));
        show("Windows Graphics Capture (1 ms interval)", captureWGC(m, seconds, true));
    }
}

static void runPipeline(double seconds) {
    Marker m;
    m.start();
    Sleep(500);
    header("pipeline: Present() -> bitstream (ms)");
    for (int c = 0; c < 3; c++) {
        Gpu g = makeGpu();
        auto dup = duplicate(g);
        if (!dup) return;
        DXGI_OUTDUPL_DESC dd;
        dup->GetDesc(&dd);
        auto copy = makeTex(g.dev.get(), dd.ModeDesc.Width, dd.ModeDesc.Height, nullptr);
        Encoder e;
        if (!e.open(g.dev.get(), Codec(c), dd.ModeDesc.Width, dd.ModeDesc.Height, 120, 60000000, true, 0)) {
            printf("%s unavailable: %s\n", codecName[c], e.error.c_str());
            continue;
        }
        MarkerReader mr;
        Stats total, enc;
        int last = -1;
        for (double end = nowMs() + seconds * 1000; nowMs() < end;) {
            DXGI_OUTDUPL_FRAME_INFO fi;
            com_ptr<IDXGIResource> res;
            HRESULT hr = dup->AcquireNextFrame(100, &fi, res.put());
            if (hr == DXGI_ERROR_WAIT_TIMEOUT) continue;
            if (FAILED(hr)) { printf("AcquireNextFrame 0x%08lx\n", hr); break; }
            if (!fi.LastPresentTime.QuadPart) { dup->ReleaseFrame(); continue; }
            g.ctx->CopyResource(copy.get(), res.as<ID3D11Texture2D>().get());
            dup->ReleaseFrame();
            double t0 = nowMs();
            if (e.encode(copy.get()) < 0) { printf("%s: %s\n", codecName[c], e.error.c_str()); break; }
            double t1 = nowMs();
            int id = mr.read(g, copy.get());
            if (id != last && m.present[id] && t1 - m.present[id] < 1000) { total.add(t1 - m.present[id]); enc.add(t1 - t0); }
            last = id;
        }
        char note[128];
        snprintf(note, sizeof note, "%ux%u, %.0f fps out, encode part p50 %.2f p95 %.2f", dd.ModeDesc.Width, dd.ModeDesc.Height,
                 total.v.size() / seconds, enc.pct(.5), enc.pct(.95));
        row(std::string("DD + copy + ") + codecName[c] + " speed 60Mbps", total, note);
    }
}

static int runDump(char** a, bool hard) {
    Gpu g = makeGpu();
    const Codec c = std::string(a[0]) == "h264" ? H264 : HEVC;
    const int w = atoi(a[1]), h = atoi(a[2]), fps = atoi(a[3]), mbps = atoi(a[4]), frames = atoi(a[5]);
    const int kSrc = 20;
    auto src = makeSource(g.dev.get(), w, h, kSrc, hard);
    Encoder e;
    if (!e.open(g.dev.get(), c, w, h, fps, mbps * 1000000LL, true, 1)) { printf("unavailable: %s\n", e.error.c_str()); return 1; }
    FILE* f = nullptr;
    if (fopen_s(&f, a[6], "wb")) { printf("cannot write %s\n", a[6]); return 1; }
    std::vector<uint8_t> bits;
    int64_t total = 0, biggest = 0;
    for (int i = 0; i < frames; i++) {
        // Play the source forwards then backwards so the motion never jumps.
        int k = i % (2 * kSrc - 2);
        if (e.encode(src[k < kSrc ? k : 2 * kSrc - 2 - k].get(), &bits) < 0) { printf("failed: %s\n", e.error.c_str()); fclose(f); return 1; }
        if (i == 0) { printf("first bytes:"); for (int b = 0; b < 8; b++) printf(" %02x", bits[b]); printf("  "); }
        int32_t n = int32_t(bits.size());
        fwrite(&n, 4, 1, f);
        fwrite(bits.data(), 1, bits.size(), f);
        total += n;
        biggest = std::max<int64_t>(biggest, n);
    }
    fclose(f);
    printf("%s %dx%d@%d: %d frames, %.1f Mbps, largest frame %lld KB\n", codecName[c], w, h, fps, frames, total * 8.0 * fps / frames / 1e6, biggest / 1024);
    return 0;
}

int main(int argc, char** argv) {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    winrt::init_apartment();
    SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
    const std::string mode = argc > 1 ? argv[1] : "caps";
    const double s = argc > 2 ? atof(argv[2]) : 0;
    try {
        if (mode == "caps") runCaps();
        else if (mode == "encode") runEncode(s ? s : 1.5);
        else if (mode == "capture") runCapture(s ? s : 5);
        else if (mode == "pipeline") runPipeline(s ? s : 6);
        else if (mode == "dump" && argc >= 9) return runDump(argv + 2, argc > 9);
        else { printf("usage: bench caps|encode|capture|pipeline [seconds]\n"); return 2; }
    } catch (const winrt::hresult_error& e) {
        printf("error 0x%08x %ls\n", unsigned(e.code()), e.message().c_str());
        return 1;
    } catch (const std::exception& e) {
        printf("error %s\n", e.what());
        return 1;
    }
    return 0;
}
