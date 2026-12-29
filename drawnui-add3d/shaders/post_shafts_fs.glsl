#version 300 es
precision highp float;
in vec2 v_uv;
// The scene's depth as its surfaces wrote it into the second target (see post_ao_fs): 0 = nothing
// drawn there, the sky the sun shines through; in .rg, or in .ba after the velocity (`u_ba`).
uniform highp sampler2D u_depth;
uniform int u_ba;
// The sun on screen (0..1, the passes' uv; may lie outside) and its disc's radius in the same units
// across the height; `u_aspect` = width / height.
uniform vec2 u_sun;
uniform float u_disc;
uniform float u_aspect;
// How far toward the sun a pixel looks (1 = all the way).
uniform float u_length;
// 0: gather the sky's light from the depth; 1: smooth the first pass's result along the ray over
// one of its steps (`u_src`), which takes its per-pixel offsets out again.
uniform int u_pass;
uniform sampler2D u_src;
// .r = how much of the sun's light reaches the pixel through the air.
out vec4 o_color;

// The sun's light at a point of the screen where nothing is drawn: a soft disc and a faint halo
// around it (three.js' god rays draw the sun as a disc into a mask, the scene black over it).
float dui_sky(vec2 uv) {
    ivec2 size = textureSize(u_depth, 0);
    ivec2 px = ivec2(uv * vec2(size));
    if (px.x < 0 || px.y < 0 || px.x >= size.x || px.y >= size.y) return 0.0;
    vec4 t = texelFetch(u_depth, px, 0);
    float far = u_ba != 0 ? t.b : t.r;
    if (far > 0.0) return 0.0;
    vec2 d = (uv - u_sun) * vec2(u_aspect, 1.0) / u_disc;
    float r2 = dot(d, d);
    return smoothstep(1.0, 0.6, sqrt(r2)) + 0.15 * exp(-r2 * 0.25);
}

// Crepuscular rays as screen-space light scattering (GPU Gems 3, ch. 13; three.js GodRaysPass):
// from the pixel toward the sun, the sky's light it passes, each step weighted less, so gaps between
// objects throw shafts over the scene. Half size; the steps start at a per-pixel offset the bilinear
// read in the last pass smooths out.
const int STEPS = 32;
void main() {
    vec2 step = (u_sun - v_uv) * u_length / float(STEPS);
    if (u_pass != 0) {
        float sum = 0.0;
        for (int i = 0; i < 8; i++) sum += texture(u_src, v_uv + step * (float(i) / 8.0)).r;
        o_color = vec4(sum / 8.0, 0.0, 0.0, 1.0);
        return;
    }
    ivec2 p = ivec2(gl_FragCoord.xy) & 3;
    const float bayer[16] = float[16](0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    vec2 uv = v_uv + step * (bayer[p.x + p.y * 4] / 16.0);
    float light = 0.0, weight = 1.0;
    for (int i = 0; i < STEPS; i++) {
        // The ray's far end fades out: where it stops short of the sun, the light ends softly instead
        // of in an edge around the sun.
        light += dui_sky(uv) * weight * (1.0 - smoothstep(0.5, 1.0, float(i) / float(STEPS)));
        weight *= 0.95;
        uv += step;
    }
    o_color = vec4(light / float(STEPS) * 4.0, 0.0, 0.0, 1.0);
}
