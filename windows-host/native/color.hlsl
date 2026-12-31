// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// Desktop colours (RGB) to video colours (BT.709, limited range, 4:2:0).
// AMD's own conversion rounds down, which takes about one step from red and blue and leaves dark greys greenish.

Texture2D<float4> desktop : register(t0);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

float4 corner(uint i : SV_VertexID) : SV_Position {
    return float4(float2((i << 1) & 2, i & 2) * float2(2, -2) + float2(-1, 1), 0, 1);
}

float luma(float4 p : SV_Position) : SV_Target {
    return (16 + 219 * dot(desktop[uint2(p.xy)].rgb, LUMA)) / 255;
}

// One colour sample stands for two by two pixels. HEVC and H.264 place it on the left column, between the rows.
float2 chroma(float4 p : SV_Position) : SV_Target {
    uint w, h;
    desktop.GetDimensions(w, h);
    int2 at = int2(p.xy) * 2, last = int2(w, h) - 1;
    float3 c = 0;
    for (int y = 0; y < 2; y++)
        for (int x = -1; x < 2; x++)
            c += (2 - abs(x)) * desktop[clamp(at + int2(x, y), 0, last)].rgb;
    c /= 8;
    float l = dot(c, LUMA);
    return (128 + 224 * float2((c.b - l) / 1.8556, (c.r - l) / 1.5748)) / 255;
}
