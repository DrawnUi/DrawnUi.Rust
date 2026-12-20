#define MATERIAL_SURFACE
uniform float time;
void materialSurface(vec3 pos,vec2 uv,vec4 attr,vec4 inst,inout vec3 albedo,inout vec3 n,inout vec3 coat){
    if(max(inst.z,inst.w)<.005)return;
    vec3 local=attr.wxy;
    vec3 dx=dFdx(local),dy=dFdy(local);
    float pixel=max(length(dx),length(dy));
    if(inst.w>.005){
        float snow=coastSnowCover(local.xz+vec2(.37,-.72)*local.y,n.y,inst.w,pixel);
        albedo=mix(albedo,vec3(.85,.92,1.),snow*mix(.61,.94,useVinyl));
    }
    if(inst.z>.005){
        vec3 panel=cross(dx,dy);
        panel/=max(length(panel),1.e-12);
        vec4 bead=coastWater(local,panel,n.y,time,inst.z,pixel);
        vec3 u=cross(dFdy(pos),n),v=cross(n,dFdx(pos));
        float area=dot(dFdx(pos),u);
        vec3 slope=(u*dot(dx,bead.xyz)+v*dot(dy,bead.xyz))*sign(area)/max(abs(area),1.e-12);
        float rim=length(slope);
        n=normalize(n+.86*slope);
        coat=normalize(coat+1.06*slope);
        albedo=albedo*(1.-.38*bead.w)+vec3(.31,.39,.48)*(.55*rim+max(0.,slope.y));
    }
}
