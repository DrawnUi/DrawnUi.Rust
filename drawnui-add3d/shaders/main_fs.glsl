#version 300 es
precision mediump float;
in vec3 v_nrm;
in vec3 v_pos;
#ifdef DUI_SHADOWS
centroid in vec3 v_shadow_pos;
#define DUI_SHADOW_AT v_shadow_pos
#else
#define DUI_SHADOW_AT v_pos
#endif
in vec2 v_uv;
in vec4 v_tan;
in vec4 v_color;
uniform vec4 u_color;
#ifdef DUI_INSTANCING
uniform bool u_instanced;
flat in vec4 v_icolor;
flat in vec3 v_ifield;
#endif
uniform float u_rough;
uniform float u_cut;
// The material's maps (`scene::Maps`): which are on (1 normal, 2 metallic-roughness, 4 emissive,
// 8 occlusion), their textures and factors.
uniform int u_maps;
#ifdef DUI_MAP_UV
in vec4 v_uv_nm;
in vec4 v_uv_ea;
#define DUI_UV(stream) (((u_maps & 32) != 0) ? (stream) : v_uv)
#else
#define DUI_UV(stream) v_uv
#endif
uniform sampler2D u_normal_map;
uniform float u_normal_scale;
uniform sampler2D u_mr_map;
uniform float u_metal;
// glTF KHR_materials_clearcoat: a clear lacquer over the surface, its strength (0 = none) and roughness.
uniform vec2 u_clearcoat;
// glTF KHR_materials_anisotropy: its strength (0 = none) and the cosine and sine of the direction's
// turn from the tangent.
uniform vec3 u_anisotropy;
// glTF KHR_materials_transmission (+ ior, + volume thickness), thin as three.js: how much light
// goes through (0 = none), the index of refraction and how far the light travels inside, in scene
// units. `u_transmit_map` holds the frame drawn so far, `u_transmit_vp` the scene's view-projection.
uniform vec3 u_transmission;
uniform sampler2D u_transmit_map;
uniform mat4 u_transmit_vp;
uniform vec3 u_emissive;
uniform sampler2D u_emissive_map;
uniform sampler2D u_occlusion_map;
uniform float u_occlusion_strength;
uniform vec4 u_eye;
uniform bool u_textured;
uniform sampler2D u_texture;
uniform vec3 u_light;
uniform int u_look;
uniform int u_tone;
uniform float u_exposure;
// 1 with bloom: light out as it is (linear, brighter than white kept), the last pass tone maps it.
uniform int u_hdr;
uniform int u_fog;
uniform vec3 u_fog_color;
uniform vec2 u_fog_range;
uniform bool u_outline_pass;
uniform vec4 u_outline_color;
#ifdef DUI_INSTANCING
uniform highp mat4 u_field_one;
#define u_field (u_instanced ? mat4(u_field_one[0], u_field_one[1], u_field_one[2], vec4(v_ifield, 1.0)) : u_field_one)
#else
uniform highp mat4 u_field_one;
#define u_field u_field_one
#endif
uniform highp int u_pick;
uniform float u_pick_id;
// Motion blur: 1 = write how far this point moved on screen since the frame before (half the
// clip-space move: uv units) into o_velocity; 0 = nothing (a blended surface leaves what is under it).
// Ambient occlusion: 2 = the depth (1 - z) in .rg as two half floats: the value cut to 8 bits, and
// what was cut, times 256 over the value (never below what a half float keeps); 3 = the move in .rg
// and the depth in .ba. 8 bits: a multisampled edge's average of two neighbouring values is still
// a half float, so the edge keeps every bit.
uniform int u_velocity;
// A mirror floor's pass (`u_mirror_fade.x` > 0, the strength): the scene drawn once more, mirrored
// across the floor. A point's height above the floor (`u_mirror`: the plane in the world, normal
// and offset) fades its reflection out by `u_mirror_fade.y` (1 / the height where it is gone);
// what lies below the floor is not reflected.
uniform highp vec4 u_mirror;
uniform vec2 u_mirror_fade;
in highp vec4 v_clip;
in highp vec4 v_before;
layout(location=0) out vec4 o_color;
layout(location=1) out vec4 o_velocity;
//!include shadow.glsl

