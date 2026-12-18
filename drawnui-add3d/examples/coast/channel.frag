#version 330 core
in vec2 UV;
in vec3 P;
uniform vec3 eye;
uniform bool scenery;
out vec4 outputColor;
void main(){
    bool upper=UV.x>12.;
    float u=mod(UV.x,16.),s=UV.y;
    float z=abs(mod(s+6.,12.)-6.);
    float joint=abs(mod(s+1.5,3.)-1.5);
    float aa=max(.002,.55*fwidth(s));
    float cap=1.-smoothstep(.047-aa,.047+aa,joint);
    float pool=exp(-.20*z*z);
    vec3 color=upper?vec3(.22,.74,.96):vec3(1.,.38,.028);
    float shade=u<1.?.38:u<2.?.65:u<3.?.23:u<4.?.11:u<5.?.08:u<6.?.46:u<7.?.19:.065;
    vec3 c=shade*vec3(.53,.63,.78)*(.51+.49*pool);
    c+=color*(upper?.18:.23)*exp(-(upper?1.45:1.55)*abs(u-4.5));
    if(u>=4. && u<=5.){
        float lens=1.-pow(abs(2.*u-9.),3.);
        float ribs=cos(6.283185*24.*s)*(1.-smoothstep(.005,.026,aa));
        c=color*(.65+.42*lens+.044*ribs)+vec3(.28,.24,.14)*lens*lens;
        if(!upper){
            float core=1.-smoothstep(.0,.67,abs(2.*u-9.));
            c=vec3(1.,.34,.015)+vec3(.18,.30,.085)*lens+vec3(.12,.22,.31)*core;
            c+=vec3(.06,.045,.014)*ribs;
        }
        c*=1.-.24*exp(-8.*joint);
    }
    c=mix(c,vec3(.09,.11,.145)*(.7+.3*pool),cap);
    c=mix(c,vec3(.21,.32,.45),smoothstep(44.,210.,distance(P,eye))*.68);
    outputColor=vec4(c,scenery?1.-min(.99,gl_FragCoord.w*3.):1.);
}
