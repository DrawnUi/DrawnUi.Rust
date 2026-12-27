#define LOCAL_HEADLIGHTS
// Four packed columns per matrix: lamp midpoint in XZ, then forward vector.
// Beam range ends at first car in path. Nearby pairs remain distinguishable.
uniform mat4 lamps0,lamps1,lamps2,lamps3,beamRange,beamHeight,beamSlope;
uniform float beamCount;
float coastLamp(vec3 p,vec3 n,vec4 lamp,float reach,float y,float slope){
    vec2 delta=p.xz-lamp.xy;
    float d=dot(delta,lamp.zw);
    if(d<.05||d>reach)return 0.;
    float height=p.y-y-d*slope;
    float x=abs(dot(delta,vec2(-lamp.w,lamp.z)));
    return coastBeam(x,d,reach,vec3(p.x,height,p.z),n,lamp.zw);
}
// Constant indices avoid dynamic matrix selection inside fragment loop.
#define COAST_LAMP(M,I,J) coastLamp(p,n,M[J],beamRange[I][J],beamHeight[I][J],beamSlope[I][J])
float beamLight(vec3 p,vec3 n){
    float sum=0.;
    if(beamCount>0.)sum+=COAST_LAMP(lamps0,0,0);
    if(beamCount>1.)sum+=COAST_LAMP(lamps0,0,1);
    if(beamCount>2.)sum+=COAST_LAMP(lamps0,0,2);
    if(beamCount>3.)sum+=COAST_LAMP(lamps0,0,3);
    if(beamCount>4.)sum+=COAST_LAMP(lamps1,1,0);
    if(beamCount>5.)sum+=COAST_LAMP(lamps1,1,1);
    if(beamCount>6.)sum+=COAST_LAMP(lamps1,1,2);
    if(beamCount>7.)sum+=COAST_LAMP(lamps1,1,3);
    if(beamCount>8.)sum+=COAST_LAMP(lamps2,2,0);
    if(beamCount>9.)sum+=COAST_LAMP(lamps2,2,1);
    if(beamCount>10.)sum+=COAST_LAMP(lamps2,2,2);
    if(beamCount>11.)sum+=COAST_LAMP(lamps2,2,3);
    if(beamCount>12.)sum+=COAST_LAMP(lamps3,3,0);
    if(beamCount>13.)sum+=COAST_LAMP(lamps3,3,1);
    if(beamCount>14.)sum+=COAST_LAMP(lamps3,3,2);
    if(beamCount>15.)sum+=COAST_LAMP(lamps3,3,3);
    return 1.65*sum/(1.+.68*sum);
}

#undef COAST_LAMP
