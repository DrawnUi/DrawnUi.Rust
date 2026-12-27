#version 330 core
in vec2 uv;
out vec4 frag;
uniform sampler2D sceneDepth,noiseField;
uniform mat4 invVP;
uniform vec3 eye,lightDir,mistColor,sunTint;
uniform vec4 medium,flow,rayLimits;
uniform float scatterGain;
uniform int lightCount;
uniform mat4 worldPos0,worldPos1,worldPos2,worldRgb0,worldRgb1,worldRgb2;
vec4 lampPosition(int i){
    if(i==0)return worldPos0[0];
    if(i==1)return worldPos0[1];
    if(i==2)return worldPos0[2];
    if(i==3)return worldPos0[3];
    if(i==4)return worldPos1[0];
    if(i==5)return worldPos1[1];
    if(i==6)return worldPos1[2];
    if(i==7)return worldPos1[3];
    if(i==8)return worldPos2[0];
    if(i==9)return worldPos2[1];
    if(i==10)return worldPos2[2];
    return worldPos2[3];
}
#ifdef WORLD_SPOTS
// Spot lights: world_fragment adds volume_spot.glsl and points fogIntegral's lamp call at fogLamp.
uniform mat4 worldAxis0,worldAxis1,worldAxis2;
vec4 lampAxis(int i){
    if(i<4)return worldAxis0[i];
    if(i<8)return worldAxis1[i-4];
    return worldAxis2[i-8];
}
float lampCone(int i){
    if(i<4)return worldRgb0[i].w;
    if(i<8)return worldRgb1[i-4].w;
    return worldRgb2[i-8].w;
}
#endif
vec3 lampColor(int i){
    if(i==0)return worldRgb0[0].xyz;
    if(i==1)return worldRgb0[1].xyz;
    if(i==2)return worldRgb0[2].xyz;
    if(i==3)return worldRgb0[3].xyz;
    if(i==4)return worldRgb1[0].xyz;
    if(i==5)return worldRgb1[1].xyz;
    if(i==6)return worldRgb1[2].xyz;
    if(i==7)return worldRgb1[3].xyz;
    if(i==8)return worldRgb2[0].xyz;
    if(i==9)return worldRgb2[1].xyz;
    if(i==10)return worldRgb2[2].xyz;
    return worldRgb2[3].xyz;
}
vec2 fogLookup(vec2 p){return textureLod(noiseField,p,0.).rg;}
//!include world/volume.sksl
void main(){
    vec4 point=invVP*vec4(uv*2.-1.,texture(sceneDepth,uv).r*2.-1.,1.);
    frag=fogIntegral(eye,point.xyz/point.w-eye);
}