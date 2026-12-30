#version 300 es
layout(location=0) in vec3 a_pos;
layout(location=1) in vec3 a_nrm;
layout(location=2) in vec2 a_uv;
layout(location=3) in vec4 a_joints;
layout(location=4) in vec4 a_weights;
layout(location=5) in vec3 a_outline_nrm;
layout(location=6) in vec4 a_tangent;
uniform mat4 u_model;
uniform mat4 u_view_proj;
// The joint matrices a skin may use: the renderer sets how many its device holds.
#ifndef DUI_MAX_JOINTS
#define DUI_MAX_JOINTS 64
#endif
uniform mat4 u_joints[DUI_MAX_JOINTS];
uniform float u_outline;
uniform vec2 u_viewport;
uniform highp int u_pick;
#ifdef DUI_INSTANCING
// An object's field space: the same turn for all, its own place (per copy when instanced).
uniform highp mat4 u_field_one;
#define u_field (u_instanced ? mat4(u_field_one[0], u_field_one[1], u_field_one[2], vec4(a_i_field, 1.0)) : u_field_one)
#else
uniform highp mat4 u_field_one;
#define u_field u_field_one
#endif
// Motion blur: the frame before's camera times the node's matrix then (skinned meshes: its camera).
uniform highp mat4 u_before;
out vec3 v_nrm;
out vec3 v_pos;
#ifdef DUI_SHADOWS
// Where the surface lies in each shadow map (its clip space): worked out per corner, and taken inside the triangle
// where it covers a pixel in part (MSAA), so a map is never asked for a point beside the surface.
uniform highp mat4 u_shadow_vp[2];
centroid out highp vec4 v_shadow0;
#ifdef DUI_SHADOWS_2
centroid out highp vec4 v_shadow1;
#endif
#endif
out vec2 v_uv;
#ifdef DUI_MAP_UV
layout(location=8) in vec4 a_uv_nm;
layout(location=9) in vec4 a_uv_ea;
out vec4 v_uv_nm;
out vec4 v_uv_ea;
#endif
out vec4 v_tan;
// glTF COLOR_0, multiplied into the base color; white without one.
out vec4 v_color;
#ifndef DUI_INSTANCING
// Only the program for surfaces drawn one at a time has it: the instanced one uses every input
// location WebGL2 guarantees (16); surfaces with vertex colors are never batched.
layout(location=7) in vec4 a_color;
#endif
out highp vec4 v_clip;
out highp vec4 v_before;
#ifdef DUI_INSTANCING
// Instanced draw: per object its matrix, its matrix the frame before and its color; a skinned
// object's joints are rows of `u_joint_rows` from the index in its matrix's first value.
layout(location=7) in vec4 a_i_row0;
layout(location=8) in vec4 a_i_row1;
layout(location=9) in vec4 a_i_row2;
layout(location=10) in vec4 a_i_color;
// Its matrix the frame before, by columns (one mat4 input is four locations; Vulkan takes vec4s).
layout(location=11) in vec4 a_i_before0;
layout(location=12) in vec4 a_i_before1;
layout(location=13) in vec4 a_i_before2;
layout(location=14) in vec4 a_i_before3;
layout(location=15) in vec3 a_i_field;
flat out vec3 v_ifield;
uniform bool u_instanced;
uniform highp sampler2D u_joint_rows;
flat out vec4 v_icolor;
mat4 dui_row(int i) {
    int t = i * 4;
    ivec2 at = ivec2(t % 1024, t / 1024);
    return mat4(texelFetch(u_joint_rows, at, 0), texelFetch(u_joint_rows, at + ivec2(1, 0), 0),
                texelFetch(u_joint_rows, at + ivec2(2, 0), 0), texelFetch(u_joint_rows, at + ivec2(3, 0), 0));
}
#endif
#ifdef DUI_MORPH
// Vertex-major RGB deltas: position, normal and tangent for each target.
uniform highp sampler2D u_morph_data;
uniform highp int u_morph_count;
// Up to 8 weights as two vec4: a float[8] is laid out differently in the Vulkan and Metal texts.
uniform highp vec4 u_morph_weights[2];
vec3 dui_delta(int i) {
    return texelFetch(u_morph_data, ivec2(i % 2048, i / 2048), 0).xyz;
}
#endif
//DUI_SLOTS
void main() {
    vec3 dui_p = a_pos;
    vec3 dui_n = a_nrm;
    vec3 dui_t = a_tangent.xyz;
    vec3 dui_o = a_outline_nrm;
#ifdef DUI_MORPH
    for (int j = 0; j < u_morph_count; ++j) {
        int idx = 3 * (int(gl_VertexID) * u_morph_count + j);
        float weight = u_morph_weights[j / 4][j % 4];
        dui_p += weight * dui_delta(idx);
        vec3 normalDelta = weight * dui_delta(idx + 1);
        dui_n += normalDelta;
        dui_o += normalDelta;
        dui_t += weight * dui_delta(idx + 2);
    }
#endif
#ifdef DUI_INPUTS
    // A movement slot's 3D inputs: the vertex in the model's own units, before skinning.
    iPosition = dui_p;
    iNormal = dui_n;
    iViewDirection = vec3(0.0);
#endif
#ifdef DUI_MOVEMENT
    dui_p += dui_movement(a_uv * u_shader_size).xyz;
#endif
    mat4 model = u_model;
    mat4 before = u_before;
#ifdef DUI_INSTANCING
    v_icolor = vec4(1.0);
    v_ifield = a_i_field;
    if (u_instanced) { model = transpose(mat4(a_i_row0, a_i_row1, a_i_row2, vec4(0.0, 0.0, 0.0, 1.0))); before = mat4(a_i_before0, a_i_before1, a_i_before2, a_i_before3); v_icolor = a_i_color; }
#endif
    mat4 skin = mat4(1.0);
#ifdef DUI_SKINNED
    {
#ifdef DUI_INSTANCING
        if (u_instanced) {
            int row = int(model[0].x);
            model = mat4(1.0);
            skin = a_weights.x * dui_row(row + int(a_joints.x)) + a_weights.y * dui_row(row + int(a_joints.y))
                 + a_weights.z * dui_row(row + int(a_joints.z)) + a_weights.w * dui_row(row + int(a_joints.w));
        } else
#endif
        skin = a_weights.x * u_joints[int(a_joints.x)] + a_weights.y * u_joints[int(a_joints.y)]
             + a_weights.z * u_joints[int(a_joints.z)] + a_weights.w * u_joints[int(a_joints.w)];
    }
#endif
    mat4 m = model * skin;
    mat3 normalFrame = mat3(m);
#ifdef DUI_INSTANCING
    // Explicit affine batches mark unused draw model (M44 zero, M11 one).
    if (u_instanced && u_model[3].w == 0.0 && u_model[0].x == 1.0) {
        normalFrame = mat3(cross(m[1].xyz, m[2].xyz), cross(m[2].xyz, m[0].xyz), cross(m[0].xyz, m[1].xyz));
    }
#endif
    v_nrm = normalFrame * dui_n;
    v_tan = vec4(mat3(m) * dui_t, a_tangent.w);
    v_uv = a_uv;
#ifdef DUI_MAP_UV
    v_uv_nm = a_uv_nm;
    v_uv_ea = a_uv_ea;
#endif
#ifdef DUI_INSTANCING
    v_color = vec4(1.0);
#else
    v_color = a_color;
#endif
    vec4 world = m * vec4(dui_p, 1.0);
    v_pos = world.xyz;
#ifdef DUI_SHADOWS
    highp vec4 dui_at = u_field * vec4(world.xyz, 1.0);
    v_shadow0 = u_shadow_vp[0] * dui_at;
#ifdef DUI_SHADOWS_2
    v_shadow1 = u_shadow_vp[1] * dui_at;
#endif
#endif
    gl_Position = u_view_proj * world;
    v_clip = gl_Position;
    // ponytail: a skinned mesh's limbs are placed where they are now; its blur is the camera's only.
#ifdef DUI_SKINNED
    v_before = before * world;
#else
    v_before = before * vec4(dui_p, 1.0);
#endif
    // A shadow map: the point in field space, seen from the light (`u_view_proj` there).
    if (u_pick == 3) { gl_Position = u_view_proj * (u_field * world); return; }
    if (u_outline > 0.0) {
        // The outline pass: the back faces pushed out along their smoothed normals (one per
        // position, so hard edges do not split), a fixed number of pixels on screen.
        vec4 n = u_view_proj * vec4(normalFrame * dui_o, 0.0);
        vec2 dir = normalize(n.xy + vec2(1e-6));
        gl_Position.xy += dir * u_outline * 2.0 / u_viewport * gl_Position.w;
        // A little behind: where it meets a surface at the same depth, the surface wins.
        gl_Position.z += 0.002 * gl_Position.w;
    }
}