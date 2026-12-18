in vec2 UV;
in vec3 P;
uniform vec3 eye;
uniform vec2 limits;
uniform sampler2D residue;
uniform bool scenery;
out vec4 outputColor;
float bar(float d,float w){
    float aa=max(fwidth(d)*.55,.001);
    return 1.-smoothstep(w-aa,w+aa,abs(d));
}
void main(){
    float u=abs(UV.x),s=UV.y;
    float z=abs(mod(s+6.,12.)-6.);
    float seam=abs(mod(s+1.5,3.)-1.5);
    float rib=abs(mod(u+.05,.1)-.05);
    float rail=abs(u-1.235);
    float lamp=abs(u-.315);
    float pool=exp(-.20*z*z);
    float beam=exp(-9.*lamp);
    vec3 c=mix(vec3(.093,.144,.205),vec3(.26,.36,.46),smoothstep(.78,1.1,u));
    c+=vec3(.22,.32,.42)*pool*(.37+beam);
    c*=1.-.35*bar(seam,.029)-.19*bar(rib,.002);
    c*=1.-.47*bar(z-5.8,.16);
    vec3 grit=texture(residue,vec2(s/14.,UV.x*1.6)).rgb;
    vec3 leaks=texture(residue,vec2(s/23.+.12*grit.r,UV.x*.73)).rgb;
    float grime=.33*grit.r+.23*leaks.r+.16*grit.b+.28*grit.g;
    float runoff=smoothstep(.48,.74,grit.g*.67+leaks.g*.33)*smoothstep(.53,1.06,u);
    float soot=.32*(1.-smoothstep(.05,.55,u))+.46*smoothstep(1.19,1.44,u);
    c*=clamp(.83+1.15*(grime-.48)-.32*runoff-.23*exp(-5.*seam)*grit.g-soot,.23,1.08);
    c+=vec3(.116,.056,.011)*runoff;
    float portal=min(s-limits.x,limits.y-s);
    // Match baked floor falloff in display space. Keep emissive strips intact.
    c*=1.-.34*smoothstep(1.8,5.,z)*smoothstep(0.,12.,portal);
    c+=vec3(.13,.54,.81)*exp(-22.*lamp)*exp(-.22*z*z);
    c=mix(c,vec3(.87,1.,1.),bar(lamp,.022)*bar(z,1.68));
    // Contact shade under raised housings, colored spill on adjacent concrete.
    float station=limits.x+(UV.x<0.?120.:360.);
    float socket=smoothstep(2.1,2.9,abs(s-station+.5));
    c*=1.-.55*socket*bar(u-1.255,.021)-.4*bar(u-.842,.012);
    c+=vec3(1.,.39,.035)*.33*exp(-36.*rail)*socket;
    c+=vec3(.08,.42,.52)*.55*exp(-44.*abs(u-.83));

    vec3 normal=normalize(cross(dFdx(P),dFdy(P)));
    if(P.y<1.65){
        c+=vec3(.33,.39,.45)*beamLight(P,normal)*smoothstep(0.,5.,portal);
    }
    c+=vec3(.19,.23,.26)*exp(-.32*portal);
    c=mix(c,vec3(.21,.32,.45),smoothstep(44.,210.,distance(P,eye))*.68);
    outputColor=vec4(c,scenery?1.-min(.99,gl_FragCoord.w*3.):1.);
}