// A tangent-space normal map's color (rgb = n * 0.5 + 0.5, green up, as glTF normal textures) on
// normal `n`, its frame from the surface's texture coordinates on screen.
vec3 dui_perturb(vec3 n, vec3 rgb, vec2 uv) {
    vec3 dp1 = dFdx(v_pos), dp2 = dFdy(v_pos);
    vec2 duv1 = dFdx(uv), duv2 = dFdy(uv);
    vec3 dp2perp = cross(dp2, n), dp1perp = cross(n, dp1);
    vec3 t = dp2perp * duv1.x + dp1perp * duv2.x;
    vec3 b = dp2perp * duv1.y + dp1perp * duv2.y;
    float scale = inversesqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
    vec3 m = rgb * 2.0 - 1.0;
    // v runs down the image, the map's green up.
    return normalize(mat3(t * scale, -b * scale, n) * m);
}
// The material's normal map on `n`: along the file's tangents (w = the bitangent's sign, 0 = none),
// else as `dui_perturb`.
vec3 dui_normal_map(vec3 n) {
    vec3 m = texture(u_normal_map, DUI_UV(v_uv_nm.xy)).rgb * 2.0 - 1.0;
    m.xy *= u_normal_scale;
    if (v_tan.w == 0.0) return dui_perturb(n, m * 0.5 + 0.5, DUI_UV(v_uv_nm.xy));
    vec3 t = normalize(v_tan.xyz - n * dot(n, v_tan.xyz));
    vec3 b = cross(n, t) * sign(v_tan.w);
    return normalize(mat3(t, b, n) * m);
}
// The direction brushed metal is drawn along (glTF KHR_materials_anisotropy): the file's tangents,
// else the texture's u along the surface, else around the up axis (a lathe's rings); turned by the
// material's rotation.
vec3 dui_aniso_dir(vec3 n) {
    vec3 t;
    if (v_tan.w != 0.0) t = v_tan.xyz;
    else {
        vec3 dp1 = dFdx(v_pos), dp2 = dFdy(v_pos);
        vec2 duv1 = dFdx(v_uv), duv2 = dFdy(v_uv);
        t = cross(dp2, n) * duv1.x + cross(n, dp1) * duv2.x;
    }
    t -= n * dot(n, t);
    if (dot(t, t) < 1e-12) t = cross(abs(n.y) < 0.99 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0), n);
    t = normalize(t);
    // ponytail: the bitangent's sign is not read, so a mirrored texture turns the other way.
    return t * u_anisotropy.y + cross(n, t) * u_anisotropy.z;
}
// The normal an anisotropic surface mirrors along, as three.js: bent across the brushing toward
// the viewer, more so the stronger and smoother it is.
vec3 dui_aniso_bent(vec3 n, vec3 v, vec3 dir, float rough) {
    vec3 across = cross(n, dir);
    vec3 bent = normalize(cross(cross(across, v), across));
    float k = 1.0 - u_anisotropy.x * (1.0 - rough);
    return normalize(mix(bent, n, k * k * k * k));
}
// The environment (`crate::Environment`): an equirectangular panorama with its levels, each half
// the one before, and its diffuse light as 9 spherical harmonics (env.rs).
uniform sampler2D u_env;
// The rougher surfaces' bands, 64 x 32 each, roughness ROUGH_64 to 1 (env.rs).
uniform sampler2D u_env_rough;
uniform int u_env_on;
uniform vec4 u_env_sh[9];
// Intensity, the turn's cosine and sine, the level 64 wide.
uniform vec4 u_env_look;
//!include env.glsl

