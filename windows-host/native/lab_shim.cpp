// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// For experiments only, see examples/encoder_lab: lists what an AMD encoder can do. Not part of the program people install.

#include "named.h"
#include "components/ComponentCaps.h"

namespace {
typedef void (*Say)(void*, const char*);

std::string narrow(const wchar_t* w) {
    if (!w) return "";
    int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, nullptr, 0, nullptr, nullptr);
    std::string s(n > 0 ? n - 1 : 0, 0);
    WideCharToMultiByte(CP_UTF8, 0, w, -1, s.data(), n, nullptr, nullptr);
    return s;
}
}

extern "C" {

void lr_lab_describe(ID3D11Device* dev, const char* component, Say say, void* to) {
    char b[640];
    uint64_t v = 0;
    auto* f = lr_factory(&v);
    if (!f) { say(to, "no AMD encoder library"); return; }
    snprintf(b, sizeof b, "runtime %d.%d.%d", int(v >> 48), int(v >> 32 & 0xffff), int(v >> 16 & 0xffff));
    say(to, b);
    amf::AMFContextPtr ctx;
    amf::AMFComponentPtr enc;
    AMF_RESULT r = f->CreateContext(&ctx);
    if (r == AMF_OK) r = ctx->InitDX11(dev);
    if (r == AMF_OK) r = f->CreateComponent(ctx, lr_widen(component).c_str(), &enc);
    if (r != AMF_OK) { snprintf(b, sizeof b, "absent (AMF result %d)", int(r)); say(to, b); return; }
    amf::AMFCapsPtr caps;
    if (enc->GetCaps(&caps) == AMF_OK) {
        for (amf_size i = 0; i < caps->GetPropertyCount(); i++) {
            wchar_t name[256];
            amf::AMFVariant x;
            if (caps->GetPropertyAt(i, name, 256, &x) == AMF_OK) { snprintf(b, sizeof b, "can %s = %s", narrow(name).c_str(), lr_text(x).c_str()); say(to, b); }
        }
        amf::AMFIOCapsPtr io;
        if (caps->GetInputCaps(&io) == AMF_OK) {
            amf_int32 a, c, d, g;
            io->GetWidthRange(&a, &c);
            io->GetHeightRange(&d, &g);
            snprintf(b, sizeof b, "input %d..%d x %d..%d, rows in steps of %d", a, c, d, g, io->GetVertAlign());
            say(to, b);
        }
    }
    for (amf_size i = 0; i < enc->GetPropertiesInfoCount(); i++) {
        const amf::AMFPropertyInfo* p = nullptr;
        if (enc->GetPropertyInfo(i, &p) != AMF_OK || !p) continue;
        std::string choices;
        for (auto* c = p->pEnumDescription; c && c->name; c++) choices += " " + std::to_string(c->value) + ":" + narrow(c->name);
        snprintf(b, sizeof b, "set %s = %s [%s..%s]%s", narrow(p->name).c_str(), lr_text(p->defaultValue).c_str(), lr_text(p->minValue).c_str(), lr_text(p->maxValue).c_str(), choices.c_str());
        say(to, b);
    }
    enc->Terminate();
    ctx->Terminate();
}
}
