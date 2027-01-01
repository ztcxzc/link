// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// The same colours as color.hlsl, made by a compute shader: it can run beside the game's drawing instead of after it.

Texture2D<float4> desktop : register(t0);
RWTexture2D<unorm float> luma : register(u0);
RWTexture2D<unorm float2> chroma : register(u1);
SamplerState smooth : register(s0);
cbuffer Size : register(b0) { float2 step; float2 texel; };

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
#define LAYOUT "DescriptorTable(SRV(t0), UAV(u0, numDescriptors = 2)), RootConstants(num32BitConstants = 4, b0), StaticSampler(s0, filter = FILTER_MIN_MAG_MIP_LINEAR, addressU = TEXTURE_ADDRESS_CLAMP, addressV = TEXTURE_ADDRESS_CLAMP)"

float bright(float3 c) { return (16 + 219 * dot(c, LUMA)) / 255; }
float2 colour(float3 s) { float l = dot(s, LUMA); return (128 + 224 * float2((s.b - l) / 1.8556, (s.r - l) / 1.5748)) / 255; }

[RootSignature(LAYOUT)]
[numthreads(8, 8, 1)]
void convert(uint2 at : SV_DispatchThreadID) {
    uint w, h;
    desktop.GetDimensions(w, h);
    int2 p = int2(at) * 2, last = int2(w, h) - 1;
    // Six pixels wide would be read twice; four of the six are the ones whose brightness is needed as well.
    float3 a = desktop[p].rgb, b = desktop[p + int2(1, 0)].rgb, c = desktop[p + int2(0, 1)].rgb, d = desktop[p + 1].rgb;
    luma[p] = bright(a);
    luma[p + int2(1, 0)] = bright(b);
    luma[p + int2(0, 1)] = bright(c);
    luma[p + 1] = bright(d);
    float3 left = desktop[clamp(p + int2(-1, 0), 0, last)].rgb + desktop[clamp(p + int2(-1, 1), 0, last)].rgb;
    chroma[at] = colour((left + 2 * (a + c) + b + d) / 8);
}

// `p` in pixels of the result, `reach` the size of the area to average, in pixels of the result as well.
float3 area(float2 p, float reach) {
    float2 c = p * step, o = step * reach / 4;
    return (desktop.SampleLevel(smooth, (c - o) * texel, 0).rgb + desktop.SampleLevel(smooth, (c + o) * texel, 0).rgb
        + desktop.SampleLevel(smooth, (c + float2(o.x, -o.y)) * texel, 0).rgb + desktop.SampleLevel(smooth, (c + float2(-o.x, o.y)) * texel, 0).rgb) / 4;
}

// For a stream smaller than the display.
[RootSignature(LAYOUT)]
[numthreads(8, 8, 1)]
void shrink(uint2 at : SV_DispatchThreadID) {
    uint2 p = at * 2;
    for (uint i = 0; i < 4; i++) {
        uint2 q = p + uint2(i & 1, i >> 1);
        luma[q] = bright(area(q + 0.5, 1));
    }
    // The colour belongs to the left one of two pixels, between two rows.
    chroma[at] = colour(area(p + float2(0.5, 1), 2));
}
