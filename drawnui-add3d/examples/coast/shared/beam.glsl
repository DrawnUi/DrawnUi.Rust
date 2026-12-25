#define LOCAL_HEADLIGHTS
// Four packed columns per matrix: lamp midpoint in XZ, then forward vector.
// Beam range ends at first car in path. Nearby pairs remain distinguishable.
uniform mat4 lamps0,lamps1,lamps2,lamps3,beamRange,beamHeight,beamSlope;
uniform float beamCount;
float beamOne(vec4 lamp,float reach,float base,float slope,vec3 p,vec3 n){
    vec2 delta=p.xz-lamp.xy;
    float d=dot(delta,lamp.zw);
    if(d<.05||d>reach)return 0.;
    float height=p.y-base-d*slope;
    float x=abs(dot(delta,vec2(-lamp.w,lamp.z)));
    return coastBeam(x,d,reach,vec3(p.x,height,p.z),n,lamp.zw);
}
// Fixed trip counts and one matrix per loop: every index is a constant once unrolled
// (a uniform matrix read with a changing index is slow on mobile GPUs).
float beamLight(vec3 p,vec3 n){
    float sum=0.;
    int count=int(beamCount);
    for(int j=0;j<4;j++)if(j<count)sum+=beamOne(lamps0[j],beamRange[0][j],beamHeight[0][j],beamSlope[0][j],p,n);
    if(count>4){
        for(int j=0;j<4;j++)if(j+4<count)sum+=beamOne(lamps1[j],beamRange[1][j],beamHeight[1][j],beamSlope[1][j],p,n);
        if(count>8){
            for(int j=0;j<4;j++)if(j+8<count)sum+=beamOne(lamps2[j],beamRange[2][j],beamHeight[2][j],beamSlope[2][j],p,n);
            for(int j=0;j<4;j++)if(j+12<count)sum+=beamOne(lamps3[j],beamRange[3][j],beamHeight[3][j],beamSlope[3][j],p,n);
        }
    }
    return 1.65*sum/(1.+.68*sum);
}
