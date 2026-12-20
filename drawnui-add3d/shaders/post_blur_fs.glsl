#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_scene;
uniform sampler2D u_velocity;
uniform sampler2D u_near;
uniform float u_shutter;
uniform int u_samples;
uniform vec2 u_size;
out vec4 o_color;
float dui_cone(float dist, float len) { return clamp(1.0 - dist / max(len, 1e-3), 0.0, 1.0); }
void main() {
    vec4 here = texture(u_scene, v_uv);
    vec2 far = texture(u_near, v_uv).xy;
    float far_len = length(far);
    if (far_len < 0.5) { o_color = here; return; }
    float own = length(texture(u_velocity, v_uv).xy * u_size * u_shutter);
    float w0 = 1.0 / max(own, 1.0);
    vec4 sum = here * w0;
    float weight = w0;
    for (int i = 0; i < 32; i++) {
        if (i >= u_samples) break;
        float t = (float(i) + 0.5) / float(u_samples) - 0.5;
        vec2 at = v_uv + far * t / u_size;
        float dist = abs(t) * far_len;
        float theirs = length(texture(u_velocity, at).xy * u_size * u_shutter);
        float w = dui_cone(dist, theirs) / max(theirs, 1.0) + dui_cone(dist, own) / max(own, 1.0);
        sum += texture(u_scene, at) * w;
        weight += w;
    }
    o_color = sum / weight;
}