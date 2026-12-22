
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
// 2 x 2 filter).
uniform float u_shadow_grid;
uniform highp sampler2DShadow u_shadow0;
uniform highp sampler2DShadow u_shadow1;
float dui_shadow_map(int s, highp vec3 fp, vec3 fn) {
    highp vec4 c = u_shadow_vp[s] * vec4(fp + fn * u_shadow_bias[s], 1.0);
    if (c.w <= 0.0) return 1.0;
    highp vec3 p = c.xyz / c.w * 0.5 + 0.5;
    if (p.z >= 1.0 || p.x < 0.0 || p.y < 0.0 || p.x > 1.0 || p.y > 1.0) return 1.0;
    highp vec2 step = u_shadow_soft / vec2(textureSize(u_shadow0, 0));
    float sum = 0.0;
    // n x n taps over the 16 taps' footprint: 2 x 2 at +-1 texel step, 3 x 3 at 0 and +-1, 4 x 4 at
    // +-0.5 and +-1.5.
    int n = int(u_shadow_grid + 0.5);
    float k = n == 2 ? 2.0 : 1.0;
    for (int y = 0; y < n; y++) {
        for (int x = 0; x < n; x++) {
            highp vec3 q = vec3(p.xy + (vec2(float(x), float(y)) - 0.5 * float(n - 1)) * k * step, p.z);
            sum += s == 0 ? texture(u_shadow0, q) : texture(u_shadow1, q);
        }
    }
    return sum / float(n * n);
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
