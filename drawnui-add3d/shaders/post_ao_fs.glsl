#version 300 es
precision highp float;
in vec2 v_uv;
// The scene's depth as its surfaces wrote it into the second target: 1 - z in two half floats (the
// value cut to 8 bits, 0 = nothing drawn, and what was cut times 256 over it), in .rg, or in .ba
// after the velocity (`u_ba`).
uniform highp sampler2D u_depth;
uniform int u_ba;
// Clip space to world: the camera's inverse.
uniform mat4 u_inverse;
// How far a surface darkens its neighbours, in world units, and how dark.
uniform float u_radius;
uniform float u_intensity;
// 1 where the passes' first row is the top of the scene's clip space (Metal), 0 the bottom.
uniform int u_y_down;
// .r = how much light reaches the point (1 = all), .g = its distance along the view for the
// blur, .b = 1 where a surface is.
out vec4 o_color;

ivec2 dui_size;
// The depth at a pixel of the depth image (0 near to 1 far; 1 = nothing drawn there).
float dui_z(vec2 px) {
    vec4 t = texelFetch(u_depth, clamp(ivec2(px), ivec2(0), dui_size - 1), 0);
    vec2 far = u_ba != 0 ? t.ba : t.rg;
    return 1.0 - far.x * (1.0 + far.y / 256.0);
}

// Scalable Ambient Obscurance (McGuire et al. 2012), the light version three.js SAOPass draws: the
// point and its normal from the depth, then 8 points on a spiral within the radius, each darkening
// by how far above the surface it stands; the spiral turns per pixel in a 4 x 4 pattern the blur
// takes out again. World space: the same for a perspective and a straight-on camera.
void main() {
    dui_size = textureSize(u_depth, 0);
    vec2 size = vec2(dui_size);
    vec2 px = v_uv * size;
    float z = dui_z(px);
    if (z >= 1.0) { o_color = vec4(1.0, 0.0, 0.0, 1.0); return; }
    // Clip space is linear in the pixel and the depth: a point's world position is the center's
    // plus steps along these (then the divide).
    float fy = u_y_down != 0 ? -1.0 : 1.0;
    vec4 h = u_inverse * vec4(v_uv.x * 2.0 - 1.0, (v_uv.y * 2.0 - 1.0) * fy, z * 2.0 - 1.0, 1.0);
    vec4 hx = u_inverse[0] * (2.0 / size.x), hy = u_inverse[1] * (2.0 * fy / size.y), hz = u_inverse[2] * 2.0;
    vec3 c = h.xyz / h.w;
    vec4 hn = h - hz * z;
    vec3 ray = normalize(c - hn.xyz / hn.w);
    float zl = dui_z(px - vec2(1.0, 0.0)), zr = dui_z(px + vec2(1.0, 0.0)), zb = dui_z(px - vec2(0.0, 1.0)), zt = dui_z(px + vec2(0.0, 1.0));
    // Of each pair the side on the same surface (the smaller step), so edges keep their normal.
    vec4 r = h + hx + hz * (zr - z), l = h - hx + hz * (zl - z), t = h + hy + hz * (zt - z), b = h - hy + hz * (zb - z);
    vec3 dx = abs(zr - z) < abs(z - zl) ? r.xyz / r.w - c : c - l.xyz / l.w;
    vec3 dy = abs(zt - z) < abs(z - zb) ? t.xyz / t.w - c : c - b.xyz / b.w;
    vec3 n = normalize(cross(dx, dy));
    if (dot(n, ray) > 0.0) n = -n;
    // The radius on screen, in pixels: the world size of a pixel at this depth.
    vec4 sx = h + hx, sy = h + hy;
    vec2 world_px = vec2(length(sx.xyz / sx.w - c), length(sy.xyz / sy.w - c));
    vec2 reach = min(u_radius / max(world_px, vec2(1e-6)), size * 0.15);
    ivec2 p = ivec2(gl_FragCoord.xy) & 3;
    const float bayer[16] = float[16](0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    float turn = bayer[p.x + p.y * 4] / 16.0 * 6.2831853;
    mat2 spin = mat2(cos(turn), sin(turn), -sin(turn), cos(turn));
    // Point i of the spiral: (i + 0.5) / 8 out, 3 turns in all (prime to 8: every point its own
    // direction; McGuire's table).
    const vec2 spiral[8] = vec2[8](vec2(0.02392, 0.05774),
        vec2(-0.17323, -0.07175),
        vec2(0.28871, -0.11959),
        vec2(-0.16742, 0.40420),
        vec2(-0.21526, -0.51968),
        vec2(0.63517, 0.26309),
        vec2(-0.75065, 0.31093),
        vec2(0.35877, -0.86614));
    float inv_r2 = 1.0 / (u_radius * u_radius);
    float lift = u_radius * 0.02;
    float sum = 0.0;
    for (int i = 0; i < 8; i++) {
        vec2 d = spin * spiral[i] * reach;
        float sz = dui_z(px + d);
        if (sz >= 1.0) continue;
        vec4 s = h + hx * d.x + hy * d.y + hz * (sz - z);
        vec3 v = s.xyz / s.w - c;
        float vv = dot(v, v);
        // Above the surface by more than a few degrees, fading with distance.
        sum += max((dot(v, n) - lift) * inversesqrt(vv + 1e-9) - 0.1, 0.0) * max(1.0 - vv * inv_r2, 0.0);
    }
    o_color = vec4(clamp(1.0 - u_intensity * sum * (2.0 / 8.0), 0.0, 1.0), distance(c, hn.xyz / hn.w), 1.0, 1.0);
}
