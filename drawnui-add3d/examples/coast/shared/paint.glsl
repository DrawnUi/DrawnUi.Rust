#define LOCAL_REFLECTION
uniform sampler2D roadAmbient;
uniform vec2 roadCenter;
// Fade between full environment response and pigment-preserving finish.
const float coatBalance=.66;
// Resolve diffuse and broad clearcoat response separately from reflected emitters.
void roadLighting(vec3 p,vec3 n,vec3 view,vec3 pool,inout vec3 hemi,inout float direct,out vec3 bounce){
    vec4 field=textureLod(roadAmbient,.5+(p.xz-roadCenter)/1024.,0.);
    float enclosure=smoothstep(.0,1.,field.a);
    float side=dot(n.xz,field.rg*2.-1.);
    float bank=field.b*clamp(.28-side,.0,1.)*(1.-smoothstep(.55,1.5,p.y));
    float sky=smoothstep(-.3,1.,n.y);
    float coast=max(0.,side);
    float rim=1.-clamp(dot(n,view),0.,1.);
    vec3 cool=vec3(.13,.38,.76)*(sky+.48*coast);
    vec3 grass=vec3(.23,.48,.055)*bank;
    vec3 outdoor=hemi*(1.-.29*bank)+cool*.53+grass;
    vec3 strip=vec3(1.,.245,.025)*(0.014+.09*abs(side))*(1.-.7*sky);
    vec3 indoor=vec3(.038,.061,.105)+vec3(.24,.56,.94)*pool.g*(.26+.94*sky)+strip;
    // PBR body already receives sky illumination and reflected radiance.
    // Reserve stylized sky fill for legacy finish and mirrors.
    bool enamel=useVinyl>.5&&lacquer<=0.;
    if(enamel)outdoor=hemi*(1.-.29*bank);
    if(lacquer>0.){
        outdoor=mix(outdoor,hemi*(1.-.29*bank)+mutedColor(cool*.53+grass)*.72,coatBalance);
        indoor=mix(indoor,vec3(.04,.049,.064)+vec3(.34,.45,.57)*pool.g*(.26+.94*sky)+strip,coatBalance);
    }
    outdoor=mix(outdoor,hemi,.93*paintDark);
    hemi=mix(outdoor,indoor,enclosure);
    direct*=1.-enclosure;
    bounce=mix((cool*.095+grass*.225)*(1.-paintDark),strip*.32+vec3(.016,.054,.115)*pool.g*(.4+sky),enclosure)*(.45+rim);
    if(enamel)bounce*=enclosure;
    if(windowPane>.5){
        // No body pigment or painted rim lighting on tinted glazing.
        hemi*=.32;
        bounce=vec3(0.);
    }
}
void coatResponse(vec3 p,inout vec3 e,inout vec3 b){
    if(windowPane>.5){
        float luma=dot(e,vec3(.2126,.7152,.0722));
        e=mix(e,vec3(luma),.58)*vec3(.91,1.,.98);
        e*=.76+.62*smoothstep(.42,1.36,luma);
        return;
    }
    coastCoat(p,e,b,lacquer,coatBalance);
}
