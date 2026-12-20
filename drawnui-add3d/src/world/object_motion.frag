#version 330 core
in vec3 P;
uniform mat4 prior;
uniform sampler2D sourceImage,opaqueDepth;
uniform vec2 pixel;
uniform float exposure;
out vec4 frag;
vec3 motionColor(vec2 q){return texture(sourceImage,q).rgb;}
float motionDepth(vec2 q){return 1.-texture(opaqueDepth,q).r;}
//!include world/object_motion.sksl
uniform int matchDepth;
//!include world/receiver_depth.sksl
void main(){
    if(matchDepth!=0 && !sameReceiver(gl_FragCoord.z,texelFetch(opaqueDepth,ivec2(gl_FragCoord.xy),0).r)) discard;
    vec4 pos=prior*vec4(P,1.);
    if(pos.w<=.01)discard;
    vec2 coord=gl_FragCoord.xy*pixel;
    vec2 shift=(pos.xy/pos.w*.5+.5-coord)*exposure;
    float span=length(shift/pixel);
    if(span<.85)discard;
    frag=vec4(blurMoving(coord,shift,span),1.);
}