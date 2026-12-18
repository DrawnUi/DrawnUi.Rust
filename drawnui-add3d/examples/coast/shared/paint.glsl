#define LOCAL_REFLECTION
uniform sampler2D roadAmbient;
uniform vec2 roadCenter;
uniform float lacquer;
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
    if(lacquer>0.){
        outdoor=mix(outdoor,hemi*(1.-.29*bank)+mutedColor(cool*.53+grass)*.72,coatBalance);
        indoor=mix(indoor,vec3(.04,.049,.064)+vec3(.34,.45,.57)*pool.g*(.26+.94*sky)+strip,coatBalance);
    }
    hemi=mix(outdoor,indoor,enclosure);
    direct*=1.-enclosure;
    bounce=mix(cool*.095+grass*.225,strip*.32+vec3(.016,.054,.115)*pool.g*(.4+sky),enclosure)*(.45+rim);
}
void coatResponse(vec3 p,inout vec3 e,inout vec3 b){coastCoat(p,e,b,lacquer,coatBalance);}
