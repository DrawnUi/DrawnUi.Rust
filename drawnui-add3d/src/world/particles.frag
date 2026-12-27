in vec4 ink;
in vec2 st;
out vec4 frag;
#ifdef PARTICLE_SHEET
in vec4 cells;
in float frameMix;
uniform sampler2D baseMap;
uniform vec2 sheetCells;
#endif
//!include world/particles.sksl
#ifdef WORLD_DEPTH_FADE
// Soft depth fade (Material3D::depth_fade), as in standard.frag.
uniform float depthFade;
uniform sampler2D opaqueDepthMap;
uniform vec3 depthCamera;
float eyeDepth(float z){
    return depthCamera.z>0.?mix(depthCamera.x,depthCamera.y,z)
        :2.*depthCamera.x*depthCamera.y/(depthCamera.y+depthCamera.x-(z*2.-1.)*(depthCamera.y-depthCamera.x));
}
#endif
void main(){
#ifdef PARTICLE_SHEET
    // Half a texel of the level in use stays free at the edge of a frame: its neighbours never show.
    vec2 p=vec2(st.x,-st.y)*.5+.5;
    vec2 edge=min(max(fwidth(p)*.5,.5*sheetCells/vec2(textureSize(baseMap,0))),vec2(.5));
    p=clamp(p,edge,1.-edge);
    vec4 picture=particlePicture(texture(baseMap,(cells.xy+p)/sheetCells),texture(baseMap,(cells.zw+p)/sheetCells),frameMix);
    float a=ink.a;
#else
    float a=ink.a*particleCoverage(st);
#endif
#ifdef WORLD_DEPTH_FADE
    if(depthFade>0.)a*=clamp((eyeDepth(texelFetch(opaqueDepthMap,ivec2(gl_FragCoord.xy),0).r)-eyeDepth(gl_FragCoord.z))/depthFade,0.,1.);
#endif
#ifdef PARTICLE_SHEET
    frag=vec4(ink.rgb*picture.rgb*a,picture.a*a);
#else
    frag=vec4(ink.rgb*a,a);
#endif
}