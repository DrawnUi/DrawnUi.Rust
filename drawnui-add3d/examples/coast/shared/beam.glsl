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
        sum+=coastBeam(x,d,reach,vec3(p.x,height,p.z),n,lamp.zw);
    }
    return 1.65*sum/(1.+.68*sum);
}