// The light a surface facing `n` gets from all around (white, linear).
vec3 dui_env_diffuse(vec3 n) {
    vec3 d = dui_env_dir(n);
    vec3 e = u_env_sh[0].rgb * 0.282095 + u_env_sh[1].rgb * (0.488603 * d.y) + u_env_sh[2].rgb * (0.488603 * d.z)
        + u_env_sh[3].rgb * (0.488603 * d.x) + u_env_sh[4].rgb * (1.092548 * d.x * d.y) + u_env_sh[5].rgb * (1.092548 * d.y * d.z)
        + u_env_sh[6].rgb * (0.315392 * (3.0 * d.z * d.z - 1.0)) + u_env_sh[7].rgb * (1.092548 * d.x * d.z)
        + u_env_sh[8].rgb * (0.546274 * (d.x * d.x - d.y * d.y));
    return max(e, 0.0) * u_env_look.x;
}
// The environment's light on a surface (`albedo`, glTF `metal` and `rough`) seen from `v`, as
// three.js' MeshStandardMaterial takes it: what it mirrors along the reflected ray from a level as
// blurred as it is rough, weighted by Karis' analytic environment BRDF (UE4 mobile), the light
// bounced more than once inside rough metal (Fdez-Aguera 2019), and the diffuse light under what
// the surface mirrors.
// Karis' analytic environment BRDF (scale, bias of f0) for a surface of `rough` seen from `v`.
vec2 dui_env_ab(vec3 n, vec3 v, float rough) {
    vec4 k = rough * vec4(-1.0, -0.0275, -0.572, 0.022) + vec4(1.0, 0.0425, 1.04, -0.04);
    float a004 = min(k.x * k.x, exp2(-9.28 * clamp(dot(n, v), 0.0, 1.0))) * k.x + k.y;
    return vec2(-1.04, 1.04) * a004 + k.zw;
}
// What a surface of `rough` mirrors along the reflected ray, blurred with GGX for its roughness when
// the panorama was read (env.rs): the levels down to 64 wide at three.js' roughness for their size,
// then the bands.
vec3 dui_env_mirror(vec3 n, vec3 v, float rough) {
    vec2 uv = dui_env_uv(dui_env_dir(reflect(-v, n)));
    vec3 mirrored;
    if (rough <= 0.21552) {
        mirrored = textureLod(u_env, uv, clamp(u_env_look.w + 4.0 + 2.0 * log2(max(1.16 * rough, 1e-4)), 0.0, u_env_look.w)).rgb;
    } else {
        float t = (rough - 0.21552) / (1.0 - 0.21552) * 6.0;
        float b = min(floor(t), 5.0);
        float y = clamp(uv.y * 32.0, 0.5, 31.5);
        vec3 lo = textureLod(u_env_rough, vec2(uv.x, (b * 32.0 + y) / 224.0), 0.0).rgb;
        vec3 hi = textureLod(u_env_rough, vec2(uv.x, (b * 32.0 + 32.0 + y) / 224.0), 0.0).rgb;
        mirrored = mix(lo, hi, t - b);
    }
    return mirrored * u_env_look.x;
}
// `ns`: the normal it mirrors along (bent on brushed metal), `n` the one its diffuse light comes to.
vec3 dui_env_light(vec3 n, vec3 ns, vec3 v, vec3 albedo, float metal, float rough) {
    vec2 ab = dui_env_ab(ns, v, rough);
    vec3 f0 = mix(vec3(0.04), albedo, metal);
    vec3 single = f0 * ab.x + ab.y;
    float ems = 1.0 - (ab.x + ab.y);
    vec3 favg = f0 + (1.0 - f0) * 0.047619;
    vec3 multi = single * favg / (1.0 - ems * favg) * ems;
    vec3 diffuse = dui_env_diffuse(n);
    vec3 mirrored = dui_env_mirror(ns, v, rough);
    vec3 all_ = single + multi;
    return mirrored * single + multi * diffuse + albedo * (1.0 - metal) * (1.0 - max(max(all_.r, all_.g), all_.b)) * diffuse;
}
// What a surface mirrors of `env` (the sky in the reflected direction, linear): glass and lacquer
// at grazing angles (Schlick, 4% head-on), metal in its own color; rough surfaces mirror nothing.
vec3 dui_reflect(vec3 env, float n_dot_v, vec3 albedo, float metal, float rough) {
    float gloss = 1.0 - clamp(rough, 0.0, 1.0);
    vec3 f0 = mix(vec3(0.04), albedo, metal);
    vec3 f = f0 + (1.0 - f0) * pow(1.0 - clamp(n_dot_v, 0.0, 1.0), 5.0);
    return env * f * gloss * gloss;
}
//!include tone.glsl

