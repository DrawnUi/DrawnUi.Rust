//! Metal (macOS, iOS): the same drawing as the WebGL2 path, on the device and command queue Skia
//! draws with. The shaders take their vertices from buffers by index, so a primitive without
//! texture coordinates or a skin gets default ones uploaded instead. Our command buffer is
//! committed while the frame is painted, before Skia's work of that frame on the same queue, so
//! Skia reads the finished texture.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use drawnui::skia::{ColorType, gpu::SurfaceOrigin};
use glam::{Mat4, Vec3};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBlendFactor, MTLBlitCommandEncoder, MTLBuffer, MTLClearColor, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue, MTLCompareFunction, MTLCreateSystemDefaultDevice, MTLCullMode,
    MTLDataType, MTLDepthStencilDescriptor, MTLDepthStencilState, MTLDevice, MTLFunction, MTLFunctionConstantValues, MTLIndexType, MTLLibrary, MTLLoadAction, MTLOrigin, MTLPixelFormat, MTLPrimitiveType, MTLRegion, MTLRenderCommandEncoder,
    MTLRenderPassDescriptor, MTLRenderPipelineColorAttachmentDescriptor, MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLResourceOptions, MTLSamplerAddressMode, MTLSamplerDescriptor, MTLSamplerMinMagFilter, MTLSamplerMipFilter,
    MTLSamplerState, MTLSize, MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage, MTLWinding,
};

use super::super::scene::{Scene, Texture3D};
use super::super::shaders::{self, Slot, Slots};
use super::{Item, Style};
use drawnui::Gpu;
use drawnui::skia::{ISize, Image};

/// Joint matrices a skinned mesh may use (past 64 they go in a buffer: `setVertexBytes` takes 4 KB).
const MAX_JOINTS: usize = 256;
/// The sampler the slots read their children through: clamped, linear, no mipmaps, as 2D effects
/// sample them. Index 0 is the material's own (repeating, mipmapped).
const CHILD_SAMPLER: usize = 1;
/// Where the slots' uniform buffer is bound in each stage, after the buffers the stage already takes.
const VERTEX_SLOT_UNIFORMS: usize = 9;
const FRAGMENT_SLOT_UNIFORMS: usize = 2;
/// `setBytes` takes at most 4 KB; a bigger uniform struct goes in a buffer of its own.
const MAX_SET_BYTES: usize = 4096;
/// The material's maps in the fragment stage: normal, metallic-roughness, emissive, occlusion; then
/// the two shadow maps, compared through `SHADOW_SAMPLER`.
const MAP_TEXTURE: usize = 24;
const SHADOW_TEXTURE: usize = 28;
const SHADOW_SAMPLER: usize = 2;
/// The environment panorama and its rough bands in the fragment stage (the slots' children stay
/// below), read through `ENV_SAMPLER`: around repeats, top and bottom clamp, as on GL.
const ENV_TEXTURE: usize = 22;
const ENV_SAMPLER: usize = 3;
/// Where the vertex stage takes the tangents (after the slots' uniform buffer).
const TANGENTS: usize = 10;
/// Where the vertex stage takes its objects' rows (`Row` in the shaders), and the floats in one.
const ROWS: usize = 11;
const ROW_FLOATS: usize = 40;

/// The WebGL2 shaders in Metal's language. The vertex stage ends by moving GL's depth (-1..1)
/// into Metal's (0..1), so the projections stay the same for both.
///
/// `//DUI_SLOTS` is where the SkSL slots go (`slot_sources`): the prelude, their uniforms and their
/// functions, with `DUI_<SLOT>` defined for each, exactly as the GL path inserts them. Without
/// slots the text compiles as it stands and nothing below is reached, so a plain model draws
/// through the same pipelines as before.
const SHADERS: &str = r#"
#include <metal_stdlib>
using namespace metal;

// Replaced by the slots' insert: the uniform buffer, the children and the sampler the entry points
// take, and how a slot's context is built from them.
#define DUI_VS_ARGS
#define DUI_FS_ARGS

struct Frame {
    float4x4 view_proj;
    /// Field space to each casting light's depth map, as `u_shadow_vp` on GL.
    float4x4 shadow_vp[2];
    float4 eye;
    float4 light;
    float4 outline_color;
    /// The fog's color, linear.
    float4 fog_color;
    /// Per caster its bias (x, y), and the edge softness in texels (z).
    float4 shadow;
    /// Per caster the app light it belongs to (x, y; -1 = the look's own), and how many are read (z).
    int4 shadow_light;
    float2 viewport;
    /// The slots' virtual size: `fragCoord` = uv * size, as `u_shader_size` on GL.
    float2 shader_size;
    /// Linear fog: near and far; exp2: the density.
    float2 fog_range;
    float outline;
    float exposure;
    int look;
    int outline_pass;
    /// 0 = the frame, 1 and 2 = the two passes a pick reads (see `fs`), 3 = a shadow map.
    int pick;
    /// 1 = the ACES filmic curve.
    int tone;
    /// 0 = none, 1 = linear, 2 = exp2.
    int fog;
    /// 1 = the frame is the half-float one: light out linear, no tone mapping and no gamma, and
    /// the fog mixed in linear. The last pass tone maps instead, as three.js OutputPass does.
    int hdr;
    /// What the opaque surfaces write into the second target: 1 the move, 2 the depth (ambient
    /// occlusion), 3 both; 0 none. Blended ones and the shadow floor write none.
    int velocity;
    /// 1 = a panorama lights this frame; the lights' sky is off and the SH light replaces the fill.
    int env_on;
    /// `u_env_look`: intensity, the turn's cosine and sine, and the level 64 pixels wide.
    float4 env_look;
    /// `u_env_sh`: the diffuse light as 9 spherical harmonics.
    float4 env_sh[9];
    /// The camera as it was last frame, for the velocity image.
    float4x4 before_vp;
    /// A mirror floor's pass (`mirror_fade.x` > 0, the strength): the floor's plane in the world
    /// (normal, offset) and 1 / the height where the reflection is gone (`mirror_fade.y`).
    float4 mirror;
    float4 mirror_fade;
};

/// How much of a point's reflection the mirror floor shows (1 outside its pass), as main_fs.glsl.
static float dui_mirror(constant Frame& f, float3 p) {
    if (f.mirror_fade.x <= 0.0) return 1.0;
    float k = 1.0 - clamp((dot(f.mirror.xyz, p) + f.mirror.w) * f.mirror_fade.y, 0.0, 1.0);
    return f.mirror_fade.x * k * k;
}

struct Object {
    float4x4 model;
    /// World to the lights' space, as `u_field` on GL.
    float4x4 field;
    float4 color;
    /// `iMouse` of the item's slots.
    float4 mouse;
    /// `iMaterialImageResolution` of this surface.
    float2 material_image_resolution;
    float rough;
    /// This surface's number in a pick pass (`iMaterialIndex` is below it).
    float pick_id;
    int skinned;
    int textured;
    /// `iMaterialIndex`: the surface's material, -1 for none.
    int material;
    /// The alpha under which the surface is cut away (DUI_CUT programs only).
    float cut;
    /// The light the surface gives off, linear.
    float4 emissive;
    float normal_scale;
    float metal;
    float occlusion_strength;
    /// The material's maps that are on: 1 normal, 2 metallic-roughness, 4 emissive, 8 occlusion.
    int maps;
    /// 1 = this node has a pose from last frame, so `before` is worth using; 0 = it has just
    /// appeared and must not smear in from nowhere.
    int moved;
    /// Where this node stood last frame, for the velocity image. Last so that adding it moves no
    /// other member: MSL pads it out to its own 16-byte alignment and the Rust mirror says so.
    float4x4 before;
    /// glTF KHR_materials_clearcoat: strength, roughness (x 0 = none), as `u_clearcoat` on GL.
    float4 coat;
    /// glTF KHR_materials_anisotropy: strength (0 = none), the cosine and sine of its direction's
    /// turn, as `u_anisotropy` on GL.
    float4 aniso;
    /// glTF KHR_materials_transmission, ior and volume: amount (0 = none), index of refraction,
    /// thickness, as `u_transmission` on GL.
    float4 trans;
};

/// One object of a draw, read by its instance: a draw of one reads one row, an instanced draw one
/// per object sharing the surface. Its matrix and the one the frame before, its colour, its field
/// space's place (w: 1 = `before` is worth using).
struct Row {
    float4x4 model;
    float4x4 before;
    float4 color;
    float4 field_w;
};

// Declared before VOut, whose members use it.
/// Set in the vertex function of surfaces with vertex colors or maps' own texture points (glTF
/// COLOR_0, TEXCOORD_1), as DUI_MAP_UV on GL.
constant bool dui_extra [[function_constant(6)]];
struct VOut {
    float4 position [[position]];
    float4 icolor [[flat]];
    float3 ifield [[flat]];
    float3 nrm;
    float3 pos;
    /// The point in field space for the shadow maps, taken inside the triangle where it covers a
    /// pixel in part (MSAA), so never beside the surface, as v_shadow0 on GL.
    float3 shadow_pos [[centroid_perspective]];
    float2 uv;
    float4 tan;
    /// glTF COLOR_0 and the maps' own texture points: normal, metal-roughness (`uv_nm`), emissive,
    /// occlusion (`uv_ea`), as v_color / v_uv_nm / v_uv_ea on GL. Only in the `dui_extra` variant:
    /// the other pipelines pass nothing more between the stages.
    float4 color [[function_constant(dui_extra)]];
    float4 uv_nm [[function_constant(dui_extra)]];
    float4 uv_ea [[function_constant(dui_extra)]];
    /// Where this point is now and where it was last frame, in clip space: their difference is
    /// the move motion blur smears along. Only read when `dui_velocity` is on.
    float4 clip;
    float4 before;
};

/// Set when the frame draws a second target beside its colour (motion blur's velocity, ambient
/// occlusion's depth). A function constant rather than a second shader source: one library, its
/// pipelines specialised, no second compile.
constant bool dui_velocity [[function_constant(0)]];
/// Set in the blended pipelines: their second target blends, and they write nothing into it, so
/// what is under a blended surface stays (as GL and Vulkan draw it).
constant bool dui_blend [[function_constant(1)]];
/// The shadow filter's taps per side (`render::shadow_grid`: 1 to 4): one pipeline per value, so
/// `dui_shadow_map` takes one filter, its loops unrolled.
constant int dui_shadow_grid [[function_constant(2)]];
/// Set in the pipelines of surfaces with a finish (clear coat or brushed metal, `Object::coat` /
/// `aniso`): the others keep the program without either, so a model without finishes costs the same.
constant bool dui_finish [[function_constant(3)]];
/// Glass (glTF transmission): the frame drawn so far is read through `behind`. Only surfaces with
/// glass draw through these pipelines.
constant bool dui_glass [[function_constant(4)]];
/// Set in the vertex function of surfaces with shapes (glTF morph targets), as DUI_MORPH on GL.
constant bool dui_morph [[function_constant(5)]];
/// A surface's shape weights (up to 8) and how many it has, as `u_morph_weights` / `u_morph_count`.
struct Morph {
    float4 weights[2];
    int count;
};

struct FsOut {
    float4 color [[color(0)]];
    /// The screen move since the frame before, in uv units, and/or the depth (`Frame::velocity`);
    /// declared only in the variant with a second target.
    float4 velocity [[color(1), function_constant(dui_velocity)]];
};

/// The mean of N x N comparisons (each a hardware 2 x 2 filter) over the 4 x 4 footprint of points
/// `step` apart, as the GL path. A template, so each N's loops unroll.
template <int N>
static float dui_shadow_taps(depth2d<float> map, sampler ss, float3 p, float2 step, float2 slope) {
    const float k = N == 2 ? 2.0 : 1.0;
    float sum = 0.0;
    for (int y = 0; y < N; y++) {
        for (int x = 0; x < N; x++) {
            float2 o = (float2(float(x), float(y)) - 0.5 * float(N - 1)) * k * step;
            sum += map.sample_compare(ss, p.xy + o, p.z + dot(o, slope));
        }
    }
    return sum / float(N * N);
}

/// How lit field point `fp` with normal `fn` is in caster `s`'s depth map (0 = in its shadow):
/// `shadow.w` (1 to 4) x itself points over the 4 x 4 footprint of points `shadow.z` texels apart.
/// The count is a function constant: the compiler keeps only its filter.
static float dui_shadow_map(constant Frame& f, depth2d<float> map, sampler ss, int s, float3 fp, float3 fn) {
    float4x4 m = f.shadow_vp[s];
    float4 d = m * float4(fn, 0.0);
    float4 c = m * float4(fp, 1.0) + d * f.shadow[s];
    if (c.w <= 0.0) return 1.0;
    float3 ndc = c.xyz / c.w;
    float3 p = ndc * 0.5 + 0.5;
    if (p.z >= 1.0 || p.x < 0.0 || p.y < 0.0 || p.x > 1.0 || p.y > 1.0) return 1.0;
    // A texture's rows run down from the top of its clip space.
    p.y = 1.0 - p.y;
    float2 step = f.shadow.z / float2(map.get_width(), map.get_height());
    // The taps lie on the lit surface, as in shaders/shadow.glsl (its y the other way round here).
    float3 mx = float3(m[0].x, m[1].x, m[2].x), mz = float3(m[0].z, m[1].z, m[2].z), mw = float3(m[0].w, m[1].w, m[2].w);
    float wide = length(mx), deep = length(mz);
    float toward = d.z / deep;
    if (dot(mw, mw) > 0.0) {
        toward = d.w + dot(d.xy, ndc.xy) / (wide * wide);
        deep = dot(mz, mw) - ndc.z;
    }
    if (abs(toward) < 1e-6) toward = 1e-6;
    float2 slope = clamp(float2(-d.x, d.y) / (wide * toward), -6.0, 6.0) * (deep / wide);
    switch (dui_shadow_grid) {
        case 1: return dui_shadow_taps<1>(map, ss, p, step, slope);
        case 2: return dui_shadow_taps<2>(map, ss, p, step, slope);
        case 3: return dui_shadow_taps<3>(map, ss, p, step, slope);
        default: return dui_shadow_taps<4>(map, ss, p, step, slope);
    }
}

/// How much of light `light` (-1 = the look's own) reaches field point `fp` with normal `fn`.
static float dui_light_shadow(constant Frame& f, depth2d<float> m0, depth2d<float> m1, sampler ss, int light, float3 fp, float3 fn) {
    float k = 1.0;
    if (f.shadow_light.z > 0 && f.shadow_light.x == light) k = dui_shadow_map(f, m0, ss, 0, fp, fn);
    if (f.shadow_light.z > 1 && f.shadow_light.y == light) k = dui_shadow_map(f, m1, ss, 1, fp, fn);
    return k;
}

/// A tangent-space normal map's color (rgb = n * 0.5 + 0.5, green up, as glTF normal textures) on
/// normal `n`, its frame from the surface's texture coordinates on screen.
static float3 dui_perturb(float3 n, float3 rgb, float3 pos, float2 uv) {
    float3 dp1 = dfdx(pos), dp2 = dfdy(pos);
    float2 duv1 = dfdx(uv), duv2 = dfdy(uv);
    float3 dp2perp = cross(dp2, n), dp1perp = cross(n, dp1);
    float3 t = dp2perp * duv1.x + dp1perp * duv2.x;
    float3 b = dp2perp * duv1.y + dp1perp * duv2.y;
    float scale = rsqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
    float3 m = rgb * 2.0 - 1.0;
    // v runs down the image, the map's green up.
    return normalize(float3x3(t * scale, -b * scale, n) * m);
}

/// The material's normal map on `n`: along the file's tangents (w = the bitangent's sign, 0 = none),
/// else as `dui_perturb`.
static float3 dui_normal_map(float3 n, float3 rgb, float scale, float4 tan, float3 pos, float2 uv) {
    float3 m = rgb * 2.0 - 1.0;
    m.xy *= scale;
    if (tan.w == 0.0) return dui_perturb(n, m * 0.5 + 0.5, pos, uv);
    float3 t = normalize(tan.xyz - n * dot(n, tan.xyz));
    float3 b = cross(n, t) * sign(tan.w);
    return normalize(float3x3(t, b, n) * m);
}

/// What a surface mirrors of `env` (the sky in the reflected direction, linear): glass and lacquer
/// at grazing angles (Schlick, 4% head-on), metal in its own color; rough surfaces mirror nothing.
static float3 dui_reflect(float3 env, float n_dot_v, float3 albedo, float metal, float rough) {
    float gloss = 1.0 - clamp(rough, 0.0, 1.0);
    float3 f0 = mix(float3(0.04), albedo, metal);
    float3 fr = f0 + (1.0 - f0) * pow(1.0 - clamp(n_dot_v, 0.0, 1.0), 5.0);
    return env * fr * gloss * gloss;
}

/// Lit color to screen color (linear in, linear out): exposure, then the ACES filmic curve
/// (`tone` 1), as three.js ACESFilmicToneMapping.
static float3 dui_tone(constant Frame& f, float3 c) {
    c *= f.exposure;
    if (f.tone != 1) return c;
    c = float3x3(float3(0.59719, 0.07600, 0.02840), float3(0.35458, 0.90834, 0.13383), float3(0.04823, 0.01566, 0.83777)) * (c / 0.6);
    c = (c * (c + 0.0245786) - 0.000090537) / (c * (0.983729 * c + 0.4329510) + 0.238081);
    return clamp(float3x3(float3(1.60475, -0.10208, -0.00327), float3(-0.53108, 1.10813, -0.07276), float3(-0.07367, -0.00605, 1.07602)) * c, 0.0, 1.0);
}

/// The environment (`crate::Environment`), as env.glsl and main_fs.glsl on GL: a direction turned
/// by the panorama's rotation, and where it falls on the equirectangular image.
static float3 dui_env_dir(constant Frame& f, float3 d) { return float3(f.env_look.y * d.x - f.env_look.z * d.z, d.y, f.env_look.z * d.x + f.env_look.y * d.z); }
static float2 dui_env_uv(float3 d) { return float2(atan2(d.z, d.x) * 0.15915494 + 0.5, acos(clamp(d.y, -1.0, 1.0)) * 0.31830989); }

/// The light a surface facing `n` gets from all around (white, linear): the 9 harmonics.
static float3 dui_env_diffuse(constant Frame& f, float3 n) {
    float3 d = dui_env_dir(f, n);
    float3 e = f.env_sh[0].rgb * 0.282095 + f.env_sh[1].rgb * (0.488603 * d.y) + f.env_sh[2].rgb * (0.488603 * d.z)
        + f.env_sh[3].rgb * (0.488603 * d.x) + f.env_sh[4].rgb * (1.092548 * d.x * d.y) + f.env_sh[5].rgb * (1.092548 * d.y * d.z)
        + f.env_sh[6].rgb * (0.315392 * (3.0 * d.z * d.z - 1.0)) + f.env_sh[7].rgb * (1.092548 * d.x * d.z)
        + f.env_sh[8].rgb * (0.546274 * (d.x * d.x - d.y * d.y));
    return max(e, 0.0) * f.env_look.x;
}

/// Karis' analytic environment BRDF (scale, bias of f0) for a surface of `rough` seen from `v`, as GL.
static float2 dui_env_ab(float3 n, float3 v, float rough) {
    float4 k = rough * float4(-1.0, -0.0275, -0.572, 0.022) + float4(1.0, 0.0425, 1.04, -0.04);
    float a004 = min(k.x * k.x, exp2(-9.28 * clamp(dot(n, v), 0.0, 1.0))) * k.x + k.y;
    return float2(-1.04, 1.04) * a004 + k.zw;
}

/// What a surface of `rough` mirrors along the reflected ray, as GL's `dui_env_mirror`.
static float3 dui_env_mirror(constant Frame& f, texture2d<float> env, texture2d<float> env_rough, sampler s, float3 n, float3 v, float rough) {
    float2 uv = dui_env_uv(dui_env_dir(f, reflect(-v, n)));
    float3 mirrored;
    if (rough <= 0.21552) {
        mirrored = env.sample(s, uv, level(clamp(f.env_look.w + 4.0 + 2.0 * log2(max(1.16 * rough, 1e-4)), 0.0, f.env_look.w))).rgb;
    } else {
        float t = (rough - 0.21552) / (1.0 - 0.21552) * 6.0;
        float b = min(floor(t), 5.0);
        float y = clamp(uv.y * 32.0, 0.5, 31.5);
        float3 lo = env_rough.sample(s, float2(uv.x, (b * 32.0 + y) / 224.0), level(0.0)).rgb;
        float3 hi = env_rough.sample(s, float2(uv.x, (b * 32.0 + 32.0 + y) / 224.0), level(0.0)).rgb;
        mirrored = mix(lo, hi, t - b);
    }
    return mirrored * f.env_look.x;
}

/// The environment's light on a surface seen from `v`, as GL's `dui_env_light` (three.js'
/// MeshStandardMaterial): what it mirrors from a level as blurred as it is rough, Karis' analytic
/// environment BRDF, the light bounced inside rough metal, and the diffuse light. `ns`: the normal
/// it mirrors along (bent on brushed metal), `n` the one its diffuse light comes to.
static float3 dui_env_light(constant Frame& f, texture2d<float> env, texture2d<float> env_rough, sampler s, float3 n, float3 ns, float3 v, float3 albedo, float metal, float rough) {
    float2 ab = dui_env_ab(ns, v, rough);
    float3 f0 = mix(float3(0.04), albedo, metal);
    float3 single = f0 * ab.x + ab.y;
    float ems = 1.0 - (ab.x + ab.y);
    float3 favg = f0 + (1.0 - f0) * 0.047619;
    float3 multi = single * favg / (1.0 - ems * favg) * ems;
    float3 diffuse = dui_env_diffuse(f, n);
    float3 mirrored = dui_env_mirror(f, env, env_rough, s, ns, v, rough);
    float3 all_ = single + multi;
    return mirrored * single + multi * diffuse + albedo * (1.0 - metal) * (1.0 - max(max(all_.r, all_.g), all_.b)) * diffuse;
}

/// The direction brushed metal is drawn along (glTF KHR_materials_anisotropy), as GL's
/// `dui_aniso_dir`: the file's tangents, else the texture's u along the surface, else around the
/// up axis; turned by the material's rotation (`aniso.yz`).
static float3 dui_aniso_dir(float3 n, float4 tan, float3 pos, float2 uv, float4 aniso) {
    float3 t;
    if (tan.w != 0.0) t = tan.xyz;
    else {
        float3 dp1 = dfdx(pos), dp2 = dfdy(pos);
        float2 duv1 = dfdx(uv), duv2 = dfdy(uv);
        t = cross(dp2, n) * duv1.x + cross(n, dp1) * duv2.x;
    }
    t -= n * dot(n, t);
    if (dot(t, t) < 1e-12) t = cross(abs(n.y) < 0.99 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0), n);
    t = normalize(t);
    return t * aniso.y + cross(n, t) * aniso.z;
}

/// The normal an anisotropic surface mirrors along, as GL's `dui_aniso_bent` (three.js).
static float3 dui_aniso_bent(float3 n, float3 v, float3 dir, float rough, float strength) {
    float3 across = cross(n, dir);
    float3 bent = normalize(cross(cross(across, v), across));
    float k = 1.0 - strength * (1.0 - rough);
    return normalize(mix(bent, n, k * k * k * k));
}

/// The floor under a control's objects that shows only their shadows: field-space corners in.
struct GroundOut {
    float4 position [[position]];
    float3 field;
};

vertex GroundOut ground_vs(uint vid [[vertex_id]],
                           constant packed_float3* corners [[buffer(0)]],
                           constant Frame& f [[buffer(6)]],
                           constant float4x4& to_world [[buffer(7)]]) {
    GroundOut out;
    out.field = float3(corners[vid]);
    float4 p = f.view_proj * (to_world * float4(out.field, 1.0));
    p.z = 0.5 * (p.z + p.w);
    out.position = p;
    return out;
}

/// Black, as dark as the shadow there.
fragment FsOut ground_fs(GroundOut in [[stage_in]],
                          constant Frame& f [[buffer(0)]],
                          constant float& darkness [[buffer(1)]],
                          depth2d<float> shadow0 [[texture(28)]],
                          depth2d<float> shadow1 [[texture(29)]],
                          sampler shadow_smp [[sampler(2)]]) {
    float k = 1.0;
    if (f.shadow_light.z > 0) k = min(k, dui_shadow_map(f, shadow0, shadow_smp, 0, in.field, float3(0.0, 0.0, 1.0)));
    if (f.shadow_light.z > 1) k = min(k, dui_shadow_map(f, shadow1, shadow_smp, 1, in.field, float3(0.0, 0.0, 1.0)));
    FsOut out;
    out.color = float4(0.0, 0.0, 0.0, (1.0 - k) * darkness);
    // The floor shows the shadows and moves with nothing: it writes no velocity, so a moving
    // surface behind it does not smear over it.
    if (dui_velocity) { out.velocity = float4(0.0); }
    return out;
}

/// Blob shadows (`Blobs`): each corner places itself on the ground and gives its disc's darkness.
struct BlobOut {
    float4 position [[position]];
    float2 d;
    float dark;
};

vertex BlobOut blob_vs(uint vid [[vertex_id]],
                       const device packed_float3* corners [[buffer(0)]],
                       constant float& z [[buffer(5)]],
                       constant Frame& f [[buffer(6)]],
                       constant float4x4& to_world [[buffer(7)]]) {
    float3 a = float3(corners[vid]);
    float c = floor(a.z);
    BlobOut out;
    out.d = float2(fmod(c, 2.0) * 2.0 - 1.0, step(1.5, c) * 2.0 - 1.0);
    out.dark = fract(a.z) / 0.999;
    float4 p = f.view_proj * (to_world * float4(a.xy, z, 1.0));
    p.z = 0.5 * (p.z + p.w);
    out.position = p;
    return out;
}

fragment FsOut blob_fs(BlobOut in [[stage_in]]) {
    float k = 1.0 - smoothstep(0.4, 1.0, length(in.d));
    FsOut out;
    out.color = float4(0.0, 0.0, 0.0, k * in.dark);
    if (dui_velocity) { out.velocity = float4(0.0); }
    return out;
}

/// The environment behind everything (GL's env_background): drawn first, at the far end of the
/// depth range, one strip over the whole target.
struct EnvOut {
    float4 position [[position]];
    float2 ndc;
};

vertex EnvOut env_vs(uint vid [[vertex_id]]) {
    EnvOut out;
    out.ndc = float2((vid & 1) != 0 ? 1.0 : -1.0, (vid & 2) != 0 ? 1.0 : -1.0);
    // GL's depth 0.9999 in Metal's 0..1.
    out.position = float4(out.ndc, 0.99995, 1.0);
    return out;
}

fragment FsOut env_fs(EnvOut in [[stage_in]],
                      constant Frame& f [[buffer(0)]],
                      constant float4x4& inverse [[buffer(1)]],
                      texture2d<float> env [[texture(22)]],
                      sampler env_smp [[sampler(3)]]) {
    float4 a = inverse * float4(in.ndc, -1.0, 1.0);
    float4 b = inverse * float4(in.ndc, 1.0, 1.0);
    float3 d = normalize(b.xyz / b.w - a.xyz / a.w);
    float3 c = env.sample(env_smp, dui_env_uv(dui_env_dir(f, d)), level(0.0)).rgb * f.env_look.x;
    FsOut out;
    out.color = f.hdr != 0 ? float4(c, 1.0) : float4(pow(dui_tone(f, c), float3(1.0 / 2.2)), 1.0);
    if (dui_velocity) { out.velocity = float4(0.0); }
    return out;
}

//DUI_SLOTS

