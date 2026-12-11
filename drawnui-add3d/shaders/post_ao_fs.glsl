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
// .r = how much light reaches the point (1 = all), .g = its distance along the view for the
// blur, .b = 1 where a surface is.
out vec4 o_color;

// The depth at a point (0 near to 1 far; 1 = nothing drawn there).
float dui_z(vec2 uv) {
    ivec2 size = textureSize(u_depth, 0);
    vec4 t = texelFetch(u_depth, clamp(ivec2(uv * vec2(size)), ivec2(0), size - 1), 0);
    vec2 far = u_ba != 0 ? t.ba : t.rg;
    return 1.0 - far.x * (1.0 + far.y / 256.0);
}
vec3 dui_world(vec2 uv, float z) {
    vec4 p = u_inverse * vec4(uv * 2.0 - 1.0, z * 2.0 - 1.0, 1.0);
    return p.xyz / p.w;
}

// Scalable Ambient Obscurance (McGuire et al. 2012), the light version three.js SAOPass draws: the
// point and its normal from the depth buffer, then 12 points on a spiral within the radius, each
// darkening by how far above the surface it stands; the spiral turns per pixel in a 4 x 4
// pattern the blur takes out again. World space: the same for a perspective and a straight-on camera.
void main() {
    vec2 texel = 1.0 / vec2(textureSize(u_depth, 0));
    float z = dui_z(v_uv);
    if (z >= 1.0) { o_color = vec4(1.0, 0.0, 0.0, 1.0); return; }
    vec3 c = dui_world(v_uv, z);
    vec3 near = dui_world(v_uv, 0.0);
    vec3 ray = normalize(c - near);
    vec2 ox = vec2(texel.x, 0.0), oy = vec2(0.0, texel.y);
    float zl = dui_z(v_uv - ox), zr = dui_z(v_uv + ox), zb = dui_z(v_uv - oy), zt = dui_z(v_uv + oy);
    // Of each pair the side on the same surface (the smaller step), so edges keep their normal.
    vec3 dx = abs(zr - z) < abs(z - zl) ? dui_world(v_uv + ox, zr) - c : c - dui_world(v_uv - ox, zl);
    vec3 dy = abs(zt - z) < abs(z - zb) ? dui_world(v_uv + oy, zt) - c : c - dui_world(v_uv - oy, zb);
    vec3 n = normalize(cross(dx, dy));
    if (dot(n, ray) > 0.0) n = -n;
    // The radius on screen, in uv: the world size of a pixel at this depth.
    float px = length(dui_world(v_uv + ox, z) - c) / texel.x;
    float py = length(dui_world(v_uv + oy, z) - c) / texel.y;
    vec2 reach = min(vec2(u_radius / max(px, 1e-6), u_radius / max(py, 1e-6)), vec2(0.15));
    ivec2 p = ivec2(gl_FragCoord.xy) & 3;
    const float bayer[16] = float[16](0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    float turn = bayer[p.x + p.y * 4] / 16.0 * 6.2831853;
    float r2 = u_radius * u_radius;
    float lift = u_radius * 0.02;
    float sum = 0.0;
    for (int i = 0; i < 12; i++) {
        float k = (float(i) + 0.5) / 12.0;
        float a = k * 6.2831853 * 3.0 + turn;
        vec2 uv = v_uv + vec2(cos(a), sin(a)) * reach * k;
        float sz = dui_z(uv);
        if (sz >= 1.0) continue;
        vec3 v = dui_world(uv, sz) - c;
        float vv = dot(v, v);
        // Above the surface by more than a few degrees, fading with distance.
        sum += max((dot(v, n) - lift) * inversesqrt(vv + 1e-9) - 0.1, 0.0) * max(1.0 - vv / r2, 0.0);
    }
    o_color = vec4(clamp(1.0 - u_intensity * sum * (2.0 / 12.0), 0.0, 1.0), distance(c, near), 1.0, 1.0);
}
