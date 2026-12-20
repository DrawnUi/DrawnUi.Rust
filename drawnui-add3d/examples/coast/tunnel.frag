in vec2 UV;
uniform vec2 limits;
uniform sampler2D residue;
uniform bool scenery;
out vec4 outputColor;
float bar(float d,float w){
    float aa=max(fwidth(d)*.55,.001);
    return 1.-smoothstep(w-aa,w+aa,abs(d));
}
// Integrate narrow emitters over pixel footprint, including subpixel widths.
float coverage(float d,float halfWidth,float pixel){
    float r=.5*pixel;
    return clamp((min(d+r,halfWidth)-max(d-r,-halfWidth))/pixel,0.,1.);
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
    // Recessed ceiling panels. Fade bezel detail before it aliases.
    float px=max(fwidth(u),.0001),py=max(fwidth(s),.001);
    float housing=coverage(lamp,.031,px)*coverage(z,1.82,py);
    float lens=coverage(lamp,.022,px)*coverage(z,1.65,py);
    float detail=1.-smoothstep(.003,.018,px);
    float rim=coverage(lamp,.028,px)*coverage(z,1.77,py);
    c+=vec3(.11,.34,.52)*exp(-18.*lamp-.19*z*z);
    c=mix(c,vec3(.055,.093,.14),housing*detail);
    c+=vec3(.14,.20,.25)*max(0.,rim-coverage(lamp,.025,px)*coverage(z,1.71,py))*detail;
    float edge=max(lamp/.022,z/1.65);
    float frost=1.-detail*(.18*smoothstep(.54,1.,edge)+.035*cos(11.*z));
    c=mix(c,vec3(.76,.91,.99)*frost,lens);
    // Contact shade under raised housings, colored spill on adjacent concrete.
    float station=limits.x+(UV.x<0.?120.:360.);
    float socket=smoothstep(2.1,2.9,abs(s-station+.5));
    c*=1.-.55*socket*bar(u-1.255,.021)-.4*bar(u-.842,.012);
    c+=vec3(1.,.39,.035)*.33*exp(-36.*rail)*socket;
    // Upper rail shares wall UVs so even distant bends retain fractional coverage.
    float led=abs(u-.83);
    float joint=coverage(seam,.047,py)*(1.-smoothstep(.08,.6,py));
    float caseMask=coverage(led,.010,px);
    float emitter=coverage(led,.0048,px);
    c+=vec3(.06,.32,.43)*.62*exp(-48.*led);
    c=mix(c,vec3(.045,.087,.122),caseMask*detail);
    c+=vec3(.10,.24,.31)*coverage(abs(led-.008),.0009,px)*detail;
    vec3 cyan=vec3(.19,.77,.94)+vec3(.32,.16,.05)*exp(-90000.*led*led);
    c=mix(c,cyan,emitter*(1.-.78*joint));

    vec3 normal=normalize(cross(dFdx(P),dFdy(P)));
    if(P.y<1.65){
        c+=vec3(.33,.39,.45)*beamLight(P,normal)*smoothstep(0.,5.,portal);
    }
    c+=vec3(.19,.23,.26)*exp(-.32*portal);
    c=mix(c,vec3(.21,.32,.45),smoothstep(44.,210.,distance(P,eye))*.68);
    outputColor=vec4(tunnelAir(c),scenery?1.-min(.99,gl_FragCoord.w*3.):1.);
}
