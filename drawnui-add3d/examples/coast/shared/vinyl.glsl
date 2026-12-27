#define MATERIAL_DECAL
uniform float raceMark;
#ifndef COAST_GLAZING
uniform float useVinyl;
#endif
vec4 materialDecal(vec2 uv, vec4 filtered) {
    if (useVinyl < 0.5) return filtered;
    vec2 width = max(fwidth(uv)*2048.,vec2(.001));
    float fade = smoothstep(5.,12.,max(width.x,width.y));
    if (fade >= 1.) return filtered;
    return mix(coastVinyl(uv,width,raceMark),filtered,fade);
}
