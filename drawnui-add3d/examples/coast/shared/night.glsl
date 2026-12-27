#undef main
uniform float nightLevel;
void main(){
    coastBase();
    if(nightLevel<=0. || P.y>=25.4)return;
    float dist=distance(P,eye);
    if(dist>=92.)return;
    float outside=textureLod(lightField,(P.xz-lightBounds.xy)*lightBounds.zw,0.).a;
    if(outside<=.01)return;
    vec3 n=normalize(N)*(gl_FrontFacing?1.:-1.);
    float beam=beamLight(P,n)*outside*(1.-smoothstep(48.,92.,dist));
    if(beam<.0001)return;
    vec3 pigment=baseColor.rgb*C.rgb;
    if(hasBase)pigment*=texture(baseMap,UV).rgb;
    vec3 radiance=pow(max(outputColor.rgb,vec3(0.)),vec3(2.2));
    // Preserve low-beam spill across dark pavement near bumper. Keep
    // reflective vertical faces on existing pigment response.
    float road=smoothstep(.76,.96,n.y);
    radiance+=vec3(.69,.84,1.)*beam*(.042+.53*pigment+.095*road);
    outputColor.rgb=pow(radiance,vec3(1./2.2));
}
