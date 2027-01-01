// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// An AMD encoder whose settings are given by name, so that each format keeps its own list in one place,
// see src/stream/gaming/encoder.rs. Pictures go in and come out separately.

#include "named.h"

std::wstring lr_widen(const std::string& s) {
    std::wstring w(s.size() + 1, 0);
    w.resize(MultiByteToWideChar(CP_UTF8, 0, s.data(), int(s.size()), w.data(), int(w.size())));
    return w;
}
std::string lr_text(const amf::AMFVariantStruct& v) {
    char b[96];
    switch (v.type) {
        case amf::AMF_VARIANT_BOOL: return v.boolValue ? "true" : "false";
        case amf::AMF_VARIANT_INT64: snprintf(b, sizeof b, "%lld", (long long)v.int64Value); return b;
        case amf::AMF_VARIANT_DOUBLE: snprintf(b, sizeof b, "%g", v.doubleValue); return b;
        case amf::AMF_VARIANT_RATE: snprintf(b, sizeof b, "%u/%u", v.rateValue.num, v.rateValue.den); return b;
        case amf::AMF_VARIANT_SIZE: snprintf(b, sizeof b, "%dx%d", v.sizeValue.width, v.sizeValue.height); return b;
        default: snprintf(b, sizeof b, "(kind %d)", int(v.type)); return b;
    }
}
amf::AMFFactory* lr_factory(uint64_t* v) {
    static amf::AMFFactory* f = nullptr;
    static amf_uint64 version = 0;
    if (!f) {
        HMODULE m = LoadLibraryExW(AMF_DLL_NAME, nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (!m) return nullptr;
        auto q = (AMFQueryVersion_Fn)GetProcAddress(m, AMF_QUERY_VERSION_FUNCTION_NAME);
        auto i = (AMFInit_Fn)GetProcAddress(m, AMF_INIT_FUNCTION_NAME);
        if (!q || !i || q(&version) != AMF_OK || i(version < AMF_FULL_VERSION ? version : AMF_FULL_VERSION, &f) != AMF_OK) return nullptr;
    }
    if (v) *v = version;
    return f;
}

namespace {
struct Named { amf::AMFContextPtr ctx; amf::AMFComponentPtr enc; amf::AMFBufferPtr out; };
// "Name=value" with one pair per line, onto whatever keeps settings: the encoder or one picture.
int apply(amf::AMFPropertyStorage* to, amf::AMFPropertyStorageEx* types, const char* list, char* err, int cap) {
    std::string all = list ? list : "";
    for (size_t at = 0; at < all.size();) {
        size_t end = all.find('\n', at);
        if (end == std::string::npos) end = all.size();
        std::string line = all.substr(at, end - at);
        at = end + 1;
        size_t eq = line.find('=');
        if (eq == std::string::npos) continue;
        std::wstring name = lr_widen(line.substr(0, eq));
        std::string v = line.substr(eq + 1);
        AMF_RESULT r;
        if (v == "true" || v == "false") r = to->SetProperty(name.c_str(), v == "true");
        else if (v.find('/') != std::string::npos) r = to->SetProperty(name.c_str(), AMFConstructRate(atoi(v.c_str()), atoi(v.c_str() + v.find('/') + 1)));
        else r = to->SetProperty(name.c_str(), amf_int64(_atoi64(v.c_str())));
        if (r != AMF_OK) { snprintf(err, cap, "%s refused (AMF result %d)", line.c_str(), int(r)); return 0; }
    }
    return 1;
}
}

extern "C" {

void lr_amf_close(Named* e) {
    if (!e) return;
    e->out = nullptr;
    if (e->enc) e->enc->Terminate();
    e->enc = nullptr;
    if (e->ctx) e->ctx->Terminate();
    delete e;
}

Named* lr_amf_open(ID3D11Device* dev, const char* component, int w, int h, int bgra, const char* settings, char* err, int cap) {
    auto* f = lr_factory(nullptr);
    if (!f) { snprintf(err, cap, "no AMD encoder library"); return nullptr; }
    auto* e = new Named;
    AMF_RESULT r = f->CreateContext(&e->ctx);
    if (r == AMF_OK) r = e->ctx->InitDX11(dev);
    if (r == AMF_OK) r = f->CreateComponent(e->ctx, lr_widen(component).c_str(), &e->enc);
    if (r != AMF_OK) { snprintf(err, cap, "no such encoder (AMF result %d)", int(r)); lr_amf_close(e); return nullptr; }
    if (!apply(e->enc, e->enc, settings, err, cap)) { lr_amf_close(e); return nullptr; }
    r = e->enc->Init(bgra == 2 ? amf::AMF_SURFACE_P010 : bgra ? amf::AMF_SURFACE_BGRA : amf::AMF_SURFACE_NV12, w, h);
    if (r != AMF_OK) { snprintf(err, cap, "these settings do not start (AMF result %d)", int(r)); lr_amf_close(e); return nullptr; }
    return e;
}

int lr_amf_submit(Named* e, ID3D11Texture2D* tex, const char* settings, char* err, int cap) {
    amf::AMFSurfacePtr s;
    AMF_RESULT r = e->ctx->CreateSurfaceFromDX11Native(tex, &s, nullptr);
    if (r != AMF_OK) { snprintf(err, cap, "picture refused (AMF result %d)", int(r)); return 0; }
    if (!apply(s, e->enc, settings, err, cap)) return 0;
    r = e->enc->SubmitInput(s);
    if (r != AMF_OK) { snprintf(err, cap, "submit failed (AMF result %d)", int(r)); return 0; }
    return 1;
}

// 1: data, 0: nothing yet, -1: failed. `want` lists output properties to report, one per line.
int lr_amf_query(Named* e, const uint8_t** data, int* len, const char* want, char* said, int cap) {
    amf::AMFDataPtr d;
    e->out = nullptr;
    AMF_RESULT r = e->enc->QueryOutput(&d);
    if (r == AMF_REPEAT || (r == AMF_OK && !d)) return 0;
    if (r != AMF_OK) { snprintf(said, cap, "query failed (AMF result %d)", int(r)); return -1; }
    e->out = amf::AMFBufferPtr(d);
    *data = static_cast<const uint8_t*>(e->out->GetNative());
    *len = int(e->out->GetSize());
    std::string names = want ? want : "", all;
    for (size_t at = 0; at < names.size();) {
        size_t end = names.find('\n', at);
        if (end == std::string::npos) end = names.size();
        amf::AMFVariant v;
        if (d->GetProperty(lr_widen(names.substr(at, end - at)).c_str(), &v) == AMF_OK) all += lr_text(v);
        all += "\n";
        at = end + 1;
    }
    snprintf(said, cap, "%s", all.c_str());
    return 1;
}

// Settings that may change while it runs.
int lr_amf_set(Named* e, const char* settings, char* err, int cap) { return apply(e->enc, e->enc, settings, err, cap); }
}
