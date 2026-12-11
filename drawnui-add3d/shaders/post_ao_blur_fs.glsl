#version 300 es
precision highp float;
in vec2 v_uv;
// The ambient occlusion: .r = light reaching, .g = distance along the view, .b = 1 where a surface
// is; after the first pass .a = how many of the row's pixels it averaged.
uniform sampler2D u_ao;
// Neighbours farther along the view than this (world units) are another surface.
uniform float u_apart;
// (1, 0) along the rows, then (0, 1) along the columns of the first pass's result.
uniform vec2 u_dir;
out vec4 o_color;
// The 4 x 4 block around the pixel (the spiral's pattern) in two passes of 4, each pixel weighted by
// how near its depth is: the darkening never spreads from one object onto another behind it.
void main() {
    ivec2 p = ivec2(gl_FragCoord.xy);
    ivec2 last = textureSize(u_ao, 0) - 1;
    ivec2 dir = ivec2(u_dir);
    bool columns = dir.y != 0;
    vec4 here = texelFetch(u_ao, p, 0);
    if (here.b < 0.5) { o_color = vec4(1.0, 0.0, 0.0, 0.0); return; }
    float apart = u_apart + here.g * 0.01;
    float sum = 0.0, weight = 0.0;
    for (int i = -2; i < 2; i++) {
        vec4 s = texelFetch(u_ao, clamp(p + dir * i, ivec2(0), last), 0);
        float w = s.b * max(1.0 - abs(s.g - here.g) / apart, 0.0) * (columns ? s.a : 1.0);
        sum += s.r * w;
        weight += w;
    }
    // A pixel alone at its depth is an edge, its depth a multisampled mix of two surfaces: no shade.
    float shade = columns ? (weight > 2.5 ? sum / weight : 1.0) : sum / max(weight, 1e-6);
    o_color = vec4(shade, here.g, 1.0, weight);
}
