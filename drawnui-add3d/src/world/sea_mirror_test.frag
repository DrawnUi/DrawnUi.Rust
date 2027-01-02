#version 330 core
in vec3 P;
uniform sampler2D planarMap;
uniform int hasPlanar;
out vec4 outputColor;
#ifdef WORLD_HDR
//!include world/range.sksl
//!include world/reflected_light.sksl
#endif
void main(){
    vec3 water=vec3(.1,.12,.15);
    vec4 mirrored=hasPlanar==1?textureLod(planarMap,gl_FragCoord.xy/vec2(textureSize(planarMap,0)*3),0.):vec4(0.);
    float share=.35*mirrored.a;
#ifdef WORLD_HDR
    if(share>0.)mirrored.rgb=reflectedOver(mirrored.rgb,water,share);
#endif
    outputColor=vec4(mix(water,mirrored.rgb,share),1.);
}