vertex VOut vs(uint vid [[vertex_id]],
               uint iid [[instance_id]],
               const device packed_float3* positions [[buffer(0)]],
               const device packed_float3* normals [[buffer(1)]],
               const device float2* uvs [[buffer(2)]],
               const device float4* joints [[buffer(3)]],
               const device float4* weights [[buffer(4)]],
               const device packed_float3* outline_normals [[buffer(5)]],
               constant Frame& f [[buffer(6)]],
               constant Object& o [[buffer(7)]],
               constant float4x4* joint_matrices [[buffer(8)]],
               const device float4* tangents [[buffer(10)]],
               const device Row* rows [[buffer(11)]],
               const device float4* morph_data [[buffer(14), function_constant(dui_morph)]],
               constant Morph& morph [[buffer(15), function_constant(dui_morph)]],
               const device float4* colors [[buffer(12), function_constant(dui_extra)]],
               const device float4* uvs_nm [[buffer(13), function_constant(dui_extra)]],
               const device float4* uvs_ea [[buffer(16), function_constant(dui_extra)]]
               DUI_VS_ARGS) {
    Row r = rows[iid];
    // The object's field space: the turn all of the draw's objects share, its own place.
    float4x4 field = o.field;
    field[3] = float4(r.field_w.xyz, 1.0);
    float3 dui_p = float3(positions[vid]);
    float3 dui_n = float3(normals[vid]);
    float4 tangent = tangents[vid];
    float3 dui_o = float3(outline_normals[vid]);
    if (dui_morph) {
        // Each shape's change of position, normal and tangent, three texels per vertex and shape.
        for (int j = 0; j < morph.count; ++j) {
            int idx = 3 * (int(vid) * morph.count + j);
            float weight = morph.weights[j / 4][j % 4];
            dui_p += weight * morph_data[idx].xyz;
            float3 normal_delta = weight * morph_data[idx + 1].xyz;
            dui_n += normal_delta;
            dui_o += normal_delta;
            tangent.xyz += weight * morph_data[idx + 2].xyz;
        }
    }
#ifdef DUI_MOVEMENT
    // A movement slot's 3D inputs: the vertex in the model's own units, before skinning.
    DuiCtx dui = DUI_CTX(dui_p, dui_n, float3(0.0), float3(0.0), float3(0.0));
    dui_p += dui.dui_movement(uvs[vid] * f.shader_size).xyz;
#endif
    float4x4 skin = float4x4(float4(1, 0, 0, 0), float4(0, 1, 0, 0), float4(0, 0, 1, 0), float4(0, 0, 0, 1));
    if (o.skinned != 0) {
        float4 j = joints[vid];
        float4 w = weights[vid];
        skin = w.x * joint_matrices[int(j.x)] + w.y * joint_matrices[int(j.y)]
             + w.z * joint_matrices[int(j.z)] + w.w * joint_matrices[int(j.w)];
    }
    float4x4 m = r.model * skin;
    float3x3 m3 = float3x3(m[0].xyz, m[1].xyz, m[2].xyz);
    VOut out;
    out.nrm = m3 * dui_n;
    out.tan = float4(m3 * tangent.xyz, tangent.w);
    out.uv = uvs[vid];
    if (dui_extra) {
        out.color = colors[vid];
        out.uv_nm = uvs_nm[vid];
        out.uv_ea = uvs_ea[vid];
    }
    float4 world = m * float4(dui_p, 1.0);
    out.pos = world.xyz;
    out.shadow_pos = (field * world).xyz;
    float4 p = f.view_proj * world;
    if (f.pick == 3) {
        // A shadow map: the point in field space, seen from the light (`view_proj` there).
        p = f.view_proj * (field * world);
    } else if (f.outline > 0.0) {
        // The outline pass: the back faces pushed out along their smoothed normals, a fixed
        // number of pixels on screen, a little behind.
        float4 n = f.view_proj * float4(m3 * dui_o, 0.0);
        float2 dir = normalize(n.xy + float2(1e-6));
        p.xy += dir * f.outline * 2.0 / f.viewport * p.w;
        p.z += 0.002 * p.w;
    }
    p.z = 0.5 * (p.z + p.w);
    out.position = p;
    out.clip = p;
    // Where the same point was last frame: the node's pose and the camera as they were. A skinned
    // mesh is given the camera move only, as on GL; a node that has just appeared is given none,
    // so it does not smear in from nowhere.
    float4 was = (r.field_w.w != 0.0 ? r.before * skin : m) * float4(dui_p, 1.0);
    out.icolor = r.color;
    out.ifield = r.field_w.xyz;
    float4 b = f.before_vp * was;
    b.z = 0.5 * (b.z + b.w);
    out.before = b;
    return out;
}

/// The fragment's colour, and with a second target what the GL path writes into `o_velocity`:
/// the screen move since the frame before in uv units, the depth, or both. A blended surface
/// writes nothing there (zero, blended away), so what is behind it stays.
static FsOut dui_out(constant Frame& f, VOut in, float4 color) {
    FsOut out;
    out.color = color * dui_mirror(f, in.pos);
    if (dui_velocity) {
        int mode = dui_blend ? 0 : f.velocity;
        float2 move = (in.clip.xy / in.clip.w - in.before.xy / in.before.w) * 0.5;
        // 1 - z in two half floats: the value cut to 8 bits, and what was cut times 256 over it.
        // Cut in the float's own bits (8 of its mantissa bits are exact in a half): the slots'
        // prelude maps `half` to float, so no half type may be spelled here.
        float far = 1.0 - in.position.z;
        float far_hi = as_type<float>(as_type<uint>(far) & 0xFFFF8000u);
        float2 depth = float2(far_hi, far_hi > 0.0 ? (far - far_hi) / far_hi * 256.0 : 0.0);
        out.velocity = mode == 0 ? float4(0.0) : mode == 1 ? float4(move, 0.0, 1.0) : mode == 2 ? float4(depth, 0.0, 1.0) : float4(move, depth);
    }
    return out;
}

fragment FsOut fs(VOut in [[stage_in]],
                   bool front [[front_facing]],
                   constant Frame& f [[buffer(0)]],
                   constant Object& o [[buffer(1)]],
                   texture2d<float> image [[texture(0)]],
                   sampler smp [[sampler(0)]],
                   texture2d<float> normal_map [[texture(24)]],
                   texture2d<float> mr_map [[texture(25)]],
                   texture2d<float> emissive_map [[texture(26)]],
                   texture2d<float> occlusion_map [[texture(27)]],
                   depth2d<float> shadow0 [[texture(28)]],
                   depth2d<float> shadow1 [[texture(29)]],
                   sampler shadow_smp [[sampler(2)]],
                   texture2d<float> env [[texture(22)]],
                   texture2d<float> env_rough [[texture(23)]],
                   sampler env_smp [[sampler(3)]],
                   texture2d<float> behind [[texture(30), function_constant(dui_glass)]],
                   sampler behind_smp [[sampler(4), function_constant(dui_glass)]]
                   DUI_FS_ARGS) {
    // The mirror floor's pass: what lies below the floor is not reflected.
    if (f.mirror_fade.x > 0.0 && dot(f.mirror.xyz, in.pos) + f.mirror.w < 0.0) discard_fragment();
    if (f.outline_pass != 0) { return dui_out(f, in, float4(f.outline_color.rgb * f.outline_color.a, f.outline_color.a)); }
    float3 n = normalize(front ? in.nrm : -in.nrm);
    // The lacquer lies on the surface as built: the normal maps and the normal slot stay under it.
    float3 dui_coat_n = n;
    float4x4 field = o.field;
    field[3] = float4(in.ifield, 1.0);
    float3x3 f3 = float3x3(field[0].xyz, field[1].xyz, field[2].xyz);
#ifdef DUI_SLOTS
    // The slots' 3D inputs, in the lights' space (lights::LIGHTS_SKSL): the surface point, its
    // normal facing the viewer and the direction toward the viewer.
    float3 dui_ip = (field * float4(in.pos, 1.0)).xyz;
    float3 dui_in = normalize(f3 * n);
    float3 dui_iv = normalize(f.eye.w > 0.5 ? (field * float4(f.eye.xyz, 1.0)).xyz - dui_ip : f3 * f.eye.xyz);
    // The normal the app lights' shadows are read along (`lightShadow`), as the GL path's.
    DuiCtx dui = DUI_CTX(dui_ip, dui_in, dui_iv, normalize(f3 * in.nrm), in.shadow_pos);
#endif
#ifdef DUI_COLOR
    // The slot's color (premultiplied sRGB, as Skia's) in place of the material's.
    float4 dui_c = dui.dui_color(in.uv * f.shader_size);
    float4 c = float4(pow(dui_c.rgb / max(dui_c.a, 1e-5), float3(2.2)), dui_c.a);
#else
    float4 c = in.icolor;
    if (dui_extra) c *= in.color;
    // glTF colors are linear; textures are sRGB: light in linear, show in sRGB.
    if (o.textured != 0) { float4 t = image.sample(smp, in.uv); c *= float4(pow(t.rgb, float3(2.2)), t.a); }
#endif
#ifdef DUI_ALPHA
    c.a *= dui.dui_alpha(in.uv * f.shader_size).a;
#endif
#ifdef DUI_CUT
    if (c.a < o.cut) discard_fragment();
#endif
    // A shadow map keeps only the depth.
    if (f.pick == 3) { return dui_out(f, in, float4(0.0)); }
    // A pick (one pixel under a tap), two passes: the surface (its id, signed as the normal's z),
    // the texture coordinate and the normal's x; then the point and the normal's y.
    if (f.pick > 0) {
        return dui_out(f, in, f.pick == 1 ? float4(n.z < 0.0 ? -o.pick_id : o.pick_id, in.uv, n.x) : float4(in.pos, n.y));
    }
    float rough = o.rough;
    float metal = o.metal;
    float ao = 1.0;
    // glTF KHR_materials_unlit (map bit 16): the color as it is, toned and fogged as the rest.
    bool dui_unlit = (o.maps & 16) != 0;
    float3 glow = dui_unlit ? float3(0.0) : o.emissive.rgb;
    // Bit 32: the maps read their own texture points.
    float4 uv_nm = in.uv.xyxy, uv_ea = in.uv.xyxy;
    if (dui_extra && (o.maps & 32) != 0) { uv_nm = in.uv_nm; uv_ea = in.uv_ea; }
    if ((o.maps & 1) != 0) n = dui_normal_map(n, normal_map.sample(smp, uv_nm.xy).rgb, o.normal_scale, in.tan, in.pos, uv_nm.xy);
    if ((o.maps & 2) != 0) { float4 mr = mr_map.sample(smp, uv_nm.zw); rough *= mr.g; metal *= mr.b; }
    if ((o.maps & 4) != 0) glow *= pow(emissive_map.sample(smp, uv_ea.xy).rgb, float3(2.2));
    if ((o.maps & 8) != 0) ao = 1.0 + o.occlusion_strength * (occlusion_map.sample(smp, uv_ea.zw).r - 1.0);
#ifdef DUI_NORMAL
    n = dui_perturb(n, dui.dui_normal(in.uv * f.shader_size).rgb, in.pos, in.uv);
#endif
    float3 dui_view = f.eye.w > 0.5 ? normalize(f.eye.xyz - in.pos) : normalize(f.eye.xyz);
    float3 dui_aniso = float3(0.0);
    float3 ns = n;
    bool dui_brushed = dui_finish && o.aniso.x > 0.0;
    if (dui_brushed) { dui_aniso = dui_aniso_dir(n, in.tan, in.pos, in.uv, o.aniso); ns = dui_aniso_bent(n, dui_view, dui_aniso, clamp(rough, 0.0, 1.0), o.aniso.x); }
    float3 light = f.light.xyz;
    float sun = max(dot(n, light), 0.0);
    if (f.shadow_light.z > 0 && !dui_unlit) sun *= dui_light_shadow(f, shadow0, shadow1, shadow_smp, -1, in.shadow_pos, normalize(f3 * dui_coat_n));
    float sky = 0.5 + 0.5 * n.y;
    float3 lit;
#ifdef DUI_LIGHTS
    // The app's lights (lights::LIGHTS_SKSL), in their own space.
    float3 dui_fp = (field * float4(in.pos, 1.0)).xyz;
    float3 dui_fn = normalize(f3 * n);
    float3 dui_eye = normalize(f.eye.w > 0.5 ? (field * float4(f.eye.xyz, 1.0)).xyz - dui_fp : f3 * f.eye.xyz);
    if (dui_unlit || f.look == 2) lit = c.rgb;
    else if (f.look == 1) lit = dui.lightToon(dui_fp, dui_fn, c.rgb);
    else {
        // Metal lights little by diffuse light; smooth surfaces mirror the app's sky.
        lit = dui.lightSurface(dui_fp, dui_fn, dui_eye, c.rgb * (1.0 - 0.8 * metal), rough);
        if (f.env_on != 0) {
            // The environment in place of the sky: its light from all around, what it mirrors.
            float3 v = f.eye.w > 0.5 ? normalize(f.eye.xyz - in.pos) : normalize(f.eye.xyz);
            lit += dui_env_light(f, env, env_rough, env_smp, n, ns, v, c.rgb, metal, rough) * ao;
        } else {
            float3 dui_r = reflect(-dui_eye, normalize(f3 * ns));
            lit += dui_reflect(mix(float3(dui.u.iSkyBottom), float3(dui.u.iSkyTop), 0.5 + 0.5 * dui_r.z), dot(dui_fn, dui_eye), c.rgb, metal, rough) * ao;
        }
    }
#else
    if (dui_unlit || f.look == 2) {
        lit = c.rgb;
    } else if (f.look == 1) {
        lit = c.rgb * (sun > 0.35 ? 1.0 : 0.62);
    } else if (f.env_on != 0) {
        // The environment alone lights it, as three.js with `scene.environment` and no lights.
        float3 v = f.eye.w > 0.5 ? normalize(f.eye.xyz - in.pos) : normalize(f.eye.xyz);
        lit = dui_env_light(f, env, env_rough, env_smp, n, ns, v, c.rgb, metal, rough) * ao;
    } else {
        // A key light, a soft fill from the other side, the sky; a highlight as glossy as the
        // material is smooth. Metal: little diffuse light, the sky and the highlight in its own color.
        float fill = max(dot(n, normalize(float3(-light.x, 0.3, -light.z))), 0.0);
        lit = c.rgb * ((0.24 + 0.20 * sky) * ao + mix(0.68 * sun + 0.22 * fill, 0.2 * sun, metal));
        float gloss = 1.0 - clamp(rough, 0.0, 1.0);
        float3 v = f.eye.w > 0.5 ? normalize(f.eye.xyz - in.pos) : normalize(f.eye.xyz);
        if (gloss > 0.01 && sun > 0.0) {
            float3 h = normalize(light + v);
            float e = mix(6.0, 90.0, gloss * gloss);
            float s;
            if (dui_brushed) {
                // Brushed (Ashikhmin-Shirley): the highlight stretched across the brushing.
                float ht = dot(h, dui_aniso), hb = dot(h, cross(n, dui_aniso)), hn = max(dot(n, h), 0.0);
                float et = e * (1.0 - 0.95 * o.aniso.x);
                s = pow(hn, (et * ht * ht + e * hb * hb) / max(1.0 - hn * hn, 1e-4));
            } else s = pow(max(dot(n, h), 0.0), e);
            lit += mix(float3(1.0), c.rgb, metal) * ((0.55 + 0.45 * metal) * gloss * gloss * s);
        }
        // Smooth surfaces mirror a neutral sky: ground below, light above.
        float3 r = reflect(-v, ns);
        lit += dui_reflect(mix(float3(0.16), float3(0.62, 0.66, 0.72), 0.5 + 0.5 * r.y), dot(ns, v), c.rgb, metal, rough) * ao;
    }
#endif
    if (dui_finish && o.coat.x > 0.0 && !dui_unlit && f.look == 0) {
        // The lacquer (glTF KHR_materials_clearcoat, as GL and three.js' MeshPhysicalMaterial): it
        // mirrors as glass does (4% head-on), the surface under it gets what the lacquer lets through.
        float3 v = dui_view;
        float cr = clamp(o.coat.y, 0.0, 1.0);
        float nv = clamp(dot(dui_coat_n, v), 0.0, 1.0);
        float fc = o.coat.x * (0.04 + 0.96 * pow(1.0 - nv, 5.0));
        float3 coat;
        if (f.env_on != 0) {
            float2 ab = dui_env_ab(dui_coat_n, v, cr);
            coat = dui_env_mirror(f, env, env_rough, env_smp, dui_coat_n, v, cr) * (0.04 * ab.x + ab.y) * ao;
        } else {
            float3 r = reflect(-v, dui_coat_n);
            coat = dui_reflect(mix(float3(0.16), float3(0.62, 0.66, 0.72), 0.5 + 0.5 * r.y), nv, float3(1.0), 0.0, cr) * ao;
            float g = 1.0 - cr;
            float key = max(dot(dui_coat_n, light), 0.0);
            if (g > 0.01 && key > 0.0) coat += float3(0.55 * g * g * key * pow(max(dot(dui_coat_n, normalize(light + v)), 0.0), mix(6.0, 90.0, g * g)));
        }
        lit = lit * (1.0 - fc) + coat * o.coat.x;
    }
    if (dui_glass && o.trans.x > 0.0 && !dui_unlit && f.look == 0) {
        // Seen through, as main_fs.glsl: what is behind, where the refracted ray comes out, blurred
        // as the surface is rough; the surface's color tints it and the glass mirrors on top.
        float3 v = dui_view;
        float3 r = refract(-v, n, 1.0 / max(o.trans.y, 1.0));
        float4 out_ = f.view_proj * float4(in.pos + r * o.trans.z, 1.0);
        // Metal's texture rows run down where GL's run up.
        float2 uv = clamp(float2(0.5, -0.5) * out_.xy / max(out_.w, 1e-4) + 0.5, 0.0, 1.0);
        // The frame is premultiplied: where nothing is drawn behind (alpha 0) the page shows through.
        float4 behind_p = behind.sample(behind_smp, uv, level(clamp(rough, 0.0, 1.0) * 6.0));
        float3 seen = behind_p.rgb / max(behind_p.a, 1e-4);
        if (f.hdr == 0) seen = pow(seen, float3(2.2));
        float nv = clamp(dot(n, v), 0.0, 1.0);
        float fr = 0.04 + 0.96 * pow(1.0 - nv, 5.0);
        float t = o.trans.x * (1.0 - fr);
        float3 shine;
        if (f.env_on != 0) {
            float2 ab = dui_env_ab(n, v, rough);
            shine = dui_env_mirror(f, env, env_rough, env_smp, n, v, rough) * (0.04 * ab.x + ab.y);
        } else {
            float3 rr = reflect(-v, n);
            shine = dui_reflect(mix(float3(0.16), float3(0.62, 0.66, 0.72), 0.5 + 0.5 * rr.y), nv, float3(1.0), 0.0, rough);
        }
        float a0 = c.a;
        float3 sum = seen * behind_p.a * c.rgb * t + lit * a0 * (1.0 - t) + shine * o.trans.x;
        float a = t * behind_p.a + (1.0 - t) * a0;
        a += min(dot(shine, float3(0.2126, 0.7152, 0.0722)) * o.trans.x, 1.0) * (1.0 - a);
        c.a = clamp(a, 0.0, 1.0);
        lit = sum / max(c.a, 1e-4);
    }
    lit = f.hdr != 0 ? lit + glow : dui_tone(f, lit + glow);
    if (f.fog != 0 && f.eye.w > 0.5) {
        // Distance fog, after tone mapping as three.js: 1 linear (near, far), 2 exp2 (density).
        float d = length(f.eye.xyz - in.pos);
        float k = f.fog == 1 ? clamp((d - f.fog_range.x) / max(f.fog_range.y - f.fog_range.x, 1e-4), 0.0, 1.0)
                             : 1.0 - exp(-f.fog_range.x * f.fog_range.x * d * d);
        lit = mix(lit, f.fog_color.rgb, k);
    }
#ifdef DUI_GLOW
    float4 dui_g = dui.dui_glow(in.uv * f.shader_size);
    // In the half-float frame the glow slot's color is linear too, and nothing is clamped to one:
    // light brighter than white is what the bloom chain looks for.
    if (f.hdr != 0) { return dui_out(f, in, float4((lit + pow(max(dui_g.rgb, 0.0), float3(2.2))) * c.a, c.a)); }
    return dui_out(f, in, float4(min(pow(lit, float3(1.0 / 2.2)) + dui_g.rgb, float3(1.0)) * c.a, c.a));
#else
    if (f.hdr != 0) { return dui_out(f, in, float4(lit * c.a, c.a)); }
    return dui_out(f, in, float4(pow(lit, float3(1.0 / 2.2)) * c.a, c.a));
#endif
}
"#;

/// SkSL's names in MSL, for the slots: their text compiles as written. MSL already spells SkSL's
/// types (`float2`, `float3x3`, `int2`) and has `saturate`, so only `half` needs mapping — to full
/// float, as the GL path does, which is also what keeps the two paths' pixels the same. The four
/// functions below are the ones SkSL has and MSL does not; `mod` is GLSL's, not C's `fmod`, which
/// differs for negative values.
const MSL_PRELUDE: &str = r#"
#define half float
#define half2 float2
#define half3 float3
#define half4 float4
#define half2x2 float2x2
#define half3x3 float3x3
#define half4x4 float4x4
static inline float  mod(float x, float y)   { return x - y * floor(x / y); }
static inline float2 mod(float2 x, float2 y) { return x - y * floor(x / y); }
static inline float3 mod(float3 x, float3 y) { return x - y * floor(x / y); }
static inline float4 mod(float4 x, float4 y) { return x - y * floor(x / y); }
static inline float2 mod(float2 x, float y)  { return x - y * floor(x / y); }
static inline float3 mod(float3 x, float y)  { return x - y * floor(x / y); }
static inline float4 mod(float4 x, float y)  { return x - y * floor(x / y); }
static inline float  inversesqrt(float x)    { return rsqrt(x); }
static inline float2 inversesqrt(float2 x)   { return rsqrt(x); }
static inline float3 inversesqrt(float3 x)   { return rsqrt(x); }
static inline float4 inversesqrt(float4 x)   { return rsqrt(x); }
static inline float  radians(float d)        { return d * (M_PI_F / 180.0); }
static inline float2 radians(float2 d)       { return d * (M_PI_F / 180.0); }
static inline float3 radians(float3 d)       { return d * (M_PI_F / 180.0); }
static inline float  degrees(float r)        { return r * (180.0 / M_PI_F); }
static inline float  atan(float y, float x)  { return atan2(y, x); }
"#;

/// `child.eval(p)` of a slot: p in the image's pixels, y down, clamped to its edge, linear,
/// premultiplied, as the GL path's `dui_eval`.
const MSL_EVAL: &str = r#"
    float4 dui_eval(texture2d<float> s, float2 p) const {
        float2 size = max(float2(s.get_width(), s.get_height()), float2(1.0));
        float4 t = s.sample(dui_child_sampler, clamp(p, float2(0.5), size - 0.5) / size);
        return float4(t.rgb * t.a, t.a);
    }
"#;

/// GLSL numbers the texts a shader was built from, so `#line 1 2` means "line 1 of the second
/// text" and a slot's compile errors carry its own line numbers. MSL takes a C `#line`, whose
/// second word is a file name in quotes, so the number becomes a name here; the lines a slot's
/// author wrote still come back in the compiler's messages.
fn msl_lines(code: &str) -> String {
    code.lines()
        .map(|line| match line.trim_start().strip_prefix("#line ") {
            Some(rest) => match rest.trim().split_once(char::is_whitespace) {
                Some((at, text)) => format!("#line {at} \"slot {}\"\n", text.trim()),
                None => format!("{line}\n"),
            },
            None => format!("{line}\n"),
        })
        .collect()
}

/// The shaders for these slots, and where their uniforms and children go.
///
/// MSL has no global uniforms, so a slot's text cannot read `iTime` where it stands: the uniforms
/// go in a `DuiU` buffer, the children and the 3D inputs are members of a `DuiCtx`, every slot
/// function is a member of it too, and a `#define` per name points each one at its place (the same
/// shape Skia's own Metal backend uses). The `#define`s are closed again right after the struct, or
/// they would rewrite `u.…` in the entry points below them.
fn slot_sources(slots: &Slots) -> (String, SlotLayout) {
    let fs_slots = [Slot::Color, Slot::Alpha, Slot::Normal, Slot::Glow];
    let text = |slot: Slot| slots.get(slot).map(|s| (slot, &**s));
    let mut decls = Vec::new();
    let movement = text(Slot::Movement);
    let vs_code: String = movement.iter().map(|(slot, sksl)| msl_lines(&shaders::slot_code(*slot, sksl, &mut decls))).collect();
    let mut fs_code: String = fs_slots.iter().filter_map(|&s| text(s)).map(|(slot, sksl)| msl_lines(&shaders::slot_code(slot, sksl, &mut decls))).collect();
    if slots.1 {
        // The library's shadow hook (1 in 2D) reads this surface's shadow maps, as on GL. Here a slot can
        // reach it (one struct holds both), so a point beside the surface keeps its own shadow.
        let lib = drawnui::lights::LIGHTS_SKSL.replacen(
            drawnui::lights::LIGHT_SHADOW_SKSL,
            "float lightShadow(int i, float3 position) { return dui_light_shadow(dui_f, dui_s0, dui_s1, dui_ss, i, dui_sp + (position - iPosition), dui_sn); }",
            1,
        );
        fs_code.push_str(&msl_lines(&shaders::library_code(&lib, &mut decls)));
    }
    let mut seen = std::collections::HashSet::new();
    decls.retain(|d| seen.insert(d.name.clone()));
    let u = shaders::msl_uniforms(&decls);
    // The children in binding order: `iMaterialImage` last, as the GL path puts it on the unit
    // after the given images.
    let mut children: Vec<String> = decls.iter().filter(|d| d.ty == "shader" && d.name != "iMaterialImage").map(|d| d.name.clone()).collect();
    if decls.iter().any(|d| d.ty == "shader" && d.name == "iMaterialImage") {
        children.push("iMaterialImage".to_string());
    }

    let mut insert = String::new();
    for &(slot, _) in fs_slots.iter().filter_map(|&s| text(s)).collect::<Vec<_>>().iter() {
        insert.push_str(&format!("#define DUI_{}\n", slot.name().to_uppercase()));
    }
    if movement.is_some() {
        insert.push_str("#define DUI_MOVEMENT\n");
    }
    if slots.1 {
        insert.push_str("#define DUI_LIGHTS\n");
    }
    if slots.2 {
        insert.push_str("#define DUI_CUT\n");
    }
    // The fragment stage builds a context when anything in it draws through the slots.
    let fs_used = fs_slots.iter().any(|&s| text(s).is_some()) || slots.1;
    if fs_used {
        insert.push_str("#define DUI_SLOTS\n");
    }
    insert.push_str(MSL_PRELUDE);
    insert.push_str("struct DuiU {\n");
    insert.push_str(&u.fields);
    // A struct with no members is not MSL: an unused word keeps the buffer valid.
    if u.fields.is_empty() {
        insert.push_str("    float dui_unused;\n");
    }
    insert.push_str("};\n");
    insert.push_str(&u.defines);
    insert.push_str("struct DuiCtx {\n    constant DuiU& u;\n    constant Object& o;\n    constant Frame& dui_f;\n");
    for child in &children {
        insert.push_str(&format!("    texture2d<float> {child};\n"));
    }
    insert.push_str("    sampler dui_child_sampler;\n");
    // The shadow maps the lights' `lightShadow` reads, the normal and the point it reads them at (below).
    insert.push_str("    depth2d<float> dui_s0;\n    depth2d<float> dui_s1;\n    sampler dui_ss;\n");
    for input in shaders::INPUTS {
        insert.push_str(&format!("    float3 {input};\n"));
    }
    insert.push_str("    float3 dui_sn;\n    float3 dui_sp;\n");
    insert.push_str(MSL_EVAL);
    insert.push_str(&vs_code);
    insert.push_str(&fs_code);
    insert.push_str("};\n");
    insert.push_str(&u.undefs);
    // How the entry points take them, and how a slot's context is built.
    let args = |buffer: usize, vertex: bool| {
        let mut args = format!(", constant DuiU& u [[buffer({buffer})]]");
        for (i, child) in children.iter().enumerate() {
            args.push_str(&format!(", texture2d<float> dui_{i} [[texture({})]]", i + 1));
            let _ = child;
        }
        args.push_str(&format!(", sampler dui_smp [[sampler({CHILD_SAMPLER})]]"));
        // The fragment stage takes the shadow maps anyway; the vertex stage only for the context.
        if vertex {
            args.push_str(&format!(
                ", depth2d<float> shadow0 [[texture({SHADOW_TEXTURE})]], depth2d<float> shadow1 [[texture({})]], sampler shadow_smp [[sampler({SHADOW_SAMPLER})]]",
                SHADOW_TEXTURE + 1
            ));
        }
        args
    };
    insert.push_str("#undef DUI_VS_ARGS\n#undef DUI_FS_ARGS\n");
    insert.push_str(&format!("#define DUI_VS_ARGS {}\n", args(VERTEX_SLOT_UNIFORMS, true)));
    insert.push_str(&format!("#define DUI_FS_ARGS {}\n", args(FRAGMENT_SLOT_UNIFORMS, false)));
    let built: String = (0..children.len()).map(|i| format!("dui_{i}, ")).collect();
    insert.push_str(&format!("#define DUI_CTX(p, n, v, sn, sp) DuiCtx{{u, o, f, {built}dui_smp, shadow0, shadow1, shadow_smp, p, n, v, sn, sp}}\n"));
    let layout = SlotLayout {
        bindings: u.bindings,
        size: u.size,
        children,
        blend: slots.get(Slot::Alpha).is_some(),
        vertex: movement.is_some(),
    };
    (SHADERS.replacen("//DUI_SLOTS\n", &insert, 1), layout)
}

