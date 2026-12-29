#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_small;
uniform vec2 u_texel;
uniform float u_small_gain;
uniform sampler2D u_level;
uniform float u_level_gain;
out vec4 o_color;
vec3 dui_read(float x, float y) { return texture(u_small, v_uv + vec2(x, y) * u_texel).rgb; }
void main() {
    vec3 up = (dui_read(-1.0, 1.0) + dui_read(1.0, 1.0) + dui_read(-1.0, -1.0) + dui_read(1.0, -1.0)
        + 2.0 * (dui_read(0.0, 1.0) + dui_read(-1.0, 0.0) + dui_read(1.0, 0.0) + dui_read(0.0, -1.0))
        + 4.0 * dui_read(0.0, 0.0)) / 16.0;
    o_color = vec4(texture(u_level, v_uv).rgb * u_level_gain + up * u_small_gain, 1.0);
}