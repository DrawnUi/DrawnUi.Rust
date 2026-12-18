#version 330 core
#define LOCAL_REFLECTION
uniform sampler2D tunnelCoordinates,roadAmbient;
uniform vec2 roadCenter;
uniform float lacquer;
// Fade between full environment response and pigment-preserving finish.
const float coatBalance=.66;
vec3 mutedColor(vec3 c){
    float grey=dot(c,vec3(.2126,.7152,.0722));
    return mix(vec3(grey),c,.36);
}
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
// Recessed chrome sees less of the environment under bodywork. Preserve
// some sky in shade and let overhead fixtures light the barrel independently.
float reflectionFill(float amount,vec4 field,float visibilitySun,vec3 n){
    float outdoor=mix(.22,1.,visibilitySun);
    float overhead=smoothstep(.035,.54,field.g);
    float tunnel=mix(.095,.84,overhead);
    float ground=mix(.47,1.,smoothstep(-.75,.25,n.y));
    return mix(1.,ground*mix(tunnel,outdoor,field.a),amount);
}
// Limit broad sky, ground and wall reflections on enamel. Preserve HDR
// hot spots, direct sun and separately traced tunnel emitters.
void coatResponse(vec3 pigment,inout vec3 env,inout vec3 bounce){
    if(lacquer<=0.)return;
    vec3 broad=min(env,vec3(1.65));
    vec3 response=mix(vec3(.32),vec3(.67),pigment);
    env+=coatBalance*(mutedColor(broad)*response-broad);
    bounce=mix(bounce,mutedColor(bounce)*(.14+.16*pigment),coatBalance);
}
uniform vec2 probeRange;
// Trace against nearby strips in track tangent space. Ambient probe is replaced
// inside tunnel. Add reflected emitters after indirect-light modulation.
vec3 localReflection(vec3 p,vec3 r,float rough,vec3 fresnel,vec4 bounds,inout vec3 env){
    vec4 field=textureLod(tunnelCoordinates,(p.xz-bounds.xy)*bounds.zw,0.)*255.;
    float s=(256.*field.r+field.g)*.01;
    float weight=smoothstep(0.,6.,min(s,probeRange.x-s))*probeRange.y;
    if(weight<=0.)return vec3(0.);
    float x=field.b/14.-9.;
    float angle=-field.a/70.-3.;
    vec2 lateral=vec2(cos(angle),-sin(angle));
    vec3 ray=vec3(dot(r.xz,lateral),r.y,dot(r.xz,-lateral.yx*vec2(-1.,1.)));
    env=mix(env,vec3(.09,.16,.27),weight);
    float softness=rough*rough;
    float t=(8.77-p.y)/max(.035,ray.y);
    float across=abs(x+t*ray.x);
    float lampX=abs(across-3.44);
    float lampS=abs(mod(s+t*ray.z+6.,12.)-6.);
    float width=.24+softness*2.45+t*.014;
    float beam=exp(-pow(lampX/width,2.))*(1.-smoothstep(1.55,2.25+width,lampS));
    beam*=smoothstep(.08,.26,ray.y);
    float wall=(7.105-sign(ray.x)*x)/max(.02,abs(ray.x));
    float band=abs(p.y+wall*ray.y-1.4);
    float stripe=exp(-pow(band/(.082+softness*.92+wall*.009),2.))*(1.-smoothstep(15.,36.,wall));
    float hitS=s+wall*ray.z;
    stripe*=smoothstep(2.1,2.9,abs(hitS-(ray.x<0.?120.:360.)+.5));
    stripe*=.38+.62*smoothstep(.02,.11+softness,abs(mod(hitS+1.5,3.)-1.5));
    float wash=exp(-lampX*.75-lampS*.38)*smoothstep(.12,.38,ray.y);
    vec3 lights=vec3(.60,.86,1.)*(beam*3.35+wash*.74)+vec3(1.,.38,.048)*stripe*1.55;
    return weight*lights*(.075+min(fresnel,vec3(.36)))/(1.+3.*softness);
}
