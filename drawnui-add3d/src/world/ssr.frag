in vec3 P,N;
in vec2 UV;
uniform vec2 wearRepeat;
uniform vec4 wetParams;
uniform sampler2D wearMap;
uniform mat4 vp;
uniform vec3 eye;
uniform int steps;
uniform int behindSteps;
uniform vec4 trace;
uniform float strength,roughness;
#ifdef GL_ES
precision highp sampler2D;
#endif
uniform sampler2D sceneColor,sceneDepth,normalMap;
uniform sampler2D selectedMirror;
uniform int useSelected;
uniform vec3 bumpParams;
vec3 sceneTap(vec2 uv,vec3 center){
    vec4 tap=textureLod(sceneColor,uv,0.);
    return useSelected!=0 && tap.a>.5 ? center : tap.rgb;
}
out vec4 frag;
// Any trace of the selected mask: Metal and Vulkan sample the scene copy linearly, so beside
// an object its alpha is fractional where the depth (never filtered) still shows the object.
bool selectedAt(vec2 uv){
    return useSelected!=0 && textureLod(sceneColor,uv,0.).a>.01;
}

float gap(vec3 point){
    float z = textureLod(sceneDepth,point.xy,0.).r;
    return worldEyeDepth(point.z,trace.x,trace.y)-worldEyeDepth(z,trace.x,trace.y);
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
    if(bumpParams.z>0.){
        vec3 dx=dFdx(P),dy=dFdy(P);
        vec2 a=dFdx(UV),b=dFdy(UV);
        vec3 u=cross(dy,normal),v=cross(normal,dx);
        vec3 T=u*a.x+v*b.x,B=u*a.y+v*b.y;
        float inv=inversesqrt(max(1e-18,max(dot(T,T),dot(B,B))));
        vec3 bump=texture(normalMap,UV*bumpParams.xy).xyz*2.-1.;
        float slope=worldRaySlope(bumpParams.z,mask,wetParams.w,blur);
        normal=normalize(normal*max(bump.z,.25)+(T*bump.x+B*bump.y)*inv*slope);
    }
    if(mask<=0.)return;
    vec3 ray=reflect(incident,normal);
    if(dot(ray,geometric)<=0.)return;
    // The mirror layer of the selected objects. Where it covers the pixel fully it is the
    // reflection; at its edges the ray is traced too and the layer goes over what it finds.
    vec4 top=vec4(0.);
    float cover=0.;
    if(useSelected!=0){
        vec4 shift=vp*vec4(ray-reflect(incident,geometric),0.);
        vec2 screen=gl_FragCoord.xy/vec2(textureSize(sceneColor,0));
        vec2 uv=screen+worldMirrorSlope(blur)*(shift.xy-(2.*screen-1.)*shift.w);
        vec2 radius=vec2(.45,1.)*worldBlurRadius(blur,.2);
        vec4 layer=textureLod(selectedMirror,uv,0.);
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
        if(layer.a>.001){
            float f=worldHitWeight(dot(-incident,normal),0.,1.);
            cover=layer.a;
            top=vec4(layer.rgb/layer.a,strength*mask*f*(1.-.28*blur)*layer.a);
            frag=top;
            if(layer.a>=.999)return;
        }
    }
    vec4 a=vp*vec4(P+geometric*min(0.035,trace.w*0.1),1.);
    vec4 delta=vp*vec4(ray*trace.z,0.);
    if(a.w<=trace.x)return;
    float limit=delta.w<0.?min(1.,(trace.x-a.w)/delta.w):1.;
    vec4 b=a+delta*limit;
    vec3 lo=0.5+0.5*a.xyz/a.w, endPoint=0.5+0.5*b.xyz/b.w;
    vec3 start=lo;
    // Steps the ray has run behind a surface too thin to be its hit: it goes on to what lies behind
    // instead of leaving the pixel without a reflection, for at most behindSteps steps (a thick
    // surface hides the rest of the ray, which would only cost reads). -1: behind a selected
    // object, which the mirror layer draws; few rays meet one, so they keep their whole budget.
    int behind=0;
    for(int i=1;i<=steps;i++){
        float t=float(i)/float(steps);
        vec3 hi=mix(start,endPoint,t*(0.4+0.6*t));
        if(any(lessThan(hi,vec3(0.)))||any(greaterThanEqual(hi,vec3(1.))))return;
        // Perspective depth is monotonic. Only the final residual needs world units.
        if(hi.z<textureLod(sceneDepth,hi.xy,0.).r){lo=hi;behind=0;continue;}
        // Behind a selected object until the ray leaves it on screen; there it may already be
        // behind what lies beyond, which is then its hit, found with the object seen through.
        bool past=behind<0;
        if(past && selectedAt(hi.xy)){lo=hi;continue;}
        // The first reject may have landed beside the object: it counts from the step that meets it.
        if(behind>0 && selectedAt(hi.xy)){behind=-1;lo=hi;continue;}
        if(behind>0){behind+=1;if(behind>behindSteps)return;lo=hi;continue;}
        vec2 coarse=hi.xy;
        for(int j=0;j<5;j++){
            vec3 mid=0.5*(lo+hi);
            if(mid.z<textureLod(sceneDepth,mid.xy,0.).r || past && selectedAt(mid.xy))lo=mid;else hi=mid;
        }
        float residual=gap(hi);
        float interval=worldEyeDepth(hi.z,trace.x,trace.y)-worldEyeDepth(lo.z,trace.x,trace.y);
        float confidence=residual>trace.w?0.:worldHitConfidence(residual,interval,trace.w);
        if(confidence<=0.){
            if(behindSteps==0)return;
            lo=hi;
            // Behind a selected object the ray keeps its whole budget, as after a confident hit.
            behind=selectedAt(hi.xy) || selectedAt(coarse) ? -1 : 1;
            continue;
        }
        vec2 edge=min(hi.xy,1.-hi.xy);
        float travel=length((hi-start).xy)/max(length((endPoint-start).xy),0.00001);
        float weight=worldHitWeight(dot(-incident,normal),travel,min(edge.x,edge.y));
        // Widen footprint with projected path length and material roughness.
        vec2 radius=vec2(.45,1.)*worldBlurRadius(blur,length(hi.xy-start.xy));
        vec4 source=textureLod(sceneColor,hi.xy,0.);
        // A selected object belongs to the mirror layer, which is empty here: what lies behind it.
        if(useSelected!=0 && source.a>.5){if(behindSteps==0)return;lo=hi;behind=-1;continue;}
        vec3 color=source.rgb*0.2;
        for(int k=0;k<4;k++){
            float angle=float(k)*0.785398;
            vec2 tap=vec2(cos(angle),sin(angle))*radius*(k%2==0?1.:0.55);
            color+=0.1*(sceneTap(hi.xy+tap,source.rgb)+sceneTap(hi.xy-tap,source.rgb));
        }
        float hitAlpha=strength*confidence*mask*weight*(1.-0.28*blur);
        // The layer covers `cover` of the pixel, the traced ray the rest.
        float coverage=top.a+hitAlpha*(1.-cover);
        frag=vec4((top.rgb*top.a+color*hitAlpha*(1.-cover))/max(coverage,1e-5),coverage);
        return;
    }
}