/// `Frame` of the shaders: what every object of a pass shares.
#[repr(C)]
#[derive(Clone, Copy)]
struct Frame {
    view_proj: [f32; 16],
    shadow_vp: [[f32; 16]; 2],
    eye: [f32; 4],
    light: [f32; 4],
    outline_color: [f32; 4],
    fog_color: [f32; 4],
    shadow: [f32; 4],
    shadow_light: [i32; 4],
    viewport: [f32; 2],
    shader_size: [f32; 2],
    fog_range: [f32; 2],
    outline: f32,
    exposure: f32,
    look: i32,
    outline_pass: i32,
    pick: i32,
    tone: i32,
    fog: i32,
    hdr: i32,
    velocity: i32,
    env_on: i32,
    /// 16-byte aligned in MSL: the ints before it end at 352, so it follows them directly.
    env_look: [f32; 4],
    env_sh: [[f32; 4]; 9],
    before_vp: [f32; 16],
    mirror: [f32; 4],
    mirror_fade: [f32; 4],
}

// The MSL structs' layout, member for member: a member at another offset reads the wrong bytes
// (a Frame padded 8 bytes too far read env_look's intensity as 0: environment scenes drew black).
const _: () = {
    assert!(std::mem::offset_of!(Frame, env_on) == 348);
    assert!(std::mem::offset_of!(Frame, env_look) == 352);
    assert!(std::mem::offset_of!(Frame, env_sh) == 368);
    assert!(std::mem::offset_of!(Frame, before_vp) == 512);
    assert!(std::mem::offset_of!(Frame, mirror) == 576);
    assert!(std::mem::size_of::<Frame>() == 608);
    assert!(std::mem::offset_of!(Object, emissive) == 192);
    assert!(std::mem::offset_of!(Object, before) == 240);
    assert!(std::mem::offset_of!(Object, coat) == 304);
    assert!(std::mem::size_of::<Object>() == 352);
};

/// `Object` of the shaders: one primitive's place and material.
#[repr(C)]
#[derive(Clone, Copy)]
struct Object {
    model: [f32; 16],
    field: [f32; 16],
    color: [f32; 4],
    mouse: [f32; 4],
    material_image_resolution: [f32; 2],
    rough: f32,
    pick_id: f32,
    skinned: i32,
    textured: i32,
    material: i32,
    cut: f32,
    emissive: [f32; 4],
    normal_scale: f32,
    metal: f32,
    occlusion_strength: f32,
    maps: i32,
    moved: i32,
    /// `before` is 16-byte aligned and `maps`/`moved` leave the struct at 228 bytes.
    _pad: [i32; 3],
    before: [f32; 16],
    coat: [f32; 4],
    aniso: [f32; 4],
    trans: [f32; 4],
}

/// Where a slot program's uniforms and children go, and what its surfaces need.
struct SlotLayout {
    /// The app's uniforms and the standard inputs, by their place in the uniform buffer.
    bindings: Vec<shaders::Binding>,
    /// The uniform buffer's size in bytes.
    size: usize,
    /// The `uniform shader` children in binding order (`iMaterialImage` last).
    children: Vec<String>,
    /// An alpha slot: drawn with the blended surfaces.
    blend: bool,
    /// A movement slot: the vertex stage takes the uniforms and the children too.
    vertex: bool,
}

type Device = ProtocolObject<dyn MTLDevice>;
type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;
type Pipeline = Retained<ProtocolObject<dyn MTLRenderPipelineState>>;
type Encoder = Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>;

/// Things made once per key and kept, here or on the worker: a frame asks for them (`soon`) and
/// does without until they are there.
struct Made<K, V> {
    made: Mutex<HashMap<K, V>>,
    asked: Mutex<std::collections::HashSet<K>>,
}

impl<K: Clone + Eq + std::hash::Hash + Send + 'static, V: Clone + Send + 'static> Made<K, V> {
    fn new() -> Arc<Self> {
        Arc::new(Made { made: Mutex::new(HashMap::new()), asked: Mutex::default() })
    }

    fn get(&self, key: &K) -> Option<V> {
        self.made.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned()
    }

    fn put(&self, key: K, value: V) {
        self.made.lock().unwrap_or_else(|e| e.into_inner()).insert(key, value);
    }

    /// It is there; if not, the worker makes it (asked once).
    fn soon(self: &Arc<Self>, key: K, make: impl FnOnce() -> V + Send + 'static) -> bool {
        if self.made.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&key) {
            return true;
        }
        if self.asked.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone()) {
            let me = self.clone();
            on_worker(move || {
                let value = make();
                me.put(key, value);
            });
        }
        false
    }
}

/// The compiled shaders: the library, and the pipelines made from it as each sample count is
/// first asked for.
struct Program {
    device: Retained<Device>,
    pipelines: Pipelines,
    /// The shadow floor's, the blob shadows' and the environment's pipelines (blended, no depth writes).
    floors: Arc<Made<Floor, Option<Pipeline>>>,
}

/// A pipeline that draws on the ground or behind everything: its functions' name (`{name}_vs`,
/// `{name}_fs`), the samples, the frame's format, the second target, drawn under what is there, and
/// the shadow filter.
type Floor = (&'static str, usize, bool, u8, bool, u8);
/// A surface's pipeline: samples, half-float frame, second target, shadow filter, finish and what it
/// draws (`OPAQUE`...).
type PipelineKey = (usize, bool, u8, u8, u8, u8);

/// The pipelines of one shader source, each made when a frame first draws with it: a product page
/// with a dozen sources shows as soon as what it draws is there. A clone shares what is made.
#[derive(Clone)]
struct Pipelines {
    library: Retained<ProtocolObject<dyn MTLLibrary>>,
    /// The vertex function without variants, and its variants by `finish` bits 4 (`dui_morph`) and
    /// 8 (`dui_extra`), made once a surface needs one.
    vs: Retained<ProtocolObject<dyn MTLFunction>>,
    vs_variants: Arc<Made<u8, Retained<ProtocolObject<dyn MTLFunction>>>>,
    /// Per sample count, half-float frame, second target (`second_format`), shadow filter
    /// (`render::shadow_grid`), finish (`dui_finish`) and what it draws.
    made: Arc<Made<PipelineKey, Option<Pipeline>>>,
}

/// What a pipeline draws: an opaque or a blended surface of the frame, a pick, a shadow map (depth only).
const OPAQUE: u8 = 0;
const BLENDED: u8 = 1;
const PICK: u8 = 2;
const SHADOW: u8 = 3;
/// The depth format of the frames.
const DEPTH_FORMAT: MTLPixelFormat = MTLPixelFormat::Depth32Float;
/// The depth format of the shadow maps. Shadow edges are smooth only where the GPU filters the
/// comparison: every GPU does it in 16 bits, in 32 bits the Macs and the iPhones from A17 Pro on.
fn shadow_format(device: &Device) -> MTLPixelFormat {
    // `DRAWNUI_TEST_SHADOW16`: the tests on a newer GPU draw as an older one.
    if device.supports32BitFloatFiltering() && !(cfg!(test) && std::env::var_os("DRAWNUI_TEST_SHADOW16").is_some()) {
        MTLPixelFormat::Depth32Float
    } else {
        MTLPixelFormat::Depth16Unorm
    }
}
/// The pick target's format: the point and the normal as they are, not as 8-bit color.
const PICK_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA32Float;
/// The frame a control draws into with bloom or motion blur: light brighter than white is kept,
/// the last pass tone maps it down to `COLOR_FORMAT`.
const HDR_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA16Float;
/// What a control hands to Skia.
const COLOR_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA8Unorm;
/// Motion blur's second target: how far each pixel's surface moved since the frame before, in uv
/// units. Two half floats, as on Vulkan; ambient occlusion's depth alone takes the same, both
/// together four (`HDR_FORMAT`).
const VELOCITY_FORMAT: MTLPixelFormat = MTLPixelFormat::RG16Float;

/// The second target's format by kind: 1 two half floats, 2 four (`super::second_format`).
fn second_format(second: u8) -> MTLPixelFormat {
    if second == 2 { HDR_FORMAT } else { VELOCITY_FORMAT }
}

/// The fragment function with its constants: a second target, blended.
/// `finish`: 1 clear coat or brushed metal (`dui_finish`), 2 glass (`dui_glass`), or both.
fn specialised(library: &ProtocolObject<dyn MTLLibrary>, name: &str, second: bool, blend: bool, grid: u8, finish: u8) -> Option<Retained<ProtocolObject<dyn MTLFunction>>> {
    let constants = MTLFunctionConstantValues::new();
    let grid = grid.clamp(1, 4) as i32;
    let (coat, glass, extra) = (finish & 1 != 0, finish & 2 != 0, finish & 8 != 0);
    // SAFETY: two bools at indices 0 and 1, an int at 2, bools at 3, 4 and 6, as the shader declares them.
    unsafe {
        constants.setConstantValue_type_atIndex(NonNull::from(&second).cast(), MTLDataType::Bool, 0);
        constants.setConstantValue_type_atIndex(NonNull::from(&blend).cast(), MTLDataType::Bool, 1);
        constants.setConstantValue_type_atIndex(NonNull::from(&grid).cast(), MTLDataType::Int, 2);
        constants.setConstantValue_type_atIndex(NonNull::from(&coat).cast(), MTLDataType::Bool, 3);
        constants.setConstantValue_type_atIndex(NonNull::from(&glass).cast(), MTLDataType::Bool, 4);
        // The vertex variant's extra inputs (`dui_extra`), read by the fragment only in its pipelines.
        constants.setConstantValue_type_atIndex(NonNull::from(&extra).cast(), MTLDataType::Bool, 6);
    }
    library.newFunctionWithName_constantValues_error(&NSString::from_str(name), &constants).map_err(|e| fail!("SkiaModel3D fragment: {}", e.localizedDescription())).ok()
}

/// The vertex function with the variants of `finish` bits 4 (shapes, `dui_morph`) and 8 (vertex
/// colors and map points, `dui_extra`).
fn vertex(library: &ProtocolObject<dyn MTLLibrary>, bits: u8) -> Option<Retained<ProtocolObject<dyn MTLFunction>>> {
    let constants = MTLFunctionConstantValues::new();
    let (morph, extra) = (bits & 4 != 0, bits & 8 != 0);
    // SAFETY: bools at indices 5 and 6, as the shader declares them.
    unsafe {
        constants.setConstantValue_type_atIndex(NonNull::from(&morph).cast(), MTLDataType::Bool, 5);
        constants.setConstantValue_type_atIndex(NonNull::from(&extra).cast(), MTLDataType::Bool, 6);
    }
    library.newFunctionWithName_constantValues_error(&NSString::from_str("vs"), &constants).map_err(|e| fail!("SkiaModel3D vertex: {}", e.localizedDescription())).ok()
}

/// Blending as every blended surface draws, premultiplied.
/// `blend_over`, or with `under` drawn under what is there (only where it is not covered).
fn blend(a: &MTLRenderPipelineColorAttachmentDescriptor, under: bool) {
    blend_over(a);
    if under {
        a.setSourceRGBBlendFactor(MTLBlendFactor::OneMinusDestinationAlpha);
        a.setDestinationRGBBlendFactor(MTLBlendFactor::One);
        a.setSourceAlphaBlendFactor(MTLBlendFactor::OneMinusDestinationAlpha);
        a.setDestinationAlphaBlendFactor(MTLBlendFactor::One);
    }
}

fn blend_over(a: &MTLRenderPipelineColorAttachmentDescriptor) {
    a.setBlendingEnabled(true);
    a.setSourceRGBBlendFactor(MTLBlendFactor::One);
    a.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    a.setSourceAlphaBlendFactor(MTLBlendFactor::One);
    a.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
}

impl Pipelines {
    /// The source compiled; `Err` = what the compiler said, as the GL path hands back its log. Its
    /// pipelines are made as frames ask for them.
    fn new(device: &Device, source: &str) -> Result<Self, String> {
        let library = device.newLibraryWithSource_options_error(&NSString::from_str(source), None).map_err(|e| e.localizedDescription().to_string())?;
        let Some(vs) = vertex(&library, 0) else {
            return Err("the shaders have no vs".to_string());
        };
        Ok(Pipelines { library, vs, vs_variants: Made::new(), made: Made::new() })
    }

    /// The pipeline of this key, made and kept the first time it is asked for.
    fn make(&self, device: &Device, key: PipelineKey) -> Option<Pipeline> {
        if let Some(pipeline) = self.made.get(&key) {
            return pipeline;
        }
        let pipeline = self.build(device, key);
        self.made.put(key, pipeline.clone());
        pipeline
    }

    fn build(&self, device: &Device, (samples, hdr, second, grid, finish, draws): PipelineKey) -> Option<Pipeline> {
        if LOW.get() && WANTED.load(Ordering::Relaxed) {
            low_priority(false);
        }
        let blend = draws == BLENDED;
        // `dui_velocity` decides whether the fragment declares its second output at all and
        // `dui_blend` whether it writes it, so the function is specialised rather than the source
        // compiled again. The second target is written by the frame only: a pick and a shadow map
        // have one target of their own.
        let on = second != 0 && draws < PICK;
        let fs = specialised(&self.library, "fs", on, blend, grid, finish)?;
        // Bits 4 and 8 of `finish`: the surface has shapes, vertex colors or map points.
        let bits = finish & 12;
        let vs = match bits {
            0 => self.vs.clone(),
            _ => {
                match self.vs_variants.get(&bits) {
                    Some(vs) => vs,
                    None => {
                        let vs = vertex(&self.library, bits)?;
                        self.vs_variants.put(bits, vs.clone());
                        vs
                    }
                }
            }
        };
        let d = MTLRenderPipelineDescriptor::new();
        d.setVertexFunction(Some(&vs));
        // A shadow map keeps the fragment stage for what cut slots and masks cut away; it
        // writes no color.
        d.setFragmentFunction(Some(&fs));
        // SAFETY: index 0 always exists.
        let color = unsafe { d.colorAttachments().objectAtIndexedSubscript(0) };
        if on {
            // SAFETY: index 1 is within the eight Metal allows.
            let target = unsafe { d.colorAttachments().objectAtIndexedSubscript(1) };
            target.setPixelFormat(second_format(second));
            if blend {
                blend_over(&target);
            }
        }
        color.setPixelFormat(match draws {
            SHADOW => MTLPixelFormat::Invalid,
            PICK => PICK_FORMAT,
            _ if hdr => HDR_FORMAT,
            _ => COLOR_FORMAT,
        });
        if blend {
            blend_over(&color);
        }
        d.setDepthAttachmentPixelFormat(if draws == SHADOW { shadow_format(device) } else { DEPTH_FORMAT });
        d.setRasterSampleCount(if draws < PICK { samples } else { 1 });
        device
            .newRenderPipelineStateWithDescriptor_error(&d)
            .map_err(|e| fail!("SkiaModel3D pipeline: {}", e.localizedDescription()))
            .ok()
    }

    /// The pipeline of this key is there; if not, the worker makes it.
    fn soon(&self, device: &Retained<Device>, key: PipelineKey) -> bool {
        let (me, device) = (self.clone(), device.clone());
        // One that cannot be made is kept as none: it is said once and its surfaces are not drawn.
        self.made.soon(key, move || me.build(&device, key))
    }

    /// The pipeline for this pass, at this sample count.
    fn get(&self, device: &Device, blend: bool, samples: usize, hdr: bool, second: u8, grid: u8, finish: u8) -> Option<Pipeline> {
        self.make(device, (samples, hdr, second, grid, finish, blend as u8))
    }

    /// `vertex`: the vertex variant bits of `finish` (4 shapes, 8 vertex colors / map points).
    fn pick(&self, device: &Device, grid: u8, vertex: u8) -> Option<Pipeline> {
        self.make(device, (1, false, 0, grid, vertex & 12, PICK))
    }

    fn shadow(&self, device: &Device, grid: u8, vertex: u8) -> Option<Pipeline> {
        self.make(device, (1, false, 0, grid, vertex & 12, SHADOW))
    }
}

impl Program {
    fn new(device: Retained<Device>) -> Option<Self> {
        let pipelines = Pipelines::new(&device, SHADERS).map_err(|e| fail!("SkiaModel3D shader: {e}")).ok()?;
        Some(Self { device, pipelines, floors: Made::new() })
    }

    /// The shadow floor's pipeline at this sample count, made the first time it is asked for.
    fn ground(&self, samples: usize, hdr: bool, second: u8, grid: u8) -> Option<Pipeline> {
        self.floor(("ground", samples, hdr, second, false, grid))
    }

    /// The blob shadows' pipeline, as the floor's.
    fn blob(&self, samples: usize, hdr: bool, second: u8) -> Option<Pipeline> {
        self.floor(("blob", samples, hdr, second, false, 4))
    }

    /// The environment behind the scene, as the floor's (it covers what is there).
    fn env(&self, samples: usize, hdr: bool, second: u8) -> Option<Pipeline> {
        self.floor(("env", samples, hdr, second, false, 4))
    }

    /// The environment under a mirror floor's reflection: only what it leaves uncovered.
    fn env_under(&self, samples: usize, hdr: bool, second: u8) -> Option<Pipeline> {
        self.floor(("env", samples, hdr, second, true, 4))
    }

    /// A pipeline drawing on the ground, blended over the scene: functions `{name}_vs` / `{name}_fs`.
    fn floor(&self, key: Floor) -> Option<Pipeline> {
        if let Some(p) = self.floors.get(&key) {
            return p;
        }
        let made = Self::make_floor(&self.device, &self.pipelines.library, key);
        self.floors.put(key, made.clone());
        made
    }

    /// The floor's pipeline is there; if not, the worker makes it.
    fn floor_soon(&self, key: Floor) -> bool {
        let (device, library) = (self.device.clone(), self.pipelines.library.clone());
        self.floors.soon(key, move || Self::make_floor(&device, &library, key))
    }

    fn make_floor(device: &Device, library: &ProtocolObject<dyn MTLLibrary>, (name, samples, hdr, second, under, grid): Floor) -> Option<Pipeline> {
            let vs = library.newFunctionWithName(&NSString::from_str(&format!("{name}_vs")))?;
            let fs = specialised(library, &format!("{name}_fs"), second != 0, true, grid, 0)?;
            let d = MTLRenderPipelineDescriptor::new();
            d.setVertexFunction(Some(&vs));
            d.setFragmentFunction(Some(&fs));
            // SAFETY: index 0 always exists.
            let color = unsafe { d.colorAttachments().objectAtIndexedSubscript(0) };
            color.setPixelFormat(if hdr { HDR_FORMAT } else { COLOR_FORMAT });
            if second != 0 {
                // SAFETY: index 1 is within the eight Metal allows.
                let target = unsafe { d.colorAttachments().objectAtIndexedSubscript(1) };
                target.setPixelFormat(second_format(second));
                blend(&target, under);
            }
            blend(&color, under);
            d.setDepthAttachmentPixelFormat(DEPTH_FORMAT);
            d.setRasterSampleCount(samples);
            device.newRenderPipelineStateWithDescriptor_error(&d).map_err(|e| fail!("SkiaModel3D {name}: {}", e.localizedDescription())).ok()
    }
}

/// A program with SkSL slots: its pipelines and where its uniforms and children go.
struct SlotProgram {
    pipelines: Pipelines,
    layout: SlotLayout,
}

impl SlotProgram {
    /// The uniform buffer of this program for a frame: every binding written where it belongs.
    /// The standard inputs come from the control, the rest from what the app set by name.
    fn uniforms(&self, shaders: &super::Shaders, image_size: [f32; 2]) -> Vec<u8> {
        let mut out = vec![0u8; self.layout.size];
        let [w, h] = shaders.size;
        for binding in &self.layout.bindings {
            let standard: &[f32] = match binding.name.as_str() {
                "iTime" => &[shaders.time],
                "iResolution" => &[w, h],
                "iOffset" => &[0.0, 0.0],
                "iImageResolution" => &image_size,
                _ => &[],
            };
            let values = match standard.is_empty() {
                false => standard,
                true => match shaders.uniforms.iter().find(|(n, _)| *n == binding.name) {
                    Some((_, v)) => v.as_slice(),
                    None => continue,
                },
            };
            write_binding(&mut out, binding, values);
        }
        out
    }
}

/// One uniform's values into the buffer. A matrix's columns are 16 bytes apart in MSL while the app
/// gives them as 9 or 16 tight floats, so each column is written at its own place; everything else
/// goes in element by element at the stride `msl_uniforms` worked out.
fn write_binding(out: &mut [u8], b: &shaders::Binding, values: &[f32]) {
    let per = if b.components < 0 { (b.components * b.components) as usize } else { b.components as usize };
    if per == 0 {
        return;
    }
    let put = |out: &mut [u8], at: usize, src: &[f32]| {
        for (k, v) in src.iter().enumerate() {
            let to = at + k * 4;
            if to + 4 > out.len() {
                return;
            }
            let bytes = if b.ints { (*v as i32).to_ne_bytes() } else { v.to_ne_bytes() };
            out[to..to + 4].copy_from_slice(&bytes);
        }
    };
    for i in 0..(values.len() / per).min(b.len.max(1)) {
        let element = &values[i * per..i * per + per];
        let at = b.offset + i * b.stride;
        match b.components < 0 {
            true => {
                let m = (-b.components) as usize;
                for (c, column) in element.chunks(m).enumerate() {
                    put(out, at + c * b.column, column);
                }
            }
            false => put(out, at, element),
        }
    }
}

/// The few threads that compile slot programs and pipelines, off the thread that draws: a program is
/// built while the app lays out and the frames before it is ready leave its objects out, as the GL
/// worker does. Half the cores and not one thread per program: a page with a dozen slot texts would
/// otherwise start a dozen compiles at once.
struct Worker {
    jobs: std::sync::mpsc::Sender<Job>,
    done: std::sync::Arc<Mutex<Vec<Built>>>,
}

/// A program a worker finished, by the number its job was given.
type Built = (u64, Result<SlotProgram, String>);

/// One thing to compile.
type Job = Box<dyn FnOnce() + Send>;

/// Does `job` on a worker, or here when there is none (they stopped).
fn on_worker(job: impl FnOnce() + Send + 'static) {
    if let Err(job) = worker().jobs.send(Box::new(job)) {
        (job.0)();
    }
}

/// Compiles the program of slots on the worker: its number, the device, its MSL and where its uniforms go.
fn compile(id: u64, device: Retained<Device>, source: String, layout: SlotLayout) {
    on_worker(move || {
        let built = Pipelines::new(&device, &source).inspect_err(|log| fail!("SkiaModel3D SkSL: {log}"));
        if let Ok(mut done) = worker().done.lock() {
            done.push((id, built.map(|pipelines| SlotProgram { pipelines, layout })));
        }
    });
}

static WORKER: std::sync::OnceLock<Worker> = std::sync::OnceLock::new();

fn worker() -> &'static Worker {
    WORKER.get_or_init(|| {
        let (jobs, take) = std::sync::mpsc::channel::<Job>();
        let take = Arc::new(Mutex::new(take));
        let done: std::sync::Arc<Mutex<Vec<Built>>> = std::sync::Arc::new(Mutex::new(Vec::new()));
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        for _ in 0..(cores / 2).clamp(2, 4) {
            let take = take.clone();
            std::thread::spawn(move || {
                // Someone looks at the place the object will be at: the fast cores.
                low_priority(false);
                loop {
                    // The lock is held only while waiting, never while a job runs.
                    let job = take.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(job) = job else { break };
                    objc2::rc::autoreleasepool(|_| job());
                }
            });
        }
        Worker { jobs, done }
    })
}

