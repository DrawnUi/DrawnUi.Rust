#define LOCAL_HEADLIGHTS
// Four packed columns per matrix: lamp midpoint in XZ, then forward vector.
// Beam range ends at first car in path. Nearby pairs remain distinguishable.
uniform mat4 lamps0,lamps1,lamps2,lamps3,beamRange;
uniform float beamCount;
float beamLight(vec3 p,vec3 n){
    float sum=0.;
    for(int i=0;i<16;i++){
        if(i>=int(beamCount))break;
        int j=i%4;
        vec4 lamp=i<4?lamps0[j]:i<8?lamps1[j]:i<12?lamps2[j]:lamps3[j];
        vec2 delta=p.xz-lamp.xy;
        float d=dot(delta,lamp.zw);
        float reach=beamRange[i/4][j];
        if(d<.05||d>reach)continue;
        float x=abs(dot(delta,vec2(-lamp.w,lamp.z)));
        float width=.39+d*.185;
        if(x>.8+width)continue;
        float center=.67+d*.024;
        vec2 radial=(vec2(x,-x)-center)/width;
        vec2 cones=max(vec2(0.),1.-radial*radial);
        vec2 core=max(vec2(0.),1.-radial*radial*4.2);
        float spread=dot(cones,cones)+2.2*dot(core,core);
        float low=1.-smoothstep(.62+.008*d,1.08+.017*d,p.y);
        float road=smoothstep(.6,4.5,d);
        float incidence=max(0.,dot(n.xz,-lamp.zw));
        float side=incidence+.19*length(n.xz);
        float facing=max(side,.64*max(0.,n.y)*road);
        float fade=(1.-smoothstep(6.,31.,d))*(1.-smoothstep(reach-1.35,reach,d));
        sum+=spread*low*facing*fade*smoothstep(.05,.6,d);
    }
    return 1.65*sum/(1.+.68*sum);
}
