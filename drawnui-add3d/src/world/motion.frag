#version 330 core
in vec2 uv;
uniform sampler2D sourceImage;
uniform mat4 reproject;
uniform vec4 params;
out vec4 outputColor;
uniform mat4 jets;
uniform vec4 jetEnds;
uniform vec3 jetCamera;
uniform float clockTime;
uniform sampler2D sceneDepth;
float eyeDistance(float z,vec2 clipRange,float ortho);
vec4 hazeScene(vec2 q){return textureLod(sourceImage,q,0.);}
float hazeDistance(vec2 q){return eyeDistance(textureLod(sceneDepth,q,0.).r,jetCamera.xy,jetCamera.z);}
//!include world/haze.sksl
//!include world/eye_distance.sksl
void main(){
    if(params.w>0.){outputColor=texture(sourceImage,uv);if(params.w>1.)outputColor.a=0.;return;}
    vec2 at=uv;
    vec4 c;
    if(jets[0].w+jets[2].w>0.){
        vec2 size=vec2(textureSize(sourceImage,0));
        c=hazeThrough(uv,vec2(size.x/size.y,1.),size.y,jets[0],jets[1],jets[2],jets[3],jetEnds,clockTime,at);
    }else c=texture(sourceImage,uv);
    outputColor=vec4(c.rgb,1.);
    if(c.a>.995||params.z<=0.)return;
    float z=params.x-params.y*(1.-c.a)/3.;
    vec4 prev=reproject*vec4(uv*2.-1.,z,1.);
    if(prev.w<.01)return;
    vec2 shift=(prev.xy/prev.w*.5+.5-uv)*params.z;
    float pixels=length(shift*vec2(textureSize(sourceImage,0)));
    if(pixels<1.15)return;
    // Taps wider apart than a texel leave sharp lettering as a comb of copies: one tap a texel,
    // three a side at least, over the same length with the same falloff.
    int reach=int(clamp(ceil(pixels*.5),3.,jets[1].w));
    float n=float(reach);
    shift*=min(1.,19./pixels)/(2.*n);
    vec3 rgb=c.rgb*(n+1.);
    float weight=n+1.;
    for(int i=-reach;i<=reach;i++){
        if(i==0)continue;
        vec4 tap=texture(sourceImage,at+float(i)*shift);
        float w=(n+1.-abs(float(i)))*step(tap.a,.995);
        rgb+=tap.rgb*w;
        weight+=w;
    }
    outputColor=vec4(rgb/weight,1.);
}
