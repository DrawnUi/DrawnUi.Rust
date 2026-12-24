in vec3 P,N;
in vec2 UV;
uniform vec2 wearRepeat;
uniform vec4 wetParams;
uniform sampler2D wearMap;
uniform mat4 vp;
uniform vec3 eye;
uniform int steps;
uniform vec4 trace;
uniform float strength,roughness;
#ifdef GL_ES
precision highp sampler2D;
#endif
uniform sampler2D sceneColor,sceneDepth,normalMap;
uniform sampler2D selectedMirror;
uniform int useSelected;
// The planar mirror's alpha: 1 on the selected objects, 1/255 where it drew what lies behind them
// (standard.frag mirrorBehind), 0 where it drew nothing.
const float MIRROR_BEHIND=1./255.;
uniform vec3 bumpParams;
vec3 sceneTap(vec2 uv,vec3 center){
    vec4 tap=textureLod(sceneColor,uv,0.);
    return useSelected!=0 && tap.a>.5 ? center : tap.rgb;
}
out vec4 frag;

float gap(vec3 point){
    float z = textureLod(sceneDepth,point.xy,0.).r;
    return worldEyeDepth(point.z,trace.x,trace.y)-worldEyeDepth(z,trace.x,trace.y);
}
// How sure a hit at `hi` (bisected from `lo`) is. At a depth step the nearest depth texel can
// belong to the nearer surface while the ray meets the farther one at its edge: then the texel
// one step either way along the ray decides, and the hit moves there (its colour is read there).
// Only hits that are not sure already pay the reads.
float hitConfidence(vec3 lo,inout vec3 hi,vec3 path){
    float rayEye=worldEyeDepth(hi.z,trace.x,trace.y);
    float interval=rayEye-worldEyeDepth(lo.z,trace.x,trace.y);
    float residual=gap(hi);
    float confidence=residual>trace.w?0.:worldHitConfidence(residual,interval,trace.w);
    vec2 size=vec2(textureSize(sceneDepth,0));
    vec2 dir=path.xy*size;
    if(confidence>=1. || dot(dir,dir)<1e-6)return confidence;
    vec2 texel=normalize(dir)/size;
    vec2 at=hi.xy;
    for(int k=-1;k<=1;k+=2){
        vec2 uv=hi.xy+float(k)*texel;
        float r=rayEye-worldEyeDepth(textureLod(sceneDepth,uv,0.).r,trace.x,trace.y);
        float c=r>=0. && r<=trace.w ? worldHitConfidence(r,interval,trace.w) : 0.;
        if(c>confidence){confidence=c;at=uv;}
    }
    hi.xy=at;
    return confidence;
}
uniform int matchDepth;
//!include world/receiver_depth.sksl
void main(){
    if(matchDepth!=0 && !sameReceiver(gl_FragCoord.z,texelFetch(sceneDepth,ivec2(gl_FragCoord.xy),0).r)) discard;
    frag=vec4(0.);
    float mask=wetParams.x>0.?texture(wearMap,UV*wearRepeat).a*wetParams.x:1.;

    float blur=wetParams.x>0.?worldWetRough(roughness,wetParams.y,mask):roughness;
    vec3 incident=normalize(P-eye);
    vec3 normal=faceforward(normalize(N),incident,normalize(N));
    vec3 geometric=normal;
    // Derivatives must precede any per-fragment exits. Match standard.frag's tangent frame.
    // Derivatives before any per-fragment exit; dry pixels then leave before the normal map read
    // (read with explicit gradients, so pixels that left do not matter).
    vec3 dx=dFdx(P),dy=dFdy(P);
    vec2 uvDx=dFdx(UV),uvDy=dFdy(UV);
    if(mask<=0.)return;
    if(bumpParams.z>0.){
        vec3 u=cross(dy,normal),v=cross(normal,dx);
        vec3 T=u*uvDx.x+v*uvDy.x,B=u*uvDx.y+v*uvDy.y;
        float inv=inversesqrt(max(1e-18,max(dot(T,T),dot(B,B))));
        vec3 bump=textureGrad(normalMap,UV*bumpParams.xy,uvDx*bumpParams.xy,uvDy*bumpParams.xy).xyz*2.-1.;
        float slope=worldRaySlope(bumpParams.z,mask,wetParams.w,blur);
        normal=normalize(normal*max(bump.z,.25)+(T*bump.x+B*bump.y)*inv*slope);
    }
    vec3 ray=reflect(incident,normal);
    if(dot(ray,geometric)<=0.)return;
    vec4 layer=vec4(0.);
    if(useSelected!=0){
        vec4 shift=vp*vec4(ray-reflect(incident,geometric),0.);
        vec2 screen=gl_FragCoord.xy/vec2(textureSize(sceneColor,0));
        vec2 uv=screen+worldMirrorSlope(blur)*(shift.xy-(2.*screen-1.)*shift.w);
        vec2 radius=vec2(.45,1.)*worldBlurRadius(blur,.2);
        layer=textureLod(selectedMirror,uv,0.);
        // Within one bilinear cell, symmetric taps cancel linear and xy terms.
        vec2 sizePx=vec2(textureSize(selectedMirror,0));
        vec2 phase=fract(uv*sizePx-.5);
        if(any(greaterThan(radius*sizePx,min(phase,1.-phase)))){
            layer*=.4;
            for(int k=0;k<4;k++){
                float angle=float(k)*.7853981634;
                vec2 tap=vec2(cos(angle),sin(angle))*radius;
                layer+=.075*(textureLod(selectedMirror,uv+tap,0.)+textureLod(selectedMirror,uv-tap,0.));
            }
        }
        if(layer.a>MIRROR_BEHIND+.001){
            float f=worldHitWeight(dot(-incident,normal),0.,1.);
            float opacity=strength*mask*f*(1.-.28*blur);
            if(layer.a<.999){
                // Edge of a selected object. Where the mirror drew what lies behind it (a pixel
                // two texels away holds only that), the edge is a whole picture: object over wall.
                bool behind=false;
                for(int k=0;k<4;k++){
                    vec2 o=vec2(k==0?2.:k==1?-2.:0.,k==2?2.:k==3?-2.:0.)/sizePx;
                    float b=textureLod(selectedMirror,uv+o,0.).a;
                    behind=behind||(b>MIRROR_BEHIND*.5&&b<MIRROR_BEHIND*1.5+.002);
                }
                if(behind){frag=vec4(layer.rgb,opacity);return;}
            }
            frag=vec4(layer.rgb/layer.a,opacity*layer.a);
            return;
        }
    }
    vec4 a=vp*vec4(P+geometric*min(0.035,trace.w*0.1),1.);
    vec4 delta=vp*vec4(ray*trace.z,0.);
    if(a.w<=trace.x)return;
    float limit=delta.w<0.?min(1.,(trace.x-a.w)/delta.w):1.;
    vec4 b=a+delta*limit;
    vec3 lo=0.5+0.5*a.xyz/a.w, endPoint=0.5+0.5*b.xyz/b.w;
    vec3 start=lo;
    for(int i=1;i<=steps;i++){
        float t=float(i)/float(steps);
        vec3 hi=mix(start,endPoint,t*(0.4+0.6*t));
        if(any(lessThan(hi,vec3(0.)))||any(greaterThanEqual(hi,vec3(1.))))return;
        // Perspective depth is monotonic. Only the final residual needs world units.
        if(hi.z<textureLod(sceneDepth,hi.xy,0.).r){lo=hi;continue;}
        for(int j=0;j<5;j++){
            vec3 mid=0.5*(lo+hi);
            if(mid.z<textureLod(sceneDepth,mid.xy,0.).r)lo=mid;else hi=mid;
        }
        float confidence=hitConfidence(lo,hi,endPoint-start);
        if(confidence<=0.)return;
        vec2 edge=min(hi.xy,1.-hi.xy);
        float travel=length((hi-start).xy)/max(length((endPoint-start).xy),0.00001);
        float weight=worldHitWeight(dot(-incident,normal),travel,min(edge.x,edge.y));
        // Widen footprint with projected path length and material roughness.
        vec2 radius=vec2(.45,1.)*worldBlurRadius(blur,length(hi.xy-start.xy));
        vec4 source=textureLod(sceneColor,hi.xy,0.);
        if(useSelected!=0 && source.a>.5){
            // The ray met a selected object on screen; the mirror holds what lies behind it.
            if(layer.a>MIRROR_BEHIND*.5)frag=vec4(layer.rgb/(layer.a*(1./MIRROR_BEHIND)),strength*confidence*mask*weight*(1.-0.28*blur));
            return;
        }
        vec3 color=source.rgb;
        // Taps that all stay inside the hit's bilinear cell average to the centre sample
        // (symmetric pairs cancel the linear and xy terms): read them only when they leave it.
        vec2 colorPx=vec2(textureSize(sceneColor,0));
        vec2 cell=fract(hi.xy*colorPx-.5);
        if(any(greaterThan(radius*colorPx,min(cell,1.-cell)))){
            color*=0.2;
            for(int k=0;k<4;k++){
                float angle=float(k)*0.785398;
                vec2 tap=vec2(cos(angle),sin(angle))*radius*(k%2==0?1.:0.55);
                color+=0.1*(sceneTap(hi.xy+tap,source.rgb)+sceneTap(hi.xy-tap,source.rgb));
            }
        }
        frag=vec4(color,strength*confidence*mask*weight*(1.-0.28*blur));
        return;
    }
}
