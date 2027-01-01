// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// Game-like pictures for comparing encoders. Every picture depends only on its number, so each test sees exactly the
// same ones. They are drawn here and come from no real game.

cbuffer C : register(b0) { float2 size; float time; int scene; int steps; float3 unused; };

float4 corner(uint i : SV_VertexID) : SV_Position { return float4(float2((i << 1) & 2, i & 2) * float2(2, -2) + float2(-1, 1), 0, 1); }

float hash(float2 p) { float3 q = frac(float3(p.xyx) * .1031); q += dot(q, q.yzx + 33.33); return frac((q.x + q.y) * q.z); }
float noise(float2 p) {
    float2 i = floor(p), f = frac(p); f = f * f * (3 - 2 * f);
    return lerp(lerp(hash(i), hash(i + float2(1, 0)), f.x), lerp(hash(i + float2(0, 1)), hash(i + 1), f.x), f.y);
}
float fbm(float2 p) { float a = .5, s = 0; for (int i = 0; i < 6; i++) { s += a * noise(p); p = p * 2.03 + 17.1; a *= .5; } return s; }

// Rows of houses with irregular heights, and the street between them.
float tall(float2 c) { return 1.0 + 5.0 * hash(c * 7.3 + 1.7); }
float map(float3 p) {
    float2 c = floor(p.xz / 4), q = p.xz - (c + .5) * 4;
    float2 d = abs(q) - 1.25;
    float box = length(max(float3(d.x, p.y - tall(c), d.y), 0)) + min(max(max(d.x, d.y), p.y - tall(c)), 0);
    return min(p.y, box);
}
float3 world(float3 o, float3 r, float light) {
    float t = 0, d = 0;
    [loop] for (int i = 0; i < steps && t < 70; i++) { d = map(o + r * t); if (d < .0015 * t + .0005) break; t += d * .8; }
    float3 sky = lerp(float3(.75, .8, .85), float3(.25, .45, .8), saturate(r.y * 2 + .2)) * (.75 + .5 * fbm(r.xz / max(r.y, .05) * 1.5 + time * .05));
    if (t >= 70) return sky * light;
    float3 p = o + r * t; float2 e = float2(.002, 0) * (1 + t);
    float3 n = normalize(float3(map(p + e.xyy) - map(p - e.xyy), map(p + e.yxy) - map(p - e.yxy), map(p + e.yyx) - map(p - e.yyx)));
    float2 uv = abs(n.y) > .6 ? p.xz : abs(n.x) > .6 ? p.zy : p.xy;
    float grain = fbm(uv * 9), fine = noise(uv * 90 / (1 + t * .15));
    float3 c;
    if (p.y < .01) c = lerp(float3(.28, .27, .25), float3(.22, .32, .12), smoothstep(.45, .6, fbm(uv * .7))) * (.5 + grain);
    else {
        float2 b = uv * float2(2, 4); b.x += .5 * fmod(floor(b.y), 2); float2 f = frac(b);
        float mortar = step(.06, f.x) * step(.1, f.y);
        c = lerp(float3(.55, .52, .48), lerp(float3(.5, .25, .18), float3(.45, .42, .35), hash(floor(p.xz / 4))) * (.6 + .6 * hash(floor(b))), mortar) * (.6 + .7 * grain);
        float2 w = frac(uv * .8); if (p.y > .8 && all(w > .25) && all(w < .7)) c = float3(.1, .13, .17) + .25 * sky * hash(floor(uv * .8));
    }
    c *= .75 + .5 * fine;
    float3 sun = normalize(float3(.5, .7, .3));
    c *= .35 + .9 * saturate(dot(n, sun));
    return lerp(c, sky, 1 - exp(-t * .02)) * light;
}
// Small "letters" of 3 by 5 dots.
float ink(float2 px, float2 cell, float seed) {
    float2 c = floor(px / cell), q = floor((px - c * cell) / (cell / float2(4, 7)));
    return q.x < 3 && q.y < 5 && hash(c + seed) > .12 ? step(.45, hash(q + c * 13.7 + seed)) : 0;
}
float3 desktop(float2 px) {
    float3 c = float3(.12, .12, .125);
    if (px.x < 360) { c = .09; c = lerp(c, float3(.7, .72, .75), ink(px, float2(9, 24), 3)); }
    else if (px.y > 60) c = lerp(c, .85, ink(px, float2(10, 22), 5) * step(hash(float2(floor(px.y / 22), 2)) * .8 + .15, 1 - (px.x - 360) / size.x));
    if (px.x > size.x * .7 && px.y > size.y * .55) c = lerp(float3(.1, .2, .4), float3(.9, .6, .3), fbm(px / 190));
    if (px.y > size.y - 52) c = float3(.14, .15, .17) + .1 * step(.5, frac(px.x / 60));
    float2 caret = float2(900 + floor(time * 12) * 10, 500); // somebody types
    if (px.y > 484 && px.y < 502 && px.x > 900 && px.x < caret.x) c = lerp(.12, .95, ink(px, float2(10, 22), 77));
    return c;
}
float3 game(float2 px, float T, float yaw, float speed, float light, bool signs) {
    float2 q = (px - .5 * size) / size.y; q.y = -q.y;
    float3 o = float3(0, 1.1 + .04 * sin(T * 11), T * speed), r = normalize(float3(q * 1.5, 1));
    float s = sin(yaw), c = cos(yaw); r = float3(c * r.x + s * r.z, r.y, -s * r.x + c * r.z);
    float3 col = world(o, r, light);
    if (signs) {
        // Sparks, and the numbers a game lays over its picture.
        for (int i = 0; i < 24; i++) {
            float id = i * 3.1, life = frac(T * (.7 + hash(float2(id, 1))) + hash(float2(id, 2)));
            float2 at = float2(hash(float2(id, 3)) - .5, -.2) + float2((hash(float2(id, 4)) - .5) * life, life * .7 - life * life);
            col += float3(1, .6, .2) * (1 - life) * smoothstep(.008, 0, length(q - at));
        }
        float2 hud = px - float2(80, size.y - 130);
        if (all(hud > 0) && hud.x < 420 && hud.y < 70) col = lerp(col * .4, float3(.95, .95, .9), ink(hud, float2(28, 70), floor(T * 10)));
        hud = px - float2(size.x - 420, 60);
        if (all(hud > 0) && hud.x < 360 && hud.y < 300) col = lerp(col * .35, float3(.5, .9, .6), ink(hud, float2(12, 20), 9));
        if (abs(q.x) < .001 && abs(q.y) < .015 || abs(q.y) < .001 && abs(q.x) < .015) col = 1;
    }
    return col;
}
float4 paint(float4 p : SV_Position) : SV_Target {
    float2 px = p.xy; float T = time; float3 c;
    if (scene == 0) return float4(desktop(px), 1);
    if (scene == 1) c = game(px, T, 2.6 * sin(T * 1.6), 2, 1, false);                       // turning fast, up to 240 degrees per second
    else if (scene == 2) c = game(px, T, .5 * sin(T * 1.3) + .15 * sin(T * 5), 7, 1, true);    // running
    else if (scene == 3) { float k = floor(T * 4); c = game(px, k * 31 + T, k * 2.4, 5, .5 + .5 * hash(float2(k, 9)), true); } // another place four times per second
    else if (scene == 4) c = game(px, T, .8 * sin(T), 4, .09, true) * (1 + .5 * sin(T * 9)) + .006 * hash(px + T * 91);          // night, with film grain
    else c = lerp(float3(.07, .08, .1), .8, ink(px + float2(0, floor(T * 960)), float2(9, 15), 4)) * (.5 + .8 * fbm(px / 7 + float2(0, T * 137)));  // fine detail, scrolling
    c = scene == 5 ? c : pow(saturate(c), 1 / 2.2);
    return float4(c, 1);
}
