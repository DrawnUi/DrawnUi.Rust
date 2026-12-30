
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
float dui_shadow_map(int s, highp vec3 fp, vec3 fn) {
    highp vec4 c = u_shadow_vp[s] * vec4(fp + fn * u_shadow_bias[s], 1.0);
    if (c.w <= 0.0) return 1.0;
    highp vec3 ndc = c.xyz / c.w;
    highp vec3 p = ndc * 0.5 + 0.5;
    if (p.z >= 1.0 || p.x < 0.0 || p.y < 0.0 || p.x > 1.0 || p.y > 1.0) return 1.0;
    highp vec2 step = u_shadow_soft / vec2(textureSize(u_shadow0, 0));
    float sum = 0.0;
    // The taps lie on the lit surface, not at one depth: how the map's depth changes across it,
    // from its normal. Without it the outer taps of a soft shadow go under a surface that slopes
    // away from the light and shade it. Kept to a slope of 6 where the light only grazes it.
    highp mat4 m = u_shadow_vp[s];
    highp vec3 mw = vec3(m[0].w, m[1].w, m[2].w);
    highp vec3 mx = vec3(m[0].x, m[1].x, m[2].x) - ndc.x * mw;
    highp vec3 my = vec3(m[0].y, m[1].y, m[2].y) - ndc.y * mw;
    highp vec3 mz = vec3(m[0].z, m[1].z, m[2].z) - ndc.z * mw;
    highp float over = dot(cross(mx, my), fn);
    highp float most = 6.0 * sqrt(dot(mz, mz) / dot(mx, mx));
    highp vec2 slope = clamp(-vec2(dot(cross(my, mz), fn), dot(cross(mz, mx), fn)) / (abs(over) < 1e-12 ? 1e-12 : over), -most, most);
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
// How much of light `light` (-1 = the look's own) reaches field point `fp` with normal `fn`.
float dui_light_shadow(int light, highp vec3 fp, vec3 fn) {
    float k = 1.0;
    for (int s = 0; s < 2; s++) {
        if (s >= u_shadow_count) break;
        if (u_shadow_light[s] == light) k = dui_shadow_map(s, fp, fn);
    }
    return k;
}
