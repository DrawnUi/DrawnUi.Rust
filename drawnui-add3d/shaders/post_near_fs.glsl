#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_tiles;
out vec4 o_color;
void main() {
    ivec2 at = ivec2(gl_FragCoord.xy);
    ivec2 last = textureSize(u_tiles, 0) - 1;
    vec2 best = vec2(0.0);
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
            vec2 v = texelFetch(u_tiles, clamp(at + ivec2(x, y), ivec2(0), last), 0).xy;
            if (dot(v, v) > dot(best, best)) best = v;
        }
    }
    o_color = vec4(best, 0.0, 1.0);
}