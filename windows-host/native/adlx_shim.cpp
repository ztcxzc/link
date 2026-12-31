// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// Adds and removes desktop sizes through AMD's display interface (ADLX). Used in a short-lived process of
// its own, so that the driver's library never stays in the background program's memory.

#define NOMINMAX
#include <windows.h>

#include "SDK/Include/ADLX.h"
#include "SDK/Include/IDisplaySettings.h"
#include "SDK/Include/IDisplays.h"

using namespace adlx;

namespace {
struct Driver {
    HMODULE dll = LoadLibraryExW(ADLX_DLL_NAMEW, nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
    IADLXSystem* system = nullptr;
    template <class F> F get(const char* n) { return dll ? reinterpret_cast<F>(GetProcAddress(dll, n)) : nullptr; }
    Driver() {
        auto version = get<ADLXQueryFullVersion_Fn>(ADLX_QUERY_FULL_VERSION_FUNCTION_NAME);
        auto init = get<ADLXInitialize_Fn>(ADLX_INIT_FUNCTION_NAME);
        adlx_uint64 v = 0;
        if (!version || !init || ADLX_FAILED(version(&v)) || ADLX_FAILED(init(v < ADLX_FULL_VERSION ? v : ADLX_FULL_VERSION, &system))) system = nullptr;
    }
    ~Driver() {
        auto end = get<ADLXTerminate_Fn>(ADLX_TERMINATE_FUNCTION_NAME);
        if (system && end) end();
        if (dll) FreeLibrary(dll);
    }
};

ADLX_CustomResolution read(IADLXDisplayResolution* r) {
    ADLX_CustomResolution c{};
    if (r) r->GetValue(&c);
    return c;
}

bool add(IADLXDisplayCustomResolution* list, int w, int h, int hz) {
    // Progressively shorter pauses between lines: links with little to spare accept only the shortest.
    const struct { int columns, porch, lines; } pauses[] = {{160, 48, 60}, {80, 8, 60}, {80, 8, 50}};
    for (auto& p : pauses) {
        IADLXDisplayResolutionPtr r;
        if (ADLX_FAILED(list->GetCurrentAppliedResolution(&r))) return false;
        ADLX_CustomResolution c = read(r);
        c.resWidth = w; c.resHeight = h; c.refreshRate = hz;
        c.presentation = PROGRESSIVE;
        c.timingStandard = MANUAL;
        auto& t = c.detailedTiming;
        t.hDisplay = w; t.hFrontPorch = p.porch; t.hSyncWidth = 32; t.hTotal = w + p.columns;
        t.vDisplay = h; t.vFrontPorch = 3; t.vSyncWidth = 6; t.vTotal = h + p.lines;
        t.hPolarity = POSITIVE; t.vPolarity = NEGATIVE;
        c.GPixelClock = adlx_long(1LL * t.hTotal * t.vTotal * hz / 1000);
        if (ADLX_SUCCEEDED(r->SetValue(c)) && ADLX_SUCCEEDED(list->CreateNewResolution(r))) return true;
    }
    return false;
}

bool remove(IADLXDisplayCustomResolution* list, int w, int h, int hz) {
    IADLXDisplayResolutionListPtr all;
    if (ADLX_FAILED(list->GetResolutionList(&all)) || !all) return false;
    for (auto i = all->Begin(); i != all->End(); ++i) {
        IADLXDisplayResolutionPtr r;
        if (ADLX_FAILED(all->At(i, &r))) continue;
        auto c = read(r);
        if (c.resWidth == w && c.resHeight == h && c.refreshRate == hz) return ADLX_SUCCEEDED(list->DeleteResolution(r));
    }
    return false;
}
}

// Applies to the displays that run at now_w x now_h, or to all if that is 0. Returns 1 if anything was done.
extern "C" int lr_display_size(int on, int w, int h, int hz, int now_w, int now_h) {
    Driver d;
    if (!d.system) return 0;
    int done = 0;
    IADLXDisplayServicesPtr s;
    IADLXDisplayListPtr all;
    if (ADLX_FAILED(d.system->GetDisplaysServices(&s)) || ADLX_FAILED(s->GetDisplays(&all))) return 0;
    for (auto i = all->Begin(); i != all->End(); ++i) {
        IADLXDisplayPtr one;
        IADLXDisplayCustomResolutionPtr list;
        IADLXDisplayResolutionPtr now;
        adlx_bool can = false;
        if (ADLX_FAILED(all->At(i, &one)) || ADLX_FAILED(s->GetCustomResolution(one, &list)) || ADLX_FAILED(list->IsSupported(&can)) || !can) continue;
        if (now_w) {
            if (ADLX_FAILED(list->GetCurrentAppliedResolution(&now))) continue;
            auto c = read(now);
            if (c.resWidth != now_w || c.resHeight != now_h) continue;
        }
        done |= on ? add(list, w, h, hz) : remove(list, w, h, hz);
    }
    return done;
}
