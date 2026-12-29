#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_scene;
uniform sampler2D u_bloom;
uniform int u_blur;
uniform sampler2D u_blurred;
uniform sampler2D u_near;
uniform float u_strength;
uniform int u_tone;
uniform float u_exposure;
// Smooth edges here (FXAA) when the scene was drawn without multisampling but smoothing was asked.
uniform int u_aa;
// Ambient occlusion (.r = light reaching), 0 = none.
uniform int u_ao_on;
uniform sampler2D u_ao;
// Light shafts (.r = the sun's light reaching through the air, half size), times the sun's color.
uniform int u_shafts_on;
uniform sampler2D u_shafts;
uniform vec3 u_shafts_color;
// Depth of field: the half-size gathered scene, mixed in by each pixel's own blur circle.
uniform int u_dof_on;
uniform sampler2D u_dofed;
out vec4 o_color;
//!include tone.glsl
//!include dof.glsl
// The app's post shader (`post_shader`) reads the scene anywhere through this.
vec4 dui_scene(vec2 uv) { return texture(u_scene, uv); }
//DUI_POST_BEGIN
#ifdef DUI_POST
uniform sampler2D u_previous;
uniform sampler2D u_input;
vec4 dui_previous(vec2 uv) { return texture(u_previous, uv); }
vec4 dui_input(vec2 uv) { return texture(u_input, uv); }
#endif
//DUI_POST

float dui_luma(vec4 c) { return dot(c.rgb / (1.0 + c.rgb), vec3(0.299, 0.587, 0.114)) + c.a * 0.25; }
// FXAA (Lottes), the light variant: 4 corner reads find the edge, 2 to 4 reads along it.
vec4 dui_fxaa(vec2 uv) {
    vec2 px = 1.0 / vec2(textureSize(u_scene, 0));
    vec4 m = texture(u_scene, uv);
    float nw = dui_luma(texture(u_scene, uv + vec2(-0.5, -0.5) * px));
    float ne = dui_luma(texture(u_scene, uv + vec2(0.5, -0.5) * px));
    float sw = dui_luma(texture(u_scene, uv + vec2(-0.5, 0.5) * px));
    float se = dui_luma(texture(u_scene, uv + vec2(0.5, 0.5) * px));
    float lm = dui_luma(m);
    float lo = min(lm, min(min(nw, ne), min(sw, se)));
    float hi = max(lm, max(max(nw, ne), max(sw, se)));
    if (hi - lo < max(0.0312, hi * 0.125)) return m;
    vec2 dir = vec2(-((nw + ne) - (sw + se)), (nw + sw) - (ne + se));
    float reduce = max((nw + ne + sw + se) * 0.03125, 1.0 / 128.0);
    dir = clamp(dir / (min(abs(dir.x), abs(dir.y)) + reduce), -8.0, 8.0) * px;
    vec4 a = 0.5 * (texture(u_scene, uv - dir / 6.0) + texture(u_scene, uv + dir / 6.0));
    vec4 b = 0.5 * a + 0.25 * (texture(u_scene, uv - dir * 0.5) + texture(u_scene, uv + dir * 0.5));
    float lb = dui_luma(b);
    return lb < lo || lb > hi ? a : b;
}
void main() {
#ifdef DUI_INTERMEDIATE
    o_color = post(v_uv, dui_previous(v_uv));
#else
    vec2 far = u_blur != 0 ? texture(u_near, v_uv).xy : vec2(0.0);
    vec4 s = dot(far, far) >= 0.25 ? texture(u_blurred, v_uv) : u_aa != 0 ? dui_fxaa(v_uv) : texture(u_scene, v_uv);
    if (u_dof_on != 0) s = mix(s, texture(u_dofed, v_uv), smoothstep(1.0, 3.0, dui_coc(v_uv)));
    if (u_ao_on == 2) { o_color = vec4(vec3(texture(u_ao, v_uv).r), 1.0); return; }
    if (u_shafts_on == 2) { o_color = vec4(vec3(texture(u_shafts, v_uv).r), 1.0); return; }
    if (u_ao_on != 0) s.rgb *= texture(u_ao, v_uv).r;
#ifdef DUI_POST
    s = post(v_uv, s);
#endif
    vec3 b = texture(u_bloom, v_uv).rgb * u_strength;
    if (u_shafts_on != 0) b += texture(u_shafts, v_uv).r * u_shafts_color;
    vec3 c = s.rgb + b;
    float a = clamp(max(s.a, max(b.r, max(b.g, b.b))), 0.0, 1.0);
    if (a <= 0.0) { o_color = vec4(0.0); return; }
    o_color = vec4(pow(dui_tone(c / a), vec3(1.0 / 2.2)) * a, a);
#endif
}
