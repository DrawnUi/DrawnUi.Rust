#version 330 core
uniform sampler2D imageColor,imageDepth,imageBloom;
uniform vec2 pixel,focus;
uniform vec3 balance,grade,clip,lens;
uniform int stage;
in vec2 uv;
float eyeDistance(float z,vec2 clipRange,float ortho);
out vec4 frag;
#ifdef WORLD_HDR
#define FINISH_LIGHT
// An HDR frame (World3D::hdr): blur, bloom and exposure work on light, the curve comes after them.
//!include world/range.sksl
vec3 finishReal(vec3 c){return worldReal(pow(max(c,vec3(0.)),vec3(2.2)));}
vec3 finishShow(vec3 c){return pow(worldWide(c),vec3(1./2.2));}
vec3 finishGain(vec3 c,vec3 gain){return min(finishShow(c*pow(gain,vec3(2.2))),vec3(1.));}
// White glows as much as 1, a lamp nine times as much. A lone bright pixel counts less: no flicker.
vec3 finishGlow(vec3 c){return c/7.2417;}
float finishWeight(vec3 c){return 1./(1.+max(c.x,max(c.y,c.z)));}
#else
vec3 finishReal(vec3 c){return c;}
vec3 finishShow(vec3 c){return c;}
vec3 finishGain(vec3 c,vec3 gain){return c*gain;}
vec3 finishGlow(vec3 c){return c;}
float finishWeight(vec3 c){return 1.;}
float finishInside(vec2 q,float depth){return 1.;}
#endif
vec3 sourceColor(vec2 q){return finishReal(texture(imageColor,q).rgb);}
float sourceDepth(vec2 q){return texture(imageDepth,q).r;}
#ifdef WORLD_HDR
// 0 at the edge of a surface: with MSAA such a pixel can hold a lamp's color and the sky's depth.
float finishInside(vec2 q,float depth){
    float most=0.;
    for(int i=0;i<4;i++){
        vec2 side=vec2(float(i&1),float(i>>1))*2.-1.;
        most=max(most,abs(eyeDistance(sourceDepth(q+side*pixel),clip.xy,clip.z)-depth));
    }
    return 1.-smoothstep(.04,.18,most/max(depth,.001));
}
#endif
vec3 bloomColor(vec2 q){return texture(imageBloom,q).rgb;}
uniform sampler2D volumeMap;
uniform vec2 volumeSize;
vec4 readVolume(vec2 q){return texture(volumeMap,q);}
//!include world/volume_composite.sksl
//!include world/finish.sksl
void main(){frag=vec4(finishWorld(uv),1.);}
