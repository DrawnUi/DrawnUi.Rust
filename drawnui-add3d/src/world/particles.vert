layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec2 uv;
layout(location=4) in vec4 birth;
layout(location=8) in mat4 model;
layout(location=12) in vec4 tint;
layout(location=13) in vec4 instanceData;
uniform mat4 vp;
uniform vec3 cameraRight,cameraUp,sizes;
uniform vec4 accelLife;
uniform float time,particleWorld;
#ifdef PARTICLE_SHEET
uniform vec4 sheetGrid,sheetMotion;
uniform float sheetStart;
out vec4 cells;
out float frameMix;
#endif
out vec4 ink;
out vec2 st;
//!include world/particles.sksl
#ifdef PARTICLE_LIT
uniform vec2 particleLight;
uniform vec3 sun,sunColor;
uniform mat4 skyFillA,skyFillB;
uniform int worldLightCount;
uniform mat4 worldPos0,worldPos1,worldPos2;
uniform mat4 worldRgb0,worldRgb1,worldRgb2;
uniform mat4 worldAxis0,worldAxis1,worldAxis2;
uniform int hasShadow;
uniform mat4 lightVP;
uniform vec3 shadowSettings;
uniform sampler2DShadow shadowMap;
//!include world/sky.sksl
//!include world/shadow_edge.sksl
// 1 where the sun reaches p, 0 in its shadow: one look into the map for each corner of a particle.
float sunReaches(vec3 p){
    if(hasShadow==0)return 1.;
    vec3 q=(lightVP*vec4(p,1.)).xyz*.5+.5;
    return mix(1.,textureLod(shadowMap,vec3(q.xy,q.z-shadowSettings.x),0.),worldShadowCoverage(q.x,q.y,q.z));
}
// 1 for a point light; the cone of a spot (worldSpotCone of standard.frag).
vec3 lamp(vec4 source,vec4 rgb,vec4 axis,vec3 pos,vec3 n){
    float f=1.;
    if(rgb.a>0.)f=clamp((dot(normalize(pos-source.xyz),normalize(axis.xyz))-axis.w)*rgb.a,0.,1.);
    return particleLamp(source,rgb.rgb,pos,n)*(f*f*(3.-2.*f));
}
#endif
void main(){
    float t=instanceData.z>0.5 && instanceData.x>=0.0?instanceData.x:time;
    float id=float(gl_VertexID/4);
    float turns=t/accelLife.w+id*0.618034;
    float age=fract(turns);
    float cycle=mod(floor(turns),1024.);
    float strength=instanceData.z>0.5?instanceData.y:1.;
    bool alive=true;
    // A particle that stays in the world: born at `birth.x`, where and as strong as the emitter then was.
    if(particleWorld>0.5){
        age=(t-birth.x)/accelLife.w;
        alive=birth.y>0. && age>=0. && age<1.;
        age=clamp(age,0.,1.);
        cycle=birth.z;
        strength=birth.y;
    }
    vec3 p=particlePosition(position,normal,accelLife.xyz,age*accelLife.w);
    vec3 center=particleWorld>0.5?p:(model*vec4(p,1.)).xyz;
    st=uv*2.-1.;
    vec2 halfWidth=vec2(1.,sizes.z)*mix(sizes.x,sizes.y,age)*(alive?.5:0.);
    vec2 offset=halfWidth*st;
    float fade=particleFade(age);
#ifdef PARTICLE_SHEET
    float frame=age*sheetGrid.w*sheetGrid.z+sheetStart*particleRandom(id,cycle,.17)*sheetGrid.z;
    cells=particleCells(frame,sheetGrid.xyz,sheetStart>0.||sheetGrid.w!=1.);
    frameMix=fract(frame);
    offset=particleTurn(offset,sheetMotion.x*(particleRandom(id,cycle,.41)*2.-1.)
        +sheetMotion.y*(particleRandom(id,cycle,.73)*2.-1.)*age*accelLife.w);
    fade=particleEnds(age,sheetMotion.zw);
#endif
    vec3 corner=center+cameraRight*offset.x+cameraUp*offset.y;
    gl_Position=vp*vec4(corner,1.);
    ink=vec4(tint.rgb,tint.a*fade*strength);
#ifdef PARTICLE_LIT
    vec3 n=normalize(normalize(offset.x*cameraRight+offset.y*cameraUp+cameraRight*1e-6)+.7*cross(cameraRight,cameraUp));
    // Reach and cone of a lamp at the middle: a beam narrower than the particle still lights it.
    vec3 light=worldSkyFill(skyFillA,skyFillB,n)+sunColor*particleWrap(n,sun)*sunReaches(mix(center,corner,.5));
    for(int j=0;j<4;++j)if(j<worldLightCount)light+=lamp(worldPos0[j],worldRgb0[j],worldAxis0[j],center,n);
    for(int j=0;j<4;++j)if(j+4<worldLightCount)light+=lamp(worldPos1[j],worldRgb1[j],worldAxis1[j],center,n);
    for(int j=0;j<4;++j)if(j+8<worldLightCount)light+=lamp(worldPos2[j],worldRgb2[j],worldAxis2[j],center,n);
    ink.rgb=particleShade(ink.rgb,light,particleLight.x,particleLight.y);
#endif
}