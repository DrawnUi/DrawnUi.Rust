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
        float width=.42+d*.203;
        if(x>.8+width)continue;
        float center=.67+d*.012;
        vec2 radial=(vec2(x,-x)-center)/width;
        vec2 cones=max(vec2(0.),1.-radial*radial);
        vec2 core=max(vec2(0.),1.-radial*radial*3.4);
        float spread=dot(cones,cones)+2.2*dot(core,core);
        // Dipped cutoff descends 1.6 cm per metre. Keep spill off roof and glass.
        float low=1.-smoothstep(.38,.78,p.y+.016*d);
        float road=smoothstep(.15,2.55,d);
        float incidence=max(0.,dot(n.xz,-lamp.zw));
        float side=incidence+.19*length(n.xz);
        float facing=max(side,.86*max(0.,n.y)*road);
        float falloff=1./(1.+.013*d*d);
        float fade=(1.-smoothstep(6.,31.,d))*(1.-smoothstep(reach-1.35,reach,d));
        sum+=spread*low*facing*fade*falloff*smoothstep(.05,.6,d);
    }
    return 1.65*sum/(1.+.68*sum);
}
