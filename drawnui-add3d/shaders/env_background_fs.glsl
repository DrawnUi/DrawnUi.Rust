#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_env;
uniform vec4 u_env_look;
uniform highp mat4 u_inverse;
uniform int u_hdr;
uniform int u_tone;
uniform float u_exposure;
layout(location=0) out vec4 o_color;
layout(location=1) out vec4 o_velocity;
//!include env.glsl
//!include tone.glsl

void main() {
    vec2 ndc = v_uv * 2.0 - 1.0;
    vec4 a = u_inverse * vec4(ndc, -1.0, 1.0);
    vec4 b = u_inverse * vec4(ndc, 1.0, 1.0);
    vec3 d = normalize(b.xyz / b.w - a.xyz / a.w);
    vec3 c = textureLod(u_env, dui_env_uv(dui_env_dir(d)), 0.0).rgb * u_env_look.x;
    o_velocity = vec4(0.0);
    o_color = u_hdr != 0 ? vec4(c, 1.0) : vec4(pow(dui_tone(c), vec3(1.0 / 2.2)), 1.0);
}