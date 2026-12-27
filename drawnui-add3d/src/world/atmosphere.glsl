uniform vec4 airControl,airMedium,airTint,airSun;
#ifndef WORLD_AIR_SHADOW_INPUTS
uniform sampler2DShadow shadowMap;
uniform mat4 lightVP;
uniform vec3 shadowSettings;
#endif
//!include world/shadow_edge.sksl
// Outside shadow coverage there is no occlusion evidence. Keep analytic haze only.
float worldAirVisibility(vec3 position){
    vec4 q=lightVP*vec4(position,1.);
    if(q.w<=0.)return 0.;
    vec3 uvw=q.xyz/q.w*.5+.5;
    if(any(lessThan(uvw,vec3(0.)))||any(greaterThan(uvw,vec3(1.))))return 0.;
    return worldShadowCoverage(uvw.x,uvw.y,uvw.z)*texture(shadowMap,vec3(uvw.xy,uvw.z-shadowSettings.x));
}
//!include world/atmosphere.sksl
