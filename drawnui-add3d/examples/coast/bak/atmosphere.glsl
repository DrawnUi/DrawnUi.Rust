#version 330 core
uniform float sunPower;
in vec3 P;
uniform vec3 eye,sun;
out vec4 outputColor;
float hash(vec2 i){
    vec3 q=fract(i.xyx*vec3(.1031,.1030,.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}
float noise(vec2 p){
    vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);
    vec4 k=vec4(hash(i),hash(i+vec2(1,0)),hash(i+vec2(0,1)),hash(i+vec2(1,1)));
    return mix(mix(k.x,k.y,f.x),mix(k.z,k.w,f.x),f.y);
}
vec3 skyRadiance(vec3 v){
    float h=max(v.y,0.);
    vec3 c=mix(vec3(.91,.92,.91),vec3(.12,.53,.9),smoothstep(.0,.52,pow(h,.76)));
    vec2 p=v.xz/max(.02,h)*1.4;
    float cloud=noise(p)*.59+noise(p*2.3)*.26+noise(p*5.)*.11+noise(p*11.)*.04;
    c=mix(c,vec3(1.,.98,.96),smoothstep(.48,.76,cloud)*smoothstep(.025,.18,h)*.87);
    // Angular distance to same source used by shadow camera and paint probe.
    vec3 background=c;
    float radius=length(v-sun);
    float disk=1.-smoothstep(.010,.013,radius);
    float aureole=exp(-radius*27.);
    float scatter=exp(-radius*radius*29.);
    c=mix(c,vec3(.88,.95,1.),.16*scatter+.38*aureole);
    c+=vec3(.095,.075,.045)*scatter+vec3(.29,.23,.15)*aureole;
    c=mix(c,vec3(1.,1.,.96),disk);
    return mix(background,c,sunPower);
}
