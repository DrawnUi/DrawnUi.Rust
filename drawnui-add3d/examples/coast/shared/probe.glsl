//!include world/reflection.sksl
uniform sampler2D tunnelCoordinates;
uniform vec2 probeRange;
#ifdef COAST_GLAZING
uniform vec4 portalA,portalB;
uniform float lacquer,paintDark,windowPane,useVinyl;
#endif
// Trace against nearby strips in track tangent space. Ambient probe is replaced
// inside tunnel. Add reflected emitters after indirect-light modulation.
vec3 localReflection(vec3 p,vec3 r,float rough,vec3 fresnel,vec4 bounds,inout vec3 env){
#ifdef COAST_GLAZING
    // Keep sun glints and direct emitter radiance. Reduce broad sky
    // response on enamel only, including physical clearcoat.
    if(useVinyl>.5&&lacquer<=0.){
        vec3 broad=min(env,vec3(1.8));
        env+=.43*mutedColor(broad)-broad;
    }
    if(p.y>17.&&r.y>.04&&rough<.32){
        float steel=max(portalOcclusion(p,r,portalA,rough),portalOcclusion(p,r,portalB,rough));
        env*=1.-.85*steel*(1.-smoothstep(.2,.32,rough));
    }
#endif
    vec4 field=textureLod(tunnelCoordinates,(p.xz-bounds.xy)*bounds.zw,0.)*255.;
    float s=(256.*field.r+field.g)*.01;
    float weight=worldZoneWeight(min(s,probeRange.x-s),6.)*probeRange.y;
    if(weight<=0.)return vec3(0.);
    float x=field.b/14.-9.;
    float angle=-field.a/70.-3.;
    vec2 lateral=vec2(cos(angle),-sin(angle));
    vec3 ray=vec3(dot(r.xz,lateral),r.y,dot(r.xz,-lateral.yx*vec2(-1.,1.)));
    float softness=rough*rough;
    float t=(8.77-p.y)/max(.035,ray.y);
    float across=abs(x+t*ray.x);
    float lampX=abs(across-3.44);
    float lampS=abs(mod(s+t*ray.z+6.,12.)-6.);
    float width=worldStripWidth(.24,softness,2.45,t,.014);
    float beam=worldStripProfile(lampX,width)*worldStripEnd(lampS,1.55,2.25+width);
    beam*=smoothstep(.08,.26,ray.y);
    float wall=(7.105-sign(ray.x)*x)/max(.02,abs(ray.x));
    float height=p.y+wall*ray.y;
    float band=abs(height-1.4);
    float stripe=worldStripProfile(band,worldStripWidth(.082,softness,.92,wall,.009))*worldStripEnd(wall,15.,36.);
    float hitS=s+wall*ray.z;
    stripe*=smoothstep(2.1,2.9,abs(hitS-(ray.x<0.?120.:360.)+.5));
    stripe*=.38+.62*smoothstep(.02,.11+softness,abs(mod(hitS+1.5,3.)-1.5));
    float wash=exp(-lampX*.75-lampS*.38)*smoothstep(.12,.38,ray.y);
    env=mix(env,coastInterior(ray,height,wash,wall),weight);
    vec3 lights=vec3(.60,.86,1.)*(beam*3.35+wash*.74)+vec3(1.,.38,.048)*stripe*1.55;
    return weight*lights*(.075+min(fresnel,vec3(.36)))/(1.+3.*softness);
}

