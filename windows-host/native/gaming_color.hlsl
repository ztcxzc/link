// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// The same colours as color.hlsl, made by a compute shader: it can run beside the game's drawing instead of after it.

Texture2D<float4> desktop : register(t0);
RWTexture2D<unorm float> luma : register(u0);
RWTexture2D<unorm float2> chroma : register(u1);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

[RootSignature("DescriptorTable(SRV(t0), UAV(u0, numDescriptors = 2))")]
[numthreads(8, 8, 1)]
void convert(uint2 at : SV_DispatchThreadID) {
    uint w, h;
    desktop.GetDimensions(w, h);
    int2 p = int2(at) * 2, last = int2(w, h) - 1;
    // Six pixels wide would be read twice; four of the six are the ones whose brightness is needed as well.
    float3 a = desktop[p].rgb, b = desktop[p + int2(1, 0)].rgb, c = desktop[p + int2(0, 1)].rgb, d = desktop[p + 1].rgb;
    luma[p] = (16 + 219 * dot(a, LUMA)) / 255;
    luma[p + int2(1, 0)] = (16 + 219 * dot(b, LUMA)) / 255;
    luma[p + int2(0, 1)] = (16 + 219 * dot(c, LUMA)) / 255;
    luma[p + 1] = (16 + 219 * dot(d, LUMA)) / 255;
    float3 left = desktop[clamp(p + int2(-1, 0), 0, last)].rgb + desktop[clamp(p + int2(-1, 1), 0, last)].rgb;
    float3 s = (left + 2 * (a + c) + b + d) / 8;
    float l = dot(s, LUMA);
    chroma[at] = (128 + 224 * float2((s.b - l) / 1.8556, (s.r - l) / 1.5748)) / 255;
}