//DUI_SLOTS
void dui_surface() {
    // A uniform branch: frames with no second target pay nothing for it.
    o_velocity = vec4(0.0);
    if (u_velocity != 0) {
        float far = 1.0 - gl_FragCoord.z;
        float far_hi = unpackHalf2x16(packHalf2x16(vec2(far, 0.0)) & 0xFFFCu).x;
        vec2 depth = vec2(far_hi, far_hi > 0.0 ? (far - far_hi) / far_hi * 256.0 : 0.0);
        vec2 move = (v_clip.xy / v_clip.w - v_before.xy / v_before.w) * 0.5;
        o_velocity = u_velocity == 1 ? vec4(move, 0.0, 1.0) : u_velocity == 2 ? vec4(depth, 0.0, 1.0) : vec4(move, depth);
    }
    if (u_outline_pass) { o_color = vec4((u_hdr != 0 ? pow(u_outline_color.rgb, vec3(2.2)) : u_outline_color.rgb) * u_outline_color.a, u_outline_color.a); return; }
#ifdef DUI_INPUTS
    // The slots' 3D inputs, in the lights' space (lights::LIGHTS_SKSL): the surface point, its
    // normal facing the viewer and the direction toward the viewer.
    iPosition = (u_field * vec4(v_pos, 1.0)).xyz;
    iNormal = normalize(mat3(u_field) * (gl_FrontFacing ? v_nrm : -v_nrm));
    iViewDirection = normalize(u_eye.w > 0.5 ? (u_field * vec4(u_eye.xyz, 1.0)).xyz - iPosition : mat3(u_field) * u_eye.xyz);
#endif
#ifdef DUI_COLOR
    // The slot's color (premultiplied sRGB, as Skia's) in place of the material's.
    vec4 dui_c = dui_color(v_uv * u_shader_size);
    vec4 c = vec4(pow(dui_c.rgb / max(dui_c.a, 1e-5), vec3(2.2)), dui_c.a);
#else
    vec4 c = u_color;
#ifdef DUI_INSTANCING
    if (u_instanced) c = v_icolor;
#endif
    c *= v_color;
    // glTF colors are linear; textures are sRGB: light in linear, show in sRGB.
    if (u_textured) { vec4 t = texture(u_texture, v_uv); c *= vec4(pow(t.rgb, vec3(2.2)), t.a); }
#endif
#ifdef DUI_ALPHA
    c.a *= dui_alpha(v_uv * u_shader_size).a;
#endif
#ifdef DUI_CUT
    if (c.a < u_cut) discard;
#endif
    if (u_pick == 3) { o_color = vec4(0.0); return; }
    // A pick (one pixel under a tap), two passes: the surface (its id, signed as the normal's z),
    // the texture coordinate and the normal's x; then the point and the normal's y.
    if (u_pick > 0) {
        vec3 dui_n = normalize(gl_FrontFacing ? v_nrm : -v_nrm);
        o_color = u_pick == 1 ? vec4(dui_n.z < 0.0 ? -u_pick_id : u_pick_id, v_uv, dui_n.x) : vec4(v_pos, dui_n.y);
        return;
    }
    vec3 n = normalize(v_nrm);
    if (!gl_FrontFacing) n = -n;
    // The lacquer lies on the surface as built: the normal maps and the normal slot stay under it.
    vec3 dui_coat_n = n;
    float rough = u_rough;
    float metal = u_metal;
    float ao = 1.0;
    // glTF KHR_materials_unlit (map bit 16): the color as it is, toned and fogged as the rest.
    bool dui_unlit = (u_maps & 16) != 0;
    vec3 glow = dui_unlit ? vec3(0.0) : u_emissive;
    if ((u_maps & 1) != 0) n = dui_normal_map(n);
    if ((u_maps & 2) != 0) { vec4 mr = texture(u_mr_map, DUI_UV(v_uv_nm.zw)); rough *= mr.g; metal *= mr.b; }
    if ((u_maps & 4) != 0) glow *= pow(texture(u_emissive_map, DUI_UV(v_uv_ea.xy)).rgb, vec3(2.2));
    if ((u_maps & 8) != 0) ao = 1.0 + u_occlusion_strength * (texture(u_occlusion_map, DUI_UV(v_uv_ea.zw)).r - 1.0);
#ifdef DUI_NORMAL
    n = dui_perturb(n, dui_normal(v_uv * u_shader_size).rgb, v_uv);
#endif
    vec3 dui_view = u_eye.w > 0.5 ? normalize(u_eye.xyz - v_pos) : normalize(u_eye.xyz);
    vec3 dui_aniso = vec3(0.0);
    vec3 ns = n;
    if (u_anisotropy.x > 0.0) { dui_aniso = dui_aniso_dir(n); ns = dui_aniso_bent(n, dui_view, dui_aniso, clamp(rough, 0.0, 1.0)); }
    float sun = max(dot(n, u_light), 0.0);
    if (u_shadow_count > 0 && !dui_unlit) sun *= dui_light_shadow(-1, (u_field * vec4(DUI_SHADOW_AT, 1.0)).xyz, normalize(mat3(u_field) * dui_coat_n));
    float sky = 0.5 + 0.5 * n.y;
    vec3 lit;
#ifdef DUI_LIGHTS
    // The app's lights (lights::LIGHTS_SKSL), in their own space.
    vec3 dui_fp = (u_field * vec4(v_pos, 1.0)).xyz;
    vec3 dui_fn = normalize(mat3(u_field) * n);
    vec3 dui_eye = normalize(u_eye.w > 0.5 ? (u_field * vec4(u_eye.xyz, 1.0)).xyz - dui_fp : mat3(u_field) * u_eye.xyz);
    if (dui_unlit || u_look == 2) lit = c.rgb;
    else if (u_look == 1) lit = lightToon(dui_fp, dui_fn, c.rgb);
    else {
        // Metal lights little by diffuse light; smooth surfaces mirror the app's sky.
        lit = lightSurface(dui_fp, dui_fn, dui_eye, c.rgb * (1.0 - 0.8 * metal), rough);
        if (u_env_on != 0) {
            // The environment in place of the sky: its light from all around, what it mirrors.
            vec3 v = u_eye.w > 0.5 ? normalize(u_eye.xyz - v_pos) : normalize(u_eye.xyz);
            lit += dui_env_light(n, ns, v, c.rgb, metal, rough) * ao;
        } else {
            vec3 dui_r = reflect(-dui_eye, normalize(mat3(u_field) * ns));
            lit += dui_reflect(mix(iSkyBottom, iSkyTop, 0.5 + 0.5 * dui_r.z), dot(dui_fn, dui_eye), c.rgb, metal, rough) * ao;
        }
    }
#else
    if (dui_unlit || u_look == 2) lit = c.rgb;                     // flat or unlit: the color as it is
    else if (u_look == 1) lit = c.rgb * (sun > 0.35 ? 1.0 : 0.62);  // toon: lit and shade, two tones
    else if (u_env_on != 0) {
        // The environment alone lights it, as three.js with `scene.environment` and no lights.
        vec3 v = u_eye.w > 0.5 ? normalize(u_eye.xyz - v_pos) : normalize(u_eye.xyz);
        lit = dui_env_light(n, ns, v, c.rgb, metal, rough) * ao;
    }
    else {
        // A key light, a soft fill from the other side, the sky; a highlight as glossy as the
        // material is smooth (glTF roughness 1 = none).
        // Metal (glTF metallic 1): little diffuse light, the sky and the highlight in its own color.
        float fill = max(dot(n, normalize(vec3(-u_light.x, 0.3, -u_light.z))), 0.0);
        lit = c.rgb * ((0.24 + 0.20 * sky) * ao + mix(0.68 * sun + 0.22 * fill, 0.2 * sun, metal));
        float gloss = 1.0 - clamp(rough, 0.0, 1.0);
        if (gloss > 0.01 && sun > 0.0) {
            vec3 v = u_eye.w > 0.5 ? normalize(u_eye.xyz - v_pos) : normalize(u_eye.xyz);
            vec3 h = normalize(u_light + v);
            float e = mix(6.0, 90.0, gloss * gloss);
            float s;
            if (u_anisotropy.x > 0.0) {
                // Brushed (Ashikhmin-Shirley): the highlight stretched across the brushing.
                float ht = dot(h, dui_aniso), hb = dot(h, cross(n, dui_aniso)), hn = max(dot(n, h), 0.0);
                float et = e * (1.0 - 0.95 * u_anisotropy.x);
                s = pow(hn, (et * ht * ht + e * hb * hb) / max(1.0 - hn * hn, 1e-4));
            } else s = pow(max(dot(n, h), 0.0), e);
            lit += mix(vec3(1.0), c.rgb, metal) * ((0.55 + 0.45 * metal) * gloss * gloss * s);
        }
        // Smooth surfaces mirror a neutral sky: ground below, light above.
        vec3 v = u_eye.w > 0.5 ? normalize(u_eye.xyz - v_pos) : normalize(u_eye.xyz);
        vec3 r = reflect(-v, ns);
        lit += dui_reflect(mix(vec3(0.16), vec3(0.62, 0.66, 0.72), 0.5 + 0.5 * r.y), dot(ns, v), c.rgb, metal, rough) * ao;
    }
#endif
    if (u_clearcoat.x > 0.0 && !dui_unlit && u_look == 0) {
        // The lacquer (glTF KHR_materials_clearcoat, as three.js' MeshPhysicalMaterial): it mirrors
        // as glass does (4% head-on), and the surface under it gets what the lacquer lets through.
        vec3 v = u_eye.w > 0.5 ? normalize(u_eye.xyz - v_pos) : normalize(u_eye.xyz);
        float cr = clamp(u_clearcoat.y, 0.0, 1.0);
        float nv = clamp(dot(dui_coat_n, v), 0.0, 1.0);
        float fc = u_clearcoat.x * (0.04 + 0.96 * pow(1.0 - nv, 5.0));
        vec3 coat;
        if (u_env_on != 0) {
            vec2 ab = dui_env_ab(dui_coat_n, v, cr);
            coat = dui_env_mirror(dui_coat_n, v, cr) * (0.04 * ab.x + ab.y) * ao;
        } else {
            // ponytail: the neutral sky of the plain path, also under app lights; their own sky when a demo needs it.
            vec3 r = reflect(-v, dui_coat_n);
            coat = dui_reflect(mix(vec3(0.16), vec3(0.62, 0.66, 0.72), 0.5 + 0.5 * r.y), nv, vec3(1.0), 0.0, cr) * ao;
            float g = 1.0 - cr;
            float key = max(dot(dui_coat_n, u_light), 0.0);
            if (g > 0.01 && key > 0.0) coat += vec3(0.55 * g * g * key * pow(max(dot(dui_coat_n, normalize(u_light + v)), 0.0), mix(6.0, 90.0, g * g)));
        }
        lit = lit * (1.0 - fc) + coat * u_clearcoat.x;
    }
    if (u_transmission.x > 0.0 && !dui_unlit && u_look == 0) {
        // Seen through: what is behind, where the refracted ray comes out, blurred as the surface
        // is rough; the surface's color tints it and the glass mirrors on top at grazing angles.
        vec3 v = u_eye.w > 0.5 ? normalize(u_eye.xyz - v_pos) : normalize(u_eye.xyz);
        vec3 r = refract(-v, n, 1.0 / max(u_transmission.y, 1.0));
        vec4 out_ = u_transmit_vp * vec4(v_pos + r * u_transmission.z, 1.0);
        vec2 uv = clamp(out_.xy / max(out_.w, 1e-4) * 0.5 + 0.5, 0.0, 1.0);
        // The frame is premultiplied: where nothing is drawn behind (alpha 0) the page shows through.
        vec4 behind_p = textureLod(u_transmit_map, uv, clamp(rough, 0.0, 1.0) * 6.0);
        vec3 behind = behind_p.rgb / max(behind_p.a, 1e-4);
        if (u_hdr == 0) behind = pow(behind, vec3(2.2));
        float nv = clamp(dot(n, v), 0.0, 1.0);
        float f = 0.04 + 0.96 * pow(1.0 - nv, 5.0);
        float t = u_transmission.x * (1.0 - f);
        vec3 shine;
        if (u_env_on != 0) {
            vec2 ab = dui_env_ab(n, v, rough);
            shine = dui_env_mirror(n, v, rough) * (0.04 * ab.x + ab.y);
        } else {
            vec3 rr = reflect(-v, n);
            shine = dui_reflect(mix(vec3(0.16), vec3(0.62, 0.66, 0.72), 0.5 + 0.5 * rr.y), nv, vec3(1.0), 0.0, rough);
        }
        // Premultiplied: what passes through keeps the alpha behind it, the surface's own light covers
        // the rest, the reflection adds its own cover. The blend (one, one minus alpha) then keeps the
        // frame where neither covers.
        // ponytail: exact where behind is fully drawn or empty; half-transparent edges count twice a little.
        float a0 = c.a;
        vec3 sum = behind * behind_p.a * c.rgb * t + lit * a0 * (1.0 - t) + shine * u_transmission.x;
        float a = t * behind_p.a + (1.0 - t) * a0;
        a += min(dot(shine, vec3(0.2126, 0.7152, 0.0722)) * u_transmission.x, 1.0) * (1.0 - a);
        c.a = clamp(a, 0.0, 1.0);
        lit = sum / max(c.a, 1e-4);
    }
    lit = u_hdr != 0 ? lit + glow : dui_tone(lit + glow);
    if (u_fog != 0 && u_eye.w > 0.5) {
        // Distance fog, after tone mapping as three.js: 1 linear (near, far), 2 exp2 (density).
        float d = length(u_eye.xyz - v_pos);
        float f = u_fog == 1 ? clamp((d - u_fog_range.x) / max(u_fog_range.y - u_fog_range.x, 1e-4), 0.0, 1.0)
                             : 1.0 - exp(-u_fog_range.x * u_fog_range.x * d * d);
        lit = mix(lit, u_fog_color, f);
    }
#ifdef DUI_GLOW
    vec4 dui_g = dui_glow(v_uv * u_shader_size);
    if (u_hdr != 0) { o_color = vec4((lit + pow(max(dui_g.rgb, 0.0), vec3(2.2))) * c.a, c.a); return; }
    o_color = vec4(min(pow(lit, vec3(1.0 / 2.2)) + dui_g.rgb, vec3(1.0)) * c.a, c.a);
#else
    o_color = u_hdr != 0 ? vec4(lit * c.a, c.a) : vec4(pow(lit, vec3(1.0 / 2.2)) * c.a, c.a);
#endif
}

void main() {
    float dui_m = 1.0;
    if (u_mirror_fade.x > 0.0) {
        float h = dot(u_mirror.xyz, v_pos) + u_mirror.w;
        if (h < 0.0) discard;
        dui_m = 1.0 - clamp(h * u_mirror_fade.y, 0.0, 1.0);
        dui_m = u_mirror_fade.x * dui_m * dui_m;
    }
    dui_surface();
    o_color *= dui_m;
}