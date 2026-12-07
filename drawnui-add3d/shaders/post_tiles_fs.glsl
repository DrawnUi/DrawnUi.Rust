#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_velocity;
uniform vec2 u_scale;
uniform vec2 u_size;
uniform int u_tile;
uniform int u_step;
uniform float u_max;
out vec4 o_color;
void main() {
    vec2 corner = floor(gl_FragCoord.xy) * float(u_tile);
    vec2 best = vec2(0.0);
    for (int y = 0; y < 8; y++) {
        if (y * u_step >= u_tile) break;
        for (int x = 0; x < 8; x++) {
            if (x * u_step >= u_tile) break;
            vec2 v = texture(u_velocity, (corner + vec2(float(x), float(y)) * float(u_step) + 0.5) / u_size).xy * u_scale;
            if (dot(v, v) > dot(best, best)) best = v;
        }
    }
    float len = length(best);
    o_color = vec4(len > u_max ? best * u_max / len : best, 0.0, 1.0);
}