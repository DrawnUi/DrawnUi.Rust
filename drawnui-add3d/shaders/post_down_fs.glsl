#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_src;
uniform vec2 u_texel;
uniform float u_threshold;
out vec4 o_color;
vec3 dui_read(float x, float y) {
    vec3 c = min(texture(u_src, v_uv + vec2(x, y) * u_texel).rgb, vec3(64.0));
    if (u_threshold >= 0.0) c *= smoothstep(u_threshold, u_threshold + 0.1, dot(c, vec3(0.2126, 0.7152, 0.0722)));
    return c;
}
void main() {
    if (u_threshold >= 0.0) {
        o_color = vec4((dui_read(-1.0, -1.0) + dui_read(1.0, -1.0) + dui_read(-1.0, 1.0) + dui_read(1.0, 1.0)) * 0.25, 1.0);
        return;
    }
    vec3 o = dui_read(0.0, 0.0) * 0.125
        + (dui_read(-2.0, 2.0) + dui_read(2.0, 2.0) + dui_read(-2.0, -2.0) + dui_read(2.0, -2.0)) * 0.03125
        + (dui_read(0.0, 2.0) + dui_read(-2.0, 0.0) + dui_read(2.0, 0.0) + dui_read(0.0, -2.0)) * 0.0625
        + (dui_read(-1.0, 1.0) + dui_read(1.0, 1.0) + dui_read(-1.0, -1.0) + dui_read(1.0, -1.0)) * 0.125;
    o_color = vec4(o, 1.0);
}