thread_local! {
    /// See `super::waiting`: the last draw left objects out, their programs still being built.
    static WAITING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// See `super::pending`.
    static PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The last `draw` gave no image because SkiaModel3D's shaders are still being made.
pub(in super::super) fn pending() -> bool {
    PENDING.get()
}

/// The last `draw` left objects out: their programs are still being built on the worker.
pub(in super::super) fn waiting() -> bool {
    WAITING.get()
}

static STARTED: Mutex<Option<JoinHandle<Option<Program>>>> = Mutex::new(None);
/// The thread behind `STARTED` was started (once per process).
static BEGUN: AtomicBool = AtomicBool::new(false);
/// A model control exists: what `make_ahead` still has to make is no longer background work.
static WANTED: AtomicBool = AtomicBool::new(false);

/// Darwin's thread classes (sys/qos.h): work nobody waits for, and work the user waits for.
const QOS_UTILITY: u32 = 0x11;
const QOS_USER_INITIATED: u32 = 0x19;
unsafe extern "C" {
    fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
}
thread_local! {
    /// This thread makes SkiaModel3D's shaders ahead, at low priority.
    static LOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
fn low_priority(low: bool) {
    LOW.set(low);
    // SAFETY: changes only the calling thread's own class.
    unsafe { pthread_set_qos_class_self_np(if low { QOS_UTILITY } else { QOS_USER_INITIATED }, 0) };
}

/// Compiles the shaders and makes the pipelines on a thread of their own, on the system's default
/// device (the one Skia draws with), while the app lays out: the first 3D frame only collects
/// them. Called when a 3D control gets its properties; once per process.
pub(in super::super) fn start_program() {
    WANTED.store(true, Ordering::Relaxed);
    if BEGUN.swap(true, Ordering::Relaxed) {
        return;
    }
    let job = std::thread::spawn(|| {
        let device = MTLCreateSystemDefaultDevice()?;
        first_pass(&device);
        Program::new(device)
    });
    if let Ok(mut slot) = STARTED.lock() {
        *slot = Some(job);
    }
}

/// One small render pass before any shader of ours is compiled: a device's first one waits for what
/// the compiler is doing, and would else hold the thread that draws (0.6 s on an iPhone).
fn first_pass(device: &Device) {
    if let (Some(queue), Some(depth)) = (device.newCommandQueue(), render_texture(device, DEPTH_FORMAT, ISize::new(1, 1), 1, true)) {
        clear_depth(&queue, &depth);
    }
}

/// `start_program` for an app whose World3D draws and that has no model yet, at low priority, so a
/// model added later shows at once. Also makes the pipelines of a multisampled frame, which that
/// model's first frame would make. A model that comes meanwhile raises the priority of the rest.
fn make_ahead(device: &Retained<Device>, max: usize) {
    if BEGUN.swap(true, Ordering::Relaxed) {
        return;
    }
    let device = device.clone();
    // Without a thread the first model starts it, as in an app without a World3D.
    match std::thread::Builder::new().name("model-metal".into()).spawn(move || ahead(device, max)) {
        Ok(job) => {
            if let Ok(mut slot) = STARTED.lock() {
                *slot = Some(job);
            }
        }
        Err(_) => BEGUN.store(false, Ordering::Relaxed),
    }
}

/// What `make_ahead`'s thread makes: the program, and at low priority what a first frame draws with,
/// single sampled and with `max` samples, and its shadow map.
fn ahead(device: Retained<Device>, max: usize) -> Option<Program> {
    objc2::rc::autoreleasepool(|_| {
        // The one long step (0.2 s on an iPhone 16 Pro, 0.7 s at low priority): a model that comes
        // during it could not hurry it. The pipelines are many short ones.
        let program = Program::new(device)?;
        low_priority(true);
        let grid = super::shadow_grid(None);
        for (samples, draws) in [(1, OPAQUE), (1, BLENDED), (1, SHADOW), (max, OPAQUE), (max, BLENDED)] {
            program.pipelines.make(&program.device, (samples, false, 0, grid, 0, draws));
        }
        Some(program)
    })
}

/// The thread of `start_program` or `make_ahead` still works.
fn making() -> bool {
    STARTED.lock().is_ok_and(|job| job.as_ref().is_some_and(|j| !j.is_finished()))
}

/// The programs of these slots, built now on the context of the thread that draws. Called while
/// the app is idle, ahead of the frame that first draws them.
pub(in super::super) fn prepare_slots(gpu: &mut Gpu, slots: &Slots) {
    if slots.is_empty() {
        return;
    }
    let epoch = gpu.epoch();
    CONTEXT.with_borrow_mut(|slot| {
        if slot.as_ref().is_some_and(|c| c.epoch != epoch) {
            *slot = None;
        }
        if slot.is_none() {
            *slot = Context::new(gpu, epoch);
        }
        if let Some(context) = slot.as_mut() {
            // Also where a control that is not drawing takes in what the worker finished: a
            // hidden model would otherwise wait for a frame that never comes.
            context.poll_building();
            context.slot_program(slots);
        }
    });
}

/// Whether the program of these slots is built, and the compiler's text when it would not build.
pub(in super::super) fn slots_state(slots: &Slots) -> Option<Result<(), String>> {
    if slots.is_empty() {
        return Some(Ok(()));
    }
    CONTEXT.with_borrow(|context| context.as_ref()?.slotted.get(slots).map(|built| built.as_ref().map(|_| ()).map_err(Clone::clone)))
}

/// The program for `device`: the one started early when it was made on it, else made now.
fn program(device: &Retained<Device>) -> Option<Program> {
    let started = STARTED.lock().ok().and_then(|mut slot| slot.take()).and_then(|job| job.join().ok()).flatten();
    match started {
        Some(p) if Retained::as_ptr(&p.device) == Retained::as_ptr(device) => Some(p),
        _ => Program::new(device.clone()),
    }
}

/// One primitive on the GPU: its vertex buffers (positions, normals, texture coordinates, joints,
/// weights, outline normals, tangents), its indices and their count.
struct Primitive {
    vertices: [Buffer; 7],
    /// glTF COLOR_0 and the maps' own texture points, only on surfaces that have any (`dui_extra`).
    extra: Option<[Buffer; 3]>,
    indices: Buffer,
    count: usize,
    /// Its levels of detail (`lod`): one index buffer, per level its first index and count; made
    /// the first time a level other than the full one is drawn.
    lods: std::cell::OnceCell<Option<(Buffer, Vec<(usize, usize)>)>>,
}

/// One model on the GPU: per mesh its primitives; its textures.
struct Model {
    meshes: Vec<Vec<Option<Primitive>>>,
    textures: Vec<Texture>,
    /// Per surface (mesh, primitive) with shapes: its deltas, read by the vertex index.
    morphs: HashMap<(usize, usize), Buffer>,
}

/// The Metal objects of one context: the device, the queue, the program, the states and the models
/// uploaded to it.
struct Context {
    world_images: Vec<(u64, Texture)>,
    epoch: u32,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    device: Retained<Device>,
    /// The most samples a pixel this device has (1 = no multisampling).
    max: usize,
    /// SkiaModel3D's own shaders, taken at the first draw of a model: a World3D has its own and
    /// never waits for these. `None` inside = they did not compile.
    program: std::cell::OnceCell<Option<Program>>,
    /// Depth test with writes (opaque and outline) and without (blended); none (under a mirror floor's reflection).
    depth: [Retained<ProtocolObject<dyn MTLDepthStencilState>>; 3],
    sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
    /// How slots sample their children, as 2D effects do: linear, no mipmaps, clamped
    /// (a texture shared with a material keeps its own mipmaps and repeat).
    child_sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
    /// A white pixel, bound where nothing is textured.
    blank: Texture,
    /// Transparent black, bound for a child the app gave no image: what an empty texture unit
    /// reads on GL.
    blank_child: Texture,
    /// The shadow maps compared (a 2 x 2 comparison per read where linear).
    shadow_sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
    /// A 1 x 1 depth map at the far plane, bound where no shadow map is read: everything lit.
    blank_depth: Texture,
    /// The environment panoramas a control lights with, by `EnvData::id`: the levels as one
    /// mipmapped half-float texture, and the rough bands beside it.
    envs: HashMap<u64, (Texture, Texture)>,
    /// The post passes, asked for by the first frame that draws with bloom; `None` = one of them would
    /// not compile, and the control then draws without glow rather than not at all.
    post: Arc<Made<(), Option<Arc<Post>>>>,
    /// The app's post shaders by text and stage (true = intermediate); `None` = did not build.
    // ponytail: kept until the context goes, one per text; evict when apps swap post texts while animating.
    post_custom: RefCell<HashMap<(String, bool), Option<Rc<PostProgram>>>>,
    /// The sampler the post passes read through: linear, clamped, no mipmaps.
    post_sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
    /// The environment panorama's sampler: around repeats, top and bottom clamp, mipmaps linear.
    env_sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
    /// The copy of the frame behind glass: linear between its mipmaps, clamped.
    behind_sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
    /// Programs with SkSL slots, by their texts; `Err` = why they did not compile.
    slotted: HashMap<Slots, Result<SlotProgram, String>>,
    /// Programs the worker is still compiling, by the number it will answer with.
    building: HashMap<Slots, u64>,
    /// The number of the next program handed to the worker.
    next_job: u64,
    /// 1 x 1 textures of material colors, for `iMaterialImage` on surfaces without a texture.
    color_textures: HashMap<[u8; 4], Texture>,
    // ponytail: a model whose scene is gone keeps its buffers until the context goes, as on WebGL.
    models: HashMap<usize, (Weak<Scene>, Rc<Model>)>,
    /// Images put on materials from code (`set_material_image`), by their pixels' address.
    images: HashMap<usize, (Weak<(Vec<u8>, u32, u32)>, Texture)>,
    /// Models and pictures on their way to the GPU, a few pieces a frame.
    models_coming: HashMap<usize, super::Coming<Context>>,
    images_coming: HashMap<usize, (Weak<(Vec<u8>, u32, u32)>, Option<(Texture, u32)>)>,
}

thread_local! {
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

/// A control's frame: the texture it draws into and its depth buffer, and with `antialias` the
/// multisampled color and depth drawn into, resolved into `color`.
pub(in super::super) struct Target {
    epoch: u32,
    size: ISize,
    /// The samples a pixel its multisampled textures hold (0 or 1 = none).
    samples: usize,
    color: Texture,
    depth: Texture,
    msaa: Option<(Texture, Texture)>,
    /// The 1 x 1 float target a pick draws into, its depth, and the buffer its two pixels are
    /// copied to; made the first time the control is picked on.
    pick: Option<(Texture, Texture, Buffer)>,
    /// A pick whose pixels the GPU is still writing: nothing waits for it.
    pending: Option<Picking>,
    /// With bloom or motion blur: the half-float frame and its chain, made the first frame that
    /// asks for them and kept while the size and the sample count hold.
    hdr: Option<Hdr>,
    /// With shadows: per casting light a depth map of `shadow_size` texels a side.
    shadow_maps: Vec<Texture>,
    shadow_size: i32,
    /// What the depth maps show (`super::shadow_key`); `None` = to draw.
    shadow_key: Option<u64>,
    /// Made for frames with glass: the multisampled textures in memory (stored and loaded around
    /// the copy of the frame) instead of tile memory only.
    glass: bool,
    /// The copy of the frame behind glass, with its mipmaps; made at the first frame with glass.
    behind: Option<Texture>,
}

/// With bloom: the half-float frame the scene draws into (its own depth, and the multisampled
/// pair where the control smooths edges), then the chain the glow is gathered through. `down[0]`
/// is a quarter of the frame's size, as the GL path does it; `up` has one level fewer, and `up[0]`
/// is the glow the last pass adds.
struct Hdr {
    size: ISize,
    samples: usize,
    /// Made for a target with glass (`Target::glass`).
    glass: bool,
    scene: Texture,
    depth: Texture,
    msaa: Option<(Texture, Texture)>,
    /// The second target, resolved like the colour, and the multisampled one it resolves from:
    /// motion blur's move since the frame before, ambient occlusion's depth, or both
    /// (`second`: `super::second_format`, 0 = none).
    velocity: Option<Texture>,
    velocity_msaa: Option<Texture>,
    second: u8,
    /// Ambient occlusion: the light reaching each pixel at half size, and the blur's other half.
    ao: Option<[(Texture, ISize); 2]>,
    /// Light shafts: the sun's light along each ray at a quarter of the size, then smoothed along it.
    shafts: Option<[(Texture, ISize); 2]>,
    /// Depth of field: the scene gathered over each pixel's blur circle, at half size.
    dof: Option<(Texture, ISize)>,
    /// The app's post chain: one level per intermediate output, at its divisor's size.
    extra: Vec<(Texture, ISize)>,
    /// The scene blurred along the move, at half size, and the largest move per block, per tile
    /// and per tile's neighbourhood (McGuire 2012).
    motion: Option<Motion>,
    down: Vec<(Texture, ISize)>,
    up: Vec<(Texture, ISize)>,
}

/// Motion blur's images, as the GL path keeps them.
struct Motion {
    blurred: (Texture, ISize),
    blocks: (Texture, ISize),
    tiles: (Texture, ISize),
    near: (Texture, ISize),
}

/// A pick on its way back: what it asked, the surfaces its first pass numbered, and the command
/// buffer whose end means the pixels are there.
struct Picking {
    request: super::PickRequest,
    surfaces: Vec<(u32, usize, usize)>,
    commands: Retained<ProtocolObject<dyn MTLCommandBuffer>>,
}

/// A linear color as 8-bit sRGB (how images are stored), alpha as it is; as the GL path's.
fn srgb8(c: [f32; 4]) -> [u8; 4] {
    let e = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
    [e(c[0]), e(c[1]), e(c[2]), (c[3].clamp(0.0, 1.0) * 255.0).round() as u8]
}

fn bytes<T>(v: &[T]) -> &[u8] {
    // SAFETY: plain f32 / u32 arrays.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

fn buffer(device: &Device, data: &[u8]) -> Option<Buffer> {
    let ptr = NonNull::new(data.as_ptr() as *mut c_void)?;
    // SAFETY: `data` is valid for its length; the buffer copies it.
    unsafe { device.newBufferWithBytes_length_options(ptr, data.len(), MTLResourceOptions::StorageModeShared) }
}

/// Memory the CPU writes a texture's pixels into: shared on iOS, managed on macOS (every Mac).
fn cpu_storage() -> MTLStorageMode {
    if cfg!(target_os = "ios") { MTLStorageMode::Shared } else { MTLStorageMode::Managed }
}

/// One RGBA image as a mipmapped texture; the mipmaps are made on `queue` before any later work.
fn texture(device: &Device, queue: &ProtocolObject<dyn MTLCommandQueue>, (rgba, w, h): &(Vec<u8>, u32, u32)) -> Option<Texture> {
    let (w, h) = ((*w).max(1) as usize, (*h).max(1) as usize);
    upload_rgba(device, Some(queue), rgba, w, h)
}
fn upload_rgba(device: &Device, queue: Option<&ProtocolObject<dyn MTLCommandQueue>>, rgba: &[u8], w: usize, h: usize) -> Option<Texture> {
    if rgba.len() < w * h * 4 {
        return None;
    }
    let t = empty_texture(device, w, h)?;
    put_rows(&t, rgba, w, 0, h)?;
    make_mipmaps(&t, queue);
    Some(t)
}

/// A mipmapped texture for RGBA pixels from the CPU.
fn empty_texture(device: &Device, w: usize, h: usize) -> Option<Texture> {
    // SAFETY: a valid format and a size above zero.
    let d = unsafe { MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(MTLPixelFormat::RGBA8Unorm, w, h, true) };
    d.setUsage(MTLTextureUsage::ShaderRead);
    d.setStorageMode(cpu_storage());
    device.newTextureWithDescriptor(&d)
}

/// `rows` rows from `row` on of `rgba`, `w` pixels wide, into the texture's first level.
fn put_rows(t: &Texture, rgba: &[u8], w: usize, row: usize, rows: usize) -> Option<()> {
    let data = rgba.get(4 * w * row..4 * w * (row + rows))?;
    let region = MTLRegion { origin: MTLOrigin { x: 0, y: row, z: 0 }, size: MTLSize { width: w, height: rows, depth: 1 } };
    // SAFETY: `data` holds these rows, each of 4 x w bytes.
    unsafe { t.replaceRegion_mipmapLevel_withBytes_bytesPerRow(region, 0, NonNull::new(data.as_ptr() as *mut c_void)?, 4 * w) };
    Some(())
}

fn make_mipmaps(t: &Texture, queue: Option<&ProtocolObject<dyn MTLCommandQueue>>) {
    // A 1 x 1 image has one level, and asking for mipmaps of a single-level texture is an error
    // Metal only reports with the validation layer on.
    if t.mipmapLevelCount() > 1
        && let Some(queue) = queue
        && let Some(commands) = queue.commandBuffer()
        && let Some(blit) = commands.blitCommandEncoder()
    {
        blit.generateMipmapsForTexture(t);
        blit.endEncoding();
        commands.commit();
    }
}

/// A texture the control draws into, `samples` > 1 multisampled; GPU memory only.
fn render_texture(device: &Device, format: MTLPixelFormat, size: ISize, samples: usize, read: bool) -> Option<Texture> {
    render_texture_in(device, format, size, samples, read, samples > 1)
}

/// `memoryless`: the texture lives only in tile memory and is never written out. The multisampled
/// attachments are drawn into and resolved inside one pass, so they want nothing else: with the
/// half-float frame plus the velocity image and depth, 2x fills Apple's 32 KB tile exactly, and
/// anything that spills it halves the tile (measured on an M1: 32x32 at 2x, 32x16 at 4x).
fn render_texture_in(device: &Device, format: MTLPixelFormat, size: ISize, samples: usize, read: bool, memoryless: bool) -> Option<Texture> {
    // SAFETY: a valid format and a size above zero.
    let d = unsafe { MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(format, size.width as usize, size.height as usize, false) };
    if samples > 1 {
        d.setTextureType(MTLTextureType::Type2DMultisample);
        // SAFETY: a count the device supports.
        unsafe { d.setSampleCount(samples) };
    }
    d.setUsage(if read { MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead } else { MTLTextureUsage::RenderTarget });
    d.setStorageMode(if memoryless { MTLStorageMode::Memoryless } else { MTLStorageMode::Private });
    device.newTextureWithDescriptor(&d)
}

impl Context {
    fn new(gpu: &Gpu, epoch: u32) -> Option<Self> {
        let (device, queue) = gpu.metal_handles()?;
        // SAFETY: Skia owns the handles for the lifetime of this call.
        unsafe { Self::from_handles(device, queue, epoch) }
    }

    unsafe fn from_handles(device: *const c_void, queue: *const c_void, epoch: u32) -> Option<Self> {
        // SAFETY: the handles are the live `id<MTLDevice>` and `id<MTLCommandQueue>` Skia draws with;
        // retaining keeps them for this context.
        let device: Retained<Device> = unsafe { Retained::retain(device as *mut Device) }?;
        let queue: Retained<ProtocolObject<dyn MTLCommandQueue>> = unsafe { Retained::retain(queue as *mut ProtocolObject<dyn MTLCommandQueue>) }?;
        let max = [4, 2].into_iter().find(|n| device.supportsTextureSampleCount(*n)).unwrap_or(1);
        let depth_state = |write: bool, test: MTLCompareFunction| {
            let d = MTLDepthStencilDescriptor::new();
            d.setDepthCompareFunction(test);
            d.setDepthWriteEnabled(write);
            device.newDepthStencilStateWithDescriptor(&d)
        };
        let depth = [depth_state(true, MTLCompareFunction::Less)?, depth_state(false, MTLCompareFunction::Less)?, depth_state(false, MTLCompareFunction::Always)?];
        let s = MTLSamplerDescriptor::new();
        s.setMinFilter(MTLSamplerMinMagFilter::Linear);
        s.setMagFilter(MTLSamplerMinMagFilter::Linear);
        s.setMipFilter(MTLSamplerMipFilter::Linear);
        s.setSAddressMode(MTLSamplerAddressMode::Repeat);
        s.setTAddressMode(MTLSamplerAddressMode::Repeat);
        // Text and fine lines on a surface at an angle (a tilted card) stay sharp.
        s.setMaxAnisotropy(8);
        let sampler = device.newSamplerStateWithDescriptor(&s)?;
        let c = MTLSamplerDescriptor::new();
        c.setMinFilter(MTLSamplerMinMagFilter::Linear);
        c.setMagFilter(MTLSamplerMinMagFilter::Linear);
        c.setMipFilter(MTLSamplerMipFilter::NotMipmapped);
        c.setSAddressMode(MTLSamplerAddressMode::ClampToEdge);
        c.setTAddressMode(MTLSamplerAddressMode::ClampToEdge);
        let child_sampler = device.newSamplerStateWithDescriptor(&c)?;
        let blank = texture(&device, &queue, &(vec![255; 4], 1, 1))?;
        let blank_child = texture(&device, &queue, &(vec![0; 4], 1, 1))?;
        let z = MTLSamplerDescriptor::new();
        z.setMinFilter(MTLSamplerMinMagFilter::Linear);
        z.setMagFilter(MTLSamplerMinMagFilter::Linear);
        z.setMipFilter(MTLSamplerMipFilter::NotMipmapped);
        z.setSAddressMode(MTLSamplerAddressMode::ClampToEdge);
        z.setTAddressMode(MTLSamplerAddressMode::ClampToEdge);
        z.setCompareFunction(MTLCompareFunction::LessEqual);
        let shadow_sampler = device.newSamplerStateWithDescriptor(&z)?;
        let blank_depth = render_texture(&device, DEPTH_FORMAT, ISize::new(1, 1), 1, true)?;
        clear_depth(&queue, &blank_depth);
        // The post passes read their inputs the way the GL path does: linear, clamped, no mipmaps.
        let post_sampler = device.newSamplerStateWithDescriptor(&c)?;
        let e = MTLSamplerDescriptor::new();
        e.setMinFilter(MTLSamplerMinMagFilter::Linear);
        e.setMagFilter(MTLSamplerMinMagFilter::Linear);
        e.setMipFilter(MTLSamplerMipFilter::Linear);
        e.setSAddressMode(MTLSamplerAddressMode::Repeat);
        e.setTAddressMode(MTLSamplerAddressMode::ClampToEdge);
        let env_sampler = device.newSamplerStateWithDescriptor(&e)?;
        e.setSAddressMode(MTLSamplerAddressMode::ClampToEdge);
        let behind_sampler = device.newSamplerStateWithDescriptor(&e)?;
        Some(Self {
            world_images: Vec::new(),
            epoch,
            queue,
            device,
            max,
            program: std::cell::OnceCell::new(),
            depth,
            sampler,
            child_sampler,
            blank,
            blank_child,
            shadow_sampler,
            blank_depth,
            envs: HashMap::new(),
            post: Made::new(),
            post_custom: RefCell::new(HashMap::new()),
            post_sampler,
            env_sampler,
            behind_sampler,
            slotted: HashMap::new(),
            building: HashMap::new(),
            next_job: 0,
            color_textures: HashMap::new(),
            models: HashMap::new(),
            images: HashMap::new(),
            models_coming: HashMap::new(),
            images_coming: HashMap::new(),
        })
    }

    fn device(&self) -> &Device {
        &self.device
    }

    /// SkiaModel3D's shaders, collected or built the first time.
    fn program(&self) -> Option<&Program> {
        self.program.get_or_init(|| program(&self.device)).as_ref()
    }

    /// The shaders are still being made on their thread: the control draws once they are there.
    fn program_pending(&self) -> bool {
        self.program.get().is_none() && making()
    }

    /// The program of these slots, handed to the worker the first time they are drawn or
    /// prepared. Nothing for slots that are empty: those surfaces draw through the plain program.
    /// The MSL is written here, where the slots' text lives; only the compile goes to the worker.
    fn slot_program(&mut self, slots: &Slots) {
        if slots.is_empty() || self.slotted.contains_key(slots) || self.building.contains_key(slots) {
            return;
        }
        let (source, layout) = slot_sources(slots);
        let id = self.next_job;
        self.next_job += 1;
        self.building.insert(slots.clone(), id);
        compile(id, self.device.clone(), source, layout);
    }

    /// Programs the worker finished become the context's, with the compiler's text for any that
    /// did not build.
    fn poll_building(&mut self) {
        if self.building.is_empty() {
            return;
        }
        let Ok(mut done) = worker().done.lock() else { return };
        if done.is_empty() {
            return;
        }
        for (id, built) in done.drain(..) {
            let Some(slots) = self.building.iter().find(|(_, at)| **at == id).map(|(s, _)| s.clone()) else { continue };
            self.building.remove(&slots);
            self.slotted.insert(slots, built);
        }
    }

    /// `iMaterialImage` on a surface without a texture reads a 1 x 1 of the color it draws.
    fn color_texture(&mut self, color: [f32; 4]) {
        let key = srgb8(color);
        if self.color_textures.contains_key(&key) {
            return;
        }
        let Some(t) = texture(self.device(), &self.queue, &(key.to_vec(), 1, 1)) else { return };
        self.color_textures.insert(key, t);
    }

    /// The scene's model on this context, uploaded the first time any control draws it as far as
    /// this frame has time; `None` until it is all there.
    fn model(&mut self, scene: &Rc<Scene>) -> Option<Rc<Model>> {
        let key = Rc::as_ptr(scene) as usize;
        if let Some((weak, model)) = self.models.get(&key)
            && weak.upgrade().is_some_and(|s| Rc::ptr_eq(&s, scene))
        {
            return Some(model.clone());
        }
        let mut coming = super::coming(&mut self.models_coming, scene);
        if !super::in_portions(|| coming.piece(scene, self)) {
            self.models_coming.insert(key, coming);
            return None;
        }
        let model = Rc::new(Model { meshes: coming.meshes, textures: coming.textures, morphs: coming.morphs });
        self.models.retain(|_, (weak, _)| weak.strong_count() > 0);
        self.models.insert(key, (Rc::downgrade(scene), model.clone()));
        self.models_coming.retain(|_, c| c.scene.strong_count() > 0);
        self.images_coming.retain(|_, (weak, _)| weak.strong_count() > 0);
        Some(model)
    }

    /// The texture of an image put on a material, uploaded the first time it is drawn as far as
    /// this frame has time. True = it can be drawn.
    fn image(&mut self, image: &Texture3D) -> bool {
        let key = Rc::as_ptr(&image.0) as usize;
        if let Some((weak, _)) = self.images.get(&key)
            && weak.upgrade().is_some_and(|i| Rc::ptr_eq(&i, &image.0))
        {
            return true;
        }
        let mut part = self.images_coming.remove(&key).filter(|(weak, _)| weak.upgrade().is_some_and(|i| Rc::ptr_eq(&i, &image.0))).and_then(|(_, part)| part);
        let mut made = None;
        if !super::in_portions(|| {
            made = self.rows(&image.0, &mut part);
            made.is_some()
        }) {
            self.images_coming.insert(key, (Rc::downgrade(&image.0), part));
            return false;
        }
        let Some(t) = made.flatten() else { return true };
        self.images.retain(|_, (weak, _)| weak.strong_count() > 0);
        self.images.insert(key, (Rc::downgrade(&image.0), t));
        true
    }

    /// The next rows of a picture; `None` = more are to come, `Some(None)` = it cannot be made.
    fn rows(&self, (rgba, w, h): &(Vec<u8>, u32, u32), part: &mut Option<(Texture, u32)>) -> Option<Option<Texture>> {
        let (w, h) = ((*w).max(1), (*h).max(1));
        let Some((t, row)) = part.take().or_else(|| Some((empty_texture(self.device(), w as usize, h as usize)?, 0))) else { return Some(None) };
        let rows = super::rows_a_piece(w).min(h - row);
        if put_rows(&t, rgba, w as usize, row as usize, rows as usize).is_none() {
            return Some(None);
        }
        if row + rows < h {
            *part = Some((t, row + rows));
            return None;
        }
        make_mipmaps(&t, Some(&self.queue));
        Some(Some(t))
    }

    /// The control's frame at `size` with `samples` a pixel for this context, made again when any
    /// of them changed: the level the app asks for can change while it runs.
    fn target<'a>(&self, slot: &'a mut Option<Target>, size: ISize, samples: usize, glass: bool) -> Option<&'a Target> {
        self.target_of(slot, size, samples, glass, MTLPixelFormat::RGBA8Unorm)
    }

    /// `target` with colors of `format`.
    fn target_of<'a>(&self, slot: &'a mut Option<Target>, size: ISize, samples: usize, glass: bool, format: MTLPixelFormat) -> Option<&'a Target> {
        let fits = |t: &Target| t.epoch == self.epoch && t.size == size && t.samples == samples && t.glass == glass && t.color.pixelFormat() == format;
        if !slot.as_ref().is_some_and(fits) {
            let device = self.device();
            let msaa = match samples > 1 {
                true => Some((
                    render_texture_in(device, format, size, samples, false, !glass)?,
                    render_texture_in(device, MTLPixelFormat::Depth32Float, size, samples, false, !glass)?,
                )),
                false => None,
            };
            let pick = slot.take().and_then(|t| t.pick);
            *slot = Some(Target {
                epoch: self.epoch,
                size,
                samples,
                color: render_texture(device, format, size, 1, true)?,
                depth: render_texture(device, DEPTH_FORMAT, size, 1, false)?,
                msaa,
                hdr: None,
                pick,
                pending: None,
                shadow_maps: Vec::new(),
                shadow_size: 0,
                shadow_key: None,
                glass,
                behind: None,
            });
        }
        slot.as_ref()
    }

    /// The target's half-float frame and bloom chain, made again when the size or the sample count
    /// changed. `None` only when a texture could not be made: every Metal device draws into
    /// RGBA16Float and filters it, so there is no capability to test here as there is on GL ES.
    fn hdr(&self, t: &mut Target, size: ISize, samples: usize, motion_on: bool, ao_on: bool, shafts_on: bool, dof_on: bool, custom: Option<&[u8]>) -> Option<()> {
        // The depth of field and the app's post shaders read the depth too.
        let second = super::second_format(motion_on, ao_on || shafts_on || dof_on || custom.is_some(), 1u8, 2u8);
        let glass = t.glass;
        let scales = custom.unwrap_or(&[]);
        let extra_size = |d: u8| ISize::new((size.width / d as i32).max(1), (size.height / d as i32).max(1));
        let same = |h: &Hdr| {
            h.size == size && h.samples == samples && h.second == second && h.motion.is_some() == motion_on && h.ao.is_some() == ao_on && h.shafts.is_some() == shafts_on && h.glass == glass
                && h.dof.is_some() == dof_on && h.extra.len() == scales.len() && h.extra.iter().zip(scales).all(|(l, d)| l.1 == extra_size(*d))
        };
        if t.hdr.as_ref().is_some_and(same) {
            return Some(());
        }
        let device = self.device();
        let msaa = match samples > 1 {
            true => Some((render_texture_in(device, HDR_FORMAT, size, samples, false, !glass)?, render_texture_in(device, DEPTH_FORMAT, size, samples, false, !glass)?)),
            false => None,
        };
        // The chain starts at a quarter of the frame and halves until a level would be too small
        // to filter: at most BLOOM_LEVELS of them.
        let mut down: Vec<(Texture, ISize)> = Vec::new();
        let mut at = ISize::new((size.width / 4).max(1), (size.height / 4).max(1));
        while down.len() < super::BLOOM_LEVELS && at.width >= 4 && at.height >= 4 {
            down.push((render_texture(device, HDR_FORMAT, at, 1, true)?, at));
            at = ISize::new((at.width / 2).max(1), (at.height / 2).max(1));
        }
        let up: Vec<(Texture, ISize)> = down
            .iter()
            .take(down.len().saturating_sub(1))
            .map(|(_, s)| render_texture(device, HDR_FORMAT, *s, 1, true).map(|t| (t, *s)))
            .collect::<Option<_>>()?;
        let (velocity, velocity_msaa) = match second {
            0 => (None, None),
            _ => (
                Some(render_texture(device, second_format(second), size, 1, true)?),
                match samples > 1 {
                    true => Some(render_texture_in(device, second_format(second), size, samples, false, !glass)?),
                    false => None,
                },
            ),
        };
        let half = ISize::new((size.width / 2).max(1), (size.height / 2).max(1));
        let tiles_size = super::blocks(size, super::BLUR_TILE);
        let level = |format: MTLPixelFormat, s: ISize| render_texture(device, format, s, 1, true).map(|t| (t, s));
        let motion = match motion_on {
            true => Some(Motion {
                blurred: level(HDR_FORMAT, half)?,
                blocks: level(VELOCITY_FORMAT, super::blocks(size, super::BLUR_BLOCK))?,
                tiles: level(VELOCITY_FORMAT, tiles_size)?,
                near: level(VELOCITY_FORMAT, tiles_size)?,
            }),
            false => None,
        };
        let ao = match ao_on {
            true => Some([level(HDR_FORMAT, half)?, level(HDR_FORMAT, half)?]),
            false => None,
        };
        let shafts = match shafts_on {
            true => Some([level(HDR_FORMAT, super::shafts_size(size))?, level(HDR_FORMAT, super::shafts_size(size))?]),
            false => None,
        };
        let dof = match dof_on {
            true => Some(level(HDR_FORMAT, half)?),
            false => None,
        };
        let extra = scales.iter().map(|d| level(HDR_FORMAT, extra_size(*d))).collect::<Option<Vec<_>>>()?;
        t.hdr = Some(Hdr {
            size,
            samples,
            glass,
            scene: render_texture(device, HDR_FORMAT, size, 1, true)?,
            depth: render_texture(device, DEPTH_FORMAT, size, 1, false)?,
            msaa,
            velocity,
            velocity_msaa,
            second,
            ao,
            shafts,
            dof,
            extra,
            motion,
            down,
            up,
        });
        Some(())
    }
}

