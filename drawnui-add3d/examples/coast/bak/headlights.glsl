#define LOCAL_HEADLIGHTS
// Four packed columns per matrix: lamp midpoint in XZ, then forward vector.
// Beam range ends at first car in path. Nearby pairs remain distinguishable.
uniform mat4 lamps0,lamps1,lamps2,lamps3,beamRange,beamHeight,beamSlope;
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
        float height=p.y-beamHeight[i/4][j]-d*beamSlope[i/4][j];
        float x=abs(dot(delta,vec2(-lamp.w,lamp.z)));
        float width=.28+.395*d;
        if(x>.8+width)continue;
        float center=.59+.045*d;
        vec2 radial=(vec2(x,-x)-center)/width;
        vec2 cones=1.-smoothstep(vec2(.42),vec2(1.),abs(radial));
        float spread=(cones.x+cones.y)*1.65/(1.+.008*d*d);
        float low=1.-smoothstep(.40-.015*d,.675-.015*d,height);
        float road=smoothstep(.12,1.95,d);
        float incidence=max(0.,dot(n.xz,-lamp.zw));
        float side=incidence+.19*length(n.xz);
        float facing=max(side,.64*max(0.,n.y)*road);
        float fade=(1.-smoothstep(6.,31.,d))*(1.-smoothstep(reach-1.35,reach,d));
        sum+=spread*low*facing*fade*smoothstep(.05,.45,d);
    }
    return 1.65*sum/(1.+.68*sum);
}
