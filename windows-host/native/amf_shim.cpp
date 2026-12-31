// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// Thin C interface over AMD AMF, because AMD publishes C++ headers only.
// One frame in, one bitstream out: the call returns when the frame has been encoded.

#define NOMINMAX
#include <windows.h>
#include <d3d11.h>
#include <cstdint>
#include <cstdio>

#include "components/ColorSpace.h"
#include "components/VideoEncoderHEVC.h"
#include "components/VideoEncoderVCE.h"
#include "core/Context.h"
#include "core/Factory.h"

namespace {
struct Encoder {
    amf::AMFContextPtr ctx;
    amf::AMFComponentPtr enc;
    amf::AMFBufferPtr out;
    bool hevc = true;
    int fps = 60;
    template <class T> bool set(const wchar_t* k, const T& v) { return enc->SetProperty(k, v) == AMF_OK; }
};
int fail(char* err, int cap, const char* what, int code) { snprintf(err, cap, "%s (AMF result %d)", what, code); return 0; }
}

extern "C" {

void lr_enc_close(Encoder* e) {
    if (!e) return;
    e->out = nullptr;
    if (e->enc) e->enc->Terminate();
    e->enc = nullptr;
    if (e->ctx) e->ctx->Terminate();
    delete e;
}

int lr_enc_bitrate(Encoder* e, int64_t bps) {
    const amf_int64 vbv = bps / e->fps;
    if (e->hevc)
        return e->set(AMF_VIDEO_ENCODER_HEVC_TARGET_BITRATE, amf_int64(bps)) & e->set(AMF_VIDEO_ENCODER_HEVC_PEAK_BITRATE, amf_int64(bps)) &
               e->set(AMF_VIDEO_ENCODER_HEVC_VBV_BUFFER_SIZE, vbv);
    return e->set(AMF_VIDEO_ENCODER_TARGET_BITRATE, amf_int64(bps)) & e->set(AMF_VIDEO_ENCODER_PEAK_BITRATE, amf_int64(bps)) &
           e->set(AMF_VIDEO_ENCODER_VBV_BUFFER_SIZE, vbv);
}

// preset: 0 speed, 1 balanced, 2 quality
Encoder* lr_enc_open(ID3D11Device* dev, int hevc, int w, int h, int fps, int64_t bps, int preset, char* err, int cap) {
    static amf::AMFFactory* factory = nullptr;
    if (!factory) {
        HMODULE m = LoadLibraryExW(AMF_DLL_NAME, nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (!m) { fail(err, cap, "the AMD encoder library is not installed", int(GetLastError())); return nullptr; }
        auto version = (AMFQueryVersion_Fn)GetProcAddress(m, AMF_QUERY_VERSION_FUNCTION_NAME);
        auto init = (AMFInit_Fn)GetProcAddress(m, AMF_INIT_FUNCTION_NAME);
        amf_uint64 v = 0;
        AMF_RESULT r = version && init ? version(&v) : AMF_NOT_FOUND;
        if (r == AMF_OK) r = init(v < AMF_FULL_VERSION ? v : AMF_FULL_VERSION, &factory);
        if (r != AMF_OK) { factory = nullptr; fail(err, cap, "the AMD encoder library did not start", r); return nullptr; }
    }
    auto* e = new Encoder;
    e->hevc = hevc != 0;
    e->fps = fps;
    auto stop = [&](const char* what, AMF_RESULT r) -> Encoder* { fail(err, cap, what, r); lr_enc_close(e); return nullptr; };
    AMF_RESULT r = factory->CreateContext(&e->ctx);
    if (r == AMF_OK) r = e->ctx->InitDX11(dev);
    if (r != AMF_OK) return stop("no encoder context", r);
    r = factory->CreateComponent(e->ctx, hevc ? AMFVideoEncoder_HEVC : AMFVideoEncoderVCE_AVC, &e->enc);
    if (r != AMF_OK) return stop("this graphics chip has no such encoder", r);
    if (hevc) {
        e->set(AMF_VIDEO_ENCODER_HEVC_USAGE, amf_int64(AMF_VIDEO_ENCODER_HEVC_USAGE_ULTRA_LOW_LATENCY));
        const amf_int64 q[] = {AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET_SPEED, AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET_BALANCED, AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET_QUALITY};
        e->set(AMF_VIDEO_ENCODER_HEVC_QUALITY_PRESET, q[preset]);
        e->set(AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD, amf_int64(AMF_VIDEO_ENCODER_HEVC_RATE_CONTROL_METHOD_CBR));
        e->set(AMF_VIDEO_ENCODER_HEVC_FRAMERATE, ::AMFConstructRate(fps, 1));
        e->set(AMF_VIDEO_ENCODER_HEVC_LOWLATENCY_MODE, true);
        e->set(AMF_VIDEO_ENCODER_HEVC_GOP_SIZE, amf_int64(0));
        e->set(AMF_VIDEO_ENCODER_HEVC_FILLER_DATA_ENABLE, false);
        e->set(AMF_VIDEO_ENCODER_HEVC_QUERY_TIMEOUT, amf_int64(50));
        // Pictures arrive in these colours already, see color.hlsl.
        e->set(AMF_VIDEO_ENCODER_HEVC_INPUT_COLOR_PROFILE, amf_int64(AMF_VIDEO_CONVERTER_COLOR_PROFILE_709));
        e->set(AMF_VIDEO_ENCODER_HEVC_OUTPUT_COLOR_PROFILE, amf_int64(AMF_VIDEO_CONVERTER_COLOR_PROFILE_709));
        e->set(AMF_VIDEO_ENCODER_HEVC_OUTPUT_TRANSFER_CHARACTERISTIC, amf_int64(AMF_COLOR_TRANSFER_CHARACTERISTIC_BT709));
        e->set(AMF_VIDEO_ENCODER_HEVC_OUTPUT_COLOR_PRIMARIES, amf_int64(AMF_COLOR_PRIMARIES_BT709));
        e->set(AMF_VIDEO_ENCODER_HEVC_OUTPUT_FULL_RANGE_COLOR, amf_int64(AMF_VIDEO_ENCODER_HEVC_NOMINAL_RANGE_STUDIO));
    } else {
        e->set(AMF_VIDEO_ENCODER_USAGE, amf_int64(AMF_VIDEO_ENCODER_USAGE_ULTRA_LOW_LATENCY));
        const amf_int64 q[] = {AMF_VIDEO_ENCODER_QUALITY_PRESET_SPEED, AMF_VIDEO_ENCODER_QUALITY_PRESET_BALANCED, AMF_VIDEO_ENCODER_QUALITY_PRESET_QUALITY};
        e->set(AMF_VIDEO_ENCODER_PROFILE, amf_int64(AMF_VIDEO_ENCODER_PROFILE_HIGH));
        e->set(AMF_VIDEO_ENCODER_QUALITY_PRESET, q[preset]);
        e->set(AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD, amf_int64(AMF_VIDEO_ENCODER_RATE_CONTROL_METHOD_CBR));
        e->set(AMF_VIDEO_ENCODER_FRAMERATE, ::AMFConstructRate(fps, 1));
        e->set(AMF_VIDEO_ENCODER_LOWLATENCY_MODE, true);
        e->set(AMF_VIDEO_ENCODER_B_PIC_PATTERN, amf_int64(0));
        e->set(AMF_VIDEO_ENCODER_IDR_PERIOD, amf_int64(0));
        e->set(AMF_VIDEO_ENCODER_FILLER_DATA_ENABLE, false);
        e->set(AMF_VIDEO_ENCODER_QUERY_TIMEOUT, amf_int64(50));
        e->set(AMF_VIDEO_ENCODER_INPUT_COLOR_PROFILE, amf_int64(AMF_VIDEO_CONVERTER_COLOR_PROFILE_709));
        e->set(AMF_VIDEO_ENCODER_OUTPUT_COLOR_PROFILE, amf_int64(AMF_VIDEO_CONVERTER_COLOR_PROFILE_709));
        e->set(AMF_VIDEO_ENCODER_OUTPUT_TRANSFER_CHARACTERISTIC, amf_int64(AMF_COLOR_TRANSFER_CHARACTERISTIC_BT709));
        e->set(AMF_VIDEO_ENCODER_OUTPUT_COLOR_PRIMARIES, amf_int64(AMF_COLOR_PRIMARIES_BT709));
        e->set(AMF_VIDEO_ENCODER_FULL_RANGE_COLOR, false);
    }
    lr_enc_bitrate(e, bps);
    r = e->enc->Init(amf::AMF_SURFACE_NV12, w, h);
    return r == AMF_OK ? e : stop("the encoder rejected these settings", r);
}

// Returns 1 and the bitstream, valid until the next call. Returns 0 on failure.
int lr_enc_encode(Encoder* e, ID3D11Texture2D* tex, int force_key, const uint8_t** data, int* len, int* key, char* err, int cap) {
    amf::AMFSurfacePtr s;
    e->out = nullptr;
    AMF_RESULT r = e->ctx->CreateSurfaceFromDX11Native(tex, &s, nullptr);
    if (r != AMF_OK) return fail(err, cap, "the encoder rejected the picture", r);
    if (force_key) {
        if (e->hevc) {
            s->SetProperty(AMF_VIDEO_ENCODER_HEVC_FORCE_PICTURE_TYPE, amf_int64(AMF_VIDEO_ENCODER_HEVC_PICTURE_TYPE_IDR));
            s->SetProperty(AMF_VIDEO_ENCODER_HEVC_INSERT_HEADER, true);
        } else {
            s->SetProperty(AMF_VIDEO_ENCODER_FORCE_PICTURE_TYPE, amf_int64(AMF_VIDEO_ENCODER_PICTURE_TYPE_IDR));
            s->SetProperty(AMF_VIDEO_ENCODER_INSERT_SPS, true);
            s->SetProperty(AMF_VIDEO_ENCODER_INSERT_PPS, true);
        }
    }
    r = e->enc->SubmitInput(s);
    if (r != AMF_OK) return fail(err, cap, "the encoder did not accept a frame", r);
    const ULONGLONG until = GetTickCount64() + 500;
    do {
        amf::AMFDataPtr d;
        r = e->enc->QueryOutput(&d);
        if (r == AMF_OK && d) {
            e->out = amf::AMFBufferPtr(d);
            amf_int64 type = -1;
            d->GetProperty(e->hevc ? AMF_VIDEO_ENCODER_HEVC_OUTPUT_DATA_TYPE : AMF_VIDEO_ENCODER_OUTPUT_DATA_TYPE, &type);
            *key = type == (e->hevc ? amf_int64(AMF_VIDEO_ENCODER_HEVC_OUTPUT_DATA_TYPE_IDR) : amf_int64(AMF_VIDEO_ENCODER_OUTPUT_DATA_TYPE_IDR));
            *data = static_cast<const uint8_t*>(e->out->GetNative());
            *len = int(e->out->GetSize());
            return 1;
        }
        if (r != AMF_OK && r != AMF_REPEAT) return fail(err, cap, "the encoder failed", r);
        if (r == AMF_REPEAT) SwitchToThread();
    } while (GetTickCount64() < until);
    return fail(err, cap, "the encoder gave no result within 500 ms", r);
}
}