/// A depth texture cleared to the far plane on `queue`, before any later work.
fn clear_depth(queue: &ProtocolObject<dyn MTLCommandQueue>, texture: &Texture) {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    let depth = pass.depthAttachment();
    depth.setTexture(Some(texture));
    depth.setLoadAction(MTLLoadAction::Clear);
    depth.setClearDepth(1.0);
    depth.setStoreAction(MTLStoreAction::Store);
    if let Some(commands) = queue.commandBuffer()
        && let Some(encoder) = commands.renderCommandEncoderWithDescriptor(&pass)
    {
        encoder.endEncoding();
        commands.commit();
    }
}

impl Context {
    /// The target's shadow maps: `count` of `size` texels a side, made again when the size changed.
    fn shadow_maps(&self, t: &mut Target, count: usize, size: i32) -> Option<()> {
        if t.shadow_size != size {
            t.shadow_maps.clear();
            t.shadow_size = size;
        }
        while t.shadow_maps.len() < count {
            t.shadow_maps.push(render_texture(self.device(), shadow_format(self.device()), ISize::new(size, size), 1, true)?);
            t.shadow_key = None;
        }
        Some(())
    }
}

/// The color a surface draws: the material's, or what the app put over it.
fn color_of(changed: Option<&super::super::scene::MaterialOverride>, material: Option<&super::super::scene::Material>) -> [f32; 4] {
    changed.and_then(|c| c.color).unwrap_or(material.map_or([0.8, 0.8, 0.8, 1.0], |m| m.color))
}

/// A slot program's uniforms, children and sampler, bound for the surfaces that follow. The vertex
/// stage takes them too when a movement slot moves the vertices.
fn bind_slots<'a>(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    context: &'a Context,
    program: &SlotProgram,
    uniforms: &[u8],
    child: &dyn Fn(&str) -> &'a Texture,
) {
    let layout = &program.layout;
    let big = (uniforms.len() > MAX_SET_BYTES).then(|| buffer(context.device(), uniforms)).flatten();
    // SAFETY: the bound objects outlive the encoder; the indices are the ones `slot_sources` wrote.
    unsafe {
        let bind = |fragment: bool, index: usize| {
            match (&big, NonNull::new(uniforms.as_ptr() as *mut c_void)) {
                (Some(b), _) if fragment => encoder.setFragmentBuffer_offset_atIndex(Some(b), 0, index),
                (Some(b), _) => encoder.setVertexBuffer_offset_atIndex(Some(b), 0, index),
                (None, Some(ptr)) if fragment => encoder.setFragmentBytes_length_atIndex(ptr, uniforms.len(), index),
                (None, Some(ptr)) => encoder.setVertexBytes_length_atIndex(ptr, uniforms.len(), index),
                (None, None) => {}
            }
            for (i, name) in layout.children.iter().enumerate() {
                // `iMaterialImage` is bound per surface: its own texture, not one of the app's.
                let t = if name == "iMaterialImage" { &context.blank_child } else { child(name) };
                match fragment {
                    true => encoder.setFragmentTexture_atIndex(Some(t), i + 1),
                    false => encoder.setVertexTexture_atIndex(Some(t), i + 1),
                }
            }
            match fragment {
                true => encoder.setFragmentSamplerState_atIndex(Some(&context.child_sampler), CHILD_SAMPLER),
                false => {
                    encoder.setVertexSamplerState_atIndex(Some(&context.child_sampler), CHILD_SAMPLER);
                    // The context's shadow members, which only the fragment stage reads.
                    encoder.setVertexTexture_atIndex(Some(&context.blank_depth), SHADOW_TEXTURE);
                    encoder.setVertexTexture_atIndex(Some(&context.blank_depth), SHADOW_TEXTURE + 1);
                    encoder.setVertexSamplerState_atIndex(Some(&context.shadow_sampler), SHADOW_SAMPLER);
                }
            }
        };
        bind(true, FRAGMENT_SLOT_UNIFORMS);
        if layout.vertex {
            bind(false, VERTEX_SLOT_UNIFORMS);
        }
    }
}

/// A slot program's uniforms alone (`bind_slots` binds its children too), for a surface whose
/// values differ from the frame's.
fn bind_uniforms(encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>, context: &Context, program: &SlotProgram, uniforms: &[u8]) {
    // ponytail: a uniform block over 4 KB makes a buffer per surface; a ring buffer if that shows.
    let big = (uniforms.len() > MAX_SET_BYTES).then(|| buffer(context.device(), uniforms)).flatten();
    let Some(ptr) = NonNull::new(uniforms.as_ptr() as *mut c_void) else { return };
    // SAFETY: `uniforms` lives through the calls, which copy it; the indices are `slot_sources`'.
    unsafe {
        match &big {
            Some(b) => encoder.setFragmentBuffer_offset_atIndex(Some(b), 0, FRAGMENT_SLOT_UNIFORMS),
            None => encoder.setFragmentBytes_length_atIndex(ptr, uniforms.len(), FRAGMENT_SLOT_UNIFORMS),
        }
        if program.layout.vertex {
            match &big {
                Some(b) => encoder.setVertexBuffer_offset_atIndex(Some(b), 0, VERTEX_SLOT_UNIFORMS),
                None => encoder.setVertexBytes_length_atIndex(ptr, uniforms.len(), VERTEX_SLOT_UNIFORMS),
            }
        }
    }
}

/// A post pass's uniform block, whose size the translated shader decides rather than a Rust type.
fn set_fragment_bytes(encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>, bytes: &[u8], index: usize) {
    let Some(ptr) = NonNull::new(bytes.as_ptr() as *mut c_void) else { return };
    // SAFETY: `bytes` lives through the call, which copies it.
    unsafe { encoder.setFragmentBytes_length_atIndex(ptr, bytes.len(), index) };
}

fn set_bytes<T>(encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>, value: &T, index: usize, fragment: bool) {
    let ptr = NonNull::from(value).cast::<c_void>();
    let len = std::mem::size_of::<T>();
    // SAFETY: `value` lives through the call, which copies it.
    unsafe {
        if fragment {
            encoder.setFragmentBytes_length_atIndex(ptr, len, index);
        } else {
            encoder.setVertexBytes_length_atIndex(ptr, len, index);
        }
    }
}

/// A pick's own target: one float pixel (the point and the normal as they are, not as colour), its
/// depth, and the buffer the two passes' pixels are copied into.
fn pick_target(device: &Device) -> Option<(Texture, Texture, Buffer)> {
    let one = ISize::new(1, 1);
    let color = render_texture(device, PICK_FORMAT, one, 1, false)?;
    let depth = render_texture(device, MTLPixelFormat::Depth32Float, one, 1, false)?;
    // Shared: the CPU reads it without a copy once the GPU is done.
    let buffer = device.newBufferWithLength_options(32, MTLResourceOptions::StorageModeShared)?;
    Some((color, depth, buffer))
}

/// What every pass of a draw shares: the frame's objects, their programs and what those read.
/// What the surfaces drawn in one instanced call share (Vulkan's `InstanceKey`): the program, the
/// model's surface, what a slot or the material reads, the field space's turn.
#[derive(Hash, PartialEq, Eq)]
struct InstanceKey {
    program: usize,
    model: usize,
    mesh: usize,
    prim: usize,
    cut: u32,
    rough: u32,
    image: usize,
    color: [u32; 4],
    mouse: [u32; 4],
    field: [u32; 12],
}

/// A surface's row (`Row` in the shaders): its matrix, its matrix the frame before, its colour, its
/// field space's place and whether `before` is worth using.
fn row(out: &mut Vec<f32>, model: Mat4, before: Option<Mat4>, color: [f32; 4], field: Mat4) {
    out.extend_from_slice(&model.to_cols_array());
    out.extend_from_slice(&before.unwrap_or(model).to_cols_array());
    out.extend_from_slice(&color);
    out.extend_from_slice(&field.w_axis.truncate().extend(before.is_some() as i32 as f32).to_array());
}

struct Pass<'a> {
    context: &'a Context,
    items: &'a [Item<'a>],
    models: &'a [Rc<Model>],
    base: Option<&'a SlotProgram>,
    /// Per material of each item (from `starts`): the program of its slots and its cut. Empty
    /// when every surface takes the control's program.
    programs: Vec<(Option<&'a SlotProgram>, f32)>,
    starts: Vec<usize>,
    uniform_bytes: Vec<(*const SlotProgram, Vec<u8>)>,
    style: &'a Style<'a>,
    /// The samples a pixel the frame draws with (1 = none); a pick always draws with one.
    samples: usize,
    /// The frame is the half-float one bloom or motion blur draws into: the surfaces light it
    /// linearly and the last pass tone maps, so their pipelines write `HDR_FORMAT`.
    hdr: bool,
    /// The frame's second target (`super::second_format`: 0 none, 1 two half floats, 2 four).
    second: u8,
    /// Per item: its program is still being built, so it is not drawn this frame.
    waiting: Vec<bool>,
    /// The shadow maps the frame reads (0 = no shadows).
    casting: i32,
    /// Per item: drawn whatever the frustum (snow and rain, slots that move vertices, `nocull`).
    kept: Vec<bool>,
    /// Levels of detail on, and the frame's camera they are measured with (view-projection, pixels).
    lod: (bool, Mat4, ISize),
    /// More lights than a surface takes: each surface lit by the ones that light it most.
    many: bool,
    casters: &'a [super::Caster],
    /// The bias of the shadow map being drawn and its depth offset, 0 outside a shadow map's pass.
    shadow: std::cell::Cell<(f32, f32)>,
    picks: RefCell<super::LightPicks>,
    /// The environment's panorama and rough bands, when it lights the frame.
    env: Option<(&'a Texture, &'a Texture)>,
}

/// A surface's clear coat, brushing and glass: the app's change, else the file's.
fn looks(changed: Option<&super::MaterialOverride>, material: Option<&super::super::scene::Material>) -> ([f32; 2], [f32; 2], [f32; 3]) {
    let maps = material.map(|m| &m.maps);
    (
        changed.and_then(|c| c.clearcoat).unwrap_or(maps.map_or([0.0; 2], |m| m.clearcoat)),
        changed.and_then(|c| c.anisotropy).unwrap_or(maps.map_or([0.0; 2], |m| m.anisotropy)),
        changed.and_then(|c| c.transmission).unwrap_or(maps.map_or([0.0, 1.5, 0.0], |m| m.transmission)),
    )
}

/// The surface is drawn with the blended ones: see-through by its material or its glass (the app's,
/// the file's are blended already), or by an alpha slot (`slot`).
fn blends(changed: Option<&super::super::scene::MaterialOverride>, material: Option<&super::super::scene::Material>, slot: bool) -> bool {
    material.is_some_and(|m| m.blend) || slot || changed.is_some_and(|c| c.transmission.is_some_and(|t| t[0] > 0.0))
}

/// Every pipeline this object draws through is there, as `Pass::run` picks them; what is not, the
/// worker makes. `of`: a material's pipelines, and whether its slots blend; `frame`: the frame's
/// samples, format, second target and shadow filter; then whether shadow maps, a pick and a mirror
/// floor draw it too (the floor's pass shows its glass as a usual surface).
/// `last`: the surface asked for before, so a crowd asks once.
fn surfaces_soon(device: &Retained<Device>, item: &Item, model: &Model, of: &dyn Fn(Option<usize>) -> (*const Pipelines, bool), (samples, hdr, second, grid): (usize, bool, u8, u8), (casts, picks, mirror): (bool, bool, bool), last: &mut Option<(*const Pipelines, u8, bool)>) -> bool {
    let mut all = true;
    for (i, node) in item.scene.nodes.iter().enumerate() {
        let (Some(m), Some(primitives)) = (node.mesh, node.mesh.and_then(|m| model.meshes.get(m))) else { continue };
        if item.hidden.get(i).copied().unwrap_or(false) {
            continue;
        }
        for (pi, (p, gpu_p)) in item.scene.meshes[m].iter().zip(primitives).enumerate() {
            let Some(gpu_p) = gpu_p else { continue };
            let changed = p.material.and_then(|i| item.materials.get(i));
            if changed.is_some_and(|c| c.hidden) {
                continue;
            }
            let material = p.material.and_then(|i| item.scene.materials.get(i));
            let (coat, aniso, trans) = looks(changed, material);
            let (set, slot) = of(p.material);
            let blend = blends(changed, material, slot);
            let morph = item.morphs.contains_key(&i) && model.morphs.contains_key(&(m, pi));
            let finish = (coat[0] > 0.0 || aniso[0] > 0.0) as u8 | ((blend && trans[0] > 0.0) as u8) << 1 | (morph as u8) << 2 | (gpu_p.extra.is_some() as u8) << 3;
            if *last == Some((set, finish, blend)) {
                continue;
            }
            // SAFETY: the sets live in the context, which is borrowed through the whole draw.
            let pipelines = unsafe { &*set };
            let mut there = pipelines.soon(device, (samples, hdr, second, grid, finish, blend as u8));
            if mirror && finish & 2 != 0 {
                there &= pipelines.soon(device, (samples, hdr, second, grid, finish & !2, BLENDED));
            }
            if casts && !blend {
                there &= pipelines.soon(device, (1, false, 0, grid, finish & 12, SHADOW));
            }
            if picks {
                there &= pipelines.soon(device, (1, false, 0, grid, finish & 12, PICK));
            }
            match there {
                true => *last = Some((set, finish, blend)),
                false => all = false,
            }
        }
    }
    all
}

impl<'a> Pass<'a> {
    fn uniforms_of(&self, program: &SlotProgram) -> &[u8] {
        self.uniform_bytes.iter().find(|(at, _)| std::ptr::eq(*at, program)).map_or(&[][..], |(_, v)| v.as_slice())
    }

