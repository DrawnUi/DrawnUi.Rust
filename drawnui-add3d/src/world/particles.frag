#version 330 core
in vec4 ink;
in vec2 st;
out vec4 frag;
//!include world/particles.sksl
// Soft depth fade (Material3D::depth_fade), as in standard.frag.
uniform float depthFade;
uniform sampler2D opaqueDepthMap;
uniform vec3 depthCamera;
float eyeDepth(float z){
    return depthCamera.z>0.?mix(depthCamera.x,depthCamera.y,z)
        :2.*depthCamera.x*depthCamera.y/(depthCamera.y+depthCamera.x-(z*2.-1.)*(depthCamera.y-depthCamera.x));
}
void main(){
    float a=ink.a*particleCoverage(st);
    if(depthFade>0.)a*=clamp((eyeDepth(texelFetch(opaqueDepthMap,ivec2(gl_FragCoord.xy),0).r)-eyeDepth(gl_FragCoord.z))/depthFade,0.,1.);
    frag=vec4(ink.rgb*a,a);
}