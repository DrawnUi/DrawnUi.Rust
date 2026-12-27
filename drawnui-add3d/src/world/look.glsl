
uniform vec3 lookGain;
// Shift, saturation, coverage (0 additive, 1 opaque, 2 from alpha), table on.
uniform vec4 lookGrade;
//!include world/look.sksl
#ifdef WORLD_LOOK_TABLE
uniform sampler2D lookTable;
vec3 worldLookTable(vec3 c){
    vec4 q=worldLookCell(c,float(textureSize(lookTable,0).y));
    return mix(textureLod(lookTable,q.xy,0.).rgb,textureLod(lookTable,q.zy,0.).rgb,q.w);
}
#endif
void main(){
    worldMain();
#ifdef FINISH_LIGHT
    // The bloom source of an HDR frame holds light, not colors to grade.
    if(stage>0)return;
#endif
    float cover=lookGrade.z>1.5?LOOK_OUT.a:lookGrade.z;
    vec3 c=worldLook(LOOK_OUT.rgb,cover,lookGain,lookGrade.x,lookGrade.y);
#ifdef WORLD_LOOK_TABLE
    if(lookGrade.w>0.){
        if(cover>0.)c=worldLookTable(min(c/max(cover,.001),vec3(1.)))*cover+max(c-vec3(cover),vec3(0.));
        else c=max(worldLookTable(min(c,vec3(1.)))-worldLookTable(vec3(0.)),vec3(0.));
    }
#endif
    LOOK_OUT.rgb=c;
}