    /// The indices surface `prim` of mesh `mesh` on `item`'s node `node` draws with at its level of
    /// detail (`lod_level`): the buffer, its first index and count.
    fn level<'p>(&self, item: &Item, gpu_p: &'p Primitive, node: usize, mesh: usize, prim: usize, bias: f32) -> (&'p Buffer, usize, usize) {
        let (on, vp, size) = self.lod;
        let level = super::lod_level(on, item, node, mesh, prim, (vp, size), bias) as usize;
        let levels = item.scene.lods.of(mesh, prim);
        if level == 0 || level > levels.len() {
            return (&gpu_p.indices, 0, gpu_p.count);
        }
        let made = gpu_p.lods.get_or_init(|| {
            let all: Vec<u32> = levels.iter().flat_map(|l| l.indices.iter().copied()).collect();
            let mut ranges = Vec::with_capacity(levels.len());
            let mut first = 0;
            for l in levels {
                ranges.push((first, l.indices.len()));
                first += l.indices.len();
            }
            buffer(self.context.device(), bytes(&all)).map(|b| (b, ranges))
        });
        match made {
            Some((b, ranges)) => (b, ranges[level - 1].0, ranges[level - 1].1),
            None => (&gpu_p.indices, 0, gpu_p.count),
        }
    }

    /// The image the app gave for a child, or transparent black where it gave none, which is what
    /// an empty texture unit reads on GL.
    fn child(&self, name: &str) -> &'a Texture {
        self.style
            .shaders
            .images
            .iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, i)| self.context.images.get(&(Rc::as_ptr(&i.0) as usize)))
            .map_or(&self.context.blank_child, |e| &e.1)
    }

    /// Draws every surface through `encoder`. `pick` 0 = the frame; 1 and 2 = the passes a pick
    /// reads (see `fs`), through `vp`, with the surfaces numbered into `ids` in pass 1; 3 = a
    /// shadow map, `vp` from field space. `maps` are the shadow maps the frame reads.
    /// `mirrored`: the mirror floor's pass (`vp` mirrored across the floor), its winding flipped.
    /// `glass`: the frame has glass; its blended pass starts in the encoder this gives after it
    /// ended `encoder` and copied the frame drawn so far, returned for what follows.
    fn run(&self, encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>, frame: &mut Frame, vp: Mat4, pick: i32, ids: &mut Vec<(u32, usize, usize)>, maps: [&Texture; 2], mirrored: bool, glass: Option<&dyn Fn(&ProtocolObject<dyn MTLRenderCommandEncoder>) -> Option<Encoder>>) -> Option<Encoder> {
        let mut after: Option<Encoder> = None;
        let mut encoder = encoder;
        let context = self.context;
        let style = self.style;
        let device = context.device();
        // Made before the pass began (`draw`).
        let own = context.program()?;
        let samples = if pick > 0 { 1 } else { self.samples };
        frame.view_proj = vp.to_cols_array();
        frame.pick = pick;
        // Only the frame reads the shadow maps (GL: a shadow map or a pick has no shadows).
        frame.shadow_light[2] = if pick == 0 { self.casting } else { 0 };
        let identity = Mat4::IDENTITY.to_cols_array();
        let mut joints = vec![identity; MAX_JOINTS];
        let planes = super::frustum(vp);
        let setup = |encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>| {
        encoder.setFrontFacingWinding(if mirrored { MTLWinding::Clockwise } else { MTLWinding::CounterClockwise });
        // SAFETY: the bound objects outlive the encoder; indices match the shaders.
        unsafe {
            encoder.setFragmentSamplerState_atIndex(Some(&context.sampler), 0);
            // Bound for every draw: Metal checks each binding the shaders name.
            encoder.setVertexBytes_length_atIndex(NonNull::from(&identity).cast(), std::mem::size_of_val(&identity), 8);
            encoder.setFragmentTexture_atIndex(Some(maps[0]), SHADOW_TEXTURE);
            encoder.setFragmentTexture_atIndex(Some(maps[1]), SHADOW_TEXTURE + 1);
            encoder.setFragmentSamplerState_atIndex(Some(&context.shadow_sampler), SHADOW_SAMPLER);
            let (env, rough) = self.env.unwrap_or((&context.blank, &context.blank));
            encoder.setFragmentTexture_atIndex(Some(env), ENV_TEXTURE);
            encoder.setFragmentTexture_atIndex(Some(rough), ENV_TEXTURE + 1);
            encoder.setFragmentSamplerState_atIndex(Some(&context.env_sampler), ENV_SAMPLER);
        }
        if pick == 3 {
            // A shadow map keeps the surfaces' depth a little behind.
            encoder.setDepthBias_slopeScale_clamp(self.shadow.get().1, 1.5, 0.0);
        }
        };
        setup(encoder);
        let mut behind_bound = false;
        // The outline first (back faces pushed out), then opaque, then blended, each in tree order.
        // A pick draws neither the outline nor anything blended apart; a shadow map what blocks the
        // light, opaque surfaces only.
        let passes: &[(bool, bool)] = match (pick, style.outline > 0.0) {
            (3, _) => &[(false, false)],
            (0, true) => &[(true, false), (false, false), (false, true)],
            _ => &[(false, false), (false, true)],
        };
        // The shadow filter of this frame (`Frame::shadow.w`): its function constant.
        let grid = style.shadows.as_ref().filter(|s| !s.casters.is_empty()).map_or(4, |s| s.grid);
        let pipeline_of = |set: &Pipelines, blend: bool, finish: u8| match pick {
            3 => set.shadow(device, grid, finish),
            1 | 2 => set.pick(device, grid, finish),
            _ => set.get(device, blend, samples, self.hdr, self.second, grid, finish),
        };
        for &(outline_pass, pass_blend) in passes {
            if pass_blend && pick == 0 && !mirrored && let Some(next) = glass {
                // As DrawnUi.Net: the frame behind glass is copied before any blended surface.
                after = next(encoder);
                let Some(e) = after.as_deref() else { return None };
                encoder = e;
                setup(encoder);
                behind_bound = true;
            }
            encoder.setDepthStencilState(Some(&context.depth[if pick > 0 { 0 } else { pass_blend as usize }]));
            frame.outline = if outline_pass { style.outline } else { 0.0 };
            frame.outline_pass = outline_pass as i32;
            set_bytes(encoder, frame, 6, false);
            set_bytes(encoder, frame, 0, true);
            // As Vulkan: unskinned opaque surfaces sharing all but place and colour, in the frame
            // or a shadow map, drawn in one call by the first of them (`lead`, its rows); the
            // others (`follows`) are not drawn on their own. A pick numbers each surface; many
            // lights pick per surface.
            let mut lead: HashMap<(usize, usize, usize), Vec<f32>> = HashMap::new();
            let mut follows: std::collections::HashSet<(usize, usize, usize)> = std::collections::HashSet::new();
            if matches!(pick, 0 | 3) && !self.many && !outline_pass && !pass_blend && !super::debug_flag("noinst") {
                let mut groups: HashMap<InstanceKey, (usize, usize, usize)> = HashMap::new();
                for (n, (item, gpu_model)) in self.items.iter().zip(self.models).enumerate() {
                    if self.waiting.get(n).copied().unwrap_or(false) || (pick == 3 && !item.casts) {
                        continue;
                    }
                    let scene = item.scene;
                    for (i, node) in scene.nodes.iter().enumerate() {
                        let (Some(m), Some(primitives)) = (node.mesh, node.mesh.and_then(|m| gpu_model.meshes.get(m))) else { continue };
                        // Skinned and shape-changing (morph) nodes draw alone.
                        if node.skin.is_some() || item.morphs.contains_key(&i) || item.hidden.get(i).copied().unwrap_or(false) {
                            continue;
                        }
                        for (pi, (p, gpu_p)) in scene.meshes[m].iter().zip(primitives).enumerate() {
                            // Surfaces with vertex colors or map points draw alone.
                            if gpu_p.as_ref().is_none_or(|g| g.extra.is_some()) {
                                continue;
                            }
                            let material = p.material.and_then(|i| scene.materials.get(i));
                            let changed = p.material.and_then(|i| item.materials.get(i));
                            let (program, cut) = p.material.and_then(|at| self.programs.get(self.starts.get(n)? + at).copied()).unwrap_or((self.base, 0.0));
                            let blend = blends(changed, material, program.is_some_and(|p| p.layout.blend));
                            if changed.is_some_and(|c| c.hidden) || blend {
                                continue;
                            }
                            if !self.kept[n] && !super::may_show(&planes, item, i, m, pi, pick == 3) {
                                continue;
                            }
                            let color = color_of(changed, material);
                            let reads_own = program.is_some_and(|p| p.layout.children.last().is_some_and(|c| c == "iMaterialImage"));
                            let key = InstanceKey {
                                program: program.map_or(0, |p| p as *const SlotProgram as usize),
                                model: Rc::as_ptr(gpu_model) as usize,
                                mesh: m,
                                prim: pi,
                                cut: cut.to_bits(),
                                rough: changed.and_then(|c| c.roughness).map_or(u32::MAX, f32::to_bits),
                                image: changed.and_then(|c| c.image.as_ref()).map_or(0, |image| Rc::as_ptr(&image.0) as usize),
                                // `iMaterialImage` is made from the colour: there it is shared too.
                                color: if reads_own { color.map(f32::to_bits) } else { [0; 4] },
                                mouse: item.mouse.map(f32::to_bits),
                                field: std::array::from_fn(|k| item.field.to_cols_array()[k].to_bits()),
                            };
                            let before = item.before.and_then(|b| b.get(i)).copied();
                            match groups.get(&key) {
                                Some(first) => {
                                    if let Some(rows) = lead.get_mut(first) {
                                        row(rows, item.pose[i], before, color, item.field);
                                    }
                                    follows.insert((n, i, pi));
                                }
                                None => {
                                    let mut rows = Vec::new();
                                    row(&mut rows, item.pose[i], before, color, item.field);
                                    groups.insert(key, (n, i, pi));
                                    lead.insert((n, i, pi), rows);
                                }
                            }
                        }
                    }
                }
            }
            // The first surface of the pass puts its program in use.
            let mut current: Option<*const SlotProgram> = None;
            let mut current_finish = 0;
            let mut started = false;
            for (n, (item, gpu_model)) in self.items.iter().zip(self.models).enumerate() {
                if self.waiting.get(n).copied().unwrap_or(false) {
                    continue;
                }
                // Snow and rain are never picked: a tap goes through them. A blob caster draws no map.
                if (pick > 0 && item.key == crate::PARTICLES) || (pick == 3 && !item.casts) {
                    continue;
                }
                let scene = item.scene;
                for (i, node) in scene.nodes.iter().enumerate() {
                    let (Some(m), Some(primitives)) = (node.mesh, node.mesh.and_then(|m| gpu_model.meshes.get(m))) else { continue };
                    if (outline_pass && !style.outlines(item.key, i)) || item.hidden.get(i).copied().unwrap_or(false) {
                        continue;
                    }
                    let skin = node.skin.and_then(|s| scene.skins.get(s));
                    // A skinned mesh is placed by its joints only (glTF ignores its node's
                    // transform); the object's place is in the joints' world matrices.
                    let model = if skin.is_some() { Mat4::IDENTITY } else { item.pose[i] };
                    // Where this node stood last frame. A skinned mesh is placed by its joints, so
                    // it takes the camera move only; a node the frame before did not have is given
                    // none, so it does not smear in from nowhere.
                    let before = match (skin.is_some(), item.before.and_then(|b| b.get(i))) {
                        (false, Some(was)) => Some(*was),
                        _ => None,
                    };
                    // The joints are posed once per node, at its first surface drawn in this pass
                    // (none in a pass that draws none of it, as the blended pass of an opaque crowd).
                    let mut posed = false;
                    for (pi, (p, gpu_p)) in scene.meshes[m].iter().zip(primitives).enumerate() {
                        let Some(gpu_p) = gpu_p else { continue };
                        let material = p.material.and_then(|i| scene.materials.get(i));
                        let changed = p.material.and_then(|i| item.materials.get(i));
                        let (program, cut) = p.material.and_then(|at| self.programs.get(self.starts.get(n)? + at).copied()).unwrap_or((self.base, 0.0));
                        // An alpha slot makes the surface see-through: it draws with the blended ones.
                        let blend = blends(changed, material, program.is_some_and(|p| p.layout.blend));
                        if changed.is_some_and(|c| c.hidden) || blend != pass_blend {
                            continue;
                        }
                        if (!self.kept[n] && !super::may_show(&planes, item, i, m, pi, pick == 3)) || follows.contains(&(n, i, pi)) {
                            continue;
                        }
                        if let Some(skin) = skin.filter(|_| !posed) {
                            posed = true;
                            super::over_joints(item.scene, skin, MAX_JOINTS);
                            let used = skin.joints.len().clamp(1, MAX_JOINTS);
                            for (j, (joint, ibm)) in skin.joints.iter().zip(&skin.inverse_bind).take(MAX_JOINTS).enumerate() {
                                joints[j] = (item.pose[*joint] * *ibm).to_cols_array();
                            }
                            let data = bytes(&joints[..used]);
                            // SAFETY: `joints` lives through the call, which copies it; the encoder keeps the buffer.
                            unsafe {
                                match (data.len() > MAX_SET_BYTES).then(|| buffer(context.device(), data)).flatten() {
                                    Some(b) => encoder.setVertexBuffer_offset_atIndex(Some(&b), 0, 8),
                                    None => encoder.setVertexBytes_length_atIndex(NonNull::from(&joints[0]).cast(), data.len(), 8),
                                }
                            }
                        }
                        let texture = match changed.and_then(|c| c.image.as_ref()) {
                            Some(image) => context.images.get(&(Rc::as_ptr(&image.0) as usize)).map(|e| &e.1),
                            None => material.and_then(|m| m.texture).and_then(|t| gpu_model.textures.get(t)),
                        };
                        // The program in use, and what it reads for the surfaces that follow: only
                        // when it changes.
                        let at = program.map(|p| p as *const SlotProgram);
                        // Clear coat and brushed metal, as GL: the app's change, else the file's. Only
                        // surfaces with one draw through the finish pipelines.
                        let (coat, aniso, mut trans) = looks(changed, material);
                        // Glass, as GL: only in the frame's blended pass once the frame behind is copied;
                        // the mirror floor's pass and picks draw it as clear as its alpha says.
                        if pick != 0 || mirrored || !pass_blend || !behind_bound {
                            trans[0] = 0.0;
                        }
                        // Shapes (morph targets): the node's weights and the surface's deltas.
                        let morph = item.morphs.get(&i).zip(gpu_model.morphs.get(&(m, pi)));
                        let finish = (pick == 0 && (coat[0] > 0.0 || aniso[0] > 0.0)) as u8 | ((trans[0] > 0.0) as u8) << 1 | (morph.is_some() as u8) << 2 | (gpu_p.extra.is_some() as u8) << 3;
                        if !started || current != at || current_finish != finish {
                            started = true;
                            current = at;
                            current_finish = finish;
                            let set = program.map_or(&own.pipelines, |p| &p.pipelines);
                            let pipeline = pipeline_of(set, pass_blend, finish);
                            let Some(pipeline) = pipeline else { continue };
                            encoder.setRenderPipelineState(&pipeline);
                            if let Some(program) = program {
                                bind_slots(encoder, context, program, self.uniforms_of(program), &|name| self.child(name));
                            }
                        }
                        let color = color_of(changed, material);
                        // `iMaterialImage`: the surface's own texture, else a 1 x 1 of its colour.
                        let reads_own = program.is_some_and(|p| p.layout.children.last().is_some_and(|c| c == "iMaterialImage"));
                        let (own, own_size) = match reads_own {
                            false => (&context.blank_child, [1.0, 1.0]),
                            true => match changed.and_then(|c| c.image.as_ref()) {
                                Some(image) => (texture.unwrap_or(&context.blank_child), [image.0.1 as f32, image.0.2 as f32]),
                                None => {
                                    let size = material.and_then(|m| m.texture).and_then(|t| scene.images.get(t)).map_or([1.0, 1.0], |i| [i.1 as f32, i.2 as f32]);
                                    match texture {
                                        Some(t) => (t, size),
                                        None => (context.color_textures.get(&srgb8(color)).unwrap_or(&context.blank_child), [1.0, 1.0]),
                                    }
                                }
                            },
                        };
                        if pick == 1 {
                            ids.push((item.key, i, pi));
                        }
                        // The material's maps (the frame only), as the GL path's.
                        let maps = material.map_or_else(Default::default, |m| m.maps);
                        let map = |image: Option<usize>| image.and_then(|i| gpu_model.textures.get(i));
                        let map_textures = [map(maps.normal.map(|n| n.0)), map(maps.metal_rough), map(maps.emissive_map), map(maps.occlusion.map(|o| o.0))];
                        let on = match pick {
                            // Bit 32: the maps read their own texture points.
                            0 => map_textures.iter().enumerate().fold((maps.unlit as i32) << 4 | ((gpu_p.extra.is_some() && !p.map_uvs[0].is_empty()) as i32) << 5, |on, (unit, t)| on | ((t.is_some() as i32) << unit)),
                            _ => 0,
                        };
                        let object = Object {
                            model: model.to_cols_array(),
                            field: item.field.to_cols_array(),
                            color,
                            mouse: item.mouse,
                            material_image_resolution: own_size,
                            rough: changed.and_then(|c| c.roughness).unwrap_or(material.map_or(1.0, |m| m.roughness)),
                            pick_id: ids.len() as f32,
                            skinned: (skin.is_some() && !p.joints.is_empty()) as i32,
                            moved: before.is_some() as i32,
                            before: before.unwrap_or(model).to_cols_array(),
                            _pad: [0; 3],
                            textured: texture.is_some() as i32,
                            material: p.material.map_or(-1, |m| m as i32),
                            cut,
                            emissive: [maps.emissive[0], maps.emissive[1], maps.emissive[2], 0.0],
                            normal_scale: maps.normal.map_or(1.0, |n| n.1),
                            metal: maps.metallic,
                            occlusion_strength: maps.occlusion.map_or(1.0, |o| o.1),
                            maps: on,
                            coat: [coat[0], coat[1], 0.0, 0.0],
                            aniso: [aniso[0], aniso[1].cos(), aniso[1].sin(), 0.0],
                            trans: [trans[0], trans[1], trans[2], 0.0],
                        };
                        let cull = match (outline_pass, material.is_some_and(|m| m.double_sided)) {
                            (true, _) => MTLCullMode::Front,
                            (false, true) => MTLCullMode::None,
                            (false, false) => MTLCullMode::Back,
                        };
                        encoder.setCullMode(cull);
                        set_bytes(encoder, &object, 7, false);
                        set_bytes(encoder, &object, 1, true);
                        if self.many && pick == 0 {
                            // As GL: this surface's lights, and where the shadow casters are among them.
                            let values = self.picks.borrow_mut().surface(style.shaders.lights, self.casters, item, item.pose[i], scene.sphere(m, pi));
                            if let Some(program) = program {
                                let mut bytes = self.uniforms_of(program).to_vec();
                                for (name, v) in &values.uniforms {
                                    for b in program.layout.bindings.iter().filter(|b| b.name == *name) {
                                        write_binding(&mut bytes, b, v);
                                    }
                                }
                                bind_uniforms(encoder, context, program, &bytes);
                            }
                            for (k, l) in values.shadow_light.iter().take(2).enumerate() {
                                frame.shadow_light[k] = *l;
                            }
                            set_bytes(encoder, frame, 0, true);
                        }
                        // SAFETY: as above; the index buffer holds `count` u32 indices.
                        unsafe {
                            for (index, b) in gpu_p.vertices.iter().enumerate() {
                                // The tangents go after the stage's other buffers.
                                encoder.setVertexBuffer_offset_atIndex(Some(b), 0, if index == 6 { TANGENTS } else { index });
                            }
                            encoder.setFragmentTexture_atIndex(Some(texture.unwrap_or(&context.blank)), 0);
                            for (unit, t) in map_textures.iter().enumerate() {
                                encoder.setFragmentTexture_atIndex(Some(t.unwrap_or(&context.blank)), MAP_TEXTURE + unit);
                            }
                            if reads_own {
                                encoder.setFragmentTexture_atIndex(Some(own), program.map_or(0, |p| p.layout.children.len()));
                            }
                            // Its objects' rows: the group it leads, else its own.
                            let mut one = Vec::new();
                            let rows = match lead.get(&(n, i, pi)) {
                                Some(rows) => rows,
                                None => {
                                    row(&mut one, model, before, color, item.field);
                                    &one
                                }
                            };
                            if let Some(extra) = &gpu_p.extra {
                                for (b, index) in extra.iter().zip([12, 13, 16]) {
                                    encoder.setVertexBuffer_offset_atIndex(Some(b), 0, index);
                                }
                            }
                            if let Some((weights, data)) = morph {
                                let mut values = [0f32; 12];
                                values[..8].copy_from_slice(&crate::morph::eight(weights));
                                values[8] = f32::from_bits(weights.len().min(8) as u32);
                                encoder.setVertexBuffer_offset_atIndex(Some(data), 0, 14);
                                // SAFETY: `values` lives through the call, which copies it: Morph's 48 bytes.
                                encoder.setVertexBytes_length_atIndex(NonNull::from(&values).cast(), std::mem::size_of_val(&values), 15);
                            }
                            let row_bytes = bytes(rows);
                            // ponytail: a group over 4 KB of rows makes a buffer per draw; a ring buffer if that shows.
                            let big = (row_bytes.len() > MAX_SET_BYTES).then(|| buffer(context.device(), row_bytes)).flatten();
                            match (&big, NonNull::new(row_bytes.as_ptr() as *mut c_void)) {
                                (Some(b), _) => encoder.setVertexBuffer_offset_atIndex(Some(b), 0, ROWS),
                                (None, Some(ptr)) => encoder.setVertexBytes_length_atIndex(ptr, row_bytes.len(), ROWS),
                                (None, None) => {}
                            }
                            let (indices, first, count) = self.level(item, gpu_p, i, m, pi, self.shadow.get().0);
                            encoder.drawIndexedPrimitives_indexCount_indexType_indexBuffer_indexBufferOffset_instanceCount(MTLPrimitiveType::Triangle, count, MTLIndexType::UInt32, indices, first * 4, rows.len() / ROW_FLOATS);
                        }
                    }
                }
            }
        }
        after
    }
}

/// The render pass a frame or a pick draws into: cleared, with depth, multisampled where the
/// frame is.
fn render_pass(color_texture: &Texture, depth_texture: &Texture, msaa: Option<&(Texture, Texture)>, velocity: Option<(&Texture, Option<&Texture>)>) -> Retained<MTLRenderPassDescriptor> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    // SAFETY: index 0 always exists.
    let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    color.setLoadAction(MTLLoadAction::Clear);
    color.setClearColor(MTLClearColor { red: 0.0, green: 0.0, blue: 0.0, alpha: 0.0 });
    let depth = pass.depthAttachment();
    depth.setLoadAction(MTLLoadAction::Clear);
    depth.setClearDepth(1.0);
    depth.setStoreAction(MTLStoreAction::DontCare);
    match msaa {
        Some((ms_color, ms_depth)) => {
            color.setTexture(Some(ms_color));
            color.setResolveTexture(Some(color_texture));
            color.setStoreAction(MTLStoreAction::MultisampleResolve);
            depth.setTexture(Some(ms_depth));
        }
        None => {
            color.setTexture(Some(color_texture));
            color.setStoreAction(MTLStoreAction::Store);
            depth.setTexture(Some(depth_texture));
        }
    }
    // Motion blur's second target, resolved like the colour. Cleared to no move, so a pixel no
    // surface covers smears nothing.
    if let Some((resolved, multisampled)) = velocity {
        // SAFETY: index 1 is within the eight Metal allows.
        let v = unsafe { pass.colorAttachments().objectAtIndexedSubscript(1) };
        v.setLoadAction(MTLLoadAction::Clear);
        v.setClearColor(MTLClearColor { red: 0.0, green: 0.0, blue: 0.0, alpha: 0.0 });
        match multisampled {
            Some(ms) => {
                v.setTexture(Some(ms));
                v.setResolveTexture(Some(resolved));
                v.setStoreAction(MTLStoreAction::MultisampleResolve);
            }
            None => {
                v.setTexture(Some(resolved));
                v.setStoreAction(MTLStoreAction::Store);
            }
        }
    }
    pass
}

/// A frame with glass: before the copy of the frame (`load` false) every attachment is stored as
/// well as resolved; after it (`load` true) every attachment loads what was drawn.
fn glass_pass(pass: &MTLRenderPassDescriptor, load: bool) {
    let depth = pass.depthAttachment();
    // SAFETY: indices 0 and 1 are within the eight Metal allows.
    let colors = unsafe { [pass.colorAttachments().objectAtIndexedSubscript(0), pass.colorAttachments().objectAtIndexedSubscript(1)] };
    if load {
        depth.setLoadAction(MTLLoadAction::Load);
        for c in colors.iter().filter(|c| c.texture().is_some()) {
            c.setLoadAction(MTLLoadAction::Load);
        }
        return;
    }
    depth.setStoreAction(MTLStoreAction::Store);
    for c in colors.iter().filter(|c| c.texture().is_some()) {
        c.setStoreAction(if c.resolveTexture().is_some() { MTLStoreAction::StoreAndMultisampleResolve } else { MTLStoreAction::Store });
    }
}

