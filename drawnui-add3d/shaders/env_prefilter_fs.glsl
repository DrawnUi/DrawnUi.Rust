#version 300 es
precision highp float;
precision highp int;
// One level of a panorama as a mirror of roughness u_rough shows it, drawn on the GPU (three.js
// PMREMGenerator's job): GGX importance sampled (Karis 2013), each sample read from the source
// level as wide as its share of the lobe (Krivanek 2008), the same sums as the CPU filter
// (EnvReader.Filter in .NET, env.rs in Rust), so either one makes the same image.
uniform sampler2D u_src;
uniform float u_rough;
uniform int u_samples;
// 4 pi / the pixels of the source's level 0: one texel's solid angle.
uniform float u_texel;
// The source's last level.
uniform float u_last;
// The level drawn, pixels, and its first row in the target (the rough bands share one texture).
uniform vec2 u_size;
uniform float u_y0;
out vec4 o_color;

// The Hammersley point's second coordinate: the sample's bits reversed.
float dui_radical(uint v) {
    v = ((v >> 1u) & 0x55555555u) | ((v & 0x55555555u) << 1u);
    v = ((v >> 2u) & 0x33333333u) | ((v & 0x33333333u) << 2u);
    v = ((v >> 4u) & 0x0F0F0F0Fu) | ((v & 0x0F0F0F0Fu) << 4u);
    v = ((v >> 8u) & 0x00FF00FFu) | ((v & 0x00FF00FFu) << 8u);
    return float((v >> 16u) | (v << 16u)) * 2.3283064365386963e-10;
}

void main() {
    const float PI = 3.14159265358979;
    const float TAU = 6.28318530717959;
    // The pixel's direction: theta down from up, the normal turned toward +x (u = 0.5); a turn
    // around the up axis only moves along the row, so u is added to every sample after.
    float theta = (gl_FragCoord.y - u_y0) / u_size.y * PI;
    float u = gl_FragCoord.x / u_size.x;
    float st = sin(theta), ct = cos(theta);
    vec3 n = vec3(st, ct, 0.0), t = vec3(-ct, st, 0.0), b = vec3(0.0, 0.0, 1.0);
    float a2 = max(1e-8, u_rough * u_rough * u_rough * u_rough);
    float count = float(u_samples);
    vec3 sum = vec3(0.0);
    float total = 0.0;
    for (int i = 0; i < u_samples; i++) {
        float phi = TAU * float(i) / count;
        float x2 = dui_radical(uint(i));
        float ch = sqrt((1.0 - x2) / (1.0 + (a2 - 1.0) * x2));
        float sh = sqrt(max(0.0, 1.0 - ch * ch));
        vec3 h = t * (sh * cos(phi)) + b * (sh * sin(phi)) + n * ch;
        float nl = 2.0 * ch * ch - 1.0;
        if (nl <= 0.0) continue;
        vec3 l = 2.0 * ch * h - n;
        float d = ch * ch * (a2 - 1.0) + 1.0;
        float pdf = a2 / (PI * d * d) / 4.0;
        float lod = floor(clamp(0.5 * log2(1.0 / (count * pdf * u_texel)) + 1.0, 0.0, u_last) + 0.5);
        vec2 uv = vec2(u + atan(l.z, l.x) / TAU, acos(clamp(l.y, -1.0, 1.0)) / PI);
        sum += textureLod(u_src, uv, lod).rgb * nl;
        total += nl;
    }
    o_color = vec4(sum / max(total, 1e-8), 1.0);
}
