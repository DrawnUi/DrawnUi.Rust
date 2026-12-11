#version 300 es
precision highp float;
in vec2 v_uv;
// The ambient occlusion: .r = light reaching, .g = distance along the view, .b = 1 where a surface is.
uniform sampler2D u_ao;
// Neighbours farther along the view than this (world units) are another surface.
uniform float u_apart;
out vec4 o_color;
// The 4 x 4 block around the pixel (the spiral's pattern), each weighted by how near its depth is:
// the darkening never spreads from one object onto another behind it.
void main() {
    ivec2 p = ivec2(gl_FragCoord.xy);
    ivec2 last = textureSize(u_ao, 0) - 1;
    vec3 here = texelFetch(u_ao, p, 0).rgb;
    if (here.b < 0.5) { o_color = vec4(1.0, 0.0, 0.0, 1.0); return; }
    float apart = u_apart + here.g * 0.01;
    float sum = 0.0, weight = 0.0;
    for (int y = -2; y < 2; y++) {
        for (int x = -2; x < 2; x++) {
            vec3 s = texelFetch(u_ao, clamp(p + ivec2(x, y), ivec2(0), last), 0).rgb;
            float w = s.b * max(1.0 - abs(s.g - here.g) / apart, 0.0);
            sum += s.r * w;
            weight += w;
        }
    }
    // A pixel alone at its depth is an edge, its depth a multisampled mix of two surfaces: no shade.
    o_color = vec4(weight > 2.5 ? sum / weight : 1.0, here.g, 1.0, 1.0);
}
