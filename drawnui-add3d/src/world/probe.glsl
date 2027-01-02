#define WORLD_DYNAMIC_PROBE
uniform samplerCube dynamicCube;
uniform vec4 probeBounds;
uniform vec2 probeParams;
#define float3 vec3
#define float4 vec4
//!include world/probe.sksl
#undef float4
#undef float3
vec3 probeLighting(vec3 p,vec3 ray,float rough,vec3 fallback){
    vec3 offset=(p-probeBounds.xyz)/probeBounds.w;
    float weight=probeParams.x*(1.-smoothstep(.55,1.,length(offset)));
    if(weight<=0.)return fallback;
    vec4 sampleColor=textureLod(dynamicCube,probeDirection(offset,ray),rough*rough*probeParams.y);
    // Most of a surface mirrors nothing the cube holds.
    float share=clamp(sampleColor.a*weight,0.,1.);
    if(share<=0.)return fallback;
    vec3 light=probeShown(sampleColor);
#ifdef WORLD_HDR
    // The cube holds colors after the tone curve, where a strong lamp is nearly white.
    if(surfaceParams.z>0.)light=worldMirrored(light,surfaceParams.z);
#endif
    return mix(fallback,light,share);
}