/// Draws the objects into the control's texture in one pass and hands it to Skia as an image.
pub(in super::super) fn draw(target: &mut Option<Target>, gpu: &mut Gpu, items: &[Item], style: &Style, view_proj: Mat4, size: ISize) -> Option<Image> {
    if size.width <= 0 || size.height <= 0 {
        return None;
    }
    with_context(gpu, |context, gpu| {
        context.poll_building();
        // The programs of the control's slots, and of each material's over them: side by side with
        // the plain shaders.
        let slots = style.shaders.slots.clone();
        context.slot_program(&slots);
        // Per material: its program's slots and cut, when not every surface takes the control's.
        let own = super::material_programs(items, &slots);
        for (one, _) in own.iter().flat_map(|(keys, _)| keys) {
            context.slot_program(one);
        }
        let pending = context.program_pending();
        PENDING.set(pending);
        if pending {
            return None;
        }
        context.program()?;
        // What the whole frame needs, and each object, as far as it is on the GPU.
        let mut late = false;
        let mut missing = vec![false; items.len()];
        for (item, missing) in items.iter().zip(&mut missing) {
            for image in item.materials.iter().filter_map(|m| m.image.as_ref()) {
                *missing |= !context.image(image);
            }
        }
        for (_, image) in style.shaders.images {
            late |= !context.image(image);
        }
        // `iMaterialImage` on surfaces without a texture: a 1 x 1 of the colour they draw.
        let reads_image = |s: &Slots| s.0.iter().flatten().any(|t| t.contains("iMaterialImage"));
        if reads_image(&slots) || items.iter().any(|i| i.materials.iter().any(|m| reads_image(&m.shaders))) {
            for item in items {
                let colors: Vec<[f32; 4]> = item.scene.materials.iter().enumerate().map(|(i, m)| item.materials.get(i).and_then(|c| c.color).unwrap_or(m.color)).collect();
                for color in colors.into_iter().chain([[0.8, 0.8, 0.8, 1.0]]) {
                    context.color_texture(color);
                }
            }
        }
        // The panorama's levels and rough bands, uploaded once, while the context can still take
        // them: `env` is None until the reader has the image, and the lights' sky draws instead.
        let env_late = style.environment.as_ref().is_some_and(|e| !context.envs.contains_key(&e.data.id)) && !super::upload_left();
        late |= env_late;
        let env_ready = !env_late && style.environment.as_ref().is_some_and(|e| {
            let new = !context.envs.contains_key(&e.data.id);
            let ready = context.env_textures(&e.data).is_some();
            if new {
                super::upload_done();
            }
            ready
        });
        if style.environment.is_some() && !env_ready && !env_late {
            // Once: the scene is lit with the sky instead, which would otherwise pass unnoticed.
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                fail!("SkiaModel3D env: the panorama could not be put on the GPU; lit with the sky instead");
            }
        }
        let empty = Rc::new(Model { meshes: Vec::new(), textures: Vec::new(), morphs: HashMap::new() });
        let models: Vec<Rc<Model>> = items
            .iter()
            .zip(&mut missing)
            .map(|(item, missing)| {
                context.model(item.scene).unwrap_or_else(|| {
                    *missing = true;
                    empty.clone()
                })
            })
            .collect();
        let context = &*context;
        let program = context.program()?;
        // Objects whose model is on its way are left out until it is there. Objects whose programs
        // the worker is still building are left out until they are, so a
        // surface is never drawn plain for a frame or two and then with its slots.
        let building = |s: &Slots| !context.building.is_empty() && context.building.contains_key(s);
        let all_wait = building(&slots);
        let mut waiting: Vec<bool> = items
            .iter()
            .enumerate()
            .map(|(n, item)| missing[n] || all_wait || own.as_ref().is_some_and(|(keys, starts)| keys[starts[n]..starts[n] + item.scene.materials.len()].iter().any(|(k, _)| !k.is_empty() && building(k))))
            .collect();
        let env = style.environment.as_ref().filter(|_| env_ready);
        let samples = super::msaa_level(style.samples.0, context.max as i32) as usize;
        let wants_hdr = style.bloom.is_some() || style.motion_blur.is_some() || style.ambient_occlusion.is_some() || style.light_shafts.is_some() || style.depth_of_field.is_some() || style.post_shader.is_some() || style.post_chain.is_some();
        let motion_on = style.motion_blur.is_some() && style.before.is_some();
        // The pipelines this frame draws through, before anything is drawn: the worker makes what is
        // missing (130 ms an object on a phone), its object waits; what the whole frame needs, the frame.
        let depth_read = style.ambient_occlusion.is_some() || style.light_shafts.is_some() || style.depth_of_field.is_some() || style.post_shader.is_some() || style.post_chain.is_some();
        let asked_second = super::second_format(motion_on, depth_read, 1u8, 2u8);
        let asked_grid = style.shadows.as_ref().filter(|s| !s.casters.is_empty()).map_or(4, |s| s.grid);
        let casting = style.shadows.as_ref().is_some_and(|s| !s.casters.is_empty());
        let frame_key = (samples.max(1), wants_hdr, asked_second, asked_grid);
        let floor = |name: &'static str, under: bool, grid: u8| program.floor_soon((name, samples.max(1), wants_hdr, asked_second, under, grid));
        let mut all = !wants_hdr || context.post_soon();
        all &= style.shadows.as_ref().is_none_or(|s| s.casters.is_empty() || s.ground <= 0.0) || floor("ground", false, asked_grid);
        all &= style.blobs.as_ref().is_none_or(|b| b.strip.is_empty()) || floor("blob", false, 4);
        all &= !env.is_some_and(|e| e.background) || floor("env", style.mirror.is_some(), 4);
        let pipelines_of = |slots: &Slots| context.slotted.get(slots).and_then(|p| p.as_ref().ok()).map_or((&program.pipelines as *const Pipelines, false), |p| (&p.pipelines as *const Pipelines, p.layout.blend));
        let plain = pipelines_of(&slots);
        let mut last = None;
        for (n, (item, model)) in items.iter().zip(&models).enumerate() {
            let of = |material: Option<usize>| match (&own, material) {
                (Some((keys, starts)), Some(at)) => pipelines_of(&keys[starts[n] + at].0),
                _ => plain,
            };
            waiting[n] = waiting[n] || !surfaces_soon(&context.device, item, model, &of, frame_key, (item.casts && casting, style.pick.is_some(), style.mirror.is_some()), &mut last);
        }
        if super::keeps(style.shown, style.pick.is_some(), late || !all, items, &waiting) {
            return None;
        }
        let glass = super::has_glass(items);
        context.target(target, size, samples, glass)?;
        // Bloom draws the scene into the half-float frame and tone maps it in a last pass. If the
        // frame cannot be made the control still draws, without the glow.
        // The app's post shader or chain: its last pass replaces the plain one, its other passes run
        // before it into the chain's levels. One that does not build drops the whole chain (GL's).
        let last_text = style.post_chain.map(|c| c.0.passes.last().expect("a chain has passes").source.as_str()).or(style.post_shader);
        let custom_last = last_text.and_then(|t| context.post_custom(t, false));
        let chain_programs = match (style.post_chain, &custom_last) {
            (Some(c), Some(_)) => c.0.outputs.iter().enumerate().map(|(i, _)| context.post_custom(&c.0.passes[i].source, true)).collect::<Option<Vec<_>>>(),
            _ => None,
        };
        let custom_last = custom_last.filter(|_| style.post_chain.is_none() || chain_programs.is_some());
        let custom_scales = custom_last.as_ref().map(|_| style.post_chain.map_or(&[][..], |c| c.0.scales.as_slice()));
        let hdr = wants_hdr && context.hdr(target.as_mut()?, size, samples.max(1), motion_on, style.ambient_occlusion.is_some(), style.light_shafts.is_some(), style.depth_of_field.is_some(), custom_scales).is_some();
        // Motion blur draws a velocity image beside the colour: only with a frame before to
        // measure against, and only in the half-float frame it rides on. Ambient occlusion draws
        // the depth there too.
        let velocity = hdr && motion_on;
        let ao = hdr && style.ambient_occlusion.is_some();
        let shafts = hdr && style.light_shafts.is_some();
        // The depth for ambient occlusion, light shafts, depth of field and the app's post shaders.
        let depth_out = ao || shafts || (hdr && (style.depth_of_field.is_some() || custom_last.is_some()));
        let second = super::second_format(velocity, depth_out, 1u8, 2u8);
        // The frame's textures, kept while the target itself is written to again below.
        let (color_texture, depth_texture, msaa_pair) = {
            let t = target.as_ref()?;
            (t.color.clone(), t.depth.clone(), t.msaa.clone())
        };
        // With bloom the surfaces draw into the half-float frame instead, and the last pass puts
        // the result into `color_texture` for Skia.
        let scene = match hdr {
            true => target.as_ref().and_then(|t| t.hdr.as_ref()).map(|h| (h.scene.clone(), h.depth.clone(), h.msaa.clone())),
            false => None,
        };
        let (scene_color, scene_depth, scene_msaa) = match &scene {
            Some((c, d, m)) => (c, d, m),
            None => (&color_texture, &depth_texture, &msaa_pair),
        };
        // The copy of the frame behind glass, as GL's: the frame's format, mipmaps down to the 7
        // levels the shader reads.
        let behind: Option<Texture> = match glass {
            false => None,
            true => {
                let t = target.as_mut()?;
                let format = scene_color.pixelFormat();
                if !t.behind.as_ref().is_some_and(|b| b.pixelFormat() == format) {
                    let levels = (u32::BITS - (size.width.max(size.height).max(1) as u32).leading_zeros()).min(7) as usize;
                    // SAFETY: a valid format and a size above zero.
                    let d = unsafe { MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(format, size.width as usize, size.height as usize, true) };
                    // SAFETY: at most the levels the size has.
                    unsafe { d.setMipmapLevelCount(levels) };
                    d.setUsage(MTLTextureUsage::ShaderRead);
                    d.setStorageMode(MTLStorageMode::Private);
                    t.behind = context.device().newTextureWithDescriptor(&d);
                }
                Some(t.behind.clone()?)
            }
        };
        let slotted = |s: &Slots| context.slotted.get(s).and_then(|p| p.as_ref().ok());
        let base = slotted(&slots);
        WAITING.set(waiting.contains(&true));

        // Shadows: per casting light a depth map, drawn again only when what it shows changed.
        let shadows = style.shadows.as_ref().filter(|s| !s.casters.is_empty());
        let casters = shadows.map_or(&[][..], |s| &s.casters[..]);
        let casting = casters.len().min(super::MAX_CASTERS);
        let mut draw_maps = false;
        let mut maps: Vec<Texture> = Vec::new();
        if let Some(s) = shadows {
            let t = target.as_mut()?;
            context.shadow_maps(t, casting, s.map)?;
            // Movement and alpha slots can change them every frame: with those, drawn every frame.
            let moving = |s: &Slots| s.get(Slot::Movement).is_some() || s.get(Slot::Alpha).is_some();
            let still = !moving(&slots) && items.iter().filter(|i| i.key != crate::PARTICLES).all(|i| i.materials.iter().all(|m| !moving(&m.shaders)));
            let key = still.then(|| super::shadow_key(casters, items, &waiting));
            draw_maps = key.is_none() || key != t.shadow_key;
            t.shadow_key = key;
            maps = t.shadow_maps.iter().take(casting).cloned().collect();
        }
        let map_or_blank = |k: usize| maps.get(k).unwrap_or(&context.blank_depth);

        // Empty when every surface takes the control's program: nothing is made per frame then.
        let (programs, starts): (Vec<(Option<&SlotProgram>, f32)>, Vec<usize>) = match own {
            Some((keys, starts)) => (keys.iter().map(|(k, cut)| (if k.is_empty() { None } else if *k == slots { base } else { slotted(k) }, *cut)).collect(), starts),
            None => (Vec::new(), Vec::new()),
        };
        // Each program's uniforms, written once for the frame (what changes per surface is in `Object`).
        let image_size = style.shaders.images.iter().find(|(n, _)| n == "iImage1").map_or(style.shaders.size, |(_, i)| [i.0.1 as f32, i.0.2 as f32]);
        let uniform_bytes: Vec<(*const SlotProgram, Vec<u8>)> =
            base.into_iter().chain(programs.iter().filter_map(|p| p.0)).map(|p| (p as *const SlotProgram, p.uniforms(&style.shaders, image_size))).collect();
        // As GL: surfaces outside a pass's frustum are not drawn, but for objects whose slots move
        // vertices (their bounds at rest do not hold) and snow or rain.
        let moving = |s: &Slots| s.get(Slot::Movement).is_some();
        let kept: Vec<bool> = items.iter().map(|i| super::debug_flag("nocull") || i.key == crate::PARTICLES || moving(&slots) || i.materials.iter().any(|m| moving(&m.shaders))).collect();
        let lod = (style.lod && !super::debug_flag("nolod"), view_proj, size);
        let pass = Pass { context, items, models: &models, base, programs, starts, uniform_bytes, style, samples: samples.max(1), hdr, second, waiting, casting: casting as i32, kept, lod, many: super::many_lights(style.shaders.lights), casters, shadow: Default::default(), picks: Default::default(), env: env.and_then(|e| context.envs.get(&e.data.id)).map(|(l, r)| (l, r)) };

        let light = Vec3::from(super::OWN_LIGHT).normalize();
        let lin = |c: drawnui::skia::Color| [c.r(), c.g(), c.b()].map(|v| (v as f32 / 255.0).powf(2.2));
        let (fog, fog_color, fog_range) = match style.fog {
            crate::Fog::None => (0, [0.0; 3], [0.0, 0.0]),
            crate::Fog::Linear { color, near, far } => (1, lin(color), [near, far]),
            crate::Fog::Exp2 { color, density } => (2, lin(color), [density, 0.0]),
        };
        let caster = |k: usize| casters.get(k).filter(|_| k < casting);
        let mut frame = Frame {
            view_proj: view_proj.to_cols_array(),
            shadow_vp: [0, 1].map(|k| caster(k).map_or(Mat4::IDENTITY, |c| c.view_proj).to_cols_array()),
            eye: super::eye(view_proj).to_array(),
            light: light.extend(0.0).to_array(),
            outline_color: style.outline_color,
            fog_color: [fog_color[0], fog_color[1], fog_color[2], 1.0],
            shadow: [caster(0).map_or(0.0, |c| c.bias), caster(1).map_or(0.0, |c| c.bias), shadows.map_or(0.0, |s| s.soft), shadows.map_or(4.0, |s| s.grid as f32)],
            shadow_light: [caster(0).map_or(-2, |c| c.light), caster(1).map_or(-2, |c| c.light), casting as i32, 0],
            viewport: [size.width as f32, size.height as f32],
            shader_size: style.shaders.size,
            fog_range,
            outline: 0.0,
            exposure: style.tone.1,
            look: style.look as i32,
            outline_pass: 0,
            pick: 0,
            tone: (style.tone.0 == crate::ToneMapping::AcesFilmic) as i32,
            fog,
            hdr: hdr as i32,
            // The move only where a velocity image is drawn (there was a frame before to measure
            // against), the depth with ambient occlusion.
            velocity: super::second_out(velocity, depth_out),
            // The panorama's light, once it is read; `None` leaves the lights' sky as it was.
            env_on: env.is_some() as i32,
            env_look: env.map_or([0.0; 4], |e| e.look()),
            env_sh: env.map_or([[0.0; 4]; 9], |e| e.data.sh),
            before_vp: style.before.unwrap_or(view_proj).to_cols_array(),
            mirror: [0.0; 4],
            mirror_fade: [0.0; 4],
        };
        let commands = context.queue.commandBuffer()?;
        // The shadow maps first, each a depth-only pass seen from its light.
        if draw_maps {
            for (k, c) in casters.iter().take(casting).enumerate() {
                let descriptor = MTLRenderPassDescriptor::renderPassDescriptor();
                let depth = descriptor.depthAttachment();
                depth.setTexture(Some(&maps[k]));
                depth.setLoadAction(MTLLoadAction::Clear);
                depth.setClearDepth(1.0);
                depth.setStoreAction(MTLStoreAction::Store);
                let Some(encoder) = commands.renderCommandEncoderWithDescriptor(&descriptor) else { continue };
                let blank = &context.blank_depth;
                // A step of a 32-bit float is 2^-26 where the sun sees the model, of Vulkan's 16 bits 2^-16.
                // In steps of the map's format: 16 bits take Vulkan's 4.
                let fine = shadow_format(context.device()) == DEPTH_FORMAT;
                pass.shadow.set((c.bias, if c.even() && fine { 4096.0 } else { 4.0 }));
                pass.run(&encoder, &mut frame, c.view_proj, 3, &mut Vec::new(), [blank, blank], false, None);
                encoder.endEncoding();
            }
            pass.shadow.set((0.0, 0.0));
        }
        let velocity_pair = match (second != 0, target.as_ref().and_then(|t| t.hdr.as_ref())) {
            (true, Some(h)) => h.velocity.as_ref().map(|v| (v, h.velocity_msaa.as_ref())),
            _ => None,
        };
        let descriptor = render_pass(scene_color, scene_depth, scene_msaa.as_ref(), velocity_pair);
        if behind.is_some() {
            glass_pass(&descriptor, false);
        }
        let encoder = commands.renderCommandEncoderWithDescriptor(&descriptor)?;
        // Glass: the scene's encoder ends before its blended pass, the frame drawn so far is copied
        // with its mipmaps, and the scene goes on in an encoder that loads what was drawn.
        let next = |old: &ProtocolObject<dyn MTLRenderCommandEncoder>| -> Option<Encoder> {
            old.endEncoding();
            let behind = behind.as_ref()?;
            let blit = commands.blitCommandEncoder()?;
            let origin = MTLOrigin { x: 0, y: 0, z: 0 };
            let whole = MTLSize { width: size.width as usize, height: size.height as usize, depth: 1 };
            // SAFETY: same format, level 0 of both the size of the frame.
            unsafe { blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(scene_color, 0, 0, origin, whole, behind, 0, 0, origin) };
            blit.generateMipmapsForTexture(behind);
            blit.endEncoding();
            let d = render_pass(scene_color, scene_depth, scene_msaa.as_ref(), velocity_pair);
            glass_pass(&d, true);
            let e = commands.renderCommandEncoderWithDescriptor(&d)?;
            // SAFETY: the texture and sampler outlive the encoder; indices match `fs`.
            unsafe {
                e.setFragmentTexture_atIndex(Some(behind), 30);
                e.setFragmentSamplerState_atIndex(Some(&context.behind_sampler), 4);
            }
            Some(e)
        };
        // The mirror floor first: the scene mirrored across the floor, faded, over nothing (GL's).
        let mirror = style.mirror.as_ref().and_then(|m| m.view_proj(view_proj).map(|vp| (m, vp)));
        if let Some((m, vp)) = mirror {
            let (eye, before) = (frame.eye, frame.before_vp);
            frame.eye = super::eye(vp).to_array();
            frame.before_vp = style.before.map_or(vp, |b| b * m.matrix).to_cols_array();
            frame.mirror = m.plane;
            frame.mirror_fade = [m.fade[0], m.fade[1], 0.0, 0.0];
            pass.run(&encoder, &mut frame, vp, 0, &mut Vec::new(), [map_or_blank(0), map_or_blank(1)], true, None);
            (frame.eye, frame.before_vp, frame.mirror_fade) = (eye, before, [0.0; 4]);
        }
        // The environment behind everything: first in the frame, no depth written (under the
        // reflection, where one is drawn).
        if let (true, Some((panorama, _))) = (env.is_some_and(|e| e.background), pass.env)
            && let Some(pipeline) = if mirror.is_some() { program.env_under(samples.max(1), hdr, second) } else { program.env(samples.max(1), hdr, second) }
        {
            encoder.setRenderPipelineState(&pipeline);
            encoder.setDepthStencilState(Some(&context.depth[if mirror.is_some() { 2 } else { 1 }]));
            encoder.setCullMode(MTLCullMode::None);
            let inverse = view_proj.inverse().to_cols_array();
            set_bytes(&encoder, &frame, 0, true);
            set_bytes(&encoder, &inverse, 1, true);
            // SAFETY: the bound objects outlive the encoder; indices match `env_fs`.
            unsafe {
                encoder.setFragmentTexture_atIndex(Some(panorama), ENV_TEXTURE);
                encoder.setFragmentSamplerState_atIndex(Some(&context.env_sampler), ENV_SAMPLER);
                encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, 4);
            }
        }
        let after = pass.run(&encoder, &mut frame, view_proj, 0, &mut Vec::new(), [map_or_blank(0), map_or_blank(1)], false, behind.as_ref().map(|_| &next as &dyn Fn(&ProtocolObject<dyn MTLRenderCommandEncoder>) -> Option<Encoder>));
        if behind.is_some() && after.is_none() {
            return None;
        }
        let encoder = after.unwrap_or(encoder);
        // The floor showing the shadows, over what is drawn, under nothing that stands on it.
        if let Some(s) = shadows.filter(|s| s.ground > 0.0)
            && let Some(pipeline) = program.ground(samples.max(1), hdr, second, shadows.map_or(4, |s| s.grid))
        {
            encoder.setRenderPipelineState(&pipeline);
            encoder.setDepthStencilState(Some(&context.depth[1]));
            encoder.setCullMode(MTLCullMode::None);
            // GL's fan 0 1 2 3 as a strip.
            let q = s.ground_quad;
            let corners = [q[0].to_array(), q[1].to_array(), q[3].to_array(), q[2].to_array()];
            let to_world = s.ground_to_world.to_cols_array();
            set_bytes(&encoder, &corners, 0, false);
            set_bytes(&encoder, &frame, 6, false);
            set_bytes(&encoder, &to_world, 7, false);
            set_bytes(&encoder, &frame, 0, true);
            set_bytes(&encoder, &s.ground, 1, true);
            // SAFETY: the bound objects outlive the encoder; indices match `ground_fs`.
            unsafe {
                encoder.setFragmentTexture_atIndex(Some(map_or_blank(0)), SHADOW_TEXTURE);
                encoder.setFragmentTexture_atIndex(Some(map_or_blank(1)), SHADOW_TEXTURE + 1);
                encoder.setFragmentSamplerState_atIndex(Some(&context.shadow_sampler), SHADOW_SAMPLER);
                encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, 4);
            }
        }
        // Blob shadows, as the floor: over what is drawn, under nothing that stands on them.
        // ponytail: a new buffer per frame (a few KB per hundred blobs); a reused ring if it shows in profiles.
        if let Some(b) = style.blobs.as_ref().filter(|b| !b.strip.is_empty())
            && let Some(pipeline) = program.blob(samples.max(1), hdr, second)
            && let Some(strip) = buffer(context.device(), bytes(&b.strip))
        {
            encoder.setRenderPipelineState(&pipeline);
            encoder.setDepthStencilState(Some(&context.depth[1]));
            encoder.setCullMode(MTLCullMode::None);
            let to_world = b.ground_to_world.to_cols_array();
            set_bytes(&encoder, &b.z, 5, false);
            set_bytes(&encoder, &frame, 6, false);
            set_bytes(&encoder, &to_world, 7, false);
            // SAFETY: the buffer outlives the encoder (the command buffer keeps it); indices match `blob_vs`.
            unsafe {
                encoder.setVertexBuffer_offset_atIndex(Some(&strip), 0, 0);
                encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, b.strip.len() / 3);
            }
        }
        encoder.endEncoding();
        // The glow, then the scene and its glow tone mapped into the texture Skia takes. FXAA runs
        // only where the scene was drawn without multisampling.
        if hdr && let Some(h) = target.as_ref().and_then(|t| t.hdr.as_ref()) {
            let ao = style.ambient_occlusion.filter(|_| ao).map(|a| (a, view_proj.inverse()));
            let shafts = style.light_shafts.filter(|s| shafts && s.seen);
            // The passes' first row is the top of the scene here: clip space to world with y the other way.
            let inverse = view_proj.inverse() * Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0));
            let custom = custom_last.as_ref().map(|last| Custom { last, stages: chain_programs.as_deref().unwrap_or(&[]), chain: style.post_chain, shaders: &style.shaders });
            context.bloom(&commands, h, &color_texture, style.bloom, style.motion_blur.filter(|_| velocity), ao, shafts, style.depth_of_field, custom, inverse, style.tone, samples <= 1);
        }
        commands.commit();

        let target = target.as_mut().expect("made above");
        // A pick read earlier: answered once the GPU has written its pixels, never waited for.
        if target.pending.as_ref().is_some_and(|p| p.commands.status() == MTLCommandBufferStatus::Completed || p.commands.status() == MTLCommandBufferStatus::Error) {
            let done = target.pending.take().expect("checked");
            let read = match (done.commands.status(), &target.pick) {
                (MTLCommandBufferStatus::Completed, Some((_, _, buffer))) => {
                    let mut read = [[0f32; 4]; 2];
                    // SAFETY: a shared buffer of 32 bytes the GPU has finished writing.
                    unsafe { std::ptr::copy_nonoverlapping(buffer.contents().as_ptr().cast::<u8>(), read.as_mut_ptr().cast::<u8>(), 32) };
                    Some(read)
                }
                _ => None,
            };
            let outcome = match read {
                Some(read) => super::PickOutcome::Found(super::picked(&done.surfaces, read)),
                None => super::PickOutcome::Cpu,
            };
            super::PICKS.with_borrow_mut(|r| r.answered.push((done.request, outcome)));
        }
        if let Some(request) = style.pick {
            // Busy with an earlier pick: the control asks again next frame.
            let taken = target.pending.is_none();
            super::PICKS.with_borrow_mut(|r| r.taken = Some(taken));
            if taken {
                if target.pick.is_none() {
                    target.pick = pick_target(context.device());
                }
                match &target.pick {
                    // No float target here: the CPU ray answers this one.
                    None => super::PICKS.with_borrow_mut(|r| r.answered.push((request, super::PickOutcome::Cpu))),
                    Some((color, depth, buffer)) => {
                        // The picked pixel made the whole 1 x 1 target.
                        let (w, h) = (size.width as f32, size.height as f32);
                        let (nx, ny) = ((request.x + 0.5) / w * 2.0 - 1.0, 1.0 - (request.y + 0.5) / h * 2.0);
                        let vp = Mat4::from_scale(Vec3::new(w, h, 1.0)) * Mat4::from_translation(Vec3::new(-nx, -ny, 0.0)) * view_proj;
                        let commands = context.queue.commandBuffer();
                        let mut surfaces = Vec::new();
                        if let Some(commands) = &commands {
                            for mode in 0..2 {
                                let descriptor = render_pass(color, depth, None, None);
                                let Some(encoder) = commands.renderCommandEncoderWithDescriptor(&descriptor) else { continue };
                                let blank = &context.blank_depth;
                                pass.run(&encoder, &mut frame, vp, mode + 1, &mut surfaces, [blank, blank], false, None);
                                encoder.endEncoding();
                                if let Some(blit) = commands.blitCommandEncoder() {
                                    let region = MTLRegion { origin: MTLOrigin { x: 0, y: 0, z: 0 }, size: MTLSize { width: 1, height: 1, depth: 1 } };
                                    // SAFETY: one float pixel into 16 bytes of a 32-byte buffer.
                                    unsafe {
                                        blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                                            color,
                                            0,
                                            0,
                                            region.origin,
                                            region.size,
                                            buffer,
                                            mode as usize * 16,
                                            16,
                                            16,
                                        );
                                    }
                                    blit.endEncoding();
                                }
                            }
                            commands.commit();
                        }
                        match commands {
                            Some(commands) => target.pending = Some(Picking { request, surfaces, commands }),
                            None => super::PICKS.with_borrow_mut(|r| r.answered.push((request, super::PickOutcome::Cpu))),
                        }
                    }
                }
            }
        }
        let color = Retained::as_ptr(&color_texture) as *const c_void;
        // SAFETY: the texture is an `id<MTLTexture>` of Skia's device, of `size`; the control's
        // target keeps it, and Skia keeps what it draws from until its frame ends.
        unsafe { gpu.import_metal_texture(color, size, SurfaceOrigin::TopLeft, ColorType::RGBA8888) }
    })
}


#[cfg(test)]
mod tests {
    use super::*;

    /// A slot per stage, with the inputs the shaders3d pages use: an image child, the material's
    /// own image, the 3D inputs, `iMouse`, `iMaterialIndex`, a custom uniform and an array.
    fn demo_slots() -> Slots {
        let glow = "uniform float iTime;\nuniform float2 iResolution;\nuniform float2 iOffset;\nuniform float3 iNormal;\nuniform float3 iViewDirection;\n\
             half4 main(float2 fragCoord) {\n    float2 p = (fragCoord - iOffset) / iResolution - 0.5;\n\
             float rim = pow(1.0 - saturate(dot(iNormal, iViewDirection)), 3.0);\n\
             return half4(half3(0.1, 0.9, 1.0) * mod(length(p) * 8.0 + iTime, 2.0) + rim, 1.0);\n}";
        let color = "uniform shader iImage1;\nuniform shader iMaterialImage;\nuniform float2 iMaterialImageResolution;\n\
             uniform float2 iResolution;\nuniform float2 iOffset;\nuniform float4 iMouse;\nuniform int iMaterialIndex;\n\
             uniform float uLevel;\nuniform float3 uTint;\n\
             half4 main(float2 fragCoord) {\n    float2 uv = (fragCoord - iOffset) / iResolution;\n\
             half4 own = iMaterialImage.eval(uv * iMaterialImageResolution);\n\
             half4 img = iImage1.eval(uv * iResolution);\n\
             half3 c = mix(half3(uTint) * uLevel, own.rgb + img.rgb, step(0.5, fract(uv.y * 10.0)));\n\
             if (iMouse.x + iMouse.y > 0.0) { c *= 0.5; }\n\
             return half4(iMaterialIndex == 0 ? c : c.bgr, 1.0);\n}";
        let normal = "uniform float2 iResolution;\nhalf4 main(float2 fragCoord) {\n    float2 p = fragCoord / iResolution * 6.2831853;\n\
             float3 n = normalize(float3(-cos(p.x), sin(p.y), 1.0));\n    return half4(n * 0.5 + 0.5, 1.0);\n}";
        let movement = "uniform float iTime;\nuniform float3 iPosition;\n\
             half4 main(float2 fragCoord) { return half4(iPosition * -0.42 + float3(0.0, abs(sin(iTime)), 0.0), 0.0); }";
        let alpha = "uniform float iTime;\nuniform float2 iResolution;\n\
             half4 main(float2 fragCoord) { return half4(fract(fragCoord.y / iResolution.y * 8.0 + iTime) < 0.35 ? 0.0 : 1.0); }";
        // Glow, Color, Normal, Movement, Alpha, and the app's lights on.
        Slots([Some(glow.into()), Some(color.into()), Some(normal.into()), Some(movement.into()), Some(alpha.into())], true, false, false, 0)
    }

    /// The MSL the slots make compiles on this machine's device, which is the only real check that
    /// the emitter is right: Metal's compiler is the one that runs at draw time.
    #[test]
    fn the_slots_compile_as_msl() {
        let Some(device) = MTLCreateSystemDefaultDevice() else {
            eprintln!("no Metal device here: the MSL was not compiled");
            return;
        };
        // The plain shaders first: what every model without slots draws through.
        for (what, source) in [("the plain shaders", SHADERS.to_string()), ("every slot and the lights", slot_sources(&demo_slots()).0)] {
            if let Err(log) = device.newLibraryWithSource_options_error(&NSString::from_str(&source), None).map_err(|e| e.localizedDescription().to_string()) {
                let listing: String = source.lines().enumerate().map(|(i, l)| format!("{:4} {l}\n", i + 1)).collect();
                panic!("{what} did not compile as MSL:\n{log}\n{listing}");
            }
        }
        for (what, slots) in [("every slot and the lights", demo_slots()), ("the lights alone", Slots(Default::default(), true, false, false, 0))] {
            let (source, layout) = slot_sources(&slots);
            if let Err(log) = device.newLibraryWithSource_options_error(&NSString::from_str(&source), None).map_err(|e| e.localizedDescription().to_string()) {
                // The numbered source makes the compiler's line numbers readable.
                let listing: String = source.lines().enumerate().map(|(i, l)| format!("{:4} {l}\n", i + 1)).collect();
                panic!("{what} did not compile as MSL:\n{log}\n{listing}");
            }
            if slots.get(Slot::Color).is_some() {
                assert_eq!(layout.children, ["iImage1", "iMaterialImage"], "the material's own image is bound last");
                assert!(layout.blend && layout.vertex, "an alpha slot blends, a movement slot moves vertices");
                for name in ["iTime", "iResolution", "uTint", "iLightColor"] {
                    assert!(layout.bindings.iter().any(|b| b.name == name), "{name} in {:?}", layout.bindings.iter().map(|b| &b.name).collect::<Vec<_>>());
                }
                // Per-surface values are not in the buffer: they come off `Object`.
                for name in shaders::PER_SURFACE.map(|(n, _)| n) {
                    assert!(!layout.bindings.iter().any(|b| b.name == name), "{name} is per surface");
                }
            }
        }
    }

    // The work itself, not through `make_ahead`: its thread starts once per process, and the
    // tests running beside this one (any 3D control) may have started it already.
    #[test]
    fn a_world_makes_the_model_shaders_ahead() {
        let Some(device) = MTLCreateSystemDefaultDevice() else { return };
        let max = [4, 2].into_iter().find(|n| device.supportsTextureSampleCount(*n)).unwrap_or(1);
        let made = ahead(device, max).expect("the plain shaders compile");
        let grid = crate::render::shadow_grid(None);
        for key in [(1, false, 0, grid, 0, OPAQUE), (max, false, 0, grid, 0, OPAQUE), (max, false, 0, grid, 0, BLENDED), (1, false, 0, grid, 0, SHADOW)] {
            assert!(made.pipelines.made.get(&key).flatten().is_some(), "a first frame makes nothing: {key:?}");
        }
    }

    /// One library, a pipeline for each thing a frame draws: made when it is first asked for, and kept.
    #[test]
    fn a_pipeline_is_made_for_each_sample_count_asked_for() {
        let Some(device) = MTLCreateSystemDefaultDevice() else { return };
        let max = [4, 2].into_iter().find(|n| device.supportsTextureSampleCount(*n)).unwrap_or(1);
        let pipelines = Pipelines::new(&device, SHADERS).expect("the plain shaders compile");
        let count = || pipelines.made.made.lock().unwrap().len();
        let grid = crate::render::shadow_grid(None);
        assert_eq!(count(), 0, "nothing until a frame draws");
        assert!(pipelines.pick(&device, grid, 0).is_some() && pipelines.shadow(&device, grid, 0).is_some(), "a pick and a shadow map");
        let mut expected = 2;
        for samples in [1, 2, 4] {
            if samples > max {
                continue;
            }
            for blend in [false, true] {
                assert!(pipelines.get(&device, blend, samples, false, 0, grid, 0).is_some(), "{samples} samples, blend {blend}");
                expected += 1;
            }
        }
        // Each once: asking again hands back what was made.
        pipelines.get(&device, false, 1, false, 0, grid, 0);
        assert_eq!(count(), expected);
        // The half-float frame and motion blur's second output draw through their own.
        assert!(pipelines.get(&device, false, 1, true, 0, grid, 0).is_some(), "a half-float pipeline");
        assert!(pipelines.get(&device, false, 1, true, 1, grid, 0).is_some(), "a velocity pipeline");
        assert_eq!(count(), expected + 2);
    }

