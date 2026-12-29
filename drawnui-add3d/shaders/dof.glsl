// The scene's depth for the last passes (depth of field, the app's post shader): the second target,
// as `post_ao_fs.glsl` reads it (1 - z in .rg, or .ba after the velocity when `u_dof_ba`).
uniform highp sampler2D u_dof_depth;
uniform int u_dof_ba;
// Clip space to world: the camera's inverse.
uniform highp mat4 u_dof_inverse;
// Depth of field: focus distance, sharp range, aperture and largest blur (both as parts of the height).
uniform vec4 u_dof;
// The depth buffer's value at `uv` (0 near, 1 = nothing drawn).
float dui_z(vec2 uv) {
    ivec2 size = textureSize(u_dof_depth, 0);
    vec4 t = texelFetch(u_dof_depth, clamp(ivec2(uv * vec2(size)), ivec2(0), size - 1), 0);
    vec2 far = u_dof_ba != 0 ? t.ba : t.rg;
    return 1.0 - far.x * (1.0 + far.y / 256.0);
}
// The world position of the surface at `uv`.
vec3 dui_world(vec2 uv) {
    vec4 p = u_dof_inverse * vec4(uv * 2.0 - 1.0, dui_z(uv) * 2.0 - 1.0, 1.0);
    return p.xyz / p.w;
}
// The distance from the near plane along this pixel's ray (perspective and orthographic alike), in
// the scene's units; 1e30 where nothing is drawn.
float dui_depth(vec2 uv) {
    if (dui_z(uv) >= 0.99999) return 1e30;
    vec4 n = u_dof_inverse * vec4(uv * 2.0 - 1.0, -1.0, 1.0);
    return distance(dui_world(uv), n.xyz / n.w);
}
// The blur circle's diameter in full-size pixels at `uv`.
float dui_coc(vec2 uv) {
    float d = dui_depth(uv);
    float blur = d >= 1e29 ? u_dof.z : u_dof.z * max(abs(d - u_dof.x) - 0.5 * u_dof.y, 0.0) / max(d, 1e-4);
    return min(blur, u_dof.w) * float(textureSize(u_dof_depth, 0).y);
}
