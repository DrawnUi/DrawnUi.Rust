#define MATERIAL_SURFACE
uniform float time,rainFilm,snowBlend;
// Swap shoulder occlusion for lap coverage during snowfall transitions.
#define MATERIAL_DECAL
void roadRipple(vec3 pos,vec2 uv,float film,inout vec3 normal,inout vec3 albedo){
    if(snowBlend>0. && snowBlend<1.)
        albedo*=mix(.62,.98,smoothstep(.048,.078,min(uv.x,1.-uv.x)));
    if(rainFilm<=0.)return;
    float pixel=max(length(dFdx(pos)),length(dFdy(pos)));
    if(film>.18&&pixel<.045){
        vec2 tilt=coastRipple(pos.xz,time,pixel)*(.28*rainFilm*smoothstep(.18,.76,film));
        normal=normalize(normal+vec3(tilt.x,0.,tilt.y)*(1.-smoothstep(.018,.045,pixel)));
    }
}
#define materialSurface(p,u,a,d,c,n,b) roadRipple(p,u,wet,n,c)
