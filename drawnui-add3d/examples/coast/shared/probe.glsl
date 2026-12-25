//!include world/reflection.sksl
uniform sampler2D tunnelCoordinates;
uniform vec2 probeRange;
#ifdef COAST_GLAZING
uniform vec4 portalA,portalB;
uniform float lacquer,paintDark,windowPane,useVinyl;
#endif
// Trace against nearby strips in track tangent space. Ambient probe is replaced
// inside tunnel. Add reflected emitters after indirect-light modulation.
bool lrKept=false;
vec3 lrR,lrP,lrRay,lrInterior;
float lrWeight,lrT,lrLampX,lrLampS,lrBeamUp,lrWall,lrBand,lrEnd,lrGap,lrDash,lrWash;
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
#ifndef COAST_NO_SHARE
    // The coat layer traces the same ray as the base layer when both normals agree (no normal
    // map, no rain beads): the parts that do not depend on roughness are kept from that call.
    if(!lrKept||any(notEqual(r,lrR))||any(notEqual(p,lrP))){
        lrKept=true; lrR=r; lrP=p;
#endif
    vec4 field=textureLod(tunnelCoordinates,(p.xz-bounds.xy)*bounds.zw,0.)*255.;
    float s=(256.*field.r+field.g)*.01;
    lrWeight=worldZoneWeight(min(s,probeRange.x-s),6.)*probeRange.y;
    if(lrWeight>0.){
    float x=field.b/14.-9.;
    float angle=-field.a/70.-3.;
    vec2 lateral=vec2(cos(angle),-sin(angle));
    lrRay=vec3(dot(r.xz,lateral),r.y,dot(r.xz,-lateral.yx*vec2(-1.,1.)));
    lrT=(8.77-p.y)/max(.035,lrRay.y);
    float across=abs(x+lrT*lrRay.x);
    lrLampX=abs(across-3.44);
    lrLampS=abs(mod(s+lrT*lrRay.z+6.,12.)-6.);
    lrBeamUp=smoothstep(.08,.26,lrRay.y);
    lrWall=(7.105-sign(lrRay.x)*x)/max(.02,abs(lrRay.x));
    float height=p.y+lrWall*lrRay.y;
    lrBand=abs(height-1.4);
    lrEnd=worldStripEnd(lrWall,15.,36.);
    float hitS=s+lrWall*lrRay.z;
    lrGap=smoothstep(2.1,2.9,abs(hitS-(lrRay.x<0.?120.:360.)+.5));
    lrDash=abs(mod(hitS+1.5,3.)-1.5);
    lrWash=exp(-lrLampX*.75-lrLampS*.38)*smoothstep(.12,.38,lrRay.y);
    lrInterior=coastInterior(lrRay,height,lrWash,lrWall);
    }
#ifndef COAST_NO_SHARE
    }
#endif
    float weight=lrWeight;
    if(weight<=0.)return vec3(0.);
    float softness=rough*rough;
    float width=worldStripWidth(.24,softness,2.45,lrT,.014);
    float beam=worldStripProfile(lrLampX,width)*worldStripEnd(lrLampS,1.55,2.25+width);
    beam*=lrBeamUp;
    float stripe=worldStripProfile(lrBand,worldStripWidth(.082,softness,.92,lrWall,.009))*lrEnd;
    stripe*=lrGap;
    stripe*=.38+.62*smoothstep(.02,.11+softness,lrDash);
    float wash=lrWash;
    env=mix(env,lrInterior,weight);
    vec3 lights=vec3(.60,.86,1.)*(beam*3.35+wash*.74)+vec3(1.,.38,.048)*stripe*1.55;
    return weight*lights*(.075+min(fresnel,vec3(.36)))/(1.+3.*softness);
}

