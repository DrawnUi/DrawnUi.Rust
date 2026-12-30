
// How many shadow maps a surface reads: fixed per program (`DUI_SHADOWS`, 0 when not defined), so
// a program reading none or one keeps the registers the second would take; a uniform where the
// program is shared by every count (the shadow floor).
#ifdef DUI_SHADOW_COUNT_UNIFORM
uniform int u_shadow_count;
#else
#ifndef DUI_SHADOWS
#define DUI_SHADOWS 0
#endif
const int u_shadow_count = DUI_SHADOWS;
#endif
uniform highp mat4 u_shadow_vp[2];
uniform int u_shadow_light[2];
uniform highp float u_shadow_bias[2];
uniform float u_shadow_soft;
// Compared taps per side (`shadow_samples`: 1, 2, 3 or 4 = 1, 4, 9 or 16 taps, each a hardware
// 2 x 2 filter): defines (`DUI_SHADOW_GRID n` and the flag `DUI_SHADOW_GRID_n`), so the compiler
// unrolls the loops; one program per value. Flags only: the Vulkan text reader knows no `#if`.
#ifndef DUI_SHADOW_GRID
#define DUI_SHADOW_GRID 4
#define DUI_SHADOW_GRID_4
#endif
uniform highp sampler2DShadow u_shadow0;
uniform highp sampler2DShadow u_shadow1;
// How lit a surface is in map `s`: `at` its point in the map's clip space, `fn` its normal in field space.
float dui_shadow_map(int s, highp vec4 at, vec3 fn) {
    highp mat4 m = u_shadow_vp[s];
    highp vec4 d = m * vec4(fn, 0.0);
    highp vec4 c = at + d * u_shadow_bias[s];
    if (c.w <= 0.0) return 1.0;
    highp vec3 ndc = c.xyz / c.w;
    highp vec3 p = ndc * 0.5 + 0.5;
    if (p.z >= 1.0 || p.x < 0.0 || p.y < 0.0 || p.x > 1.0 || p.y > 1.0) return 1.0;
    highp vec2 step = u_shadow_soft / vec2(textureSize(u_shadow0, 0));
    // The taps lie on the lit surface, not at one depth: how the map's depth changes across it, from its
    // normal. Without it the outer taps of a soft shadow go under a surface that slopes away from the
    // light and shade it. Kept to a slope of 6 where the light only grazes it. What reads only `m` is one
    // value per draw; a spot's map (its rows of w not zero) narrows toward the light.
    highp vec3 mx = vec3(m[0].x, m[1].x, m[2].x), mz = vec3(m[0].z, m[1].z, m[2].z), mw = vec3(m[0].w, m[1].w, m[2].w);
    highp float wide = length(mx), deep = length(mz);
    highp float toward = d.z / deep;
    if (dot(mw, mw) > 0.0) {
        toward = d.w + dot(d.xy, ndc.xy) / (wide * wide);
        deep = dot(mz, mw) - ndc.z;
    }
    if (abs(toward) < 1e-6) toward = 1e-6;
    highp vec2 slope = clamp(d.xy / (-wide * toward), -6.0, 6.0) * (deep / wide);
    float sum = 0.0;
#ifdef DUI_SHADOW_GRID_2
    // 2 x 2 compared taps (each a hardware 2 x 2 filter) over the same footprint as the 16.
    for (int y = 0; y < 2; y++) {
        for (int x = 0; x < 2; x++) {
            highp vec2 o = (vec2(float(x), float(y)) * 2.0 - 1.0) * step;
            highp vec3 q = vec3(p.xy + o, p.z + dot(o, slope));
            sum += s == 0 ? texture(u_shadow0, q) : texture(u_shadow1, q);
        }
    }
    return sum / 4.0;
#else
#ifdef DUI_SHADOW_GRID_4
    for (int y = 0; y < 4; y++) {
        for (int x = 0; x < 4; x++) {
            highp vec2 o = (vec2(float(x), float(y)) - 1.5) * step;
            highp vec3 q = vec3(p.xy + o, p.z + dot(o, slope));
            sum += s == 0 ? texture(u_shadow0, q) : texture(u_shadow1, q);
        }
    }
    return sum / 16.0;
#else
    // 1 tap at the centre, or 3 x 3 at 0 and +-1 step, over the same footprint.
    for (int y = 0; y < DUI_SHADOW_GRID; y++) {
        for (int x = 0; x < DUI_SHADOW_GRID; x++) {
            highp vec2 o = (vec2(float(x), float(y)) - 0.5 * float(DUI_SHADOW_GRID - 1)) * step;
            highp vec3 q = vec3(p.xy + o, p.z + dot(o, slope));
            sum += s == 0 ? texture(u_shadow0, q) : texture(u_shadow1, q);
        }
    }
    return sum / float(DUI_SHADOW_GRID * DUI_SHADOW_GRID);
#endif
#endif
}
// How much of light `light` (-1 = the look's own) reaches this point, its normal `fn` in field space.
float dui_light_shadow(int light, vec3 fn) {
    float k = 1.0;
#ifdef DUI_SHADOW_POINTS
    if (u_shadow_count > 0 && u_shadow_light[0] == light) k = dui_shadow_map(0, v_shadow0, fn);
#ifdef DUI_SHADOWS_2
    if (u_shadow_count > 1 && u_shadow_light[1] == light) k = dui_shadow_map(1, v_shadow1, fn);
#endif
#endif
    return k;
}