    /// A frame asks for a pipeline once and does without; the worker makes it.
    #[test]
    fn a_frame_asks_for_its_pipelines_and_does_not_make_them() {
        let Some(device) = MTLCreateSystemDefaultDevice() else { return };
        let pipelines = Pipelines::new(&device, SHADERS).expect("the plain shaders compile");
        let key = (1, true, 1, crate::render::shadow_grid(None), 3, BLENDED);
        assert!(!pipelines.soon(&device, key) && !pipelines.soon(&device, key), "asked for, not there yet");
        let waited = std::time::Instant::now();
        while !pipelines.soon(&device, key) {
            assert!(waited.elapsed() < std::time::Duration::from_secs(30), "the worker did not make it");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(pipelines.made.get(&key).flatten().is_some(), "made");
    }

    /// Two programs compile side by side: a product page with a dozen shows soon.
    #[test]
    fn jobs_run_side_by_side() {
        let (say, heard) = std::sync::mpsc::channel();
        let both = Arc::new(std::sync::Barrier::new(2));
        for _ in 0..2 {
            let (say, both) = (say.clone(), both.clone());
            on_worker(move || {
                both.wait();
                let _ = say.send(());
            });
        }
        for _ in 0..2 {
            heard.recv_timeout(std::time::Duration::from_secs(30)).expect("the second job started while the first one ran");
        }
    }

    /// The worker compiles a program off the thread that draws and hands it back by its number.
    #[test]
    fn the_worker_builds_a_program_off_the_frame() {
        let Some(device) = MTLCreateSystemDefaultDevice() else { return };
        let (source, layout) = slot_sources(&demo_slots());
        let children = layout.children.clone();
        compile(7, device, source, layout);
        let waited = std::time::Instant::now();
        let built = loop {
            // One lock, dropped before the next turn: the worker needs it to answer.
            let taken = {
                let mut done = worker().done.lock().expect("the worker is alive");
                done.iter().position(|(id, _)| *id == 7).map(|at| done.remove(at).1)
            };
            if let Some(built) = taken {
                break built;
            }
            assert!(waited.elapsed() < std::time::Duration::from_secs(30), "the worker did not answer");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let program = built.expect("every slot compiles");
        assert_eq!(program.layout.children, children, "the layout comes back with the program");
    }

    /// A slot that does not compile hands back the compiler's text, so a control shows the message
    /// instead of drawing nothing.
    #[test]
    fn a_broken_slot_reports_the_compiler() {
        let Some(device) = MTLCreateSystemDefaultDevice() else { return };
        let slots = Slots([Some("half4 main(float2 p) { return nonsense(p); }".into()), None, None, None, None], false, false, false, 0);
        // The way the worker builds one: the MSL first, then the compile.
        let error = Pipelines::new(&device, &slot_sources(&slots).0).err().expect("the slot does not compile");
        assert!(error.contains("nonsense"), "{error}");
    }
}

// ---------------------------------------------------------------------------------------------
// The post passes: bloom's chain and its last pass, from the shared GLSL translated while the
// crate built. Their MSL, entry points, uniform offsets and texture slots all come out of
// build.rs, so nothing here repeats what the shader says.

/// Where a translated program's fragment uniform block is bound: `vk_glsl::MSL_BUFFERS[1]`, which
/// that module declares and the generated MSL shows as `[[buffer(9)]]`. It is written here because
/// vk_glsl is not compiled on Apple -- the translation happened while the crate built.
const POST_BLOCK_BUFFER: usize = 9;

/// One uniform of a post program, where the translator put it in the block.
#[derive(Clone)]
struct PostUniform {
    name: Cow<'static, str>,
    block: usize,
    offset: u32,
    int: bool,
    rows: u32,
    columns: u32,
    count: u32,
    stride: u32,
}

/// One texture a post program reads, at the slot the Metal path binds it to.
#[derive(Clone)]
struct PostTexture {
    name: Cow<'static, str>,
    slot: usize,
}

/// A post pass: its two stages, the pipelines it has been asked for (one per target format), and
/// what its uniform block holds.
struct PostProgram {
    vs: Retained<ProtocolObject<dyn MTLFunction>>,
    fs: Retained<ProtocolObject<dyn MTLFunction>>,
    pipelines: Arc<Made<usize, Option<Pipeline>>>,
    uniforms: Cow<'static, [PostUniform]>,
    textures: Cow<'static, [PostTexture]>,
    /// The fragment block's size in bytes, rounded up as MSL wants it.
    block: usize,
}

/// The post passes a control draws with, built once for the context.
struct Post {
    down: PostProgram,
    up: PostProgram,
    last: PostProgram,
    tiles: PostProgram,
    near: PostProgram,
    blur: PostProgram,
    ao: PostProgram,
    ao_blur: PostProgram,
    shafts: PostProgram,
    dof: PostProgram,
}

impl Post {
    /// The three bloom passes from what build.rs translated. `None` = one of them would not
    /// compile, which is reported once and leaves the control drawing without glow.
    fn new(device: &Device) -> Option<Post> {
        macro_rules! program {
            ($name:literal) => {
                PostProgram::new(
                    device,
                    include_str!(concat!(env!("OUT_DIR"), "/", $name, ".vs.metal")),
                    include_str!(concat!(env!("OUT_DIR"), "/", $name, ".fs.metal")),
                    include!(concat!(env!("OUT_DIR"), "/", $name, ".layout.rs")),
                    include!(concat!(env!("OUT_DIR"), "/", $name, ".textures.rs")),
                )
            };
        }
        let post = Post {
            down: program!("post_down_fs")?,
            up: program!("post_up_fs")?,
            last: program!("post_last_fs")?,
            tiles: program!("post_tiles_fs")?,
            near: program!("post_near_fs")?,
            blur: program!("post_blur_fs")?,
            ao: program!("post_ao_fs")?,
            ao_blur: program!("post_ao_blur_fs")?,
            shafts: program!("post_shafts_fs")?,
            dof: program!("post_dof_fs")?,
        };
        // Each with the pipeline its pass draws through (`bloom`).
        for p in [&post.down, &post.up, &post.blur, &post.ao, &post.ao_blur, &post.shafts, &post.dof] {
            p.pipeline(device, HDR_FORMAT);
        }
        for p in [&post.tiles, &post.near] {
            p.pipeline(device, VELOCITY_FORMAT);
        }
        post.last.pipeline(device, COLOR_FORMAT);
        Some(post)
    }
}

impl PostProgram {
    fn new(device: &Device, vs_src: &str, fs_src: &str, uniforms: &'static [PostUniform], textures: &'static [PostTexture]) -> Option<PostProgram> {
        // Both stages are called `main_`: naga names every entry point that way.
        Self::made(device, (vs_src, "main_"), (fs_src, "main_"), Cow::Borrowed(uniforms), Cow::Borrowed(textures))
    }

    /// The app's post shader `text` in GL's last pass text, translated here (build.rs translates the
    /// built-in ones): as an intermediate pass (into a half-float level) or the last pass.
    fn custom(device: &Device, text: &str, intermediate: bool) -> Option<PostProgram> {
        // The passes' first row is the top here: the app still sees uv.y up, as on GL and .NET's Metal.
        let (mut fs, _) = super::post_last_text_y_down(text);
        if intermediate {
            fs = fs.replacen("#define DUI_POST", "#define DUI_INTERMEDIATE\n#define DUI_POST", 1);
        }
        let t = super::vk_glsl::translate_msl(super::POST_VS, &fs).map_err(|e| fail!("SkiaModel3D post shader: {e}")).ok()?;
        // As build.rs lays them out: every block's members by name, textures at half their binding.
        let uniforms = t.blocks.iter().enumerate().flat_map(|(i, b)| {
            b.members.iter().map(move |(name, m)| PostUniform { name: Cow::Owned(name.clone()), block: i, offset: m.offset, int: m.int, rows: m.rows, columns: m.columns, count: m.count, stride: m.stride })
        });
        let textures = t.textures.iter().map(|x| PostTexture { name: Cow::Owned(x.name.clone()), slot: (x.binding / 2) as usize });
        Self::made(device, (&t.vs, &t.vs_entry), (&t.fs, &t.fs_entry), Cow::Owned(uniforms.collect()), Cow::Owned(textures.collect()))
    }

    fn made(device: &Device, (vs_src, vs_entry): (&str, &str), (fs_src, fs_entry): (&str, &str), uniforms: Cow<'static, [PostUniform]>, textures: Cow<'static, [PostTexture]>) -> Option<PostProgram> {
        let library = |src: &str| device.newLibraryWithSource_options_error(&NSString::from_str(src), None).map_err(|e| fail!("SkiaModel3D post pass: {}", e.localizedDescription())).ok();
        let (vs_lib, fs_lib) = (library(vs_src)?, library(fs_src)?);
        let (vs, fs) = (vs_lib.newFunctionWithName(&NSString::from_str(vs_entry))?, fs_lib.newFunctionWithName(&NSString::from_str(fs_entry))?);
        // The block is the fragment one (index 1 of the three the translator keeps).
        let block = uniforms.iter().filter(|u| u.block == 1).map(|u| u.offset as usize + 4 * (u.rows * u.columns * u.count.max(1)) as usize).max().unwrap_or(0);
        Some(PostProgram { vs, fs, pipelines: Made::new(), uniforms, textures, block: block.div_ceil(16) * 16 })
    }

    /// The pipeline writing into `format`, made the first time it is asked for. A post pass never
    /// blends, never writes depth and never multisamples: it covers the target once.
    fn pipeline(&self, device: &Device, format: MTLPixelFormat) -> Option<Pipeline> {
        let key = format.0 as usize;
        if let Some(p) = self.pipelines.get(&key) {
            return p;
        }
        let made = (|| {
            let d = MTLRenderPipelineDescriptor::new();
            d.setVertexFunction(Some(&self.vs));
            d.setFragmentFunction(Some(&self.fs));
            // SAFETY: index 0 always exists.
            unsafe { d.colorAttachments().objectAtIndexedSubscript(0) }.setPixelFormat(format);
            d.setRasterSampleCount(1);
            device.newRenderPipelineStateWithDescriptor_error(&d).map_err(|e| fail!("SkiaModel3D post pipeline: {}", e.localizedDescription())).ok()
        })();
        self.pipelines.put(key, made.clone());
        made
    }

    /// `values` into the block bytes, by the uniform's name; an unknown name is ignored, as a GL
    /// uniform the compiler dropped would be.
    fn set(&self, out: &mut [u8], name: &str, values: &[f32]) {
        let Some(u) = self.uniforms.iter().find(|u| u.name == name && u.block == 1) else { return };
        let at = u.offset as usize;
        let per = (u.rows * u.columns) as usize;
        for (c, chunk) in values.chunks(per.max(1)).enumerate().take(u.count.max(1) as usize) {
            let start = at + c * if u.count > 1 { u.stride as usize } else { 0 };
            for (i, v) in chunk.iter().enumerate() {
                let bytes = if u.int { (*v as i32).to_le_bytes() } else { v.to_le_bytes() };
                let to = start + 4 * i;
                if let Some(dst) = out.get_mut(to..to + 4) {
                    dst.copy_from_slice(&bytes);
                }
            }
        }
    }
}

/// The app's post shader or chain for one frame: its last pass, its intermediate passes in order.
struct Custom<'a> {
    last: &'a Rc<PostProgram>,
    stages: &'a [Rc<PostProgram>],
    chain: Option<&'a crate::PostChain3D>,
    shaders: &'a super::Shaders<'a>,
}

impl Context {
    /// The post passes, made here if no frame asked for them ahead.
    fn post(&self) -> Option<Arc<Post>> {
        if let Some(post) = self.post.get(&()) {
            return post;
        }
        let post = Post::new(self.device()).map(Arc::new);
        self.post.put((), post.clone());
        post
    }

    /// The post passes are there; if not, the worker makes them.
    fn post_soon(&self) -> bool {
        let device = self.device.clone();
        self.post.soon((), move || Post::new(&device).map(Arc::new))
    }

    /// The app's post shader `text` as an intermediate pass or the last pass, built the first time.
    fn post_custom(&self, text: &str, intermediate: bool) -> Option<Rc<PostProgram>> {
        self.post()?;
        self.post_custom
            .borrow_mut()
            .entry((text.to_owned(), intermediate))
            .or_insert_with(|| PostProgram::custom(self.device(), text, intermediate).map(Rc::new))
            .clone()
    }

    /// After the scene is in `hdr.scene` (resolved): the glow's chain down and back up, then the
    /// scene plus its glow, tone mapped and in sRGB, into `output`. The same passes and the same
    /// gains as the GL path, from the same shader text.
    ///
    /// `aa`: smooth the edges in the last pass, for a scene drawn without multisampling.
    fn bloom(
        &self,
        commands: &ProtocolObject<dyn MTLCommandBuffer>,
        hdr: &Hdr,
        output: &Texture,
        bloom: Option<crate::Bloom>,
        blur: Option<crate::MotionBlur>,
        ao: Option<((crate::AmbientOcclusion, f32), Mat4)>,
        shafts: Option<super::Shafts>,
        dof: Option<crate::DepthOfField>,
        custom: Option<Custom>,
        inverse: Mat4,
        tone: (crate::ToneMapping, f32),
        aa: bool,
    ) -> Option<()> {
        let post = self.post()?;
        let device = self.device();
        // Without bloom the chain is skipped and the last pass adds no glow: motion blur rides on
        // the same half-float frame.
        let n = if bloom.is_some() { hdr.down.len() } else { 0 };
        let bloom = bloom.unwrap_or(crate::Bloom { strength: 0.0, ..Default::default() });
        let radius = bloom.radius.clamp(0.0, 1.0);
        let factor = |i: usize| {
            let f = super::BLOOM_FACTORS[i];
            f + (1.2 - 2.0 * f) * radius
        };
        let texel = |s: ISize| [1.0 / s.width as f32, 1.0 / s.height as f32];

        /// One pass: clear nothing, draw the three vertices that cover the target, end.
        fn pass(
            commands: &ProtocolObject<dyn MTLCommandBuffer>,
            device: &Device,
            program: &PostProgram,
            sampler: &ProtocolObject<dyn MTLSamplerState>,
            into: (&Texture, ISize),
            format: MTLPixelFormat,
            textures: &[(&str, &Texture)],
            set: impl FnOnce(&PostProgram, &mut [u8]),
        ) -> Option<()> {
            let descriptor = MTLRenderPassDescriptor::renderPassDescriptor();
            // SAFETY: index 0 always exists.
            let color = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
            color.setTexture(Some(into.0));
            // The pass covers every pixel, so what was there does not matter.
            color.setLoadAction(MTLLoadAction::DontCare);
            color.setStoreAction(MTLStoreAction::Store);
            let encoder = commands.renderCommandEncoderWithDescriptor(&descriptor)?;
            let pipeline = program.pipeline(device, format)?;
            encoder.setRenderPipelineState(&pipeline);
            for (name, texture) in textures {
                let Some(t) = program.textures.iter().find(|t| t.name == *name) else { continue };
                // SAFETY: the slot is the one the translated shader declares.
                unsafe {
                    encoder.setFragmentTexture_atIndex(Some(texture), t.slot);
                    encoder.setFragmentSamplerState_atIndex(Some(sampler), t.slot);
                }
            }
            let mut block = vec![0u8; program.block.max(16)];
            set(program, &mut block);
            set_fragment_bytes(&encoder, &block, POST_BLOCK_BUFFER);
            // SAFETY: three vertices, built from the vertex id; no vertex buffer is read.
            unsafe { encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3) };
            encoder.endEncoding();
            Some(())
        }

        // Motion blur: the largest move per block, then per tile, then over each tile's
        // neighbourhood, and the scene gathered along it at half size. Exactly the GL order.
        let blurred = match (blur, &hdr.motion, &hdr.velocity) {
            (Some(blur), Some(m), Some(velocity)) => {
                let shutter = blur.shutter.clamp(0.0, 2.0);
                let full = [hdr.size.width as f32, hdr.size.height as f32];
                for (into, from, from_px, side, every, scale) in [
                    (&m.blocks, velocity, hdr.size, super::BLUR_BLOCK, 2, [full[0] * shutter, full[1] * shutter]),
                    (&m.tiles, &m.blocks.0, m.blocks.1, super::BLUR_TILE / super::BLUR_BLOCK, 1, [1.0, 1.0]),
                ] {
                    pass(commands, device, &post.tiles, &self.post_sampler, (&into.0, into.1), VELOCITY_FORMAT, &[("u_velocity", from)], |p, b| {
                        p.set(b, "u_scale", &scale);
                        p.set(b, "u_size", &[from_px.width as f32, from_px.height as f32]);
                        p.set(b, "u_tile", &[side as f32]);
                        p.set(b, "u_step", &[every as f32]);
                        p.set(b, "u_max", &[super::BLUR_TILE as f32]);
                    })?;
                }
                pass(commands, device, &post.near, &self.post_sampler, (&m.near.0, m.near.1), VELOCITY_FORMAT, &[("u_tiles", &m.tiles.0)], |_, _| {})?;
                let samples = blur.samples.clamp(2, 32) as f32;
                pass(commands, device, &post.blur, &self.post_sampler, (&m.blurred.0, m.blurred.1), HDR_FORMAT, &[("u_scene", &hdr.scene), ("u_velocity", velocity), ("u_near", &m.near.0)], |p, b| {
                    p.set(b, "u_shutter", &[shutter]);
                    p.set(b, "u_samples", &[samples]);
                    p.set(b, "u_size", &full);
                })?;
                Some((&m.blurred.0, &m.near.0))
            }
            _ => None,
        };
        // Ambient occlusion from the depth in the second target (`.ba` after the velocity), then
        // blurred along the rows into the other level and along its columns back.
        let ao_view = match (ao, &hdr.ao, &hdr.velocity) {
            (Some(((a, radius), inverse)), Some([raw, other]), Some(second)) => {
                let radius = radius.max(1e-6);
                let (inverse, ba) = (inverse.to_cols_array(), hdr.motion.is_some() as i32 as f32);
                pass(commands, device, &post.ao, &self.post_sampler, (&raw.0, raw.1), HDR_FORMAT, &[("u_depth", second)], |p, b| {
                    p.set(b, "u_inverse", &inverse);
                    p.set(b, "u_radius", &[radius]);
                    p.set(b, "u_intensity", &[a.intensity.max(0.0)]);
                    p.set(b, "u_ba", &[ba]);
                    // The passes' first row is the top of the scene's clip space here.
                    p.set(b, "u_y_down", &[1.0]);
                })?;
                for (from, into, dir) in [(raw, other, [1.0, 0.0]), (other, raw, [0.0, 1.0])] {
                    pass(commands, device, &post.ao_blur, &self.post_sampler, (&into.0, into.1), HDR_FORMAT, &[("u_ao", &from.0)], |p, b| {
                        p.set(b, "u_apart", &[radius * 0.5]);
                        p.set(b, "u_dir", &dir);
                    })?;
                }
                Some(&raw.0)
            }
            _ => None,
        };
        // Light shafts: the sun's light along each ray toward it, then smoothed along the ray.
        let shafts_view = match (shafts, &hdr.shafts, &hdr.velocity) {
            (Some(s), Some([raw, smooth]), Some(second)) => {
                let aspect = hdr.size.width as f32 / hdr.size.height.max(1) as f32;
                // The passes' first row is the top of the scene here: the sun's y the other way.
                let sun = [s.sun[0], 1.0 - s.sun[1]];
                let ba = hdr.motion.is_some() as i32 as f32;
                for (into, from, index) in [(raw, second, 0.0), (smooth, &raw.0, 1.0)] {
                    pass(commands, device, &post.shafts, &self.post_sampler, (&into.0, into.1), HDR_FORMAT, &[("u_depth", second), ("u_src", from)], |p, b| {
                        p.set(b, "u_ba", &[ba]);
                        p.set(b, "u_sun", &sun);
                        p.set(b, "u_disc", &[s.disc]);
                        p.set(b, "u_aspect", &[aspect]);
                        p.set(b, "u_length", &[s.length]);
                        p.set(b, "u_pass", &[index]);
                    })?;
                }
                Some((&smooth.0, s.color))
            }
            _ => None,
        };
        // Depth of field: the scene gathered over each pixel's blur circle, at half size (GL's).
        let ba = [hdr.motion.is_some() as i32 as f32];
        let inverse = inverse.to_cols_array();
        let dof_params = dof.map(|d| [d.focus_distance.max(0.0), d.focus_range.max(0.0), d.aperture.max(0.0), d.max_blur.max(0.0)]);
        let dof_view = match (dof_params, &hdr.dof, &hdr.velocity) {
            (Some(values), Some(half), Some(second)) => {
                pass(commands, device, &post.dof, &self.post_sampler, (&half.0, half.1), HDR_FORMAT, &[("u_scene", &hdr.scene), ("u_dof_depth", second)], |p, b| {
                    p.set(b, "u_dof_ba", &ba);
                    p.set(b, "u_dof_inverse", &inverse);
                    p.set(b, "u_dof", &values);
                })?;
                Some(&half.0)
            }
            _ => None,
        };
        // The app's values for its post shaders, at the size of the pass.
        let app_values = |p: &PostProgram, b: &mut [u8], at: ISize, shaders: &super::Shaders| {
            p.set(b, "u_dof_ba", &ba);
            p.set(b, "u_dof_inverse", &inverse);
            p.set(b, "iTime", &[shaders.time]);
            p.set(b, "iResolution", &[at.width as f32, at.height as f32]);
            for (name, v) in shaders.uniforms {
                p.set(b, name, v);
            }
        };
        let depth = hdr.velocity.as_ref().unwrap_or(&self.blank_child);
        let (mut previous, mut input) = (&hdr.scene, &hdr.scene);
        if let Some(Custom { stages, chain: Some(c), shaders, .. }) = &custom {
            let plan = &c.0;
            for (i, &slot) in plan.outputs.iter().enumerate() {
                let out = &hdr.extra[slot];
                let tap = plan.inputs[i].map_or(&hdr.scene, |j| &hdr.extra[j].0);
                pass(commands, device, &stages[i], &self.post_sampler, (&out.0, out.1), HDR_FORMAT, &[("u_scene", &hdr.scene), ("u_dof_depth", depth), ("u_previous", previous), ("u_input", tap)], |p, b| app_values(p, b, out.1, shaders))?;
                previous = &out.0;
            }
            input = plan.inputs.last().copied().flatten().map_or(&hdr.scene, |j| &hdr.extra[j].0);
        }
        if n >= 2 {
            for i in 0..n {
                let (from, size) = if i == 0 { (&hdr.scene, hdr.size) } else { (&hdr.down[i - 1].0, hdr.down[i - 1].1) };
                let threshold = if i == 0 { bloom.threshold.max(0.0) } else { -1.0 };
                let t = texel(size);
                pass(commands, device, &post.down, &self.post_sampler, (&hdr.down[i].0, hdr.down[i].1), HDR_FORMAT, &[("u_src", from)], |p, b| {
                    p.set(b, "u_texel", &t);
                    p.set(b, "u_threshold", &[threshold]);
                })?;
            }
            for i in (0..n - 1).rev() {
                // The smallest level's own bright parts, or the glow gathered below this level.
                let (from, gain) = if i == n - 2 { (&hdr.down[n - 1], factor(n - 1)) } else { (&hdr.up[i + 1], 1.0) };
                let t = texel(from.1);
                let level_gain = factor(i);
                pass(commands, device, &post.up, &self.post_sampler, (&hdr.up[i].0, hdr.up[i].1), HDR_FORMAT, &[("u_small", &from.0), ("u_level", &hdr.down[i].0)], |p, b| {
                    p.set(b, "u_texel", &t);
                    p.set(b, "u_small_gain", &[gain]);
                    p.set(b, "u_level_gain", &[level_gain]);
                })?;
            }
        }
        // The glow the last pass adds: the top of the chain, or nothing when there is no chain.
        let glow = if n >= 2 { &hdr.up[0].0 } else { &self.blank_child };
        let strength = if n >= 2 { bloom.strength } else { 0.0 };
        let (tone_kind, exposure) = (tone.0 as i32 as f32, tone.1);
        pass(
            commands,
            device,
            custom.as_ref().map_or(&post.last, |c| &**c.last),
            &self.post_sampler,
            (output, hdr.size),
            COLOR_FORMAT,
            &[
                ("u_scene", &hdr.scene),
                ("u_bloom", glow),
                ("u_blurred", blurred.map_or(&hdr.scene, |(b, _)| b)),
                ("u_near", blurred.map_or(&self.blank_child, |(_, n)| n)),
                ("u_ao", ao_view.unwrap_or(&self.blank_child)),
                ("u_shafts", shafts_view.map_or(&self.blank_child, |s| s.0)),
                ("u_dofed", dof_view.unwrap_or(&self.blank_child)),
                ("u_dof_depth", depth),
                ("u_previous", previous),
                ("u_input", input),
            ],
            |p, b| {
                if let Some(c) = &custom {
                    app_values(p, b, hdr.size, c.shaders);
                }
                p.set(b, "u_dof_on", &[dof_view.is_some() as i32 as f32]);
                p.set(b, "u_dof_ba", &ba);
                p.set(b, "u_dof_inverse", &inverse);
                p.set(b, "u_dof", &dof_params.unwrap_or([0.0; 4]));
                p.set(b, "u_strength", &[strength]);
                p.set(b, "u_tone", &[tone_kind]);
                p.set(b, "u_exposure", &[exposure]);
                p.set(b, "u_blur", &[blurred.is_some() as i32 as f32]);
                p.set(b, "u_aa", &[aa as i32 as f32]);
                p.set(b, "u_ao_on", &[if ao_view.is_none() { 0.0 } else if super::debug_flag("aoshow") { 2.0 } else { 1.0 }]);
                p.set(b, "u_shafts_on", &[if shafts_view.is_none() { 0.0 } else if super::debug_flag("shaftsshow") { 2.0 } else { 1.0 }]);
                p.set(b, "u_shafts_color", &shafts_view.map_or([0.0; 3], |s| s.1));
            },
        )?;
        Some(())
    }
}

/// Half-float pixels as one texture of `levels` mip levels, or one level for the rough bands. The
/// rows are given as they come: the environment shader reads them the way the GL path does.
fn half_float_texture(device: &Device, levels: &[(u32, u32, Vec<u16>)]) -> Option<Texture> {
    let (w, h, _) = *levels.first()?;
    // SAFETY: a valid format and a size above zero.
    let d = unsafe { MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(HDR_FORMAT, w.max(1) as usize, h.max(1) as usize, levels.len() > 1) };
    // SAFETY: at least one level, and each is given below.
    unsafe { d.setMipmapLevelCount(levels.len().max(1)) };
    d.setUsage(MTLTextureUsage::ShaderRead);
    d.setStorageMode(cpu_storage());
    let t = device.newTextureWithDescriptor(&d)?;
    for (level, (w, h, px)) in levels.iter().enumerate() {
        let (w, h) = ((*w).max(1) as usize, (*h).max(1) as usize);
        if px.len() < w * h * 4 {
            return None;
        }
        let region = MTLRegion { origin: MTLOrigin { x: 0, y: 0, z: 0 }, size: MTLSize { width: w, height: h, depth: 1 } };
        // SAFETY: `px` holds w x h RGBA half floats, rows of 8 x w bytes.
        unsafe { t.replaceRegion_mipmapLevel_withBytes_bytesPerRow(region, level, NonNull::new(px.as_ptr() as *mut c_void)?, 8 * w) };
    }
    Some(t)
}

impl Context {
    /// The panorama and its rough bands for this environment, uploaded the first time it is drawn
    /// with and kept while the context lives.
    fn env_textures(&mut self, data: &crate::env::EnvData) -> Option<()> {
        if self.envs.contains_key(&data.id) {
            return Some(());
        }
        let device = &self.device().to_owned();
        let levels = half_float_texture(device, &data.levels)?;
        let rough = half_float_texture(device, std::slice::from_ref(&data.rough))?;
        self.envs.insert(data.id, (levels, rough));
        Some(())
    }
}

impl super::Upload for Context {
    type Picture = Texture;
    type Surface = Option<Primitive>;
    type Morph = Buffer;
    /// The texture, and how many rows it has.
    type Part = (Texture, u32);

    fn picture(&mut self, image: &(Vec<u8>, u32, u32), part: &mut Option<(Texture, u32)>) -> Option<Texture> {
        Some(self.rows(image, part)?.unwrap_or_else(|| self.blank.clone()))
    }

    fn surface(&mut self, p: &crate::scene::Primitive) -> Option<Primitive> {
        let device = self.device();
        let n = p.positions.len();
        if n == 0 || p.indices.is_empty() {
            return None;
        }
        // Missing attributes get the WebGL2 defaults: no normal, texture point 0,
        // no joints, all weight on the first.
        let or = |v: &[u8], default: Vec<u8>| if v.is_empty() { default } else { v.to_vec() };
        let normals = or(bytes(&p.normals), bytes(&vec![[0f32; 3]; n]).to_vec());
        let uvs = or(bytes(&p.uvs), bytes(&vec![[0f32; 2]; n]).to_vec());
        let joints = or(bytes(&p.joints), bytes(&vec![[0f32; 4]; n]).to_vec());
        let weights = or(bytes(&p.weights), bytes(&vec![[1f32, 0.0, 0.0, 0.0]; n]).to_vec());
        let outline = super::outline_normals(p);
        // No tangents: w 0, the normal map's frame then comes from the screen.
        let tangents = or(bytes(&p.tangents), bytes(&vec![[0f32; 4]; n]).to_vec());
        let vertices = [
            buffer(device, bytes(&p.positions))?,
            buffer(device, &normals)?,
            buffer(device, &uvs)?,
            buffer(device, &joints)?,
            buffer(device, &weights)?,
            buffer(device, bytes(&outline))?,
            buffer(device, &tangents)?,
        ];
        // Vertex colors and map points: white and 0 where only the other is in the file.
        let extra = if p.colors.is_empty() && p.map_uvs[0].is_empty() {
            None
        } else {
            let four = |v: &[[f32; 4]], default: [f32; 4]| if v.is_empty() { bytes(&vec![default; n]).to_vec() } else { bytes(v).to_vec() };
            Some([buffer(device, &four(&p.colors, [1.0; 4]))?, buffer(device, &four(&p.map_uvs[0], [0.0; 4]))?, buffer(device, &four(&p.map_uvs[1], [0.0; 4]))?])
        };
        Some(Primitive { vertices, extra, indices: buffer(device, bytes(&p.indices))?, count: p.indices.len(), lods: Default::default() })
    }

    fn morph(&mut self, deltas: &Vec<[f32; 4]>) -> Option<Buffer> {
        buffer(self.device(), bytes(deltas))
    }
}

#[cfg(world_metal)]
pub(crate) mod world;

fn with_context<T>(gpu: &mut Gpu, draw: impl FnOnce(&mut Context, &mut Gpu) -> Option<T>) -> Option<T> {
    let epoch = gpu.epoch();
    CONTEXT.with_borrow_mut(|slot| {
        if slot.as_ref().is_none_or(|c| c.epoch != epoch) {
            *slot = Context::new(gpu, epoch);
        }
        let context = slot.as_mut()?;
        if !context.world_images.is_empty() {
            let completed = gpu.completed_serial();
            context.world_images.retain(|(serial, _)| *serial > completed);
        }
        draw(context, gpu)
    })
}
