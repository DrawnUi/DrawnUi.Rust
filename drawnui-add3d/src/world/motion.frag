#version 330 core
in vec2 uv;
uniform sampler2D sourceImage;
uniform mat4 reproject;
uniform vec4 params;
out vec4 outputColor;
uniform mat4 jets;
uniform float clockTime;
vec2 refractJet(vec2 p,vec4 jet,vec2 axis,out float mask){
    mask=0.;
    if(jet.w<=0.||jet.z<=0.)return vec2(0.);
    vec2 delta=p-jet.xy;
    float t=dot(delta,axis)/max(dot(axis,axis),1e-7);
    if(t<=0.||t>=1.)return vec2(0.);
    float x=dot(delta,vec2(-axis.y,axis.x))/(length(axis)*jet.z*(1.+1.45*t));
    if(abs(x)>=1.)return vec2(0.);
    // Leave metal rim undistorted, including at shallow viewing angles.
    mask=smoothstep(1.,2.1,t*length(axis)/jet.z)*(1.-smoothstep(.35,1.,t))*(1.-x*x);
    float phase=t*24.-clockTime*19.+jet.x*17.;
    float swirl=sin(phase*.61+x*4.)+sin(phase*1.32-x*3.);
    return vec2(sin(phase+swirl*1.7),cos(x*7.+phase*.82+swirl))*
        mask*jet.w*min(jet.z*.135,.003);
}
void main(){
    if(params.w>0.){outputColor=texture(sourceImage,uv);if(params.w>1.)outputColor.a=0.;return;}
    vec2 at=uv;
    vec2 size=vec2(textureSize(sourceImage,0));
    vec2 scale=vec2(size.x/size.y,1.);
    vec2 p=uv*scale;
    float left=0.,right=0.;
    if(jets[0].w+jets[2].w>0.){
        vec2 a=refractJet(p,jets[0],jets[1].xy,left);
        vec2 b=refractJet(p,jets[2],jets[3].xy,right);
        at+=(a+b)/scale;
    }
    vec4 c=texture(sourceImage,at);
    // Integrate refracted samples along projected flow only within hot air.
    if(max(left,right)>0.){
        vec4 jet=left>right?jets[0]:jets[2];
        vec3 flow=left>right?jets[1].xyz:jets[3].xyz;
        vec2 span=flow.xy*flow.z*max(left,right);
        float pixels=length(span)*size.y;
        if(pixels>0.75){
            vec2 stride=span*(min(1.,16./pixels)/6.);
            vec3 filtered=c.rgb*4.;
            for(int i=-3;i<=3;i++){
                if(i==0)continue;
                float mask;
                vec2 q=p+float(i)*stride;
                vec2 ray=q+refractJet(q,jet,flow.xy,mask);
                filtered+=textureLod(sourceImage,ray/scale,0.).rgb*(4.-abs(float(i)));
            }
            c.rgb=filtered/16.;
        }
    }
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
