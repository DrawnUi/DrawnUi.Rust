#version 330 core
layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec2 uv;
layout(location=8) in mat4 model;
layout(location=12) in vec4 tint;
layout(location=13) in vec4 instanceData;
uniform mat4 vp;
uniform vec3 cameraRight,cameraUp,eye,boxSize,rainWind,rainLens;
out vec4 ink;
out vec2 st,impact;
//!include world/rain.sksl
void main(){
    float t=instanceData.x;
    vec3 v=rainWind*vec3(1.+normal.x*.24,1.+normal.y*.17,1.+normal.z*.22);
    float fall=boxSize.y/(-v.y);
    float cycle=fall+.46;
    float age=t/cycle+position.y*.5+.5;
    // Different destinations each cycle, stable through descent and landing.
    vec2 seed=fract(position.xz*.5+.5+floor(age)*vec2(.75487767,.56984029));
    vec3 hit=vec3(seed.x*2.-1.,0.,seed.y*2.-1.)*boxSize;
    float remaining=fall-fract(age)*cycle;
    vec3 p=rainPath(hit,v,remaining,instanceData.z,boxSize.z);
    float fade=1.-smoothstep(.86,1.,max(abs(p.z)/boxSize.z,abs(p.x)/boxSize.x));
    vec3 center=model[3].xyz+p;
    float dist=length(center-eye);
    float size=1.+normal.z*.32;
    float alpha=fade*smoothstep(.84,3.8,dist)*(1.-smoothstep(20.,48.,dist));
    st=uv*2.-1.;
    impact=vec2(0.);
    vec3 corner;
    if(remaining>0.){
        vec3 travel=v+vec3(0.,0.,instanceData.w);
        vec3 dir=normalize(center-eye);
        vec3 sideways=cross(dir,travel);
        sideways*=inversesqrt(max(.0001,dot(sideways,sideways)));
        float width=max(rainLens.y*size,dist*.00165);
        alpha*=min(1.,rainLens.y*size/width)*smoothstep(0.,.08,fall-remaining);
        float tail=min(rainLens.x*size,fall-remaining);
        corner=center-travel*(.5+.5*st.y)*tail+sideways*st.x*width*.5;
    }else{
        float dt=-remaining;
        alpha*=step(.00001,rainLens.z);
        if(dt<.075){
            impact.x=1.;
            float lift=dt*(.075-dt)*37.;
            corner=center+cameraRight*st.x*.058*size+vec3(0.,.032+lift+st.y*.035,0.);
        }else{
            float progress=clamp((dt-.075)/.385,0.,1.);
            impact=vec2(2.,progress);
            float radius=rainLens.z*size*(.24+.76*sqrt(progress));
            corner=center+vec3(st.x*radius,.014,st.y*radius);
        }
    }
    gl_Position=vp*vec4(corner,1.);
    ink=vec4(tint.rgb,tint.a*instanceData.y*alpha);
}